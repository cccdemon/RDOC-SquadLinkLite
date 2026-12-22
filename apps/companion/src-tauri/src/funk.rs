//! Funk: the audio side of server voice on a Singularity server.
//!
//! The shell owns the open `AudioRig` while the user is in a Funk channel.
//! `Funk` keeps the control handles (transmit, gains, DSP, devices, earcon,
//! stop); the two transport ends (`opus_rx`, `decode_tx`) are handed out once
//! as `FunkIo` for the voice transport. Mesh/serverless and Funk exclude each
//! other: one audio rig, one microphone at a time.
//!
//! **Lock rule:** every session start (mesh `connect`, the serverless starts,
//! the Funk join) holds `AppState::audio_owner` from its `busy` check until
//! the new session is stored, so two starts cannot both see `Free`. Short
//! commands (stop, transmit, audio setters, `end_funk`) never take it.

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use companion_core::{audio, AudioRig};
use tokio::sync::mpsc;

/// What currently owns the audio: nothing, a mesh/serverless session, or Funk.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Busy {
    Free,
    Mesh,
    Funk,
}

/// Joining Funk is refused while a mesh or serverless session runs.
#[allow(dead_code)] // used by 12b (sg_voice_join)
pub(crate) fn may_join_funk(b: &Busy) -> Result<(), &'static str> {
    match b {
        Busy::Mesh => Err("mesh-active"),
        _ => Ok(()),
    }
}

/// Starting a mesh or serverless session is refused while Funk runs.
pub(crate) fn may_start_mesh(b: &Busy) -> Result<(), &'static str> {
    match b {
        Busy::Funk => Err("funk-active"),
        _ => Ok(()),
    }
}

/// Pure decision behind `busy`: mesh wins (it cannot coexist with Funk anyway).
fn busy_of(mesh: bool, funk: bool) -> Busy {
    if mesh {
        Busy::Mesh
    } else if funk {
        Busy::Funk
    } else {
        Busy::Free
    }
}

/// Who owns the audio right now, read from the app state. Each slot is
/// locked on its own, never nested.
pub(crate) fn busy(state: &crate::AppState) -> Busy {
    let engine = state.engine.lock().unwrap().is_some();
    let serverless = state.serverless.lock().unwrap().is_some();
    let funk = state.funk.lock().unwrap().is_some();
    busy_of(engine || serverless, funk)
}

/// Server voice PTT prefix: empty while transmitting (the server routes by
/// channel, nothing extra rides in the frame), `None` = not transmitting.
fn prefix(on: bool) -> Option<Bytes> {
    if on {
        Some(Bytes::new())
    } else {
        None
    }
}

pub(crate) fn apply_transmit(tx: &audio::TxPrefix, on: bool) {
    *tx.lock().unwrap() = prefix(on);
}

/// The transport ends of the rig, handed out once per Funk session.
#[allow(dead_code)] // used by 12b (becomes the client crate's VoiceIo)
pub(crate) struct FunkIo {
    /// Encoded outgoing frames (only while transmitting: DTX is on).
    pub(crate) opus_rx: mpsc::UnboundedReceiver<Bytes>,
    /// Incoming `(speaker user id, opus)` to decode; an empty payload is a
    /// lost frame.
    pub(crate) decode_tx: mpsc::UnboundedSender<(String, Bytes)>,
    /// Encoder bitrate (0 = Opus auto).
    pub(crate) bitrate: Arc<AtomicU32>,
}

/// A live Funk session's audio side. Dropping it stops the rig's threads
/// (closing the microphone) and clears transmit.
pub(crate) struct Funk {
    #[allow(dead_code)] // used by 12b (sg_voice_current)
    pub(crate) server_id: String,
    #[allow(dead_code)] // used by 12b (sg_voice_current)
    pub(crate) channel_id: String,
    tx: audio::TxPrefix,
    gains: Arc<audio::Gains>,
    dsp: Arc<Mutex<audio::DspConfig>>,
    radio: Arc<Mutex<audio::RadioCfg>>,
    monitor: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    dev_tx: std::sync::mpsc::Sender<audio::DevCmd>,
    earcon: Arc<audio::Earcon>,
}

impl Drop for Funk {
    fn drop(&mut self) {
        apply_transmit(&self.tx, false);
        self.stop.store(true, Ordering::SeqCst);
    }
}

// The setters mirror `Engine`'s one-line setters over the same rig handles.
impl Funk {
    /// Split an open rig into the Funk handles and the transport ends. Server
    /// voice never sends silent frames, so DTX is switched on here.
    pub(crate) fn new(rig: AudioRig, server_id: String, channel_id: String) -> (Funk, FunkIo) {
        rig.dtx.store(true, Ordering::SeqCst);
        let io = FunkIo { opus_rx: rig.opus_rx, decode_tx: rig.decode_tx, bitrate: rig.bitrate };
        let funk = Funk {
            server_id,
            channel_id,
            tx: rig.tx,
            gains: rig.gains,
            dsp: rig.dsp,
            radio: rig.radio,
            monitor: rig.monitor,
            stop: rig.stop,
            dev_tx: rig.dev_tx,
            earcon: rig.earcon,
        };
        (funk, io)
    }

    /// PTT: an onset plays the local click, as the mesh does for its own
    /// transmit; a release is silent.
    pub(crate) fn set_transmit(&self, on: bool) {
        self.update_transmit(|_| on);
    }

    pub(crate) fn toggle_transmit(&self) {
        self.update_transmit(|was| !was);
    }

    /// Read the old state and write the new one under one lock, so two
    /// concurrent onsets cannot both click. The click itself runs unlocked.
    fn update_transmit(&self, next: impl FnOnce(bool) -> bool) {
        let onset = {
            let mut tx = self.tx.lock().unwrap();
            let was = tx.is_some();
            let on = next(was);
            *tx = prefix(on);
            on && !was
        };
        if onset {
            self.earcon.click();
        }
    }

    pub(crate) fn set_master_volume(&self, v: f32) {
        self.gains.set_master(v);
    }
    /// Per-speaker volume, keyed by the member's Singularity user id (the id
    /// the transport passes as speaker).
    pub(crate) fn set_peer_volume(&self, user_id: &str, v: f32) {
        self.gains.set_peer(user_id, v);
    }
    pub(crate) fn set_dsp(&self, cfg: audio::DspConfig) {
        *self.dsp.lock().unwrap() = cfg;
    }
    pub(crate) fn set_radio(&self, cfg: audio::RadioCfg) {
        *self.radio.lock().unwrap() = cfg;
    }
    pub(crate) fn set_monitor(&self, on: bool) {
        self.monitor.store(on, Ordering::SeqCst);
    }
    pub(crate) fn set_input_device(&self, name: Option<String>) {
        let _ = self.dev_tx.send(audio::DevCmd::SetInput(name));
    }
    pub(crate) fn set_output_device(&self, name: Option<String>) {
        let _ = self.dev_tx.send(audio::DevCmd::SetOutput(name));
    }
    pub(crate) fn set_earcon(&self, on: bool) {
        self.earcon.set_enabled(on);
    }
    pub(crate) fn set_earcon_volume(&self, v: f32) {
        self.earcon.set_volume(v);
    }
    pub(crate) fn ptt_latch_cue(&self, on: bool) {
        self.earcon.latch_cue(on);
    }
}

/// Open the audio rig on the blocking pool, split it, and hand the transport
/// ends to `join`. Audio failure (error or panic) → `"audio"` (detail logged
/// only) and `join` is never called. A failed `join` drops the `Funk`, which
/// stops the rig; its error code is passed through.
///
/// The `Funk` is built inside the blocking task, so its `Drop` owns the rig
/// from the moment the devices are open: if this future is dropped while the
/// open is still running, tokio drops the unread output and the rig stops.
///
/// The caller holds `AppState::audio_owner` from its `busy` check until the
/// returned `Funk` is stored (see the module's lock rule).
#[allow(dead_code)] // used by 12b (sg_voice_join)
pub(crate) async fn join_with<A, J, Fut>(
    server_id: String,
    channel_id: String,
    open_audio: A,
    join: J,
) -> Result<Funk, String>
where
    A: FnOnce() -> anyhow::Result<AudioRig> + Send + 'static,
    J: FnOnce(FunkIo) -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    let opened = tauri::async_runtime::spawn_blocking(move || {
        open_audio().map(|rig| Funk::new(rig, server_id, channel_id))
    })
    .await;
    let (funk, io) = match opened {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => {
            eprintln!("funk: audio devices could not be opened: {e}");
            return Err("audio".into());
        }
        Err(e) => {
            eprintln!("funk: audio open task failed: {e}");
            return Err("audio".into());
        }
    };
    // On error `funk` is dropped here, which stops the rig.
    join(io).await?;
    Ok(funk)
}

/// End Funk: take it out of the state; the drop stops the rig and clears
/// transmit. Returns whether a session was running.
pub(crate) fn end_funk(state: &crate::AppState) -> bool {
    let f = state.funk.lock().unwrap().take();
    f.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::AtomicUsize;

    /// An `AudioRig` from plain handles: no devices, no threads. Returns the
    /// mixer map (where earcon sounds land) and the device-switch receiver.
    fn fake_rig() -> (AudioRig, audio::MixMap, std::sync::mpsc::Receiver<audio::DevCmd>) {
        let mix: audio::MixMap = Arc::new(Mutex::new(HashMap::new()));
        let (_opus_tx, opus_rx) = mpsc::unbounded_channel();
        let (decode_tx, _decode_rx) = mpsc::unbounded_channel();
        let (dev_tx, dev_rx) = std::sync::mpsc::channel();
        let rig = AudioRig {
            tx: Arc::new(Mutex::new(None)),
            opus_rx,
            decode_tx,
            gains: Arc::new(audio::Gains::new()),
            dsp: Arc::new(Mutex::new(audio::DspConfig::default())),
            radio: Arc::new(Mutex::new(audio::RadioCfg::default())),
            monitor: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
            bitrate: Arc::new(AtomicU32::new(0)),
            dtx: Arc::new(AtomicBool::new(false)),
            dev_tx,
            earcon: Arc::new(audio::Earcon::new(mix.clone(), Arc::new(AtomicBool::new(true)))),
        };
        (rig, mix, dev_rx)
    }

    fn funk() -> (Funk, FunkIo, audio::MixMap, std::sync::mpsc::Receiver<audio::DevCmd>) {
        let (rig, mix, dev_rx) = fake_rig();
        let (f, io) = Funk::new(rig, "s".into(), "c".into());
        (f, io, mix, dev_rx)
    }

    fn earcon_len(mix: &audio::MixMap) -> usize {
        mix.lock().unwrap().get(audio::EARCON_KEY).map_or(0, |b| b.len())
    }

    /// Run the real mixer once over one speaker's constant signal and return
    /// the loudest output sample — how `Gains` (private fields) is observed.
    fn mixed_peak(gains: Arc<audio::Gains>) -> i16 {
        let mix: audio::MixMap = Arc::new(Mutex::new(HashMap::new()));
        mix.lock().unwrap().insert("member-1".into(), vec![8000i16; audio::FRAME * 3].into());
        let play: audio::Buf = Arc::new(Mutex::new(Default::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let t = {
            let (mix, play, stop) = (mix.clone(), play.clone(), stop.clone());
            let radio = Arc::new(Mutex::new(audio::RadioCfg::default()));
            let rate = Arc::new(AtomicU32::new(audio::OPUS_SR));
            std::thread::spawn(move || audio::mixer_loop(mix, play, rate, gains, radio, stop))
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while play.lock().unwrap().len() < audio::FRAME * 3 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        let peak = play.lock().unwrap().iter().map(|s| s.saturating_abs()).max().unwrap_or(0);
        peak
    }

    #[test]
    fn mesh_and_funk_exclude_each_other() {
        assert_eq!(may_join_funk(&Busy::Mesh), Err("mesh-active"));
        assert_eq!(may_join_funk(&Busy::Free), Ok(()));
        assert_eq!(may_start_mesh(&Busy::Funk), Err("funk-active"));
        assert_eq!(may_start_mesh(&Busy::Free), Ok(()));
        assert_eq!(busy_of(false, false), Busy::Free);
        assert_eq!(busy_of(true, false), Busy::Mesh);
        assert_eq!(busy_of(false, true), Busy::Funk);
    }

    fn app_state(funk: Option<Funk>) -> crate::AppState {
        crate::AppState {
            engine: Mutex::new(None),
            serverless: Mutex::new(None),
            funk: Mutex::new(funk),
            audio_owner: tokio::sync::Mutex::new(()),
            control: Mutex::new(None),
        }
    }

    /// Poll a flag for up to 5 s (the blocking pool finishes asynchronously).
    fn eventually(flag: &AtomicBool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !flag.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        flag.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn a_cancelled_join_still_stops_the_rig() {
        let (rig, _mix, _dev) = fake_rig();
        let (stop, tx) = (rig.stop.clone(), rig.tx.clone());
        *tx.lock().unwrap() = Some(Bytes::new());
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        let joined = Arc::new(AtomicBool::new(false));
        let j = joined.clone();
        let fut = join_with(
            "s".into(),
            "c".into(),
            move || {
                gate_rx.recv().unwrap(); // the devices are "still opening"
                Ok(rig)
            },
            move |_io| {
                j.store(true, Ordering::SeqCst);
                async { Ok(()) }
            },
        );
        // Poll once (the open is spawned), then give up: the future is dropped.
        let r = tokio::time::timeout(std::time::Duration::from_millis(20), fut).await;
        assert!(r.is_err(), "still opening when cancelled");
        assert!(!stop.load(Ordering::SeqCst));
        gate_tx.send(()).unwrap(); // the open finishes with nobody waiting
        assert!(eventually(&stop), "the unread rig is stopped");
        assert!(tx.lock().unwrap().is_none());
        assert!(!joined.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_panicking_audio_open_is_an_audio_error() {
        let r = join_with("s".into(), "c".into(), || -> anyhow::Result<AudioRig> { panic!("device driver") }, |_io| async {
            Ok(())
        })
        .await;
        assert_eq!(r.err().as_deref(), Some("audio"));
    }

    #[tokio::test]
    async fn concurrent_starts_cannot_both_pass_the_busy_check() {
        let state = app_state(None);
        let (locked_tx, locked_rx) = tokio::sync::oneshot::channel::<()>();
        // A Funk join: owner lock → check → slow start → store.
        let funk_start = async {
            let _owner = state.audio_owner.lock().await;
            let ok = may_join_funk(&busy(&state));
            locked_tx.send(()).unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            if ok.is_ok() {
                *state.funk.lock().unwrap() = Some(funk().0);
            }
            ok
        };
        // A mesh connect arriving while the join is still starting.
        let mesh_start = async {
            locked_rx.await.unwrap();
            assert_eq!(busy(&state), Busy::Free, "without the lock it would see a free slot");
            let _owner = state.audio_owner.lock().await;
            may_start_mesh(&busy(&state))
        };
        let (a, b) = tokio::join!(funk_start, mesh_start);
        assert_eq!(a, Ok(()));
        assert_eq!(b, Err("funk-active"));
    }

    #[test]
    fn busy_reads_the_app_state_and_end_funk_stops_the_rig() {
        assert_eq!(busy(&app_state(None)), Busy::Free);
        let (f, _io, _mix, _dev) = funk();
        let (stop, tx) = (f.stop.clone(), f.tx.clone());
        f.set_transmit(true);
        let state = app_state(Some(f));
        assert_eq!(busy(&state), Busy::Funk);
        assert_eq!(may_start_mesh(&busy(&state)), Err("funk-active"));
        assert!(end_funk(&state));
        assert_eq!(busy(&state), Busy::Free);
        assert!(stop.load(Ordering::SeqCst) && tx.lock().unwrap().is_none());
        assert!(!end_funk(&state), "nothing left to end");
    }

    #[test]
    fn audio_commands_reach_funk_without_an_engine() {
        let (f, _io, _mix, _dev) = funk();
        let (tx, monitor) = (f.tx.clone(), f.monitor.clone());
        let state = app_state(Some(f));
        crate::route_audio(&state, |_| panic!("no engine"), |f| f.set_monitor(true));
        crate::route_audio(&state, |_| panic!("no engine"), |f| f.set_transmit(true));
        assert!(monitor.load(Ordering::SeqCst));
        assert!(tx.lock().unwrap().is_some());
        // Nothing open at all: both sides stay untouched.
        crate::route_audio(&app_state(None), |_| panic!("no engine"), |_| panic!("no funk"));
    }

    #[test]
    fn transmit_uses_an_empty_prefix() {
        let tx: audio::TxPrefix = Arc::new(Mutex::new(None));
        apply_transmit(&tx, true);
        assert_eq!(tx.lock().unwrap().as_ref().map(|b| b.len()), Some(0));
        apply_transmit(&tx, false);
        assert!(tx.lock().unwrap().is_none());
    }

    #[test]
    fn transmit_onset_clicks_once_and_toggle_flips() {
        let (f, _io, mix, _dev) = funk();
        f.set_transmit(true);
        assert!(f.tx.lock().unwrap().is_some());
        assert!(earcon_len(&mix) > 0, "onset plays the local click");
        mix.lock().unwrap().clear();
        f.set_transmit(true);
        assert_eq!(earcon_len(&mix), 0, "no edge, no click");
        f.toggle_transmit();
        assert!(f.tx.lock().unwrap().is_none());
        assert_eq!(earcon_len(&mix), 0, "release is silent");
        f.toggle_transmit();
        assert!(f.tx.lock().unwrap().is_some());
    }

    #[tokio::test]
    async fn failed_audio_open_leaves_no_voice_session() {
        let called = Arc::new(AtomicUsize::new(0));
        let c = called.clone();
        let r = join_with("s".into(), "c".into(), || Err(anyhow::anyhow!("no device")), move |_io| {
            c.fetch_add(1, Ordering::SeqCst);
            async { Ok(()) }
        })
        .await;
        assert_eq!(r.err().as_deref(), Some("audio"));
        assert_eq!(called.load(Ordering::SeqCst), 0, "join is never reached");
    }

    #[tokio::test]
    async fn failed_join_drops_the_rig() {
        let (rig, _mix, _dev) = fake_rig();
        let (stop, tx) = (rig.stop.clone(), rig.tx.clone());
        *tx.lock().unwrap() = Some(Bytes::new());
        let r = join_with("s".into(), "c".into(), move || Ok(rig), |_io| async { Err("voice-busy".to_string()) }).await;
        assert_eq!(r.err().as_deref(), Some("voice-busy"), "error code passed through");
        assert!(stop.load(Ordering::SeqCst), "rig threads told to stop");
        assert!(tx.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn successful_join_keeps_the_rig_running() {
        let (mut rig, _mix, _dev) = fake_rig();
        // Hold the far ends of the transport channels to see `join` gets them.
        let (opus_tx, opus_rx) = mpsc::unbounded_channel();
        let (decode_tx, mut decode_rx) = mpsc::unbounded_channel();
        (rig.opus_rx, rig.decode_tx) = (opus_rx, decode_tx);
        opus_tx.send(Bytes::from_static(b"frame")).unwrap();
        let (stop, dtx, bitrate) = (rig.stop.clone(), rig.dtx.clone(), rig.bitrate.clone());
        let got_io = Arc::new(AtomicBool::new(false));
        let g = got_io.clone();
        let f = join_with("srv".into(), "chan".into(), move || Ok(rig), move |mut io: FunkIo| {
            let ok = io.opus_rx.try_recv().ok().as_deref() == Some(&b"frame"[..])
                && io.decode_tx.send(("member-1".into(), Bytes::new())).is_ok()
                && Arc::ptr_eq(&io.bitrate, &bitrate);
            g.store(ok, Ordering::SeqCst);
            async { Ok(()) }
        })
        .await
        .expect("joined");
        assert!(got_io.load(Ordering::SeqCst), "join received the transport ends");
        assert_eq!(decode_rx.try_recv().map(|(who, _)| who).ok().as_deref(), Some("member-1"));
        assert_eq!((f.server_id.as_str(), f.channel_id.as_str()), ("srv", "chan"));
        assert!(!stop.load(Ordering::SeqCst));
        assert!(dtx.load(Ordering::SeqCst), "server voice never sends silent frames");
    }

    #[test]
    fn leaving_clears_transmit() {
        let (f, _io, _mix, _dev) = funk();
        let (stop, tx) = (f.stop.clone(), f.tx.clone());
        f.set_transmit(true);
        drop(f);
        assert!(tx.lock().unwrap().is_none());
        assert!(stop.load(Ordering::SeqCst));
    }

    #[test]
    fn volumes_land_in_the_rig_gains() {
        let (f, _io, _mix, _dev) = funk();
        assert!(mixed_peak(f.gains.clone()) > 1000, "unity gain is audible");
        f.set_master_volume(0.0);
        assert_eq!(mixed_peak(f.gains.clone()), 0, "master muted");
        f.set_master_volume(1.0);
        f.set_peer_volume("member-1", 0.0);
        assert_eq!(mixed_peak(f.gains.clone()), 0, "that speaker muted, keyed by user id");
    }

    #[test]
    fn dsp_radio_and_monitor_land_in_the_rig() {
        let (f, _io, _mix, _dev) = funk();
        f.set_dsp(audio::DspConfig { gate: false, comp_ratio: 7.0, ..audio::DspConfig::default() });
        let d = *f.dsp.lock().unwrap();
        assert!(!d.gate && d.comp_ratio == 7.0);
        f.set_radio(audio::RadioCfg { enabled: true, low_cut: 500.0, ..audio::RadioCfg::default() });
        let r = *f.radio.lock().unwrap();
        assert!(r.enabled && r.low_cut == 500.0);
        f.set_monitor(true);
        assert!(f.monitor.load(Ordering::SeqCst));
    }

    #[test]
    fn device_switches_reach_the_device_thread() {
        let (f, _io, _mix, dev) = funk();
        f.set_input_device(Some("Mic".into()));
        f.set_output_device(None);
        assert!(matches!(dev.try_recv(), Ok(audio::DevCmd::SetInput(Some(n))) if n == "Mic"));
        assert!(matches!(dev.try_recv(), Ok(audio::DevCmd::SetOutput(None))));
    }

    #[test]
    fn earcon_settings_and_latch_cue_use_the_rig_earcon() {
        let (f, _io, mix, _dev) = funk();
        f.set_earcon(false);
        f.set_transmit(true);
        assert_eq!(earcon_len(&mix), 0, "earcon off: no click");
        f.set_transmit(false);
        f.ptt_latch_cue(true);
        assert!(earcon_len(&mix) > 0, "latch cue ignores the toggle");
        mix.lock().unwrap().clear();
        f.set_earcon(true);
        f.set_earcon_volume(0.0);
        f.ptt_latch_cue(false);
        f.set_transmit(true);
        assert_eq!(earcon_len(&mix), 0, "volume 0 mutes click and cue");
    }
}
