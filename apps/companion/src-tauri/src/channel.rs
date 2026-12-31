//! Which app this build is: the released one, or the beta that is installed
//! beside it (Cargo feature `beta`, switched on by `tauri.beta.conf.json`).
//! The two share a machine, so whatever is registered with the system under a
//! name (identifier, credential store, link schemes) must differ.

pub(crate) const BETA: bool = cfg!(feature = "beta");

/// Service name of the remembered vault passphrase in the OS credential store.
#[cfg_attr(mobile, allow(dead_code))]
pub(crate) const KEYSTORE_SERVICE: &str = if BETA { "org.raumdock.subraum.beta" } else { singularity_client::keystore::KEYSTORE_SERVICE };

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn overlay() -> Value {
        serde_json::from_str(include_str!("../tauri.beta.conf.json")).unwrap()
    }
    fn base() -> Value {
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap()
    }

    #[test]
    fn the_beta_never_shares_a_registered_name_with_the_released_app() {
        let (o, b) = (overlay(), base());
        assert_eq!(o["identifier"], "org.raumdock.subraum.beta");
        assert_ne!(o["identifier"], b["identifier"]);
        assert_ne!(o["productName"], b["productName"]);
        // The installer ends a running app by the name of its program file: with
        // the same name the beta's update would end the released app.
        assert_eq!(o["mainBinaryName"], "subraum-beta");
        // The installer registers the schemes of the config, not only the app.
        assert_eq!(o["plugins"]["deep-link"]["desktop"]["schemes"], serde_json::json!([]));
        let own = if BETA { &o } else { &b };
        assert_eq!(own["identifier"], KEYSTORE_SERVICE);
    }

    #[test]
    fn the_overlay_builds_a_signed_per_user_installer_with_the_feature() {
        let o = overlay();
        assert_eq!(o["build"]["features"], serde_json::json!(["beta"]));
        assert_eq!(o["build"]["beforeBuildCommand"], "pnpm build:beta");
        assert_eq!(o["bundle"]["targets"], serde_json::json!(["nsis"]));
        assert_eq!(o["bundle"]["createUpdaterArtifacts"], true);
        assert_eq!(o["bundle"]["windows"]["nsis"]["installMode"], "currentUser");
        let u = &o["plugins"]["updater"];
        assert!(u["pubkey"].as_str().unwrap().len() > 80);
        // latest.json is not signed: without this an old, genuine beta could be
        // offered under a new number.
        assert_eq!(u["requireSignedVersion"], true);
        for e in u["endpoints"].as_array().unwrap() {
            assert!(e.as_str().unwrap().starts_with("https://"));
        }
    }

    /// An overlay replaces the window list whole: apart from the title the
    /// beta's window is the released one.
    #[test]
    fn the_beta_window_differs_in_its_title_only() {
        let (mut o, b) = (overlay()["app"]["windows"].clone(), base()["app"]["windows"].clone());
        assert_eq!(o[0]["title"], "subraum beta");
        o[0]["title"] = b[0]["title"].clone();
        assert_eq!(o, b);
    }
}
