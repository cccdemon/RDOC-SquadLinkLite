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
use singularity_client::voice::VoiceEvent;
use tokio::sync::mpsc;

/// What currently owns the audio: nothing, a mesh/serverless session, or Funk.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Busy {
    Free,
    Mesh,
    Funk,
}

/// Joining Funk is refused while a mesh or serverless session runs.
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

/// Server voice PTT prefix: the target slot while transmitting (one byte in
/// front of every captured frame, fixed at encode time; 0 = the own
/// channel, 1..=8 a whisper list, 9 the command circle), `None` = not
/// transmitting. One target at a time: there is one prefix.
fn prefix(slot: Option<u8>) -> Option<Bytes> {
    slot.map(|s| Bytes::copy_from_slice(&[s]))
}

/// The slot a prefix transmits to, `None` = not transmitting.
fn slot_of(tx: &Option<Bytes>) -> Option<u8> {
    tx.as_ref().and_then(|b| b.first().copied())
}

pub(crate) fn apply_transmit(tx: &audio::TxPrefix, on: bool) {
    *tx.lock().unwrap() = prefix(on.then_some(0));
}

/// The transport ends of the rig, handed out once per Funk session.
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
    pub(crate) server_id: String,
    pub(crate) channel_id: String,
    tx: audio::TxPrefix,
    gains: Arc<audio::Gains>,
    dsp: Arc<Mutex<audio::DspConfig>>,
    radio: Arc<Mutex<audio::RadioCfg>>,
    monitor: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    dev_tx: std::sync::mpsc::Sender<audio::DevCmd>,
    earcon: Arc<audio::Earcon>,
    /// Set by `Interrupted`, cleared by the next `Joined`: while set, PTT
    /// cannot open transmit (a held key repeats `set_transmit(true)`).
    interrupted: AtomicBool,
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
        // Every session starts silent, whatever the rig was handed over with.
        apply_transmit(&rig.tx, false);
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
            interrupted: AtomicBool::new(false),
        };
        (funk, io)
    }

    /// `Interrupted`: transmit closes and stays closed until `resume`.
    pub(crate) fn interrupt(&self) {
        let mut tx = self.tx.lock().unwrap();
        self.interrupted.store(true, Ordering::SeqCst);
        *tx = None;
    }

    /// `Joined` after an interruption: PTT works again (transmit stays off
    /// until the next press).
    pub(crate) fn resume(&self) {
        self.interrupted.store(false, Ordering::SeqCst);
    }

    /// PTT: an onset plays the local click, as the mesh does for its own
    /// transmit; a release is silent.
    pub(crate) fn set_transmit(&self, on: bool) {
        self.update_transmit(|_| on.then_some(0));
    }

    /// Transmit to `slot` (0 the own channel, 1..=8 a whisper list, 9 the
    /// command circle) or stop (`None`). While a whisper or commander key is
    /// held the voice goes to that target only. The click plays when
    /// transmit starts and when it is redirected to another target.
    pub(crate) fn set_transmit_slot(&self, slot: Option<u8>) {
        self.update_transmit(|_| slot);
    }

    /// The latch: only the own channel can be latched; toggling while any
    /// target is open closes it.
    pub(crate) fn toggle_transmit(&self) {
        self.update_transmit(|was| if was.is_some() { None } else { Some(0) });
    }

    /// Read the old state and write the new one under one lock, so two
    /// concurrent onsets cannot both click. The click itself runs unlocked.
    fn update_transmit(&self, next: impl FnOnce(Option<u8>) -> Option<u8>) {
        let onset = {
            let mut tx = self.tx.lock().unwrap();
            let was = slot_of(&tx);
            // Interrupted: nothing may be captured into a dead session.
            let now = next(was).filter(|_| !self.interrupted.load(Ordering::SeqCst));
            *tx = prefix(now);
            now.is_some() && now != was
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
    pub(crate) fn mention_cue(&self, volume: f32) {
        self.earcon.mention_cue(volume);
    }
    pub(crate) fn join_cue(&self) {
        self.earcon.join_cue();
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

/// `(server_id, channel_id)` of the stored Funk session: the shell's truth.
pub(crate) fn current(state: &crate::AppState) -> Option<(String, String)> {
    state.funk.lock().unwrap().as_ref().map(|f| (f.server_id.clone(), f.channel_id.clone()))
}

/// What `sg_voice_current` returns: the stored Funk session with the mode and
/// path its events last reported (`None` = not reported, or interrupted).
#[derive(Debug, serde::Serialize)]
pub(crate) struct VoiceCurrent {
    pub server_id: String,
    pub channel_id: String,
    pub e2e: Option<bool>,
    pub udp: Option<bool>,
}

/// `current` plus the mode and path from the `VoiceMark`. Locks the mark,
/// then the Funk (the one nested order).
pub(crate) fn current_voice(state: &crate::AppState) -> Option<VoiceCurrent> {
    let mark = state.voice_mark.lock().unwrap();
    let (server_id, channel_id) = current(state)?;
    let of = |v: &Option<(String, bool)>| v.as_ref().filter(|(s, _)| *s == server_id).map(|(_, b)| *b);
    let (e2e, udp) = (of(&mark.e2e), of(&mark.transport));
    Some(VoiceCurrent { server_id, channel_id, e2e, udp })
}

// ---------------------------------------------------------------------------
// Session lifecycle: which voice events end the audio
// ---------------------------------------------------------------------------
//
// The client crate's sink runs while the Manager holds its voice lock, so the
// sink only stamps the event and hands it to a task (`run_teardown`), which
// decides with `voice_action` and acts on `AppState.funk`.
//
// Old-session events must never tear down a newer Funk. The event carries no
// session number, so the shell stamps it at emission time with its own
// `VoiceMark`:
// - `sg_voice_join` sets `joining` (under `audio_owner`) before it leaves the
//   old session, and clears it when the new Funk is stored, with `session`
//   bumped in the same step. The client crate emits every event of a previous
//   session before `voice_join` resolves, so all of them carry
//   `joining = true` and are ignored.
// - An event stamped with another `session` than the one stored now was
//   emitted for an earlier Funk (the task may run late): ignored.
// - Otherwise, for the stored Funk's server: `Left` ends the Funk (the rig
//   stops, transmit is cleared); `Interrupted` keeps the rig (the client
//   crate rejoins with the same `VoiceIo`) but closes transmit and keeps PTT
//   from reopening it until the next `Joined`.
// - The only gap is a new session ending between `voice_join` resolving and
//   the Funk being stored (its `Left` is stamped `joining`).
//   `Joining::store_confirmed` closes it by asking the Manager after the
//   store; the join then fails with the recorded `Left` reason.
// Every event still reaches the webview; nothing is swallowed. Because the UI
// drops voice events while its join is in flight, the command re-checks
// ~200 ms after it returned (`after_join`) and repeats either the transport
// state or a `Left` the UI may have dropped.

/// Reason given when a session ended and no `Left` was recorded for it.
pub(crate) const LEFT_UNKNOWN: &str = "offline";

/// The shell's view of the voice session, as the event sink stamps it.
#[derive(Default)]
pub(crate) struct VoiceMark {
    /// Number of the stored Funk session; bumped each time one is stored.
    session: u64,
    /// Number of `sg_voice_join` calls that got past the busy check.
    joins: u64,
    /// A `sg_voice_join` runs between its start and storing its Funk.
    joining: bool,
    /// The last `Transport` seen since the old session was left (cleared by
    /// `Interrupted`).
    transport: Option<(String, bool)>,
    /// The mode of the last `Joined` / `ModeChanged` seen since the old
    /// session was left (cleared by `Interrupted`).
    e2e: Option<(String, bool)>,
    /// The last `Left` (server, reason) seen since the old session was left.
    left: Option<(String, String)>,
}

impl VoiceMark {
    fn forget_old_session(&mut self) {
        self.transport = None;
        self.e2e = None;
        self.left = None;
    }

    fn left_reason(&self, server_id: &str) -> String {
        match &self.left {
            Some((s, reason)) if s == server_id => reason.clone(),
            _ => LEFT_UNKNOWN.to_string(),
        }
    }
}

/// What the sink knew when an event was emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    session: u64,
    joining: bool,
}

/// A voice event on its way from the sink to the teardown task.
pub(crate) struct VoiceNote {
    server_id: String,
    ev: VoiceEvent,
    stamp: Stamp,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum VoiceAction {
    Keep,
    End,
    /// `Interrupted`: transmit off and locked until `Resume`.
    Interrupt,
    /// `Joined` again after an interruption: PTT may open transmit again.
    Resume,
}

/// The teardown rule (see the section comment). `session` is the number of
/// the Funk stored now, `funk_server` its server (`None` = no Funk).
pub(crate) fn voice_action(
    ev: &VoiceEvent,
    ev_server: &str,
    stamp: Stamp,
    session: u64,
    funk_server: Option<&str>,
) -> VoiceAction {
    if stamp.joining || stamp.session != session || funk_server != Some(ev_server) {
        return VoiceAction::Keep;
    }
    match ev {
        VoiceEvent::Left { .. } => VoiceAction::End,
        VoiceEvent::Interrupted => VoiceAction::Interrupt,
        VoiceEvent::Joined { .. } => VoiceAction::Resume,
        _ => VoiceAction::Keep,
    }
}

/// Sink side: stamp one voice event and remember its transport, mode and
/// `Left` reason. One short shell lock, never a call into the Manager.
#[cfg_attr(mobile, allow(dead_code))]
pub(crate) fn note_voice(state: &crate::AppState, server_id: &str, ev: &VoiceEvent) -> VoiceNote {
    let mut mark = state.voice_mark.lock().unwrap();
    match ev {
        VoiceEvent::Transport { udp } => mark.transport = Some((server_id.to_string(), *udp)),
        VoiceEvent::Left { reason } => mark.left = Some((server_id.to_string(), reason.clone())),
        VoiceEvent::Joined { e2e, .. } | VoiceEvent::ModeChanged { e2e, .. } => {
            mark.e2e = Some((server_id.to_string(), *e2e))
        }
        VoiceEvent::Interrupted => {
            mark.transport = None;
            mark.e2e = None;
        }
        // Every other event (also ones added later) changes nothing here.
        _ => {}
    }
    let stamp = Stamp { session: mark.session, joining: mark.joining };
    VoiceNote { server_id: server_id.to_string(), ev: ev.clone(), stamp }
}

/// Teardown side: apply `voice_action` to the stored Funk. Locks the mark,
/// then the Funk (the only nested order; `store` uses the same one).
pub(crate) fn on_voice(state: &crate::AppState, note: &VoiceNote) -> VoiceAction {
    let ended = {
        let mark = state.voice_mark.lock().unwrap();
        let mut slot = state.funk.lock().unwrap();
        let action =
            voice_action(&note.ev, &note.server_id, note.stamp, mark.session, slot.as_ref().map(|f| f.server_id.as_str()));
        match (&action, slot.as_ref()) {
            (VoiceAction::End, _) => slot.take(),
            (VoiceAction::Interrupt, Some(f)) => {
                f.interrupt();
                return action;
            }
            (VoiceAction::Resume, Some(f)) => {
                f.resume();
                return action;
            }
            _ => return action,
        }
    };
    // Dropped outside the locks: the rig stops and transmit is cleared.
    drop(ended);
    VoiceAction::End
}

/// The teardown task: applies every note in order until the sink is gone.
#[cfg_attr(mobile, allow(dead_code))]
pub(crate) async fn run_teardown(mut rx: mpsc::UnboundedReceiver<VoiceNote>, apply: impl Fn(&VoiceNote)) {
    while let Some(note) = rx.recv().await {
        apply(&note);
    }
}

/// A `sg_voice_join` in progress (taken under `audio_owner`). Dropping it
/// without storing (error, cancel) just ends the join marker.
pub(crate) struct Joining<'a> {
    state: &'a crate::AppState,
    joins: u64,
}

pub(crate) fn begin_join(state: &crate::AppState) -> Joining<'_> {
    let mut mark = state.voice_mark.lock().unwrap();
    mark.joining = true;
    mark.joins += 1;
    mark.forget_old_session();
    Joining { state, joins: mark.joins }
}

impl Joining<'_> {
    /// This join's number, for `after_join`.
    pub(crate) fn joins(&self) -> u64 {
        self.joins
    }

    /// The old session was left: forget its transport and `Left`, so
    /// nothing of it is ever repeated for the new one.
    pub(crate) fn old_session_left(&self) {
        self.state.voice_mark.lock().unwrap().forget_old_session();
    }

    /// Store the joined Funk as a new session; returns its number.
    pub(crate) fn store(self, funk: Funk) -> u64 {
        let mut mark = self.state.voice_mark.lock().unwrap();
        let old = {
            let mut slot = self.state.funk.lock().unwrap();
            mark.session += 1;
            mark.joining = false;
            slot.replace(funk)
        };
        let session = mark.session;
        drop(mark);
        drop(old); // none expected (the join ended it); stop it anyway
        // `Drop` runs next and only clears `joining` again.
        session
    }

    /// Store, then confirm with the Manager (`still_in`: its voice session
    /// is the one just joined). If the session already ended in between,
    /// the Funk is ended again and the join fails with the recorded `Left`
    /// reason (else `LEFT_UNKNOWN`), so the UI never shows a session that
    /// neither the shell nor the Manager has.
    pub(crate) fn store_confirmed(self, funk: Funk, still_in: impl FnOnce() -> bool) -> Result<u64, String> {
        let state = self.state;
        let server_id = funk.server_id.clone();
        let session = self.store(funk);
        if still_in() {
            return Ok(session);
        }
        end_funk(state);
        Err(state.voice_mark.lock().unwrap().left_reason(&server_id))
    }
}

impl Drop for Joining<'_> {
    fn drop(&mut self) {
        self.state.voice_mark.lock().unwrap().joining = false;
    }
}

/// What `sg_voice_join` re-sends ~200 ms after it returned, for events the
/// UI dropped while the join was in flight.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AfterJoin {
    /// Another join started since: that join owns the UI state.
    Nothing,
    /// Still the live session: repeat its last transport state.
    Transport(bool),
    /// The session already ended: send its `Left` (with this reason).
    Left(String),
}

#[cfg_attr(mobile, allow(dead_code))]
pub(crate) fn after_join(state: &crate::AppState, joins: u64, session: u64, server_id: &str) -> AfterJoin {
    let mark = state.voice_mark.lock().unwrap();
    if mark.joins != joins || mark.joining {
        return AfterJoin::Nothing;
    }
    let live = mark.session == session
        && state.funk.lock().unwrap().as_ref().is_some_and(|f| f.server_id == server_id);
    if !live {
        return AfterJoin::Left(mark.left_reason(server_id));
    }
    match &mark.transport {
        Some((s, udp)) if s == server_id => AfterJoin::Transport(*udp),
        _ => AfterJoin::Nothing,
    }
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
            voice_mark: Mutex::new(VoiceMark::default()),
            audio_owner: tokio::sync::Mutex::new(()),
            control: Mutex::new(None),
        }
    }

    fn left() -> VoiceEvent {
        VoiceEvent::Left { reason: "left".into() }
    }

    /// A stored Funk on server "s" via the real join bookkeeping; returns its
    /// stop flag and transmit handle.
    fn store_funk(state: &crate::AppState, server: &str) -> (Arc<AtomicBool>, audio::TxPrefix, u64) {
        let (rig, _mix, _dev) = fake_rig();
        let (f, _io) = Funk::new(rig, server.into(), "c".into());
        let (stop, tx) = (f.stop.clone(), f.tx.clone());
        let session = begin_join(state).store(f);
        (stop, tx, session)
    }

    #[test]
    fn the_teardown_rule() {
        let now = Stamp { session: 3, joining: false };
        let ev_int = VoiceEvent::Interrupted;
        // The stored session's server: Left ends, Interrupted locks transmit,
        // Joined (the rejoin) unlocks it.
        assert_eq!(voice_action(&left(), "s", now, 3, Some("s")), VoiceAction::End);
        assert_eq!(voice_action(&ev_int, "s", now, 3, Some("s")), VoiceAction::Interrupt);
        let joined = VoiceEvent::Joined { channel_id: "c".into(), e2e: false };
        assert_eq!(voice_action(&joined, "s", now, 3, Some("s")), VoiceAction::Resume);
        assert_eq!(voice_action(&joined, "s", Stamp { session: 3, joining: true }, 3, Some("s")), VoiceAction::Keep);
        assert_eq!(voice_action(&VoiceEvent::Transport { udp: true }, "s", now, 3, Some("s")), VoiceAction::Keep);
        // Emitted while a join was in progress: an old session's, ignored.
        let joining = Stamp { session: 3, joining: true };
        assert_eq!(voice_action(&left(), "s", joining, 3, Some("s")), VoiceAction::Keep);
        assert_eq!(voice_action(&ev_int, "s", joining, 3, Some("s")), VoiceAction::Keep);
        // Emitted for an earlier session, processed late: ignored.
        assert_eq!(voice_action(&left(), "s", Stamp { session: 2, joining: false }, 3, Some("s")), VoiceAction::Keep);
        // Another server, or no Funk at all: nothing to end.
        assert_eq!(voice_action(&left(), "other", now, 3, Some("s")), VoiceAction::Keep);
        assert_eq!(voice_action(&left(), "s", now, 3, None), VoiceAction::Keep);
    }

    #[tokio::test]
    async fn a_left_event_for_the_active_server_stops_the_audio() {
        let state = Arc::new(app_state(None));
        let (stop, tx, _) = store_funk(&state, "s");
        apply_transmit(&tx, true);
        let (notes_tx, notes_rx) = mpsc::unbounded_channel();
        let st = state.clone();
        let task = tokio::spawn(run_teardown(notes_rx, move |n| {
            on_voice(&st, n);
        }));
        // Other events and other servers leave it running.
        notes_tx.send(note_voice(&state, "s", &VoiceEvent::Transport { udp: true })).unwrap();
        notes_tx.send(note_voice(&state, "other", &left())).unwrap();
        notes_tx.send(note_voice(&state, "s", &left())).unwrap();
        drop(notes_tx);
        task.await.unwrap();
        assert!(state.funk.lock().unwrap().is_none(), "the Funk is gone");
        assert!(stop.load(Ordering::SeqCst), "the rig was told to stop");
        assert!(tx.lock().unwrap().is_none());
    }

    #[test]
    fn interrupted_clears_transmit_but_keeps_the_session() {
        let state = app_state(None);
        let (stop, tx, _) = store_funk(&state, "s");
        apply_transmit(&tx, true);
        let n = note_voice(&state, "s", &VoiceEvent::Interrupted);
        assert_eq!(on_voice(&state, &n), VoiceAction::Interrupt);
        assert!(tx.lock().unwrap().is_none());
        assert!(state.funk.lock().unwrap().is_some() && !stop.load(Ordering::SeqCst));
        // A held PTT key repeats set_transmit(true): it stays closed.
        crate::route_audio(&state, |_| panic!("no engine"), |f| f.set_transmit(true));
        crate::route_audio(&state, |_| panic!("no engine"), |f| f.toggle_transmit());
        assert!(tx.lock().unwrap().is_none(), "no capture into an interrupted session");
        // The rejoin's Joined unlocks PTT; transmit stays off until pressed.
        let j = note_voice(&state, "s", &VoiceEvent::Joined { channel_id: "c".into(), e2e: false });
        assert_eq!(on_voice(&state, &j), VoiceAction::Resume);
        assert!(tx.lock().unwrap().is_none());
        crate::route_audio(&state, |_| panic!("no engine"), |f| f.set_transmit(true));
        assert!(tx.lock().unwrap().is_some());
    }

    #[tokio::test]
    async fn rejoining_replaces_the_old_session_and_clears_transmit() {
        let state = app_state(None);
        let (old_stop, old_tx, first) = store_funk(&state, "s");
        apply_transmit(&old_tx, true);
        // sg_voice_join's order: mark the join, leave the old session.
        let joining = begin_join(&state);
        assert!(end_funk(&state));
        assert!(old_stop.load(Ordering::SeqCst) && old_tx.lock().unwrap().is_none());
        // The old session's Left is emitted during the join (the client crate
        // guarantees it comes before voice_join resolves)...
        let old_left = note_voice(&state, "s", &left());
        let old_int = note_voice(&state, "s", &VoiceEvent::Interrupted);
        let (rig, _mix, _dev) = fake_rig();
        let (new_stop, new_tx) = (rig.stop.clone(), rig.tx.clone());
        *new_tx.lock().unwrap() = Some(Bytes::new()); // whatever the rig came with
        let f = join_with("s".into(), "c2".into(), move || Ok(rig), |_io| async { Ok(()) }).await.unwrap();
        let second = joining.store(f);
        assert_eq!(second, first + 1);
        assert!(new_tx.lock().unwrap().is_none(), "a new session starts silent");
        // ...and processed only now: the new session survives.
        assert_eq!(on_voice(&state, &old_left), VoiceAction::Keep);
        assert_eq!(on_voice(&state, &old_int), VoiceAction::Keep);
        assert_eq!(current(&state), Some(("s".into(), "c2".into())));
        assert!(!new_stop.load(Ordering::SeqCst));
        // A Left stamped before that join (first session) also spares it.
        let stale = VoiceNote { server_id: "s".into(), ev: left(), stamp: Stamp { session: first, joining: false } };
        assert_eq!(on_voice(&state, &stale), VoiceAction::Keep);
        // The new session's own Left ends it.
        assert_eq!(on_voice(&state, &note_voice(&state, "s", &left())), VoiceAction::End);
        assert!(new_stop.load(Ordering::SeqCst) && current(&state).is_none());
    }

    #[test]
    fn a_failed_join_clears_the_join_marker() {
        let state = app_state(None);
        drop(begin_join(&state));
        let (stop, _tx, _) = store_funk(&state, "s");
        // Not stamped "joining" any more: the Left counts.
        assert_eq!(on_voice(&state, &note_voice(&state, "s", &left())), VoiceAction::End);
        assert!(stop.load(Ordering::SeqCst));
    }

    #[test]
    fn after_join_repeats_transport_for_the_live_session() {
        let state = app_state(None);
        let joining = begin_join(&state);
        let joins = joining.joins();
        note_voice(&state, "s", &VoiceEvent::Transport { udp: true }); // old session's
        joining.old_session_left();
        assert_eq!(after_join(&state, joins, 0, "s"), AfterJoin::Nothing, "still joining");
        note_voice(&state, "s", &VoiceEvent::Transport { udp: false }); // overtook the result
        let (rig, _mix, _dev) = fake_rig();
        let session = joining.store(Funk::new(rig, "s".into(), "c".into()).0);
        assert_eq!(after_join(&state, joins, session, "s"), AfterJoin::Transport(false), "never the old session's value");
        note_voice(&state, "s", &VoiceEvent::Transport { udp: true });
        assert_eq!(after_join(&state, joins, session, "s"), AfterJoin::Transport(true));
        // A newer join owns the UI state: nothing is sent for this one.
        drop(begin_join(&state));
        assert_eq!(after_join(&state, joins, session, "s"), AfterJoin::Nothing);
    }

    #[test]
    fn after_join_resends_a_left_the_ui_may_have_dropped() {
        let state = app_state(None);
        let joining = begin_join(&state);
        let joins = joining.joins();
        let (rig, _mix, _dev) = fake_rig();
        let session = joining.store(Funk::new(rig, "s".into(), "c".into()).0);
        assert_eq!(after_join(&state, joins, session, "s"), AfterJoin::Nothing, "live, no transport yet");
        // Ended right after the store, before the UI had the result.
        on_voice(&state, &note_voice(&state, "s", &VoiceEvent::Left { reason: "superseded".into() }));
        assert_eq!(after_join(&state, joins, session, "s"), AfterJoin::Left("superseded".into()));
        // Ended without a recorded Left (e.g. sg_leave ended the audio).
        let joining = begin_join(&state);
        let joins = joining.joins();
        let (rig, _mix, _dev) = fake_rig();
        let session = joining.store(Funk::new(rig, "s".into(), "c".into()).0);
        end_funk(&state);
        assert_eq!(after_join(&state, joins, session, "s"), AfterJoin::Left(LEFT_UNKNOWN.into()));
    }

    #[test]
    fn store_confirmed_keeps_a_live_session() {
        let state = app_state(None);
        let (rig, _mix, _dev) = fake_rig();
        let stop = rig.stop.clone();
        let session = begin_join(&state).store_confirmed(Funk::new(rig, "s".into(), "c".into()).0, || true);
        assert!(session.is_ok());
        assert_eq!(current(&state), Some(("s".into(), "c".into())));
        assert!(!stop.load(Ordering::SeqCst));
    }

    #[test]
    fn store_confirmed_fails_a_session_that_already_ended() {
        let state = app_state(None);
        let joining = begin_join(&state);
        // The new session's Left came while the join was still marked.
        let n = note_voice(&state, "s", &VoiceEvent::Left { reason: "channel-deleted".into() });
        let (rig, _mix, _dev) = fake_rig();
        let stop = rig.stop.clone();
        let r = joining.store_confirmed(Funk::new(rig, "s".into(), "c".into()).0, || false);
        assert_eq!(r, Err("channel-deleted".into()), "the recorded reason");
        assert!(current(&state).is_none() && stop.load(Ordering::SeqCst), "the rig stopped");
        assert!(!state.voice_mark.lock().unwrap().joining, "marker cleared");
        assert_eq!(on_voice(&state, &n), VoiceAction::Keep);
        // No Left recorded: "offline".
        let (rig, _mix, _dev) = fake_rig();
        let r = begin_join(&state).store_confirmed(Funk::new(rig, "s".into(), "c".into()).0, || false);
        assert_eq!(r, Err(LEFT_UNKNOWN.into()));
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

    fn slot(f: &Funk) -> Option<u8> {
        slot_of(&f.tx.lock().unwrap())
    }

    #[test]
    fn prefix_carries_the_slot() {
        assert_eq!(prefix(None), None);
        for s in [0u8, 1, 8, 9] {
            let p = prefix(Some(s)).unwrap();
            assert_eq!(&p[..], &[s], "one byte, the slot");
            assert_eq!(slot_of(&Some(p)), Some(s));
        }
        let (f, _io, mix, _dev) = funk();
        f.set_transmit_slot(Some(3));
        assert_eq!(slot(&f), Some(3));
        assert!(earcon_len(&mix) > 0, "starting clicks");
        mix.lock().unwrap().clear();
        // The same slot again (a held key repeats): no edge.
        f.set_transmit_slot(Some(3));
        assert_eq!(earcon_len(&mix), 0);
        // Another target: the voice goes there only, and that is audible.
        f.set_transmit_slot(Some(9));
        assert_eq!(slot(&f), Some(9));
        assert!(earcon_len(&mix) > 0, "a redirect clicks");
        mix.lock().unwrap().clear();
        // Plain PTT is slot 0, its release is off.
        f.set_transmit(true);
        assert_eq!(slot(&f), Some(0));
        f.set_transmit(false);
        assert_eq!(slot(&f), None);
        mix.lock().unwrap().clear();
        f.set_transmit_slot(None);
        assert_eq!(earcon_len(&mix), 0, "stopping is silent");
    }

    #[test]
    fn leaving_clears_the_transmit_slot() {
        let (f, _io, _mix, _dev) = funk();
        let tx = f.tx.clone();
        f.set_transmit_slot(Some(4));
        assert_eq!(slot_of(&tx.lock().unwrap()), Some(4));
        // Leaving, switching and a lost connection all drop the session.
        drop(f);
        assert_eq!(slot_of(&tx.lock().unwrap()), None, "nothing is captured for a target of a session that is gone");
    }

    #[test]
    fn an_interrupted_session_cannot_open_any_slot() {
        let (f, _io, mix, _dev) = funk();
        f.set_transmit_slot(Some(2));
        f.interrupt();
        assert_eq!(slot(&f), None, "the interruption closes a held whisper key");
        mix.lock().unwrap().clear();
        for s in [0u8, 2, 9] {
            f.set_transmit_slot(Some(s));
            assert_eq!(slot(&f), None, "slot {s} stays closed while interrupted");
        }
        f.set_transmit(true);
        f.toggle_transmit();
        assert_eq!(slot(&f), None);
        assert_eq!(earcon_len(&mix), 0, "and nothing clicks");
        // After the rejoin a key press works again; nothing reopened by itself.
        f.resume();
        assert_eq!(slot(&f), None);
        f.set_transmit_slot(Some(2));
        assert_eq!(slot(&f), Some(2));
    }

    #[test]
    fn only_slot_0_latches() {
        let (f, _io, _mix, _dev) = funk();
        f.toggle_transmit();
        assert_eq!(slot(&f), Some(0), "the latch opens the own channel");
        f.toggle_transmit();
        assert_eq!(slot(&f), None);
        // With a whisper key held, the latch key closes; it never latches the whisper.
        f.set_transmit_slot(Some(5));
        f.toggle_transmit();
        assert_eq!(slot(&f), None);
        f.toggle_transmit();
        assert_eq!(slot(&f), Some(0));
    }

    #[test]
    fn transmit_prefixes_the_channel_slot() {
        let tx: audio::TxPrefix = Arc::new(Mutex::new(None));
        apply_transmit(&tx, true);
        assert_eq!(tx.lock().unwrap().as_deref(), Some(&[0u8][..]));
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
    fn the_mention_cue_is_mixed_into_the_running_session() {
        let (f, _io, mix, _dev) = funk();
        let state = app_state(Some(f));
        assert_eq!(busy(&state), Busy::Funk);
        crate::route_audio(&state, |_| panic!("no engine"), |f| f.mention_cue(1.0));
        let cue = |mix: &audio::MixMap| mix.lock().unwrap().get(audio::CUE_KEY).map(|b| b.len()).unwrap_or(0);
        assert_eq!(cue(&mix), audio::mention_cue_samples(1.0).len());
        assert_eq!(earcon_len(&mix), 0, "the click's buffer is left alone");
        // The join cue goes the same way, into a session only.
        mix.lock().unwrap().clear();
        crate::play_join_cue(&state);
        assert!(cue(&mix) > 0);
        crate::play_join_cue(&app_state(None));
        // Muted: nothing is queued.
        mix.lock().unwrap().clear();
        crate::route_audio(&state, |_| panic!("no engine"), |f| f.mention_cue(0.0));
        assert_eq!(cue(&mix), 0);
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

    #[test]
    fn current_voice_reports_mode_and_path_of_the_stored_session() {
        let state = app_state(None);
        assert!(current_voice(&state).is_none(), "no Funk, nothing to report");
        store_funk(&state, "s");
        let cur = current_voice(&state).unwrap();
        assert_eq!((cur.server_id.as_str(), cur.channel_id.as_str(), cur.e2e, cur.udp), ("s", "c", None, None));
        note_voice(&state, "s", &VoiceEvent::Joined { channel_id: "c".into(), e2e: true });
        note_voice(&state, "s", &VoiceEvent::Transport { udp: false });
        let cur = current_voice(&state).unwrap();
        assert_eq!((cur.e2e, cur.udp), (Some(true), Some(false)));
        note_voice(&state, "s", &VoiceEvent::ModeChanged { channel_id: "c".into(), e2e: false, by: "u".into() });
        assert_eq!(current_voice(&state).unwrap().e2e, Some(false));
        // Another server's events say nothing about this session.
        note_voice(&state, "other", &VoiceEvent::Transport { udp: true });
        assert_eq!(current_voice(&state).unwrap().udp, None);
        // An interruption makes both unknown until the rejoin reports them.
        note_voice(&state, "s", &VoiceEvent::Transport { udp: true });
        note_voice(&state, "s", &VoiceEvent::Interrupted);
        let cur = current_voice(&state).unwrap();
        assert_eq!((cur.e2e, cur.udp), (None, None));
        // The wire shape the webview reads.
        note_voice(&state, "s", &VoiceEvent::Joined { channel_id: "c".into(), e2e: false });
        let json = serde_json::to_value(current_voice(&state).unwrap()).unwrap();
        assert_eq!(json, serde_json::json!({ "server_id": "s", "channel_id": "c", "e2e": false, "udp": null }));
    }
}
