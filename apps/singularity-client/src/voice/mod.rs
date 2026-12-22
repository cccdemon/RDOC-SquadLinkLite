//! Server voice ("Funk") on the client side.
pub(crate) mod core;
pub mod driver;
pub(crate) mod jitter;
pub(crate) mod keys;

use std::sync::atomic::AtomicU32;
use std::sync::Arc;

use bytes::Bytes;
use serde::Serialize;
use singularity_protocol::Id;
use tokio::sync::mpsc;

/// The audio side, supplied by the application. The client crate never
/// touches audio devices.
pub struct VoiceIo {
    /// Captured Opus frames, only while transmitting (PTT held). Frames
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
}
