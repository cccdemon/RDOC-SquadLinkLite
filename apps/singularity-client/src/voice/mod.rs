//! Server voice ("Funk") on the client side.
pub(crate) mod core;
pub mod driver;
pub(crate) mod jitter;
pub(crate) mod keys;

use std::sync::atomic::AtomicU32;
use std::sync::Arc;

use bytes::Bytes;
use serde::Serialize;
use singularity_protocol::{Id, WhisperKind};
use tokio::sync::mpsc;

/// The audio side, supplied by the application. The client crate never
/// touches audio devices.
pub struct VoiceIo {
    /// Captured frames, only while transmitting (a talk key held). Every
    /// item is `slot[1] ‖ opus`: the target the frame was captured for (0
    /// the own channel, 1..=8 a whisper list, 9 the command circle), fixed
    /// at encode time, so a key change never redirects a frame already
    /// captured. An empty item or an unknown slot is dropped. Frames
    /// captured while no session is live (joining, or interrupted until the
    /// rejoin) are discarded, never sent late.
    pub opus_rx: mpsc::UnboundedReceiver<Bytes>,
    /// `(speaker user id, Opus)` to decode and mix; an EMPTY `Bytes` is a
    /// lost frame (run Opus loss concealment).
    pub play_tx: mpsc::UnboundedSender<(String, Bytes)>,
    /// The driver stores the Opus bitrate to encode with here.
    pub bitrate: Arc<AtomicU32>,
}

/// What the voice session reports to the UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum VoiceEvent {
    /// `e2e`: the mode this voice session starts in.
    Joined { channel_id: Id, e2e: bool },
    Left { reason: String },
    Transport { udp: bool },
    Speaking { user_id: Id, on: bool },
    KeyMissing { user_id: Id, missing: bool },
    Loss { bad: bool },
    ModeChanged { channel_id: Id, e2e: bool, by: Id },
    Interrupted,
    /// The peer set of the session changed: `user_id` is (`on`) or is no
    /// longer (`!on`) treated as in the channel. In the end-to-end mode these
    /// are the sessions our keys go to. After `Joined` every initial peer is
    /// reported once; a session that ends needs no `on: false` (`Left`).
    Peer { user_id: Id, on: bool },
    /// The full state of one of my whisper targets (slot 1..=8: a list,
    /// 9: the command circle) after every change. Everyone the server
    /// names is listed; only those without `held` get my keys and hear me.
    Target { slot: u8, recipients: Vec<TargetRecipient>, dropped: Vec<Id> },
    /// `user_id` is (not) whispering to me right now.
    Whisper { user_id: Id, kind: WhisperKind, on: bool },
    /// A whisper of `user_id` arrives but cannot be opened (yet).
    WhisperKeyMissing { user_id: Id, kind: WhisperKind, missing: bool },
    /// I was commander when the connection dropped, and the one attempt to
    /// take the status again after the rejoin was refused. `taken`: the
    /// channel has another commander now.
    CommanderLost { taken: bool },
    /// "Send end-to-end only" locks (`locked`) or no longer locks sending
    /// into my channel: while locked the voice core drops every channel
    /// frame. Reported after `Joined` when locked, then on every change.
    ChannelLock { locked: bool },
    /// The whisper lists and expected fingerprints of revision `rev` are
    /// in force for this voice session; `distrusted` are the members that
    /// do not show the fingerprint the user expects (no whisper key).
    /// Sent again whenever the member list changes that set.
    Trust { rev: u64, distrusted: Vec<Id> },
}

/// One recipient of a whisper target as the server named it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TargetRecipient {
    pub user_id: Id,
    pub kind: WhisperKind,
    /// `None`: released, it gets my keys. Otherwise why it is held back
    /// (one of the `HELD_*` codes in `voice::core`): the server named it,
    /// but what I chose and what the channel list shows does not explain
    /// it, or its session keys do not verify. It hears nothing from me.
    pub held: Option<String>,
}
