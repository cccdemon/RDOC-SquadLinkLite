//! Server voice ("Funk") on the client side.
pub mod core;
pub mod jitter;
pub mod keys;

use serde::Serialize;
use singularity_protocol::Id;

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
}
