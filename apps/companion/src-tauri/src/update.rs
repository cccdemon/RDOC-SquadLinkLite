//! The beta's update: ask, download, install, each only on a click except the
//! asking. The webview never names an address or a file: endpoint and public
//! key are in the config, the plugin checks the signature before installing.
//! In a build without the feature `beta` both commands answer `unavailable`.

use serde::Serialize;
use tauri::AppHandle;

/// What the webview is told about a newer beta.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    pub notes: String,
    /// Set if the new version speaks another Singularity protocol than this
    /// one: servers that were not updated are out of reach afterwards.
    pub needs_proto: Option<u32>,
}

#[cfg(all(desktop, feature = "beta"))]
mod imp {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::Arc;

    use serde_json::Value;
    use tauri::{AppHandle, Emitter, Manager};
    use tauri_plugin_updater::{Update, UpdaterExt};

    use super::Offer;
    use crate::funk::{busy, end_funk, Busy};

    /// `latest.json` carries the protocol in a field of its own. A file without
    /// it, or with nonsense in it, still offers the update, without a warning.
    pub(super) fn needs_proto(raw: &Value, own: u32) -> Option<u32> {
        let n = u32::try_from(raw.get("singularity_proto")?.as_u64()?).ok()?;
        (n != own).then_some(n)
    }

    /// Installing ends the app, so never while somebody talks.
    pub(super) fn may_install(b: &Busy) -> Result<(), &'static str> {
        match b {
            Busy::Free => Ok(()),
            _ => Err("in-voice"),
        }
    }

    /// The click was for the version the bar showed, with its protocol warning.
    /// Another one published meanwhile has to be shown first.
    pub(super) fn same_version(asked: &str, found: &str) -> Result<(), &'static str> {
        if asked == found {
            Ok(())
        } else {
            Err("changed")
        }
    }

    pub(super) static RUNNING: AtomicBool = AtomicBool::new(false);

    /// One download at a time; released when dropped.
    pub(super) struct Guard<'a>(&'a AtomicBool);
    impl<'a> Guard<'a> {
        pub(super) fn take(f: &'a AtomicBool) -> Result<Guard<'a>, &'static str> {
            f.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).map(|_| Guard(f)).map_err(|_| "busy")
        }
    }
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }

    fn failed(what: &str, e: impl std::fmt::Display) -> String {
        eprintln!("update: {what}: {e}");
        "failed".into()
    }

    async fn find(app: &AppHandle) -> Result<Option<Update>, String> {
        let handle = app.clone();
        let updater = app
            .updater_builder()
            .timeout(std::time::Duration::from_secs(600))
            // Windows: runs right before the installer starts and the process
            // ends, so the audio devices are closed in order. Nothing that
            // cannot be undone (`cleanup_before_exit` hides the windows): if
            // Windows refuses to start the installer, the app lives on.
            .on_before_exit(move || {
                if let Some(st) = handle.try_state::<crate::AppState>() {
                    end_funk(&st);
                }
            })
            .build()
            .map_err(|e| failed("setup", e))?;
        updater.check().await.map_err(|e| failed("check", e))
    }

    pub(super) async fn check(app: &AppHandle) -> Result<Option<Offer>, String> {
        Ok(find(app).await?.map(|u| Offer {
            needs_proto: needs_proto(&u.raw_json, singularity_protocol::SINGULARITY_PROTOCOL_VERSION),
            notes: u.body.clone().unwrap_or_default().chars().take(4000).collect(),
            version: u.version.clone(),
        }))
    }

    pub(super) async fn install(app: &AppHandle, version: &str) -> Result<(), String> {
        let _running = Guard::take(&RUNNING)?;
        let st = app.try_state::<crate::AppState>().ok_or("unavailable")?;
        may_install(&busy(&st))?;
        let update = find(app).await?.ok_or("no-update")?;
        same_version(version, &update.version)?;
        let got = Arc::new(AtomicU32::new(0));
        let shown = Arc::new(AtomicU32::new(u32::MAX));
        let ui = app.clone();
        let bytes = update
            .download(
                move |n, total| {
                    let have = got.fetch_add(n as u32, Ordering::Relaxed) as u64 + n as u64;
                    let Some(total) = total.filter(|t| *t > 0) else { return };
                    let percent = (have * 100 / total).min(100) as u32;
                    if shown.swap(percent, Ordering::Relaxed) != percent {
                        let _ = ui.emit("beta-progress", percent);
                    }
                },
                || {},
            )
            .await
            .map_err(|e| failed("download", e))?;
        // Voice may have been joined meanwhile. The lock is held from this
        // check to the end of the process: no session starts in between.
        let _owner = st.audio_owner.lock().await;
        may_install(&busy(&st))?;
        update.install(bytes).map_err(|e| failed("install", e))?;
        // Only reached where the installer does not end the app by itself.
        app.restart();
    }
}

#[cfg(not(all(desktop, feature = "beta")))]
mod imp {
    use super::Offer;
    use tauri::AppHandle;
    pub(super) async fn check(_: &AppHandle) -> Result<Option<Offer>, String> {
        Err("unavailable".into())
    }
    pub(super) async fn install(_: &AppHandle, _: &str) -> Result<(), String> {
        Err("unavailable".into())
    }
}

/// Is there a newer beta? `None` = this one is the newest.
#[tauri::command]
pub async fn beta_check(app: AppHandle) -> Result<Option<Offer>, String> {
    imp::check(&app).await
}

/// Downloads and installs the beta `version` that was offered; the app ends and
/// comes back. Refused with `changed` if another one is the newest by now.
/// Refused in voice (`in-voice`), before the download and before the install.
/// Emits `beta-progress` with whole percents.
#[tauri::command]
pub async fn beta_install(app: AppHandle, version: String) -> Result<(), String> {
    imp::install(&app, &version).await
}

#[cfg(all(test, desktop, feature = "beta"))]
mod tests {
    use super::imp::*;
    use crate::funk::Busy;
    use serde_json::json;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn only_another_protocol_is_named() {
        assert_eq!(needs_proto(&json!({ "singularity_proto": 15 }), 14), Some(15));
        assert_eq!(needs_proto(&json!({ "singularity_proto": 14 }), 14), None);
        for odd in [json!({}), json!({ "singularity_proto": "15" }), json!({ "singularity_proto": -1 }), json!({ "singularity_proto": 1u64 << 40 }), json!(null)] {
            assert_eq!(needs_proto(&odd, 14), None, "{odd}");
        }
    }

    #[test]
    fn voice_of_any_kind_blocks_the_install() {
        assert_eq!(may_install(&Busy::Free), Ok(()));
        assert_eq!(may_install(&Busy::Funk), Err("in-voice"));
        assert_eq!(may_install(&Busy::Mesh), Err("in-voice"));
    }

    #[test]
    fn only_the_offered_version_is_installed() {
        assert_eq!(same_version("0.5.0-beta.12", "0.5.0-beta.12"), Ok(()));
        assert_eq!(same_version("0.5.0-beta.12", "0.5.0-beta.13"), Err("changed"));
    }

    #[test]
    fn a_second_install_is_busy_until_the_first_is_over() {
        let f = AtomicBool::new(false);
        let first = Guard::take(&f).ok().unwrap();
        assert_eq!(Guard::take(&f).err(), Some("busy"));
        drop(first);
        assert!(Guard::take(&f).is_ok());
    }
}
