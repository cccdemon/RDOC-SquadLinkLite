//! Sans-IO state machine of one server voice session on the client: between
//! the key ring and jitter buffers below and the IO driver above. It takes
//! server control messages, captured Opus frames, received voice bodies and
//! time ticks, and returns what to send, what to play, what to show and the
//! Opus bitrate to use. No sockets, no clocks, no tasks.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand_core::{OsRng, RngCore};
use singularity_protocol::voice::{
    bundle_entries, encode_body, is_list_slot, is_whisper_slot, kem_sig_payload, parse_body, parse_inner, parse_sid, Body, KEM_CT_LEN,
    TARGET_CHANNEL, TARGET_COMMAND, WRAPPED_KEY_LEN,
};
use singularity_protocol::{
    Channel, ClientMsg, Id, ServerMsg, VoiceKeyOut, VoicePeerInfo, VoiceSecretInfo, VoiceSession, VoiceStateInfo, VoiceTargetMember,
    WhisperKind, KEM_PUB_LEN,
};
use zeroize::Zeroizing;

use super::jitter::{Jitter, Popped};
use super::keys::{KeyRing, OpenError, Peer};
use super::{TargetRecipient, VoiceEvent};
use crate::identity::{self, Identity};
use crate::kem::SessionKem;

/// A fresh E2E key this long after the first leave of a burst.
const REKEY_AFTER_LEAVE: Duration = Duration::from_secs(2);
/// A sender whose frames do not open this long is asked for its key.
const KEY_REQUEST_AFTER: Duration = Duration::from_secs(3);
/// The request repeats this often while frames still do not open; a sender
/// that sent nothing for this long is no longer chased.
const KEY_REQUEST_REPEAT: Duration = Duration::from_secs(5);
/// At most one key-request answer per requester in this time: each answer
/// costs a KEM encapsulation.
const KEY_ANSWER_INTERVAL: Duration = Duration::from_secs(2);
/// A fresh key for a whisper target this long after the first recipient of
/// a burst left it (the channel: [`REKEY_AFTER_LEAVE`]).
const WHISPER_REKEY_AFTER_LEAVE: Duration = Duration::from_secs(5);
/// "Is whispering to me": a whisper frame of it opened within this time.
const WHISPER_HOLD: Duration = Duration::from_millis(500);
/// Verified voice sessions remembered at most before unreferenced remote
/// ones are dropped (each holds a KEM key of about 1.2 KB).
const MAX_KNOWN_SESSIONS: usize = 1024;
/// `TargetRecipient.held`: its session keys are missing or do not verify.
pub const HELD_UNUSABLE: &str = "unusable";
/// The server's channel list has not arrived yet: nobody can be explained.
pub const HELD_NO_VIEW: &str = "no-view";
/// I have no list in this slot.
pub const HELD_NO_LIST: &str = "no-list";
/// Named as a direct recipient, but not among the persons of my list.
pub const HELD_NOT_LISTED: &str = "not-listed";
/// Named as part of an announcement, but the channel list does not show it
/// in a channel of my list.
pub const HELD_NOT_IN_CHANNEL: &str = "not-in-channel";
/// Named for the command circle, but not shown as a commander of my category.
pub const HELD_NOT_COMMANDER: &str = "not-commander";
/// A kind that does not belong to this slot.
pub const HELD_WRONG_KIND: &str = "wrong-kind";
/// The user confirmed this member's identity once, and its keys are not
/// the confirmed ones any more.
pub const HELD_CHANGED: &str = "changed";
/// Nobody told this session yet whom the user does not trust
/// (`set_distrusted`): until then no whisper key leaves it.
pub const HELD_NO_TRUST: &str = "no-trust";
/// A speaker is active while a frame of it opened within this time.
const SPEAKING_HOLD: Duration = Duration::from_millis(500);
const LOSS_WINDOW: Duration = Duration::from_secs(5);
/// Loss warning on above 5 %, off below 2 % (per mille).
const LOSS_ON_PERMILLE: u64 = 50;
const LOSS_OFF_PERMILLE: u64 = 20;
/// The server takes at most this many entries per `VoiceKeys`.
pub const MAX_KEYS_PER_MSG: usize = 24;
/// The Opus bitrate the driver starts with; never emitted.
pub const INITIAL_BITRATE: u32 = 32_000;
const SIG_LEN: usize = 64;
/// Bound on malformed peer announcements remembered (for deduplication).
const MAX_UNUSABLE: usize = 1024;
/// `Left` reason: the server answered the join for the other mode.
pub const LEFT_MODE_CHANGED: &str = "mode-changed";
/// `Left` reason: no send key can be made any more (key space used up).
pub const LEFT_RESET: &str = "reset";

/// What the driver must do. Frames are sealed; nothing here is key material.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// Send over the WebSocket.
    Control(ClientMsg),
    /// A body of kind `Frame` to send to the server (UDP or WS fallback).
    Frame(Vec<u8>),
    /// Decode and mix; `None` = a lost frame (Opus loss concealment).
    Play { user_id: Id, opus: Option<Vec<u8>> },
    Event(VoiceEvent),
    /// The Opus bitrate to encode with from now on.
    Bitrate(u32),
}

/// Bitrate ladder over the number of speakers heard at once.
fn bitrate_for(speakers: usize) -> u32 {
    match speakers {
        0..=4 => 32_000,
        5..=16 => 24_000,
        _ => 16_000,
    }
}

/// Packs keys into `VoiceKeys` messages of at most `MAX_KEYS_PER_MSG`
/// entries, never two for the same recipient in one message (the server
/// refuses that). Two keys for one recipient keep their order: the second
/// lands in a later message. Keys to recipients not `allowed` are dropped.
fn chunk(keys: Vec<VoiceKeyOut>, allowed: impl Fn(&str) -> bool) -> Vec<Out> {
    let mut msgs: Vec<Vec<VoiceKeyOut>> = Vec::new();
    for k in keys.into_iter().filter(|k| allowed(&k.to)) {
        match msgs.iter_mut().find(|m| m.len() < MAX_KEYS_PER_MSG && m.iter().all(|x| x.to != k.to)) {
            Some(m) => m.push(k),
            None => msgs.push(vec![k]),
        }
    }
    msgs.into_iter().map(|keys| Out::Control(ClientMsg::VoiceKeys { keys })).collect()
}

/// Plays all a stream's held frames in order. Gaps between held frames are
/// reported lost; nothing after the last one is.
fn drain(j: &mut Jitter, now: Instant) -> Vec<Popped> {
    let mut all = Vec::new();
    // Each pop far enough in the future releases one gap; at most three
    // frames are ever held, so four rounds empty it.
    for k in 1..=4u32 {
        all.extend(j.pop(now + Duration::from_millis(100) * k));
    }
    all
}

/// One sender's frames under one key: the counter restarts per epoch, so
/// the jitter sequence is only meaningful within it.
struct Stream {
    e2e: bool,
    epoch: u32,
    jitter: Jitter,
}

impl Stream {
    /// True if `(e2e, epoch)` belongs to an older key than this stream: an
    /// earlier epoch of the same kind, or the other kind while this one is
    /// the current mode's.
    fn is_newer_than(&self, e2e: bool, epoch: u32, mode: bool) -> bool {
        if self.e2e == e2e {
            self.epoch > epoch
        } else {
            self.e2e == mode
        }
    }
}

/// Everything held for one peer session.
struct PeerState {
    index: u16,
    sid: [u8; 8],
    /// Its session KEM key is signed by its identity: keys go to it and are
    /// taken from it. Otherwise it can only be heard in standard mode.
    e2e_ok: bool,
    /// `KeyMissing { missing: true }` was reported and not yet cleared.
    missing_reported: bool,
    /// First and latest frame that found no key, since the last one that opened.
    nokey_since: Option<Instant>,
    last_nokey: Option<Instant>,
    next_request: Option<Instant>,
    last_answer: Option<Instant>,
    last_frame: Option<Instant>,
    speaking: bool,
    stream: Option<Stream>,
}

impl PeerState {
    fn new(index: u16, sid: [u8; 8], e2e_ok: bool) -> PeerState {
        PeerState {
            index,
            sid,
            e2e_ok,
            missing_reported: false,
            nokey_since: None,
            last_nokey: None,
            next_request: None,
            last_answer: None,
            last_frame: None,
            speaking: false,
            stream: None,
        }
    }

    fn reset_missing_timer(&mut self) {
        self.nokey_since = None;
        self.last_nokey = None;
        self.next_request = None;
    }
}

/// One recipient of one of my targets, as the server named it.
struct Member {
    kind: WhisperKind,
    sid: [u8; 8],
    /// Its session is known and its KEM key verified.
    usable: bool,
    last_answer: Option<Instant>,
}

/// One of my whisper targets as the server reports it.
#[derive(Default)]
struct Target {
    members: BTreeMap<Id, Member>,
    dropped: Vec<Id>,
    /// The key ring has this target (it was set whole once).
    in_ring: bool,
    /// A recipient left or was held back: rotate the slot's key then.
    rotate_at: Option<Instant>,
}

/// A sender that has me in its target `slot`.
struct Source {
    kind: WhisperKind,
    sid: [u8; 8],
    /// `Whisper { on: true }` was reported and not yet cleared.
    whispering: bool,
    last_frame: Option<Instant>,
    missing_reported: bool,
    nokey_since: Option<Instant>,
    last_nokey: Option<Instant>,
    next_request: Option<Instant>,
    stream: Option<Stream>,
}

impl Source {
    fn new(kind: WhisperKind, sid: [u8; 8]) -> Source {
        Source { kind, sid, whispering: false, last_frame: None, missing_reported: false, nokey_since: None, last_nokey: None, next_request: None, stream: None }
    }
}

/// A voice session whose keys were verified, by sid.
struct Known {
    user_id: Id,
    /// In my channel (then the channel side owns it).
    channel_peer: bool,
}

/// What the server's member-visible state says: who is in which channel,
/// who is commander, which channel belongs to which category. The same
/// data the user sees in the channel tree.
#[derive(Default)]
struct View {
    /// user -> (channel, commander)
    voice: HashMap<Id, (Id, bool)>,
    /// channel -> category
    categories: HashMap<Id, Id>,
}

#[derive(PartialEq, Eq)]
enum Phase {
    /// `VoiceJoin` sent, waiting for `VoiceJoined`.
    Joining,
    Joined,
    /// Left or ended by the server: every method returns nothing.
    Finished,
}

/// One voice session. Deliberately no `Debug`: it owns the key ring.
pub struct VoiceCore {
    channel_id: Id,
    me: Id,
    sid: [u8; 8],
    ring: KeyRing,
    phase: Phase,
    /// Users announced with a malformed session (not in `peers`), and
    /// whether `KeyMissing{true}` was reported for them. At most
    /// `MAX_UNUSABLE` are tracked.
    unusable: HashMap<Id, bool>,
    peers: HashMap<Id, PeerState>,
    by_index: HashMap<u16, Id>,
    rotate_at: Option<Instant>,
    bitrate: u32,
    loss_since: Instant,
    lost: u64,
    played: u64,
    loss_bad: bool,
    /// My channel's category: the command circle is its commanders.
    category_id: Id,
    /// The whisper lists the user set, by slot: (channels, persons).
    lists: BTreeMap<u8, (Vec<Id>, Vec<Id>)>,
    /// My targets as the server reports them, by slot.
    targets: BTreeMap<u8, Target>,
    /// Who has me in a target: (sender, slot).
    sources: HashMap<(Id, u8), Source>,
    known: HashMap<[u8; 8], Known>,
    /// Speaker index of the remote sessions (channel peers: `by_index`).
    by_remote_index: HashMap<u16, Id>,
    /// `None` until the snapshot was handed in (`set_view`).
    view: Option<View>,
    blocked: HashSet<Id>,
    /// Members whose identity the user had confirmed and whose keys have
    /// changed since: they get no whisper key until confirmed again.
    /// `None` until the set was handed in once: nobody gets one.
    distrusted: Option<HashSet<Id>>,
    /// "Send end-to-end only": no frame goes to the channel in the standard
    /// mode unless `standard_ok`.
    e2e_only: bool,
    /// The user agreed to send into this channel in the standard mode.
    /// Ends with this session and with every mode change.
    standard_ok: bool,
    /// The lock last reported with `VoiceEvent::ChannelLock`.
    lock_reported: bool,
}

impl VoiceCore {
    /// A new session for `channel`: a fresh sid and session KEM key, and the
    /// `VoiceJoin` that announces them (the KEM key signed with `identity`).
    pub fn start(identity: &Identity, me: Id, channel: &Channel, now: Instant) -> (VoiceCore, ClientMsg) {
        let mut sid = [0u8; 8];
        OsRng.fill_bytes(&mut sid);
        let kem = SessionKem::generate();
        let kem_pub = kem.public();
        let kem_sig = identity.sign(&kem_sig_payload(&channel.id, &sid, &kem_pub));
        let join = ClientMsg::VoiceJoin {
            channel_id: channel.id.clone(),
            sid: hex::encode(sid),
            kem_pub: B64.encode(&kem_pub),
            kem_sig: B64.encode(kem_sig),
        };
        let core = VoiceCore {
            channel_id: channel.id.clone(),
            ring: KeyRing::new(channel.id.clone(), me.clone(), sid, kem, channel.e2e, now),
            me,
            sid,
            phase: Phase::Joining,
            unusable: HashMap::new(),
            peers: HashMap::new(),
            by_index: HashMap::new(),
            rotate_at: None,
            bitrate: INITIAL_BITRATE,
            loss_since: now,
            lost: 0,
            played: 0,
            loss_bad: false,
            category_id: channel.category_id.clone(),
            lists: BTreeMap::new(),
            targets: BTreeMap::new(),
            sources: HashMap::new(),
            known: HashMap::new(),
            by_remote_index: HashMap::new(),
            view: None,
            blocked: HashSet::new(),
            distrusted: None,
            e2e_only: false,
            standard_ok: false,
            lock_reported: false,
        };
        (core, join)
    }

    pub fn sid(&self) -> [u8; 8] {
        self.sid
    }

    /// The server's answer to our `VoiceJoin`. Ignored unless it names our
    /// session. Standard mode installs the server secret; E2E mode creates
    /// our first key and sends it to everyone.
    pub fn on_joined(
        &mut self,
        identity: &Identity,
        session: &VoiceSession,
        peers: &[VoicePeerInfo],
        secret: Option<&VoiceSecretInfo>,
        sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>,
        now: Instant,
    ) -> Vec<Out> {
        if self.phase != Phase::Joining || parse_sid(&session.sid) != Some(self.sid) {
            return Vec::new();
        }
        // The server treats the channel as standard while we hold it for
        // end-to-end: never take its secret, never stay in E2E there.
        if self.ring.mode() && secret.is_some() {
            self.finish();
            return vec![Out::Event(VoiceEvent::Left { reason: LEFT_MODE_CHANGED.into() })];
        }
        self.phase = Phase::Joined;
        self.loss_since = now;
        let mut admitted = Vec::new();
        for p in peers {
            self.admit(p, sign_pub_of, now, &mut admitted);
        }
        // `Joined`, then every initial peer once, then the rest.
        let mut out = vec![Out::Event(VoiceEvent::Joined { channel_id: self.channel_id.clone(), e2e: self.ring.mode() })];
        let mut ids: Vec<&Id> = self.peers.keys().collect();
        ids.sort();
        out.extend(ids.into_iter().map(|u| Out::Event(VoiceEvent::Peer { user_id: u.clone(), on: true })));
        out.extend(admitted.into_iter().filter(|o| !matches!(o, Out::Event(VoiceEvent::Peer { .. }))));
        if self.ring.mode() {
            let keys = self.ring.rotate_fresh(identity, now);
            out.extend(self.chunk(keys));
        } else if let Some(s) = secret {
            self.install_secret(s, now);
        }
        self.check_exhausted(&mut out);
        self.report_lock(&mut out);
        if self.phase == Phase::Joined {
            // Every remembered list, before any whisper key can send: the
            // server holds none for a new voice session.
            out.extend(self.lists.iter().map(|(slot, (channels, users))| {
                Out::Control(ClientMsg::VoiceTargetSet { slot: *slot, channels: channels.clone(), users: users.clone() })
            }));
        }
        out
    }

    /// Sets, replaces or (both empty) deletes the whisper list in `slot`
    /// (1..=8). It is remembered and announced once the session is joined;
    /// the server answers with the target. Recipients the new list no
    /// longer explains are cut off at once, before the answer.
    pub fn set_list(&mut self, identity: &Identity, slot: u8, channels: Vec<Id>, users: Vec<Id>, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        if !is_list_slot(slot) || self.phase == Phase::Finished {
            return out;
        }
        if channels.is_empty() && users.is_empty() {
            self.lists.remove(&slot);
        } else {
            self.lists.insert(slot, (channels.clone(), users.clone()));
        }
        if self.phase == Phase::Joined {
            out.push(Out::Control(ClientMsg::VoiceTargetSet { slot, channels, users }));
            self.sync(identity, slot, false, now, &mut out);
        }
        out
    }

    /// The server's member-visible state at this moment (from the
    /// snapshot): who is in which voice channel and who is commander, and
    /// every channel's category. Later changes arrive through `on_server`.
    /// Until this was called nobody the server names can be explained, so
    /// nobody gets a whisper key.
    pub fn set_view(&mut self, identity: &Identity, voice: &[VoiceStateInfo], channels: &[Channel], now: Instant) -> Vec<Out> {
        let mut view = View::default();
        for v in voice {
            view.voice.insert(v.user_id.clone(), (v.channel_id.clone(), v.commander));
        }
        for c in channels {
            view.categories.insert(c.id.clone(), c.category_id.clone());
        }
        self.view = Some(view);
        let mut out = Vec::new();
        self.sync_all(identity, now, &mut out);
        out
    }

    /// Replaces the set of members the user no longer trusts: it had
    /// confirmed their identity (fingerprint) and the keys the server shows
    /// for them now are different ones. They are held back from every
    /// whisper target at once, with `HELD_CHANGED`, until the set says
    /// otherwise. Before the first call nobody gets a whisper key
    /// (`HELD_NO_TRUST`).
    pub fn set_distrusted(&mut self, identity: &Identity, users: &[Id], now: Instant) -> Vec<Out> {
        let next: HashSet<Id> = users.iter().cloned().collect();
        let mut out = Vec::new();
        if self.distrusted.as_ref() != Some(&next) {
            self.distrusted = Some(next);
            if self.phase == Phase::Joined {
                self.sync_all(identity, now, &mut out);
            }
        }
        out
    }

    /// Forgets whom the user trusts: every whisper recipient is held back
    /// at once (`HELD_NO_TRUST`) until `set_distrusted` is called again.
    pub fn clear_trust(&mut self, identity: &Identity, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        if self.distrusted.take().is_some() && self.phase == Phase::Joined {
            self.sync_all(identity, now, &mut out);
        }
        out
    }

    /// Switches "send end-to-end only" for the own channel: with it on,
    /// `on_opus_to` drops every channel frame while the channel runs in the
    /// standard mode, unless `allow_standard` was called for this session
    /// and this mode. Receiving and whispering are not affected. The lock
    /// is reported with `VoiceEvent::ChannelLock` whenever it changes.
    pub fn set_e2e_only(&mut self, on: bool) -> Vec<Out> {
        self.e2e_only = on;
        let mut out = Vec::new();
        self.report_lock(&mut out);
        out
    }

    /// The user agrees to send into this channel although it runs in the
    /// standard mode. Only taken while the session is joined and in the
    /// standard mode; gone with the next mode change and with the session.
    pub fn allow_standard(&mut self) -> Vec<Out> {
        let mut out = Vec::new();
        if self.phase == Phase::Joined && !self.ring.mode() {
            self.standard_ok = true;
            self.report_lock(&mut out);
        }
        out
    }

    /// Whether channel frames are dropped right now ("send end-to-end only").
    pub fn channel_locked(&self) -> bool {
        self.e2e_only && !self.ring.mode() && !self.standard_ok
    }

    fn report_lock(&mut self, out: &mut Vec<Out>) {
        let locked = self.channel_locked();
        if self.phase == Phase::Joined && locked != self.lock_reported {
            self.lock_reported = locked;
            out.push(Out::Event(VoiceEvent::ChannelLock { locked }));
        }
    }

    /// Blocks or allows the direct whisper of `user` (also sent to the
    /// server by the caller): its direct whisper keys are erased and no
    /// direct whisper of it is opened, whatever the server delivers.
    pub fn set_blocked(&mut self, user: &str, on: bool) {
        self.ring.set_blocked(user, on);
        if on {
            self.blocked.insert(user.to_string());
        } else {
            self.blocked.remove(user);
        }
    }

    /// Any voice-related server message after `VoiceJoin`: peer joined or
    /// left, secret, key, key requested, mode changed, ended, and
    /// `ChannelUpserted` of our channel, `VoiceState` and `MemberLeft`. Anything else is
    /// ignored.
    pub fn on_server(
        &mut self,
        identity: &Identity,
        msg: &ServerMsg,
        sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>,
        now: Instant,
    ) -> Vec<Out> {
        if self.phase == Phase::Finished {
            return Vec::new();
        }
        let mut out = Vec::new();
        let view_changed = self.observe(msg);
        match msg {
            ServerMsg::VoiceEnded { reason } => {
                self.finish();
                out.push(Out::Event(VoiceEvent::Left { reason: reason.clone() }));
            }
            // A bare channel update of a joined session can only upgrade: a
            // downgrade needs the announcing `VoiceModeChanged`, so none
            // happens unannounced. While joining nothing is sent yet and
            // `Joined` reports the mode, so it is taken either way.
            ServerMsg::ChannelUpserted { channel } if channel.id == self.channel_id && (channel.e2e || self.phase == Phase::Joining) => {
                self.change_mode(identity, channel.e2e, "", now, &mut out);
            }
            ServerMsg::VoiceModeChanged { channel_id, e2e, by } if *channel_id == self.channel_id => {
                self.change_mode(identity, *e2e, by, now, &mut out);
            }
            _ if self.phase == Phase::Joining => {}
            ServerMsg::VoicePeerJoined { peer } => {
                let fresh_e2e_peer = self.admit(peer, sign_pub_of, now, &mut out);
                if fresh_e2e_peer && self.ring.mode() {
                    let keys = self.ring.on_peer_joined(identity, &peer.user_id, now);
                    out.extend(self.chunk(keys));
                }
            }
            ServerMsg::VoicePeerLeft { user_id } => self.peer_left(user_id, now, &mut out),
            // The broadcast everyone (and the UI) sees: whoever it shows
            // outside our channel is no longer a peer, whether or not the
            // server also said `VoicePeerLeft` (so it cannot keep a key
            // recipient nobody sees). No state yet is no contradiction.
            ServerMsg::VoiceState { user_id, state } if state.as_ref().is_none_or(|s| s.channel_id != self.channel_id) => {
                self.peer_left(user_id, now, &mut out);
            }
            // A peer who is no member any more is no peer either: her keys
            // may be replaced by a later `MemberUpserted`, her session not.
            ServerMsg::MemberLeft { user_id } => self.peer_left(user_id, now, &mut out),
            ServerMsg::VoiceSecret { secret } => self.install_secret(secret, now),
            ServerMsg::VoiceKey { from, slot: TARGET_CHANNEL, epoch, kem, wrapped, sig } => self.take_key(from, *epoch, kem.as_deref(), wrapped, sig, now),
            ServerMsg::VoiceKey { from, slot, epoch, kem, wrapped, sig } => {
                // Taken only from an announced source of that slot; the
                // channel's mode does not matter for a whisper.
                if let Some((kem, wrapped, sig)) = decode_key(kem.as_deref(), wrapped, sig) {
                    let _ = self.ring.on_key_from(from, *slot, *epoch, kem.as_deref(), &wrapped, &sig, now);
                }
            }
            ServerMsg::VoiceTarget { slot, members, dropped, .. } if is_whisper_slot(*slot) => {
                let mut target = Target { dropped: dropped.clone(), ..Target::default() };
                for m in members {
                    self.note_member(&mut target, m, sign_pub_of);
                }
                if target.members.is_empty() && is_list_slot(*slot) && !self.lists.contains_key(slot) {
                    // The answer to a deleted list: the target is gone.
                    self.targets.remove(slot);
                    self.ring.target_clear(*slot);
                    out.push(Out::Event(VoiceEvent::Target { slot: *slot, recipients: Vec::new(), dropped: Vec::new() }));
                } else {
                    self.targets.insert(*slot, target);
                    self.sync(identity, *slot, true, now, &mut out);
                }
                self.forget_unreferenced();
            }
            ServerMsg::VoiceTargetPeer { slot, member, on } if is_whisper_slot(*slot) => {
                let mut target = self.targets.remove(slot).unwrap_or_default();
                if *on {
                    self.note_member(&mut target, member, sign_pub_of);
                } else if target.members.get(&member.user_id).is_some_and(|m| parse_sid(&member.sid) == Some(m.sid)) {
                    // Only the session that is named: a late "gone" of an
                    // old session must not remove the new one.
                    target.members.remove(&member.user_id);
                }
                self.targets.insert(*slot, target);
                self.sync(identity, *slot, false, now, &mut out);
                self.forget_unreferenced();
            }
            ServerMsg::VoiceTargetDropped { slot, dropped } if is_whisper_slot(*slot) => {
                self.targets.entry(*slot).or_default().dropped = dropped.clone();
                self.sync(identity, *slot, false, now, &mut out);
            }
            ServerMsg::VoiceSource { slot, from, on } if is_whisper_slot(*slot) => {
                if *on {
                    self.source_on(*slot, from, sign_pub_of, now, &mut out);
                } else if self.sources.get(&(from.user_id.clone(), *slot)).is_some_and(|s| parse_sid(&from.sid) == Some(s.sid)) {
                    self.source_off(&from.user_id, *slot, now, &mut out);
                }
                self.forget_unreferenced();
            }
            ServerMsg::VoiceKeyRequested { by, slot } if is_whisper_slot(*slot) => {
                let due = self.targets.get(slot).and_then(|t| t.members.get(by)).is_some_and(|m| {
                    m.last_answer.is_none_or(|t| now.saturating_duration_since(t) >= KEY_ANSWER_INTERVAL)
                });
                if due {
                    if let Some(m) = self.targets.get_mut(slot).and_then(|t| t.members.get_mut(by)) {
                        m.last_answer = Some(now);
                    }
                    // Empty unless `by` is a released recipient of the slot.
                    let keys = self.ring.target_key_for(identity, *slot, by, now);
                    out.extend(chunk(keys, |_| true));
                }
            }
            ServerMsg::WhisperBlock { user_id, on, .. } => self.set_blocked(user_id, *on),
            ServerMsg::VoiceKeyRequested { by, slot: TARGET_CHANNEL } => {
                let due = self.ring.mode()
                    && self.peers.get(by).is_some_and(|p| {
                        p.e2e_ok && p.last_answer.is_none_or(|t| now.saturating_duration_since(t) >= KEY_ANSWER_INTERVAL)
                    });
                if due {
                    if let Some(p) = self.peers.get_mut(by) {
                        p.last_answer = Some(now);
                    }
                    // May start a fresh rotation for everyone: the requester
                    // may have retired our current generation.
                    let keys = self.ring.answer_request(identity, by, now);
                    out.extend(self.chunk(keys));
                }
            }
            _ => {}
        }
        // The channel list changed: what the server named may be explained
        // now, or no longer.
        if view_changed && self.phase == Phase::Joined {
            self.sync_all(identity, now, &mut out);
        }
        self.check_exhausted(&mut out);
        out
    }

    /// One captured Opus frame for the own channel (only while PTT is
    /// held). Nothing is sent without a key.
    #[cfg(test)]
    pub fn on_opus(&mut self, opus: &[u8], now: Instant) -> Vec<Out> {
        self.on_opus_to(TARGET_CHANNEL, opus, now)
    }

    /// One captured Opus frame for `slot`: 0 the own channel, 1..=9 a
    /// whisper target. The slot was fixed when the frame was captured.
    /// A channel frame is dropped while "send end-to-end only" locks the
    /// channel (`channel_locked`), whatever the caller believes.
    /// A whisper target that does not exist, reaches nobody or has no key
    /// yields nothing: the frame is dropped, never sent to the channel.
    pub fn on_opus_to(&mut self, slot: u8, opus: &[u8], now: Instant) -> Vec<Out> {
        if self.phase != Phase::Joined || (slot == TARGET_CHANNEL && self.channel_locked()) {
            return Vec::new();
        }
        let mut inner = Vec::new();
        if self.ring.seal_to(slot, opus, &mut inner, now).is_none() {
            return Vec::new();
        }
        let Some(inner) = parse_inner(&inner) else {
            return Vec::new();
        };
        let mut body = Vec::new();
        encode_body(&Body::Frame { target: slot, inner }, &mut body);
        vec![Out::Frame(body)]
    }

    /// A body received from the server. Only bundles carry voice; frames
    /// that do not open are dropped, and only a missing key is followed up.
    pub fn on_body(&mut self, body: &[u8], now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        if self.phase != Phase::Joined {
            return out;
        }
        let Some(Body::Bundle(entries)) = parse_body(body) else {
            return out;
        };
        for (speaker, slot, inner) in bundle_entries(entries) {
            // A whisper frame is never opened with a channel key: it goes
            // through the keys of its announced source only.
            if slot != TARGET_CHANNEL {
                self.on_whisper_frame(speaker, slot, &inner, now, &mut out);
                continue;
            }
            match self.ring.open(speaker, &inner, now) {
                Ok((user, opus)) => self.opened(&user, inner.e2e, inner.epoch, inner.counter, opus, now, &mut out),
                Err(OpenError::NoKey) => {
                    let Some(p) = self.by_index.get(&speaker).and_then(|u| self.peers.get_mut(u)) else {
                        continue;
                    };
                    p.nokey_since.get_or_insert(now);
                    p.last_nokey = Some(now);
                }
                // Unknown speaker (the roster may lag), forged, or repeated.
                Err(OpenError::Bad | OpenError::Replay) => {}
            }
        }
        out
    }

    /// Advances every timer; call every 20 ms.
    pub fn tick(&mut self, identity: &Identity, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        if self.phase != Phase::Joined {
            return out;
        }
        if self.rotate_at.is_some_and(|t| now >= t) {
            self.rotate_at = None;
            let keys = self.ring.rotate_fresh(identity, now);
            out.extend(self.chunk(keys));
            self.check_exhausted(&mut out);
            if self.phase == Phase::Finished {
                return out;
            }
        }
        let e2e = self.ring.mode();
        for (user, p) in &mut self.peers {
            // Missing key.
            if let Some(since) = p.nokey_since {
                if p.last_nokey.is_some_and(|l| now.saturating_duration_since(l) >= KEY_REQUEST_REPEAT) {
                    p.reset_missing_timer();
                } else if now.saturating_duration_since(since) >= KEY_REQUEST_AFTER && p.next_request.is_none_or(|n| now >= n) {
                    p.next_request = Some(now + KEY_REQUEST_REPEAT);
                    if !p.missing_reported {
                        p.missing_reported = true;
                        out.push(Out::Event(VoiceEvent::KeyMissing { user_id: user.clone(), missing: true }));
                    }
                    if e2e && p.e2e_ok {
                        out.push(Out::Control(ClientMsg::VoiceKeyRequest { from: user.clone(), slot: TARGET_CHANNEL }));
                    }
                }
            }
            // Speaking.
            if p.speaking && p.last_frame.is_none_or(|l| now.saturating_duration_since(l) >= SPEAKING_HOLD) {
                p.speaking = false;
                out.push(Out::Event(VoiceEvent::Speaking { user_id: user.clone(), on: false }));
            }
            // Reorder window.
            if let Some(s) = &mut p.stream {
                let pops = s.jitter.pop(now);
                play(user, pops, &mut self.lost, &mut self.played, &mut out);
            }
        }
        // Loss warning.
        self.tick_whispers(identity, now, &mut out);
        if now.saturating_duration_since(self.loss_since) >= LOSS_WINDOW {
            let total = self.lost + self.played;
            if total > 0 {
                let lost = self.lost * 1000;
                let bad = if self.loss_bad { lost >= LOSS_OFF_PERMILLE * total } else { lost > LOSS_ON_PERMILLE * total };
                if bad != self.loss_bad {
                    self.loss_bad = bad;
                    out.push(Out::Event(VoiceEvent::Loss { bad }));
                }
            }
            self.loss_since = now;
            self.lost = 0;
            self.played = 0;
        }
        // Bitrate.
        let rate = bitrate_for(self.peers.values().filter(|p| p.speaking).count());
        if rate != self.bitrate {
            self.bitrate = rate;
            out.push(Out::Bitrate(rate));
        }
        out
    }

    // --- internals ---

    /// Registers a peer from the server's announcement. Returns true for a
    /// new session whose KEM key is properly signed (keys may go to it).
    fn admit(
        &mut self,
        info: &VoicePeerInfo,
        sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>,
        now: Instant,
        out: &mut Vec<Out>,
    ) -> bool {
        if info.user_id == self.me {
            return false;
        }
        let Some(sid) = parse_sid(&info.sid) else {
            // Unusable session: whatever we held for the user is stale.
            if let Some(old) = self.peers.remove(&info.user_id) {
                self.forget(&info.user_id, old, now, out);
            }
            let e2e = self.ring.mode();
            let tracked = self.unusable.len() < MAX_UNUSABLE || self.unusable.contains_key(&info.user_id);
            let reported = self.unusable.get(&info.user_id).copied().unwrap_or(false);
            if tracked {
                self.unusable.insert(info.user_id.clone(), reported || e2e);
            }
            if e2e && !reported {
                out.push(Out::Event(VoiceEvent::KeyMissing { user_id: info.user_id.clone(), missing: true }));
            }
            return false;
        };
        if self.unusable.remove(&info.user_id) == Some(true) {
            out.push(Out::Event(VoiceEvent::KeyMissing { user_id: info.user_id.clone(), missing: false }));
        }
        let kem_pub = B64.decode(&info.kem_pub).ok().filter(|k| k.len() == KEM_PUB_LEN);
        let sig = B64.decode(&info.kem_sig).ok();
        let sign_pub = sign_pub_of(&info.user_id);
        let e2e_ok = match (&kem_pub, &sig, &sign_pub) {
            (Some(k), Some(s), Some(sp)) => identity::verify(sp, &kem_sig_payload(&self.channel_id, &sid, k), s),
            _ => false,
        };
        // A KEM key we cannot trust is never handed to the ring: no key of
        // ours can be wrapped to it, so the server cannot plant one.
        let peer = Peer {
            user_id: info.user_id.clone(),
            index: info.index,
            sid,
            sign_pub: sign_pub.unwrap_or([0; 32]),
            kem_pub: if e2e_ok { kem_pub.unwrap_or_default() } else { Vec::new() },
        };
        if let Some(p) = self.peers.get_mut(&info.user_id) {
            if p.sid == sid && p.e2e_ok == e2e_ok {
                if p.index != info.index {
                    if self.by_index.get(&p.index) == Some(&info.user_id) {
                        self.by_index.remove(&p.index);
                    }
                    p.index = info.index;
                    self.by_index.insert(info.index, info.user_id.clone());
                }
                self.ring.add_peer(peer);
                return false;
            }
            if let Some(old) = self.peers.remove(&info.user_id) {
                self.forget(&info.user_id, old, now, out);
            }
        }
        // An index taken over from a session we did not see leave: that
        // user left, with everything a leave means.
        if let Some(prev) = self.by_index.get(&info.index).cloned() {
            if let Some(old) = self.peers.remove(&prev) {
                self.forget(&prev, old, now, out);
                self.departed(now);
            }
        }
        self.ring.add_peer(peer);
        if e2e_ok {
            self.known.insert(sid, Known { user_id: info.user_id.clone(), channel_peer: true });
        }
        let mut state = PeerState::new(info.index, sid, e2e_ok);
        if !e2e_ok && self.ring.mode() {
            state.missing_reported = true;
            out.push(Out::Event(VoiceEvent::KeyMissing { user_id: info.user_id.clone(), missing: true }));
        }
        self.by_index.insert(info.index, info.user_id.clone());
        self.peers.insert(info.user_id.clone(), state);
        out.push(Out::Event(VoiceEvent::Peer { user_id: info.user_id.clone(), on: true }));
        e2e_ok
    }

    /// A user left the channel (or is shown outside it): exactly what
    /// `VoicePeerLeft` means. A no-op for someone who is no peer (any more).
    fn peer_left(&mut self, user_id: &Id, now: Instant, out: &mut Vec<Out>) {
        if let Some(reported) = self.unusable.remove(user_id) {
            if reported {
                out.push(Out::Event(VoiceEvent::KeyMissing { user_id: user_id.clone(), missing: false }));
            }
        }
        if let Some(p) = self.peers.remove(user_id) {
            self.forget(user_id, p, now, out);
            self.departed(now);
        }
    }

    /// Once the ring can produce no send key any more, the session ends
    /// visibly instead of going silent.
    fn check_exhausted(&mut self, out: &mut Vec<Out>) {
        if self.phase != Phase::Finished && self.ring.exhausted() {
            self.finish();
            out.push(Out::Event(VoiceEvent::Left { reason: LEFT_RESET.into() }));
        }
    }

    /// Drops a peer session (already taken out of `peers`) everywhere and
    /// clears what the UI shows for it.
    fn forget(&mut self, user_id: &str, p: PeerState, now: Instant, out: &mut Vec<Out>) {
        if self.by_index.get(&p.index).is_some_and(|u| u == user_id) {
            self.by_index.remove(&p.index);
        }
        self.ring.remove_peer(user_id);
        // Its session is over for the whispers too; the server's own
        // messages about that may come later or (from a faulty server) not
        // at all.
        self.known.remove(&p.sid);
        self.session_gone(user_id, &p.sid, now, out);
        out.push(Out::Event(VoiceEvent::Peer { user_id: user_id.into(), on: false }));
        if p.speaking {
            out.push(Out::Event(VoiceEvent::Speaking { user_id: user_id.into(), on: false }));
        }
        if p.missing_reported {
            out.push(Out::Event(VoiceEvent::KeyMissing { user_id: user_id.into(), missing: false }));
        }
    }

    /// A peer session left (or lost its index to another user). In E2E
    /// mode: everyone's current generations start retiring, and our own
    /// fresh key follows after the debounce.
    fn departed(&mut self, now: Instant) {
        if !self.ring.mode() {
            return;
        }
        self.ring.expect_rotation(now);
        if self.rotate_at.is_none() {
            self.rotate_at = Some(now + REKEY_AFTER_LEAVE);
        }
    }

    fn finish(&mut self) {
        self.phase = Phase::Finished;
        self.peers.clear();
        self.by_index.clear();
        self.unusable.clear();
        self.rotate_at = None;
        self.targets.clear();
        self.sources.clear();
        self.known.clear();
        self.by_remote_index.clear();
    }

    /// Switches the ring to `e2e` if it differs. While joining that is all
    /// (`Joined` reports the mode); once joined every change is announced
    /// exactly once (`by` empty if unknown). To E2E: our fresh key goes out
    /// at once; to standard the server sends a secret.
    fn change_mode(&mut self, identity: &Identity, e2e: bool, by: &str, now: Instant, out: &mut Vec<Out>) {
        if self.ring.mode() == e2e {
            return;
        }
        self.ring.set_mode(e2e, now);
        // An agreement to send in the standard mode never outlives the mode
        // it was given in.
        self.standard_ok = false;
        if self.phase != Phase::Joined {
            return;
        }
        out.push(Out::Event(VoiceEvent::ModeChanged { channel_id: self.channel_id.clone(), e2e, by: by.into() }));
        self.report_lock(out);
        self.rotate_at = None;
        for p in self.peers.values_mut() {
            p.reset_missing_timer();
        }
        // E2E: whoever cannot get keys is reported; standard: the server
        // secret covers everyone, so every report is cleared.
        let missing = |user: &Id, on: bool| Out::Event(VoiceEvent::KeyMissing { user_id: user.clone(), missing: on });
        for (user, p) in &mut self.peers {
            let reported = e2e && (p.missing_reported || !p.e2e_ok);
            if reported != p.missing_reported {
                p.missing_reported = reported;
                out.push(missing(user, reported));
            }
        }
        for (user, reported) in &mut self.unusable {
            if *reported != e2e {
                *reported = e2e;
                out.push(missing(user, e2e));
            }
        }
        if e2e {
            let keys = self.ring.rotate_fresh(identity, now);
            out.extend(self.chunk(keys));
        }
    }

    /// A standard-mode server secret; refused by the ring in E2E mode.
    fn install_secret(&mut self, s: &VoiceSecretInfo, now: Instant) {
        if self.ring.mode() {
            return;
        }
        let Ok(raw) = B64.decode(&s.secret).map(Zeroizing::new) else {
            return;
        };
        if raw.len() != 32 {
            return;
        }
        let mut secret = Zeroizing::new([0u8; 32]);
        secret.copy_from_slice(&raw);
        // The ring wipes its by-value copy.
        let _ = self.ring.set_secret(s.epoch, *secret, now);
    }

    /// A relayed sender key: only in E2E mode, only from a peer whose KEM key
    /// we trust, only with well-formed fields.
    fn take_key(&mut self, from: &str, epoch: u32, kem: Option<&str>, wrapped: &str, sig: &str, now: Instant) {
        if !self.ring.mode() || !self.peers.get(from).is_some_and(|p| p.e2e_ok) {
            return;
        }
        let Some((kem, wrapped, sig)) = decode_key(kem, wrapped, sig) else {
            return;
        };
        let _ = self.ring.on_key(from, epoch, kem.as_deref(), &wrapped, &sig, now);
    }

    /// A frame of `user` opened.
    #[allow(clippy::too_many_arguments)]
    fn opened(&mut self, user: &Id, e2e: bool, epoch: u32, counter: u32, opus: Vec<u8>, now: Instant, out: &mut Vec<Out>) {
        let mode = self.ring.mode();
        let Some(p) = self.peers.get_mut(user) else {
            return;
        };
        p.reset_missing_timer();
        if p.missing_reported {
            p.missing_reported = false;
            out.push(Out::Event(VoiceEvent::KeyMissing { user_id: user.clone(), missing: false }));
        }
        p.last_frame = Some(now);
        if !p.speaking {
            p.speaking = true;
            out.push(Out::Event(VoiceEvent::Speaking { user_id: user.clone(), on: true }));
        }
        match &mut p.stream {
            Some(s) if s.e2e == e2e && s.epoch == epoch => {}
            // A late frame of a key the sender has moved on from.
            Some(s) if s.is_newer_than(e2e, epoch, mode) => return,
            other => {
                if let Some(mut old) = other.take() {
                    let pops = drain(&mut old.jitter, now);
                    play(user, pops, &mut self.lost, &mut self.played, out);
                }
                *other = Some(Stream { e2e, epoch, jitter: Jitter::new() });
            }
        }
        let Some(s) = &mut p.stream else {
            return;
        };
        s.jitter.push(u64::from(counter), opus, now);
        let pops = s.jitter.pop(now);
        play(user, pops, &mut self.lost, &mut self.played, out);
    }

    // --- whisper targets and sources ---

    /// Keeps the view in step with the member-visible events. True if what
    /// can be explained may have changed.
    fn observe(&mut self, msg: &ServerMsg) -> bool {
        let Some(view) = &mut self.view else {
            return false;
        };
        match msg {
            ServerMsg::VoiceState { user_id, state } => {
                match state {
                    Some(s) => view.voice.insert(user_id.clone(), (s.channel_id.clone(), s.commander)),
                    None => view.voice.remove(user_id),
                };
                true
            }
            ServerMsg::MemberLeft { user_id } => view.voice.remove(user_id).is_some(),
            ServerMsg::ChannelUpserted { channel } => {
                if channel.id == self.channel_id {
                    self.category_id = channel.category_id.clone();
                }
                view.categories.insert(channel.id.clone(), channel.category_id.clone());
                true
            }
            ServerMsg::ChannelDeleted { id } => view.categories.remove(id).is_some(),
            _ => false,
        }
    }

    /// Verifies and remembers the session a target member or source names.
    /// With `remote`: the KEM key must be signed by the member's identity
    /// over the remote's own channel and sid; it is then registered with
    /// the key ring. Without: the sid must be one already verified (a
    /// channel peer, or a remote sent earlier). `None`: not usable.
    fn register(&mut self, m: &VoiceTargetMember, sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>) -> Option<[u8; 8]> {
        if m.user_id == self.me {
            return None;
        }
        let sid = parse_sid(&m.sid)?;
        if let Some(k) = self.known.get(&sid) {
            return (k.user_id == m.user_id).then_some(sid);
        }
        let r = m.remote.as_ref()?;
        let kem_pub = B64.decode(&r.kem_pub).ok().filter(|k| k.len() == KEM_PUB_LEN)?;
        let sig = B64.decode(&r.kem_sig).ok()?;
        let sign_pub = sign_pub_of(&m.user_id)?;
        if !identity::verify(&sign_pub, &kem_sig_payload(&r.channel_id, &sid, &kem_pub), &sig) {
            return None;
        }
        // A user has one voice session: an older remote one is over.
        self.known.retain(|_, k| k.channel_peer || k.user_id != m.user_id);
        self.ring.add_remote(Peer { user_id: m.user_id.clone(), index: r.index, sid, sign_pub, kem_pub });
        self.by_remote_index.insert(r.index, m.user_id.clone());
        self.known.insert(sid, Known { user_id: m.user_id.clone(), channel_peer: false });
        Some(sid)
    }

    fn note_member(&mut self, target: &mut Target, m: &VoiceTargetMember, sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>) {
        if m.user_id == self.me {
            return;
        }
        let usable = self.register(m, sign_pub_of);
        let sid = usable.or_else(|| parse_sid(&m.sid)).unwrap_or([0; 8]);
        let last_answer = target.members.get(&m.user_id).filter(|old| old.sid == sid).and_then(|old| old.last_answer);
        target.members.insert(m.user_id.clone(), Member { kind: m.kind, sid, usable: usable.is_some(), last_answer });
    }

    /// Why a recipient the server named gets no key from me, or `None` if
    /// it is explained by what the user chose and what the channel list
    /// shows. A list of persons only can therefore never reach anyone the
    /// user did not pick, whatever the server says.
    fn hold_reason(&self, slot: u8, user: &str, m: &Member) -> Option<&'static str> {
        if !m.usable {
            return Some(HELD_UNUSABLE);
        }
        match &self.distrusted {
            None => return Some(HELD_NO_TRUST),
            Some(d) if d.contains(user) => return Some(HELD_CHANGED),
            Some(_) => {}
        }
        let Some(view) = &self.view else {
            return Some(HELD_NO_VIEW);
        };
        let shown = view.voice.get(user);
        if slot == TARGET_COMMAND {
            if m.kind != WhisperKind::Command {
                return Some(HELD_WRONG_KIND);
            }
            let in_my_category = shown.is_some_and(|(ch, commander)| *commander && view.categories.get(ch) == Some(&self.category_id));
            return (!in_my_category).then_some(HELD_NOT_COMMANDER);
        }
        let Some((channels, users)) = self.lists.get(&slot) else {
            return Some(HELD_NO_LIST);
        };
        match m.kind {
            WhisperKind::Direct => (!users.iter().any(|u| u == user)).then_some(HELD_NOT_LISTED),
            WhisperKind::Announce => (!shown.is_some_and(|(ch, _)| channels.contains(ch))).then_some(HELD_NOT_IN_CHANNEL),
            WhisperKind::Command => Some(HELD_WRONG_KIND),
        }
    }

    /// Brings the key ring's target `slot` in line with the members that
    /// are released, sends the keys that takes and reports the target.
    /// `whole`: the server sent the target whole; a fresh key for the set.
    fn sync(&mut self, identity: &Identity, slot: u8, whole: bool, now: Instant, out: &mut Vec<Out>) {
        let Some(t) = self.targets.get(&slot) else {
            return;
        };
        let mut recipients = Vec::with_capacity(t.members.len());
        let mut want: Vec<(Id, WhisperKind)> = Vec::new();
        for (user, m) in &t.members {
            let held = self.hold_reason(slot, user, m);
            if held.is_none() {
                want.push((user.clone(), m.kind));
            }
            recipients.push(TargetRecipient { user_id: user.clone(), kind: m.kind, held: held.map(str::to_string) });
        }
        let dropped = t.dropped.clone();
        let mut keys = Vec::new();
        let mut lost = false;
        if whole || !t.in_ring {
            keys = self.ring.target_set(identity, slot, &want, now);
        } else {
            let have = self.ring.target_recipients(slot);
            for (user, _) in have.iter().filter(|(u, _)| !want.iter().any(|(w, _)| w == u)) {
                self.ring.target_peer_gone(slot, user);
                lost = true;
            }
            for (user, kind) in want.iter().filter(|w| !have.contains(w)) {
                keys.extend(self.ring.target_peer(identity, slot, user, *kind, now));
            }
        }
        if let Some(t) = self.targets.get_mut(&slot) {
            t.in_ring = true;
            if whole {
                t.rotate_at = None;
            } else if lost && t.rotate_at.is_none() {
                t.rotate_at = Some(now + WHISPER_REKEY_AFTER_LEAVE);
            }
        }
        out.extend(chunk(keys, |_| true));
        out.push(Out::Event(VoiceEvent::Target { slot, recipients, dropped }));
    }

    fn sync_all(&mut self, identity: &Identity, now: Instant, out: &mut Vec<Out>) {
        let slots: Vec<u8> = self.targets.keys().copied().collect();
        for slot in slots {
            self.sync(identity, slot, false, now, out);
        }
    }

    fn source_on(&mut self, slot: u8, from: &VoiceTargetMember, sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>, now: Instant, out: &mut Vec<Out>) {
        let Some(sid) = self.register(from, sign_pub_of) else {
            return;
        };
        let key = (from.user_id.clone(), slot);
        if self.sources.get(&key).is_some_and(|s| s.sid == sid && s.kind == from.kind) {
            return;
        }
        // A new session or another kind: what was shown for the old one ends.
        self.source_off(&from.user_id, slot, now, out);
        self.ring.source_set(&from.user_id, slot, from.kind);
        self.sources.insert(key, Source::new(from.kind, sid));
    }

    fn source_off(&mut self, user: &str, slot: u8, now: Instant, out: &mut Vec<Out>) {
        let Some(s) = self.sources.remove(&(user.to_string(), slot)) else {
            return;
        };
        self.ring.source_gone(user, slot, now);
        self.end_source(user, s, now, out);
    }

    /// The closing events of a source that is gone.
    fn end_source(&mut self, user: &str, mut s: Source, now: Instant, out: &mut Vec<Out>) {
        let user: Id = user.to_string();
        if let Some(st) = &mut s.stream {
            let pops = drain(&mut st.jitter, now);
            play(&user, pops, &mut self.lost, &mut self.played, out);
        }
        if s.whispering {
            out.push(Out::Event(VoiceEvent::Whisper { user_id: user.clone(), kind: s.kind, on: false }));
        }
        if s.missing_reported {
            out.push(Out::Event(VoiceEvent::WhisperKeyMissing { user_id: user, kind: s.kind, missing: false }));
        }
    }

    /// A voice session ended (seen as a channel peer leaving): it is no
    /// recipient and no source any more. The key ring has dropped it
    /// already; the targets it was in rotate after the usual debounce.
    fn session_gone(&mut self, user: &str, sid: &[u8; 8], now: Instant, out: &mut Vec<Out>) {
        let slots: Vec<u8> = self.sources.iter().filter(|((u, _), s)| u == user && &s.sid == sid).map(|((_, slot), _)| *slot).collect();
        for slot in slots {
            if let Some(s) = self.sources.remove(&(user.to_string(), slot)) {
                self.end_source(user, s, now, out);
            }
        }
        let mut changed = Vec::new();
        for (slot, t) in &mut self.targets {
            if t.members.get(user).is_some_and(|m| &m.sid == sid) {
                t.members.remove(user);
                if t.rotate_at.is_none() {
                    t.rotate_at = Some(now + WHISPER_REKEY_AFTER_LEAVE);
                }
                changed.push(*slot);
            }
        }
        for slot in changed {
            out.extend(self.target_event(slot));
        }
    }

    /// The `Target` event for `slot` as things stand.
    fn target_event(&self, slot: u8) -> Option<Out> {
        let t = self.targets.get(&slot)?;
        let recipients = t
            .members
            .iter()
            .map(|(user, m)| TargetRecipient { user_id: user.clone(), kind: m.kind, held: self.hold_reason(slot, user, m).map(str::to_string) })
            .collect();
        Some(Out::Event(VoiceEvent::Target { slot, recipients, dropped: t.dropped.clone() }))
    }

    /// Drops remote sessions no target and no source refers to, once there
    /// are very many. Not before: the server sends a session's keys once
    /// per pair of sessions and names it by sid alone afterwards, so a
    /// recipient that falls out of a target and comes back (a block lifted,
    /// a list changed back) must still be known. A session forgotten here
    /// that the server names again without its keys is held back as
    /// unusable.
    fn forget_unreferenced(&mut self) {
        if self.known.len() <= MAX_KNOWN_SESSIONS {
            return;
        }
        let used: HashSet<[u8; 8]> =
            self.targets.values().flat_map(|t| t.members.values().map(|m| m.sid)).chain(self.sources.values().map(|s| s.sid)).collect();
        let gone: Vec<[u8; 8]> = self.known.iter().filter(|(sid, k)| !k.channel_peer && !used.contains(*sid)).map(|(sid, _)| *sid).collect();
        for sid in gone {
            if let Some(k) = self.known.remove(&sid) {
                self.by_remote_index.retain(|_, u| *u != k.user_id);
            }
            self.ring.remove_remote(&sid);
        }
    }

    /// Whether the channel list shows `user` as a commander of my category.
    fn is_commander(&self, user: &str) -> bool {
        self.view.as_ref().is_some_and(|v| v.voice.get(user).is_some_and(|(ch, c)| *c && v.categories.get(ch) == Some(&self.category_id)))
    }

    fn on_whisper_frame(&mut self, speaker: u16, slot: u8, inner: &singularity_protocol::voice::Inner, now: Instant, out: &mut Vec<Out>) {
        let Some(user) = self.by_index.get(&speaker).or_else(|| self.by_remote_index.get(&speaker)).cloned() else {
            return;
        };
        let key = (user.clone(), slot);
        let Some(kind) = self.sources.get(&key).map(|s| s.kind) else {
            return;
        };
        // The circle is commanders talking to commanders: a sender the
        // channel list does not show as one is neither played nor shown.
        if kind == WhisperKind::Command && !self.is_commander(&user) {
            return;
        }
        if kind == WhisperKind::Direct && self.blocked.contains(&user) {
            return;
        }
        match self.ring.open_from(speaker, slot, inner, now) {
            Ok((from, opus)) if from == user => {
                let Some(s) = self.sources.get_mut(&key) else {
                    return;
                };
                s.nokey_since = None;
                s.last_nokey = None;
                s.next_request = None;
                if s.missing_reported {
                    s.missing_reported = false;
                    out.push(Out::Event(VoiceEvent::WhisperKeyMissing { user_id: user.clone(), kind, missing: false }));
                }
                s.last_frame = Some(now);
                if !s.whispering {
                    s.whispering = true;
                    out.push(Out::Event(VoiceEvent::Whisper { user_id: user.clone(), kind, on: true }));
                }
                match &mut s.stream {
                    Some(st) if st.epoch == inner.epoch => {}
                    // A late frame of a key the sender has moved on from.
                    Some(st) if st.epoch > inner.epoch => return,
                    other => {
                        if let Some(mut old) = other.take() {
                            let pops = drain(&mut old.jitter, now);
                            play(&user, pops, &mut self.lost, &mut self.played, out);
                        }
                        *other = Some(Stream { e2e: true, epoch: inner.epoch, jitter: Jitter::new() });
                    }
                }
                if let Some(st) = &mut s.stream {
                    st.jitter.push(u64::from(inner.counter), opus, now);
                    let pops = st.jitter.pop(now);
                    play(&user, pops, &mut self.lost, &mut self.played, out);
                }
            }
            Err(OpenError::NoKey) => {
                if let Some(s) = self.sources.get_mut(&key) {
                    s.nokey_since.get_or_insert(now);
                    s.last_nokey = Some(now);
                }
            }
            _ => {}
        }
    }

    fn tick_whispers(&mut self, identity: &Identity, now: Instant, out: &mut Vec<Out>) {
        // One rotation per slot for all the recipients that left in the
        // meantime; the keys of several slots share the messages.
        let due: Vec<u8> = self.targets.iter().filter(|(_, t)| t.rotate_at.is_some_and(|at| now >= at)).map(|(s, _)| *s).collect();
        let mut keys = Vec::new();
        for slot in due {
            if let Some(t) = self.targets.get_mut(&slot) {
                t.rotate_at = None;
            }
            keys.extend(self.ring.target_rotate(identity, slot, now));
        }
        out.extend(chunk_slots(keys));
        for ((user, slot), s) in &mut self.sources {
            if let Some(since) = s.nokey_since {
                if s.last_nokey.is_some_and(|l| now.saturating_duration_since(l) >= KEY_REQUEST_REPEAT) {
                    s.nokey_since = None;
                    s.last_nokey = None;
                    s.next_request = None;
                } else if now.saturating_duration_since(since) >= KEY_REQUEST_AFTER && s.next_request.is_none_or(|n| now >= n) {
                    s.next_request = Some(now + KEY_REQUEST_REPEAT);
                    if !s.missing_reported {
                        s.missing_reported = true;
                        out.push(Out::Event(VoiceEvent::WhisperKeyMissing { user_id: user.clone(), kind: s.kind, missing: true }));
                    }
                    out.push(Out::Control(ClientMsg::VoiceKeyRequest { from: user.clone(), slot: *slot }));
                }
            }
            if s.whispering && s.last_frame.is_none_or(|l| now.saturating_duration_since(l) >= WHISPER_HOLD) {
                s.whispering = false;
                out.push(Out::Event(VoiceEvent::Whisper { user_id: user.clone(), kind: s.kind, on: false }));
            }
            if let Some(st) = &mut s.stream {
                let pops = st.jitter.pop(now);
                play(user, pops, &mut self.lost, &mut self.played, out);
            }
        }
    }

    fn chunk(&self, keys: Vec<VoiceKeyOut>) -> Vec<Out> {
        chunk(keys, |to| self.peers.get(to).is_some_and(|p| p.e2e_ok))
    }
}

/// A key message's base64 fields, decoded and checked for length.
#[allow(clippy::type_complexity)]
fn decode_key(kem: Option<&str>, wrapped: &str, sig: &str) -> Option<(Option<Vec<u8>>, Vec<u8>, Vec<u8>)> {
    let kem = match kem {
        None => None,
        Some(k) => Some(B64.decode(k).ok().filter(|v| v.len() == KEM_CT_LEN)?),
    };
    let wrapped = B64.decode(wrapped).ok().filter(|w| w.len() == WRAPPED_KEY_LEN)?;
    let sig = B64.decode(sig).ok().filter(|s| s.len() == SIG_LEN)?;
    Some((kem, wrapped, sig))
}

/// Like [`chunk`] for whisper keys of several slots: at most
/// `MAX_KEYS_PER_MSG` entries per message and never two for the same
/// (recipient, slot) in one (the server refuses that).
fn chunk_slots(keys: Vec<VoiceKeyOut>) -> Vec<Out> {
    let mut msgs: Vec<Vec<VoiceKeyOut>> = Vec::new();
    for k in keys {
        match msgs.iter_mut().find(|m| m.len() < MAX_KEYS_PER_MSG && m.iter().all(|x| x.to != k.to || x.slot != k.slot)) {
            Some(m) => m.push(k),
            None => msgs.push(vec![k]),
        }
    }
    msgs.into_iter().map(|keys| Out::Control(ClientMsg::VoiceKeys { keys })).collect()
}

fn play(user: &Id, pops: Vec<Popped>, lost: &mut u64, played: &mut u64, out: &mut Vec<Out>) {
    for p in pops {
        let opus = match p {
            Popped::Frame(f) => {
                *played += 1;
                Some(f)
            }
            Popped::Lost => {
                *lost += 1;
                None
            }
        };
        out.push(Out::Play { user_id: user.clone(), opus });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use singularity_protocol::voice::{encode_inner, epoch, pack_bundles, MAX_DATAGRAM_BYTES, OUTER_OVERHEAD};
    use singularity_protocol::{ChannelKind, VoiceStateInfo};
    use std::cell::Cell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    const CH: &str = "chan-1";
    const OP: &str = "op";
    const MAX_BODY: usize = MAX_DATAGRAM_BYTES - OUTER_OVERHEAD;
    const TICK: Duration = Duration::from_millis(20);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn channel(e2e: bool) -> Channel {
        Channel { id: CH.into(), category_id: "cat".into(), kind: ChannelKind::Voice, name: "Funk".into(), position: 0, e2e, restricted: false }
    }

    fn gen_of(e: u32) -> u16 {
        singularity_protocol::voice::epoch_parts(e).0
    }

    /// One client: its identity, its core, what the server announces for it,
    /// and everything the core emitted.
    struct Node {
        user: Id,
        identity: Identity,
        core: VoiceCore,
        info: VoicePeerInfo,
        inbox: VecDeque<ServerMsg>,
        pending: VecDeque<Out>,
        events: Vec<VoiceEvent>,
        plays: Vec<(Id, Option<Vec<u8>>)>,
        controls: Vec<ClientMsg>,
        bitrates: Vec<u32>,
        said: u64,
    }

    type Filter = Box<dyn Fn(&str, &str, u64) -> bool>;

    /// N cores and a fake server that relays by the server's rules: keys to
    /// their `to` only while it is in the channel, at most 24 per message and
    /// one per recipient; key requests to the named sender; join/leave
    /// announcements; the standard secret on join and a new one after a
    /// leave or a switch to standard; and every sent frame as a bundle to
    /// everyone else.
    struct Net {
        t: Instant,
        ch: Channel,
        nodes: Vec<Node>,
        sign_pubs: HashMap<Id, [u8; 32]>,
        next_index: u16,
        std_epoch: u32,
        secret: [u8; 32],
        key_log: Vec<(Id, Vec<VoiceKeyOut>)>,
        swallow: Option<(Id, Id)>,
        tamper: Vec<Id>,
        drop_frame: Option<Filter>,
        frame_n: HashMap<(Id, Id), u64>,
        /// Nodes that are never told about a leave.
        hide_leave_from: Vec<Id>,
    }

    impl Net {
        fn new(e2e: bool) -> Net {
            Net {
                t: Instant::now(),
                ch: channel(e2e),
                nodes: Vec::new(),
                sign_pubs: HashMap::new(),
                next_index: 1,
                std_epoch: epoch(1, 0),
                secret: [7; 32],
                key_log: Vec::new(),
                swallow: None,
                tamper: Vec::new(),
                drop_frame: None,
                frame_n: HashMap::new(),
                hide_leave_from: Vec::new(),
            }
        }

        fn with(e2e: bool, names: &[&str]) -> Net {
            let mut net = Net::new(e2e);
            for n in names {
                net.join(n);
            }
            net
        }

        fn i(&self, name: &str) -> usize {
            self.nodes.iter().position(|n| n.user == name).unwrap_or_else(|| panic!("no node {name}"))
        }

        fn node(&mut self, name: &str) -> &mut Node {
            let i = self.i(name);
            &mut self.nodes[i]
        }

        fn join(&mut self, name: &str) {
            let identity = Identity::generate();
            self.sign_pubs.insert(name.into(), identity.sign_pub());
            let (mut core, msg) = VoiceCore::start(&identity, name.into(), &self.ch, self.t);
            let _ = core.set_distrusted(&identity, &[], self.t);
            let ClientMsg::VoiceJoin { channel_id, sid, kem_pub, kem_sig } = msg else { panic!("not a join") };
            assert_eq!(channel_id, CH);
            assert_eq!(parse_sid(&sid), Some(core.sid()));
            let kem = B64.decode(&kem_pub).unwrap();
            let sig = B64.decode(&kem_sig).unwrap();
            assert!(identity::verify(&identity.sign_pub(), &kem_sig_payload(CH, &core.sid(), &kem), &sig), "the server checks this");
            let kem_sig = if self.tamper.iter().any(|t| t == name) {
                let mut s = sig.clone();
                s[0] ^= 1;
                B64.encode(s)
            } else {
                kem_sig
            };
            let info = VoicePeerInfo { user_id: name.into(), index: self.next_index, sid: sid.clone(), kem_pub, kem_sig };
            self.next_index += 1;
            let peers: Vec<VoicePeerInfo> = self.nodes.iter().map(|n| n.info.clone()).collect();
            let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: info.index };
            let secret = (!self.ch.e2e).then(|| VoiceSecretInfo { epoch: self.std_epoch, secret: B64.encode(self.secret) });
            let sign_pubs = &self.sign_pubs;
            let out = core.on_joined(&identity, &session, &peers, secret.as_ref(), &|u| sign_pubs.get(u).copied(), self.t);
            for n in &mut self.nodes {
                n.inbox.push_back(ServerMsg::VoicePeerJoined { peer: info.clone() });
            }
            self.nodes.push(Node {
                user: name.into(),
                identity,
                core,
                info,
                inbox: VecDeque::new(),
                pending: out.into(),
                events: Vec::new(),
                plays: Vec::new(),
                controls: Vec::new(),
                bitrates: Vec::new(),
                said: 0,
            });
            self.pump();
        }

        fn leave(&mut self, name: &str) {
            let i = self.i(name);
            self.nodes.remove(i);
            for n in self.nodes.iter_mut().filter(|n| !self.hide_leave_from.contains(&n.user)) {
                n.inbox.push_back(ServerMsg::VoicePeerLeft { user_id: name.into() });
            }
            if !self.ch.e2e {
                self.reissue();
            }
            self.pump();
        }

        fn reissue(&mut self) {
            self.std_epoch = epoch(gen_of(self.std_epoch) + 1, 0);
            self.secret = [gen_of(self.std_epoch) as u8; 32];
            let secret = VoiceSecretInfo { epoch: self.std_epoch, secret: B64.encode(self.secret) };
            for n in &mut self.nodes {
                n.inbox.push_back(ServerMsg::VoiceSecret { secret: secret.clone() });
            }
            self.pump();
        }

        fn set_mode(&mut self, e2e: bool) {
            self.ch.e2e = e2e;
            for n in &mut self.nodes {
                n.inbox.push_back(ServerMsg::ChannelUpserted { channel: self.ch.clone() });
                n.inbox.push_back(ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e, by: OP.into() });
            }
            if !e2e {
                self.reissue();
            }
            self.pump();
        }

        /// A server message to one node.
        fn deliver(&mut self, name: &str, msg: ServerMsg) {
            self.node(name).inbox.push_back(msg);
            self.pump();
        }

        /// A server message to every node, delivered together.
        fn deliver_all(&mut self, msg: ServerMsg) {
            for n in &mut self.nodes {
                n.inbox.push_back(msg.clone());
            }
            self.pump();
        }

        fn mode_events(&self, name: &str) -> Vec<VoiceEvent> {
            self.nodes[self.i(name)].events.iter().filter(|e| matches!(e, VoiceEvent::ModeChanged { .. })).cloned().collect()
        }

        fn pump(&mut self) {
            loop {
                let mut busy = false;
                for i in 0..self.nodes.len() {
                    while let Some(m) = self.nodes[i].inbox.pop_front() {
                        busy = true;
                        let sign_pubs = &self.sign_pubs;
                        let n = &mut self.nodes[i];
                        let out = n.core.on_server(&n.identity, &m, &|u| sign_pubs.get(u).copied(), self.t);
                        n.pending.extend(out);
                    }
                    while let Some(o) = self.nodes[i].pending.pop_front() {
                        busy = true;
                        self.route(i, o);
                    }
                }
                if !busy {
                    break;
                }
            }
        }

        fn route(&mut self, i: usize, o: Out) {
            match o {
                Out::Control(msg) => {
                    self.nodes[i].controls.push(msg.clone());
                    self.server(i, msg);
                }
                Out::Frame(body) => self.relay(i, &body),
                Out::Play { user_id, opus } => self.nodes[i].plays.push((user_id, opus)),
                Out::Event(e) => self.nodes[i].events.push(e),
                Out::Bitrate(b) => self.nodes[i].bitrates.push(b),
            }
        }

        fn server(&mut self, i: usize, msg: ClientMsg) {
            let from = self.nodes[i].user.clone();
            match msg {
                ClientMsg::VoiceKeys { keys } => {
                    assert!(self.ch.e2e, "the server refuses keys in standard mode");
                    assert!(!keys.is_empty() && keys.len() <= MAX_KEYS_PER_MSG, "{} keys in one message", keys.len());
                    let mut to: Vec<&str> = keys.iter().map(|k| k.to.as_str()).collect();
                    to.sort();
                    to.dedup();
                    assert_eq!(to.len(), keys.len(), "two entries for one recipient");
                    self.key_log.push((from.clone(), keys.clone()));
                    for k in keys {
                        if self.swallow.as_ref().is_some_and(|(f, t)| *f == from && *t == k.to) {
                            continue;
                        }
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.user == k.to) {
                            n.inbox.push_back(ServerMsg::VoiceKey { from: from.clone(), slot: 0, epoch: k.epoch, kem: k.kem, wrapped: k.wrapped, sig: k.sig });
                        }
                    }
                }
                ClientMsg::VoiceKeyRequest { from: target, slot: 0 } => {
                    if let Some(n) = self.nodes.iter_mut().find(|n| n.user == target) {
                        n.inbox.push_back(ServerMsg::VoiceKeyRequested { by: from, slot: 0 });
                    }
                }
                other => panic!("unexpected control message {other:?}"),
            }
        }

        fn relay(&mut self, i: usize, body: &[u8]) {
            let Some(Body::Frame { target, inner }) = parse_body(body) else { panic!("not a frame body") };
            assert_eq!(target, TARGET_CHANNEL);
            let mut ib = Vec::new();
            encode_inner(&inner, &mut ib);
            let (from, idx) = (self.nodes[i].user.clone(), self.nodes[i].info.index);
            for j in 0..self.nodes.len() {
                if j == i {
                    continue;
                }
                let to = self.nodes[j].user.clone();
                let n = self.frame_n.entry((from.clone(), to.clone())).or_insert(0);
                *n += 1;
                if self.drop_frame.as_ref().is_some_and(|d| d(&from, &to, *n)) {
                    continue;
                }
                for b in pack_bundles(std::iter::once((idx, 0u8, ib.as_slice())), MAX_BODY) {
                    let out = self.nodes[j].core.on_body(&b, self.t);
                    self.nodes[j].pending.extend(out);
                }
            }
        }

        /// One captured frame from `name`; returns the bodies it sent.
        fn speak(&mut self, name: &str) -> Vec<Vec<u8>> {
            let (t, i) = (self.t, self.i(name));
            let n = &mut self.nodes[i];
            n.said += 1;
            let opus = payload(name, n.said);
            let out = n.core.on_opus(&opus, t);
            let bodies = out.iter().filter_map(|o| if let Out::Frame(b) = o { Some(b.clone()) } else { None }).collect();
            n.pending.extend(out);
            self.pump();
            bodies
        }

        /// Runs 20 ms ticks for `d`; every name in `speakers` sends a frame each tick.
        fn run(&mut self, d: Duration, speakers: &[&str]) {
            for _ in 0..(d.as_millis() / TICK.as_millis()) {
                self.t += TICK;
                for s in speakers {
                    self.speak(s);
                }
                for i in 0..self.nodes.len() {
                    let n = &mut self.nodes[i];
                    let out = n.core.tick(&n.identity, self.t);
                    n.pending.extend(out);
                }
                self.pump();
            }
        }

        fn heard(&self, listener: &str, speaker: &str, opus: &[u8]) -> bool {
            self.nodes[self.i(listener)].plays.iter().any(|(u, o)| u == speaker && o.as_deref() == Some(opus))
        }

        /// Every node speaks once; every other node must play that frame.
        fn all_hear_all(&mut self) {
            let names: Vec<Id> = self.nodes.iter().map(|n| n.user.clone()).collect();
            for s in &names {
                assert!(!self.speak(s).is_empty(), "{s} sent nothing");
                let said = payload(s, self.node(s).said);
                for r in names.iter().filter(|r| *r != s) {
                    assert!(self.heard(r, s, &said), "{r} did not hear {s}");
                }
            }
        }

        fn key_missing(&self, listener: &str, speaker: &str) -> Vec<bool> {
            self.nodes[self.i(listener)]
                .events
                .iter()
                .filter_map(|e| match e {
                    VoiceEvent::KeyMissing { user_id, missing } if user_id == speaker => Some(*missing),
                    _ => None,
                })
                .collect()
        }

        fn keys_from(&self, from: &str) -> Vec<&Vec<VoiceKeyOut>> {
            self.key_log.iter().filter(|(f, _)| f == from).map(|(_, k)| k).collect()
        }
    }

    fn payload(name: &str, n: u64) -> Vec<u8> {
        format!("{name}#{n}").into_bytes()
    }

    fn frame_epoch(body: &[u8]) -> u32 {
        let Some(Body::Frame { inner, .. }) = parse_body(body) else { panic!("not a frame") };
        inner.epoch
    }

    fn peer_on(u: &str) -> VoiceEvent {
        VoiceEvent::Peer { user_id: u.into(), on: true }
    }

    fn voice_state(user: &str, channel: Option<&str>) -> ServerMsg {
        let state = channel.map(|c| VoiceStateInfo { user_id: user.into(), channel_id: c.into(), muted: false, deafened: false, commander: false, server_muted: false });
        ServerMsg::VoiceState { user_id: user.into(), state }
    }

    impl Net {
        /// `name`'s peer events, in order, as (user, on).
        fn peer_events(&self, name: &str) -> Vec<(Id, bool)> {
            self.nodes[self.i(name)]
                .events
                .iter()
                .filter_map(|e| if let VoiceEvent::Peer { user_id, on } = e { Some((user_id.clone(), *on)) } else { None })
                .collect()
        }

        /// The users `name` currently treats as peers, from its events.
        fn shown_peers(&self, name: &str) -> Vec<Id> {
            let mut on: Vec<Id> = Vec::new();
            for (u, o) in self.peer_events(name) {
                on.retain(|x| *x != u);
                if o {
                    on.push(u);
                }
            }
            on.sort();
            on
        }

        /// A server message to some nodes, delivered together.
        fn deliver_to(&mut self, names: &[&str], msg: ServerMsg) {
            for n in names {
                self.node(n).inbox.push_back(msg.clone());
            }
            self.pump();
        }
    }

    fn secret_msg(gen: u16) -> ServerMsg {
        ServerMsg::VoiceSecret { secret: VoiceSecretInfo { epoch: epoch(gen, 0), secret: B64.encode([gen as u8; 32]) } }
    }

    fn frame_is_e2e(body: &[u8]) -> bool {
        let Some(Body::Frame { inner, .. }) = parse_body(body) else { panic!("not a frame") };
        inner.e2e
    }

    // --- talking ---

    #[test]
    fn two_cores_talk_in_standard_mode() {
        let mut net = Net::with(false, &["a", "b"]);
        assert_eq!(net.node("a").events, [VoiceEvent::Joined { channel_id: CH.into(), e2e: false }, peer_on("b")]);
        net.all_hear_all();
        assert!(!frame_is_e2e(&net.speak("a")[0]));
        assert!(net.key_log.is_empty());
    }

    #[test]
    fn e2e_only_drops_channel_frames_in_standard_mode() {
        let lock = |on: bool| vec![Out::Event(VoiceEvent::ChannelLock { locked: on })];
        let events = |out: Vec<Out>| -> Vec<VoiceEvent> { out.into_iter().filter_map(|o| if let Out::Event(e) = o { Some(e) } else { None }).collect() };
        let mut net = Net::with(false, &["a", "b"]);
        net.all_hear_all();
        // Switched on in a standard channel: locked at once, and reported.
        assert_eq!(net.node("a").core.set_e2e_only(true), lock(true));
        assert!(net.node("a").core.set_e2e_only(true).is_empty(), "reported once");
        for _ in 0..50 {
            assert!(net.speak("a").is_empty(), "no channel frame leaves a locked core");
        }
        // Receiving is not affected.
        let said = net.node("b").said + 1;
        assert_eq!(net.speak("b").len(), 1);
        net.run(ms(100), &[]);
        assert!(net.heard("a", "b", &payload("b", said)));
        // The user agrees: frames flow, in the standard mode.
        assert_eq!(net.node("a").core.allow_standard(), lock(false));
        assert!(!frame_is_e2e(&net.speak("a")[0]));
        // To end-to-end and back: the agreement is gone, the lock is back
        // before the first frame, whoever held a key down.
        net.set_mode(true);
        assert!(frame_is_e2e(&net.speak("a")[0]));
        assert!(net.node("a").core.allow_standard().is_empty(), "nothing to agree to in the end-to-end mode");
        net.set_mode(false);
        assert!(net.node("a").events.contains(&VoiceEvent::ChannelLock { locked: true }));
        assert!(net.speak("a").is_empty());
        assert!(net.node("a").core.channel_locked());
        // Switched off: free again.
        assert_eq!(events(net.node("a").core.set_e2e_only(false)), vec![VoiceEvent::ChannelLock { locked: false }]);
        assert_eq!(net.speak("a").len(), 1);
    }

    #[test]
    fn a_session_that_starts_locked_says_so_after_joining() {
        let t = Instant::now();
        let id = Identity::generate();
        let (mut core, join) = VoiceCore::start(&id, "a".into(), &channel(false), t);
        assert!(core.set_e2e_only(true).is_empty(), "nothing to report before the join is answered");
        let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let out = core.on_joined(&id, &session, &[], Some(&VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([1u8; 32]) }), &|_| None, t);
        assert!(out.contains(&Out::Event(VoiceEvent::ChannelLock { locked: true })), "{:?}", out.len());
        assert!(core.on_opus(b"x", t).is_empty());
        // In an end-to-end channel the same switch locks nothing.
        let (mut core, join) = VoiceCore::start(&id, "a".into(), &channel(true), t);
        let _ = core.set_e2e_only(true);
        let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let out = core.on_joined(&id, &session, &[], None, &|_| None, t);
        assert!(!out.iter().any(|o| matches!(o, Out::Event(VoiceEvent::ChannelLock { .. }))));
        assert_eq!(core.on_opus(b"x", t).len(), 1);
    }

    #[test]
    fn two_cores_talk_in_e2e_mode() {
        let mut net = Net::with(true, &["a", "b"]);
        net.all_hear_all();
        assert!(frame_is_e2e(&net.speak("b")[0]));
        assert!(!net.keys_from("a").is_empty() && !net.keys_from("b").is_empty());
    }

    #[test]
    fn hundred_cores_exchange_keys_in_chunks() {
        // 100 cores are ~10k ML-KEM operations, ~145 s in a debug build;
        // 40 keep it near 20 s and still fill whole 24-key messages. The
        // load tool covers 100.
        const CORES: usize = 40;
        let names: Vec<String> = (0..CORES).map(|i| format!("u{i:03}")).collect();
        let mut net = Net::new(true);
        for n in &names {
            net.join(n);
        }
        // The relay asserted ≤ 24 entries per message and one per recipient.
        assert!(net.key_log.iter().any(|(_, k)| k.len() == MAX_KEYS_PER_MSG), "chunking was exercised");
        net.all_hear_all();
    }

    #[test]
    fn join_during_rotation_converges() {
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.leave("c");
        net.run(ms(1000), &[]);
        net.join("d");
        net.run(ms(2000), &[]);
        net.all_hear_all();
        // The rotation after c left reached d too.
        let fresh = net.keys_from("a").into_iter().flatten().filter(|k| gen_of(k.epoch) == 2).map(|k| k.to.clone()).collect::<Vec<_>>();
        assert_eq!(fresh, ["b", "d"]);
    }

    #[test]
    fn missing_key_is_requested_and_reported() {
        let mut net = Net::with(true, &["a"]);
        net.swallow = Some(("a".into(), "b".into()));
        net.join("b");
        net.run(ms(2900), &["a"]);
        assert!(net.key_missing("b", "a").is_empty());
        assert!(!net.node("b").controls.iter().any(|c| matches!(c, ClientMsg::VoiceKeyRequest { .. })));
        net.swallow = None;
        net.run(ms(200), &["a"]);
        assert_eq!(net.key_missing("b", "a"), [true, false]);
        assert!(net.node("b").controls.contains(&ClientMsg::VoiceKeyRequest { from: "a".into(), slot: 0 }));
        net.all_hear_all();
    }

    #[test]
    fn a_missing_key_request_repeats_every_five_seconds() {
        let mut net = Net::with(true, &["a"]);
        net.swallow = Some(("a".into(), "b".into()));
        net.join("b");
        net.run(ms(8100), &["a"]);
        let requests = net.node("b").controls.iter().filter(|c| matches!(c, ClientMsg::VoiceKeyRequest { .. })).count();
        assert_eq!(requests, 2, "at 3 s and at 8 s");
        assert_eq!(net.key_missing("b", "a"), [true], "reported once");
    }

    #[test]
    fn several_leaves_cause_one_rotation() {
        let mut net = Net::with(true, &["a", "b", "c", "d", "e"]);
        net.all_hear_all();
        net.key_log.clear();
        net.leave("c");
        net.run(ms(500), &[]);
        net.leave("d");
        net.run(ms(1400), &[]);
        assert!(net.keys_from("a").is_empty(), "debounced");
        net.run(ms(1600), &[]);
        let msgs = net.keys_from("a");
        assert_eq!(msgs.len(), 1, "one rotation");
        assert_eq!(msgs[0].iter().map(|k| k.to.as_str()).collect::<Vec<_>>(), ["b", "e"]);
        net.all_hear_all();
    }

    #[test]
    fn mode_switch_to_e2e_rotates_and_reports() {
        let mut net = Net::with(false, &["a", "b"]);
        net.all_hear_all();
        net.set_mode(true);
        for n in ["a", "b"] {
            // The server sends `ChannelUpserted` first: it triggers the upgrade.
            assert_eq!(net.mode_events(n), [VoiceEvent::ModeChanged { channel_id: CH.into(), e2e: true, by: String::new() }]);
        }
        assert!(!net.keys_from("a").is_empty(), "keys sent at once");
        assert!(frame_is_e2e(&net.speak("a")[0]), "the server secret no longer seals");
        net.all_hear_all();
        // A server secret in E2E mode is not taken.
        let secret = VoiceSecretInfo { epoch: epoch(9, 0), secret: B64.encode([9u8; 32]) };
        net.node("a").inbox.push_back(ServerMsg::VoiceSecret { secret });
        net.pump();
        assert!(frame_is_e2e(&net.speak("a")[0]));
        // And back: the new server secret takes over.
        net.set_mode(false);
        assert!(!frame_is_e2e(&net.speak("a")[0]));
        net.all_hear_all();
        assert_eq!(net.mode_events("b")[1], VoiceEvent::ModeChanged { channel_id: CH.into(), e2e: false, by: OP.into() });
        assert_eq!(net.mode_events("b").len(), 2);
    }

    #[test]
    fn a_bare_channel_upsert_cannot_downgrade() {
        let mut net = Net::with(true, &["a", "b"]);
        net.all_hear_all();
        let e2e_epoch = frame_epoch(&net.speak("a")[0]);
        net.deliver("a", ServerMsg::ChannelUpserted { channel: channel(false) });
        net.deliver("a", secret_msg(5));
        let f = net.speak("a").remove(0);
        assert!(frame_is_e2e(&f), "still sealed end to end");
        assert_eq!(frame_epoch(&f), e2e_epoch);
        assert!(net.mode_events("a").is_empty());
        net.deliver("a", ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: false, by: OP.into() });
        assert_eq!(net.mode_events("a"), [VoiceEvent::ModeChanged { channel_id: CH.into(), e2e: false, by: OP.into() }]);
        net.deliver("a", secret_msg(6));
        let f = net.speak("a").remove(0);
        assert!(!frame_is_e2e(&f));
        assert_eq!(frame_epoch(&f), epoch(6, 0));
        net.deliver("a", ServerMsg::ChannelUpserted { channel: channel(false) });
        assert_eq!(net.mode_events("a").len(), 1);
    }

    #[test]
    fn an_upgrade_by_channel_upsert_is_announced_once() {
        let mut net = Net::with(false, &["a", "b"]);
        net.ch.e2e = true;
        net.deliver_all(ServerMsg::ChannelUpserted { channel: channel(true) });
        let up = VoiceEvent::ModeChanged { channel_id: CH.into(), e2e: true, by: String::new() };
        for n in ["a", "b"] {
            assert_eq!(net.mode_events(n), std::slice::from_ref(&up));
        }
        net.deliver_all(ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: true, by: OP.into() });
        for n in ["a", "b"] {
            assert_eq!(net.mode_events(n), std::slice::from_ref(&up), "the second message is idempotent");
        }
        assert!(frame_is_e2e(&net.speak("a")[0]));
        net.all_hear_all();
    }

    #[test]
    fn joined_reports_the_session_mode() {
        for e2e in [false, true] {
            let net = Net::with(e2e, &["a"]);
            assert_eq!(net.nodes[0].events[0], VoiceEvent::Joined { channel_id: CH.into(), e2e });
        }
        // Mode messages while joining: taken from either message (nothing is
        // sent yet; a joined session downgrades only by `VoiceModeChanged`);
        // none is announced separately.
        let t = Instant::now();
        let id = Identity::generate();
        let cases = [
            (false, ServerMsg::ChannelUpserted { channel: channel(true) }, true),
            (false, ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: true, by: OP.into() }, true),
            (true, ServerMsg::ChannelUpserted { channel: channel(false) }, false),
            (true, ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: false, by: OP.into() }, false),
        ];
        for (start_e2e, msg, want) in cases {
            let (mut core, join) = VoiceCore::start(&id, "a".into(), &channel(start_e2e), t);
            let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
            assert!(core.on_server(&id, &msg, &|_| None, t).is_empty());
            let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
            let out = core.on_joined(&id, &session, &[], None, &|_| None, t);
            assert_eq!(out, [Out::Event(VoiceEvent::Joined { channel_id: CH.into(), e2e: want })], "{msg:?}");
        }
    }

    #[test]
    fn peer_with_a_bad_kem_signature_gets_no_keys() {
        let mut net = Net::with(true, &["a", "b"]);
        net.tamper.push("c".into());
        net.key_log.clear();
        net.join("c");
        for n in ["a", "b"] {
            assert_eq!(net.key_missing(n, "c"), [true]);
            assert!(!net.keys_from(n).iter().any(|m| m.iter().any(|k| k.to == "c")), "{n} sent a key to c");
        }
        net.run(ms(4000), &["a", "c"]);
        assert!(net.node("c").controls.contains(&ClientMsg::VoiceKeyRequest { from: "a".into(), slot: 0 }));
        assert!(!net.key_log.iter().any(|(f, m)| f != "c" && m.iter().any(|k| k.to == "c")), "requests from c are not answered");
        assert!(!net.node("a").plays.iter().any(|(u, _)| u == "c"), "c's own keys are not taken");
        assert_eq!(net.key_missing("a", "c"), [true], "reported once");
        // a and b are unaffected.
        let (a, b) = (net.i("a"), net.i("b"));
        assert!(net.nodes[b].plays.iter().any(|(u, _)| u == "a"));
        assert!(net.nodes[a].plays.iter().all(|(u, _)| u != "c"));
        // Each guard on its own. The ring holds no KEM key for c, so it
        // cannot wrap one even when asked directly ...
        let t = net.t;
        let n = net.node("a");
        assert!(n.core.ring.key_for(&n.identity, "c", t).is_empty());
        assert!(!n.core.ring.key_for(&n.identity, "b", t).is_empty());
        // ... and chunking drops anything addressed to c.
        let k = |to: &str| VoiceKeyOut { to: to.into(), slot: 0, epoch: 1, kem: None, wrapped: String::new(), sig: String::new() };
        assert_eq!(n.core.chunk(vec![k("c"), k("b")]), [Out::Control(ClientMsg::VoiceKeys { keys: vec![k("b")] })]);
    }

    #[test]
    fn missing_key_reports_are_deduplicated_and_cleared_in_standard_mode() {
        let mut net = Net::with(true, &["a", "b"]);
        net.tamper.push("c".into());
        net.join("c");
        let malformed = VoicePeerInfo { user_id: "m".into(), index: 77, sid: "not-hex".into(), kem_pub: String::new(), kem_sig: String::new() };
        for _ in 0..3 {
            net.deliver("a", ServerMsg::VoicePeerJoined { peer: malformed.clone() });
        }
        assert_eq!(net.key_missing("a", "m"), [true]);
        assert_eq!(net.key_missing("a", "c"), [true]);
        net.set_mode(false);
        assert_eq!(net.key_missing("a", "m"), [true, false]);
        assert_eq!(net.key_missing("a", "c"), [true, false]);
        net.all_hear_all();
        // Back to E2E: reported again, once each.
        net.set_mode(true);
        assert_eq!(net.key_missing("a", "m"), [true, false, true]);
        assert_eq!(net.key_missing("a", "c"), [true, false, true]);
        net.deliver("a", ServerMsg::VoicePeerLeft { user_id: "m".into() });
        assert_eq!(net.key_missing("a", "m"), [true, false, true, false]);
    }

    /// a leaves, but c is never told: c keeps sending with the generation
    /// it had. b's retirement clock (10 s after the leave) must catch that.
    fn leave_hidden_from_c() -> Net {
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.hide_leave_from.push("c".into());
        net.leave("a");
        net.run(ms(9000), &["c"]);
        assert!(net.key_missing("b", "c").is_empty());
        let heard = net.node("b").plays.iter().filter(|(u, o)| u == "c" && o.is_some()).count();
        assert!(heard > 400, "b still hears c before the clock runs out ({heard})");
        net
    }

    #[test]
    fn a_leave_starts_the_retirement_clock() {
        let mut net = leave_hidden_from_c();
        // The answer is withheld, so the missing state stays visible.
        net.swallow = Some(("c".into(), "b".into()));
        net.run(ms(4500), &["c"]);
        assert_eq!(net.key_missing("b", "c"), [true]);
        assert!(net.node("b").controls.contains(&ClientMsg::VoiceKeyRequest { from: "c".into(), slot: 0 }));
    }

    #[test]
    fn a_key_request_is_answered_with_answer_request() {
        let mut net = leave_hidden_from_c();
        net.key_log.clear();
        net.run(ms(5500), &["c"]);
        assert_eq!(net.key_missing("b", "c"), [true, false]);
        // b retired c's generation 1: only a fresh generation could heal it.
        assert!(net.keys_from("c").iter().flat_map(|m| m.iter()).any(|k| k.to == "b" && gen_of(k.epoch) == 2));
        let said = payload("c", net.node("c").said);
        assert!(net.heard("b", "c", &said));
    }

    #[test]
    fn a_peer_with_a_bad_kem_signature_still_works_in_standard_mode() {
        let mut net = Net::with(false, &["a", "b"]);
        net.tamper.push("c".into());
        net.join("c");
        net.all_hear_all();
        net.run(ms(4000), &["a", "c"]);
        for n in ["a", "b", "c"] {
            assert!(!net.node(n).events.iter().any(|e| matches!(e, VoiceEvent::KeyMissing { .. })), "{n}");
        }
    }

    // --- keys ---

    #[test]
    fn key_request_answers_are_rate_limited() {
        let mut net = Net::with(true, &["a", "b"]);
        let t = net.t;
        let ask = |net: &mut Net, at: Instant| {
            let sign_pubs = net.sign_pubs.clone();
            let n = net.node("a");
            n.core.on_server(&n.identity, &ServerMsg::VoiceKeyRequested { by: "b".into(), slot: 0 }, &|u| sign_pubs.get(u).copied(), at)
        };
        let keys_to_b = |out: &[Out]| out.iter().any(|o| matches!(o, Out::Control(ClientMsg::VoiceKeys { keys }) if keys.iter().any(|k| k.to == "b")));
        assert!(keys_to_b(&ask(&mut net, t)));
        assert!(ask(&mut net, t + ms(1000)).is_empty());
        assert!(ask(&mut net, t + ms(1999)).is_empty());
        assert!(keys_to_b(&ask(&mut net, t + ms(2000))));
        // Requests from someone who is not a peer are ignored.
        let sign_pubs = net.sign_pubs.clone();
        let n = net.node("a");
        assert!(n.core.on_server(&n.identity, &ServerMsg::VoiceKeyRequested { by: "x".into(), slot: 0 }, &|u| sign_pubs.get(u).copied(), t).is_empty());
    }

    #[test]
    fn two_keys_for_one_peer_go_into_separate_messages() {
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.leave("c");
        net.run(ms(2100), &[]); // a's fresh key is now pending
        net.key_log.clear();
        net.join("d");
        let to_d: Vec<Vec<&VoiceKeyOut>> = net.keys_from("a").iter().map(|m| m.iter().filter(|k| k.to == "d").collect::<Vec<_>>()).filter(|v| !v.is_empty()).collect();
        assert_eq!(to_d.len(), 2, "current and pending key, in two messages");
        assert!(to_d.iter().all(|v| v.len() == 1));
        assert!(to_d[0][0].epoch < to_d[1][0].epoch, "current first");
        net.run(ms(1000), &[]);
        net.all_hear_all();
    }

    #[test]
    fn chunking_splits_at_24_and_never_repeats_a_recipient() {
        let key = |to: &str| VoiceKeyOut { to: to.into(), slot: 0, epoch: 1, kem: None, wrapped: String::new(), sig: String::new() };
        let mut keys: Vec<VoiceKeyOut> = (0..30).map(|i| key(&format!("p{i}"))).collect();
        keys.insert(1, key("p0"));
        let out = chunk(keys, |_| true);
        let sizes: Vec<Vec<String>> = out
            .iter()
            .map(|o| match o {
                Out::Control(ClientMsg::VoiceKeys { keys }) => keys.iter().map(|k| k.to.clone()).collect(),
                _ => panic!(),
            })
            .collect();
        assert_eq!(sizes.iter().map(Vec::len).collect::<Vec<_>>(), [24, 7]);
        assert!(sizes[1].contains(&"p0".to_string()));
        assert!(chunk(vec![key("x")], |_| false).is_empty());
    }

    // --- receiving ---

    #[test]
    fn speaking_events_follow_the_frames() {
        let mut net = Net::with(false, &["a", "b"]);
        let speaking = |net: &mut Net| -> Vec<bool> {
            net.node("b").events.iter().filter_map(|e| if let VoiceEvent::Speaking { user_id, on } = e { assert_eq!(user_id, "a"); Some(*on) } else { None }).collect()
        };
        net.run(ms(200), &["a"]);
        assert_eq!(speaking(&mut net), [true]);
        net.run(ms(400), &[]);
        assert_eq!(speaking(&mut net), [true]);
        net.run(ms(200), &[]);
        assert_eq!(speaking(&mut net), [true, false]);
        assert!(!net.node("a").events.iter().any(|e| matches!(e, VoiceEvent::Speaking { .. })), "my own speaking is not reported");
    }

    #[test]
    fn bitrate_follows_the_number_of_speakers() {
        let names: Vec<String> = (0..18).map(|i| format!("n{i:02}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut net = Net::with(false, &refs);
        net.run(ms(100), &refs[1..4]);
        assert!(net.node("n00").bitrates.is_empty());
        net.run(ms(100), &refs[1..6]);
        assert_eq!(net.node("n00").bitrates, [24000]);
        net.run(ms(100), &refs[1..18]);
        assert_eq!(net.node("n00").bitrates, [24000, 16000]);
        net.run(ms(600), &refs[1..3]);
        assert_eq!(net.node("n00").bitrates, [24000, 16000, 32000]);
    }

    #[test]
    fn loss_warning_has_hysteresis() {
        let mut net = Net::with(false, &["a", "b"]);
        let every = Rc::new(Cell::new(10u64));
        let e = every.clone();
        net.drop_frame = Some(Box::new(move |_, to, n| to == "b" && n % e.get() == 0));
        let loss = |net: &mut Net| -> Vec<bool> {
            net.node("b").events.iter().filter_map(|e| if let VoiceEvent::Loss { bad } = e { Some(*bad) } else { None }).collect()
        };
        net.run(ms(5000), &["a"]);
        assert_eq!(loss(&mut net), [true], "10 % lost");
        every.set(33);
        net.run(ms(5000), &["a"]);
        assert_eq!(loss(&mut net), [true], "3 % keeps the warning");
        every.set(100);
        net.run(ms(5000), &["a"]);
        assert_eq!(loss(&mut net), [true, false], "1 % clears it");
        assert!(net.node("a").events.iter().all(|e| !matches!(e, VoiceEvent::Loss { .. })));
    }

    #[test]
    fn a_newer_epoch_flushes_the_old_jitter_buffer() {
        let mut net = Net::with(false, &["a", "b"]);
        net.drop_frame = Some(Box::new(|from, _, n| from == "a" && n == 2));
        let mut bodies = Vec::new();
        for _ in 0..4 {
            bodies.extend(net.speak("a"));
        }
        let p = |n| Some(payload("a", n));
        let a = || "a".to_string();
        assert_eq!(net.node("b").plays, [(a(), p(1))], "2 is missing, 3 and 4 are held");
        net.reissue();
        net.speak("a");
        assert_eq!(net.node("b").plays, [(a(), p(1)), (a(), None), (a(), p(3)), (a(), p(4)), (a(), p(5))]);
        // The dropped frame of the old epoch arrives late: it is not played.
        let Some(Body::Frame { inner, .. }) = parse_body(&bodies[1]) else { panic!() };
        let mut ib = Vec::new();
        encode_inner(&inner, &mut ib);
        let idx = net.node("a").info.index;
        let t = net.t;
        for b in pack_bundles(std::iter::once((idx, 0u8, ib.as_slice())), MAX_BODY) {
            assert!(net.node("b").core.on_body(&b, t).is_empty());
        }
        net.run(ms(200), &[]);
        assert_eq!(net.node("b").plays.len(), 5);
    }

    #[test]
    fn garbage_bodies_and_unknown_indexes_are_ignored() {
        let mut net = Net::with(false, &["a", "b"]);
        let frame = net.speak("a").remove(0);
        let Some(Body::Frame { inner, .. }) = parse_body(&frame) else { panic!() };
        let mut ib = Vec::new();
        encode_inner(&inner, &mut ib);
        let mut garbage: Vec<Vec<u8>> = vec![Vec::new(), vec![0xff], vec![0x11], vec![0x11, 0, 1], frame.clone()];
        let mut probe = Vec::new();
        encode_body(&Body::Probe, &mut probe);
        garbage.push(probe);
        garbage.extend(pack_bundles(std::iter::once((999u16, 0u8, ib.as_slice())), MAX_BODY));
        let mut truncated = pack_bundles(std::iter::once((net.node("a").info.index, 0u8, ib.as_slice())), MAX_BODY).remove(0);
        truncated.pop();
        garbage.push(truncated);
        let mut seed = 0x9e37_79b9u32;
        for len in 0..200 {
            garbage.push(
                (0..len)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        seed as u8
                    })
                    .collect(),
            );
        }
        let t = net.t;
        for g in &garbage {
            assert!(net.node("b").core.on_body(g, t).is_empty(), "{g:?}");
        }
        net.run(ms(4000), &[]);
        assert!(net.node("b").events.iter().all(|e| matches!(e, VoiceEvent::Joined { .. } | VoiceEvent::Speaking { .. } | VoiceEvent::Peer { .. })));
        // Malformed or foreign messages, in E2E mode. a's key to b is held
        // back so that b's state shows whether anything was taken.
        let mut net = Net::with(true, &["a"]);
        net.swallow = Some(("a".into(), "b".into()));
        net.join("b");
        net.swallow = None;
        // A leave of someone who was never a peer schedules no rotation.
        let sent = net.keys_from("b").len();
        net.deliver("b", ServerMsg::VoicePeerLeft { user_id: "x".into() });
        net.run(ms(3000), &[]);
        assert_eq!(net.keys_from("b").len(), sent, "no rotation");
        // Another channel's mode messages change nothing.
        net.deliver("b", ServerMsg::VoiceModeChanged { channel_id: "other".into(), e2e: false, by: OP.into() });
        net.deliver("b", ServerMsg::ChannelUpserted { channel: Channel { id: "other".into(), ..channel(false) } });
        assert!(frame_is_e2e(&net.speak("b")[0]));
        assert!(net.mode_events("b").is_empty());
        // Malformed keys are not taken: a stays unheard.
        let good = net.keys_from("a")[0][0].clone();
        assert_eq!(good.to, "b");
        let bad = [
            ServerMsg::VoiceKey { from: "a".into(), slot: 0, epoch: good.epoch, kem: Some("!!".into()), wrapped: good.wrapped.clone(), sig: good.sig.clone() },
            ServerMsg::VoiceKey { from: "a".into(), slot: 0, epoch: good.epoch, kem: good.kem.clone(), wrapped: B64.encode([0u8; 47]), sig: good.sig.clone() },
            ServerMsg::VoiceKey { from: "a".into(), slot: 0, epoch: good.epoch, kem: good.kem.clone(), wrapped: good.wrapped.clone(), sig: B64.encode([0u8; 63]) },
            ServerMsg::VoiceKey { from: "x".into(), slot: 0, epoch: good.epoch, kem: good.kem.clone(), wrapped: good.wrapped.clone(), sig: good.sig.clone() },
        ];
        for m in bad {
            net.deliver("b", m);
        }
        net.speak("a");
        assert!(!net.node("b").plays.iter().any(|(u, _)| u == "a"));
        // The genuine message is.
        net.deliver("b", ServerMsg::VoiceKey { from: "a".into(), slot: 0, epoch: good.epoch, kem: good.kem, wrapped: good.wrapped, sig: good.sig });
        net.all_hear_all();
    }

    // --- peers ---

    #[test]
    fn peer_events_follow_join_leave_and_eviction() {
        for e2e in [false, true] {
            let mut net = Net::with(e2e, &["a", "b", "c"]);
            // Initial peers right after `Joined`, once each.
            let c = &net.nodes[net.i("c")].events;
            assert_eq!(c[..3], [VoiceEvent::Joined { channel_id: CH.into(), e2e }, peer_on("a"), peer_on("b")], "{e2e}");
            assert_eq!(net.peer_events("a"), [("b".into(), true), ("c".into(), true)]);
            net.leave("b");
            assert_eq!(net.peer_events("a"), [("b".into(), true), ("c".into(), true), ("b".into(), false)]);
            // A new session of c replaces the old one.
            let mut again = net.node("c").info.clone();
            again.sid = "0102030405060708".into();
            net.deliver("a", ServerMsg::VoicePeerJoined { peer: again.clone() });
            assert_eq!(net.peer_events("a")[3..], [("c".into(), false), ("c".into(), true)]);
            // Another user takes c's index over: c is gone.
            let x = VoicePeerInfo { user_id: "x".into(), index: again.index, ..again };
            net.deliver("a", ServerMsg::VoicePeerJoined { peer: x });
            assert_eq!(net.peer_events("a")[5..], [("c".into(), false), ("x".into(), true)]);
            assert_eq!(net.shown_peers("a"), ["x"]);
        }
    }

    #[test]
    fn peers_without_keys_are_peers_but_malformed_sessions_are_not() {
        let mut net = Net::with(true, &["a"]);
        net.tamper.push("c".into());
        net.join("c");
        assert_eq!(net.shown_peers("a"), ["c"], "a bad KEM signature is still in the ring");
        let malformed = VoicePeerInfo { user_id: "m".into(), index: 77, sid: "not-hex".into(), kem_pub: String::new(), kem_sig: String::new() };
        net.deliver("a", ServerMsg::VoicePeerJoined { peer: malformed });
        assert_eq!(net.shown_peers("a"), ["c"]);
        assert_eq!(net.key_missing("a", "m"), [true]);
    }

    #[test]
    fn a_voice_state_outside_the_channel_removes_the_peer() {
        // The server shows c as out of voice but never says `VoicePeerLeft`.
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.key_log.clear();
        net.deliver_to(&["a", "b"], voice_state("c", None));
        for n in ["a", "b"] {
            assert_eq!(net.peer_events(n).last(), Some(&("c".into(), false)), "{n}");
            assert!(!net.shown_peers(n).contains(&"c".to_string()));
        }
        // The fresh rotation follows the debounce and leaves c out.
        net.run(ms(2600), &[]);
        let to: Vec<Id> = net.keys_from("a").into_iter().flatten().map(|k| k.to.clone()).collect();
        assert_eq!(to, ["b"]);
        // c still gets every frame the server routes, but opens none of a's.
        net.node("c").plays.clear();
        for _ in 0..5 {
            let f = net.speak("a").remove(0);
            assert_eq!(gen_of(frame_epoch(&f)), 2);
        }
        let said = payload("a", net.node("a").said);
        assert!(net.heard("b", "a", &said));
        assert!(!net.node("c").plays.iter().any(|(u, o)| u == "a" && o.is_some()), "the removed session opened a frame");
        // Moving to another channel counts the same.
        let mut net = Net::with(false, &["a", "b"]);
        net.deliver("a", voice_state("b", Some(CH)));
        assert_eq!(net.shown_peers("a"), ["b"], "the own channel changes nothing");
        net.deliver("a", voice_state("b", Some("other")));
        assert!(net.shown_peers("a").is_empty());
    }

    #[test]
    fn a_member_left_of_a_peer_removes_it_and_rotates() {
        // The server drops c from the member list but never says she left voice.
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.key_log.clear();
        net.deliver_to(&["a", "b"], ServerMsg::MemberLeft { user_id: "c".into() });
        for n in ["a", "b"] {
            assert_eq!(net.peer_events(n).last(), Some(&("c".into(), false)), "{n}");
            assert!(!net.shown_peers(n).contains(&"c".to_string()));
        }
        net.run(ms(2600), &[]);
        let to: Vec<Id> = net.keys_from("a").into_iter().flatten().map(|k| k.to.clone()).collect();
        assert_eq!(to, ["b"], "the fresh rotation leaves c out");
        net.node("c").plays.clear();
        for _ in 0..5 {
            let f = net.speak("a").remove(0);
            assert_eq!(gen_of(frame_epoch(&f)), 2);
        }
        let said = payload("a", net.node("a").said);
        assert!(net.heard("b", "a", &said));
        assert!(!net.node("c").plays.iter().any(|(u, o)| u == "a" && o.is_some()), "the removed session opened a frame");
        // A member who is no peer changes nothing.
        net.deliver("a", ServerMsg::MemberLeft { user_id: "zz".into() });
        assert_eq!(net.shown_peers("a"), ["b"]);
    }

    #[test]
    fn a_leave_and_its_voice_state_rotate_once() {
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.key_log.clear();
        // The server's order at a real leave: `VoicePeerLeft`, then the state.
        net.leave("c");
        net.deliver_all(voice_state("c", None));
        net.run(ms(2600), &[]);
        // And a state that comes late changes nothing either.
        net.deliver_all(voice_state("c", None));
        net.run(ms(3000), &[]);
        assert_eq!(net.keys_from("a").len(), 1, "one rotation");
        assert_eq!(net.peer_events("a").iter().filter(|(u, on)| u == "c" && !on).count(), 1);
        net.all_hear_all();
    }

    #[test]
    fn a_joining_peer_without_a_voice_state_yet_stays() {
        // At a join the server sends `VoicePeerJoined` before the state.
        let mut net = Net::with(true, &["a", "b"]);
        net.join("c");
        assert_eq!(net.shown_peers("a"), ["b", "c"]);
        net.deliver_all(voice_state("c", Some(CH)));
        // A state of our own (or of someone who is no peer) is nothing.
        net.deliver("a", voice_state("a", None));
        net.deliver("a", voice_state("zz", None));
        assert_eq!(net.shown_peers("a"), ["b", "c"]);
        assert_eq!(net.shown_peers("b"), ["a", "c"]);
        net.all_hear_all();
    }

    // --- mode and key space ---

    #[test]
    fn a_secret_for_an_e2e_join_ends_the_session() {
        let t = Instant::now();
        let id = Identity::generate();
        let (mut core, join) = VoiceCore::start(&id, "a".into(), &channel(true), t);
        let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([1u8; 32]) };
        let out = core.on_joined(&id, &session, &[], Some(&secret), &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Left { reason: "mode-changed".into() })]);
        assert!(core.on_opus(b"x", t).is_empty(), "the secret was not taken");
        assert!(core.on_server(&id, &ServerMsg::VoiceSecret { secret }, &|_| None, t).is_empty());
        // A downgrade the core saw while joining is no conflict.
        let (mut core, join) = VoiceCore::start(&id, "a".into(), &channel(true), t);
        let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
        core.on_server(&id, &ServerMsg::ChannelUpserted { channel: channel(false) }, &|_| None, t);
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([1u8; 32]) };
        let out = core.on_joined(&id, &session, &[], Some(&secret), &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Joined { channel_id: CH.into(), e2e: false })]);
        assert!(matches!(core.on_opus(b"x", t).as_slice(), [Out::Frame(b)] if !frame_is_e2e(b)));
    }

    #[test]
    fn a_used_up_key_space_ends_the_session() {
        let reset = VoiceEvent::Left { reason: "reset".into() };
        // No generation left for the fresh key after a leave.
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.node("a").core.ring.set_gen(u16::MAX);
        net.leave("c");
        net.run(ms(2100), &[]);
        assert_eq!(net.node("a").events.last(), Some(&reset));
        assert!(net.speak("a").is_empty());
        // No ratchet step left for a newcomer.
        let mut net = Net::with(true, &["a", "b"]);
        net.all_hear_all();
        net.node("a").core.ring.set_send_step(u16::MAX);
        net.join("c");
        assert_eq!(net.node("a").events.last(), Some(&reset));
        assert!(net.speak("a").is_empty());
    }

    // --- lifecycle ---

    #[test]
    fn frames_before_a_key_exists_are_not_sent() {
        let t = Instant::now();
        let id = Identity::generate();
        let (mut core, msg) = VoiceCore::start(&id, "a".into(), &channel(false), t);
        let ClientMsg::VoiceJoin { sid, .. } = msg else { panic!() };
        assert!(core.on_opus(b"x", t).is_empty(), "not joined yet");
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let out = core.on_joined(&id, &session, &[], None, &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Joined { channel_id: CH.into(), e2e: false })]);
        assert!(core.on_opus(b"x", t).is_empty(), "no server secret yet");
        let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([1u8; 32]) };
        assert!(core.on_server(&id, &ServerMsg::VoiceSecret { secret }, &|_| None, t).is_empty());
        let out = core.on_opus(b"x", t);
        assert!(matches!(out.as_slice(), [Out::Frame(b)] if !frame_is_e2e(b) && frame_epoch(b) == epoch(1, 0)));
        // A secret of the wrong length is ignored: still sealing with epoch 1.
        let bad = VoiceSecretInfo { epoch: epoch(2, 0), secret: B64.encode([1u8; 31]) };
        core.on_server(&id, &ServerMsg::VoiceSecret { secret: bad }, &|_| None, t);
        assert!(matches!(core.on_opus(b"x", t).as_slice(), [Out::Frame(b)] if frame_epoch(b) == epoch(1, 0)));
        let good = VoiceSecretInfo { epoch: epoch(2, 0), secret: B64.encode([1u8; 32]) };
        core.on_server(&id, &ServerMsg::VoiceSecret { secret: good }, &|_| None, t);
        assert!(matches!(core.on_opus(b"x", t).as_slice(), [Out::Frame(b)] if frame_epoch(b) == epoch(2, 0)));
    }

    #[test]
    fn a_join_reply_for_another_session_is_ignored() {
        let t = Instant::now();
        let id = Identity::generate();
        let (mut core, _) = VoiceCore::start(&id, "a".into(), &channel(false), t);
        let session = VoiceSession { sid: "0000000000000000".into(), key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        assert!(core.on_joined(&id, &session, &[], None, &|_| None, t).is_empty());
    }

    fn joined_core(t: Instant) -> (Identity, VoiceCore) {
        let id = Identity::generate();
        let (mut core, msg) = VoiceCore::start(&id, "a".into(), &channel(false), t);
        let ClientMsg::VoiceJoin { sid, .. } = msg else { panic!() };
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([1u8; 32]) };
        core.on_joined(&id, &session, &[], Some(&secret), &|_| None, t);
        (id, core)
    }

    #[test]
    fn ended_by_the_server_finishes_the_core() {
        let t = Instant::now();
        let (id, mut core) = joined_core(t);
        assert_eq!(core.on_opus(b"x", t).len(), 1);
        let out = core.on_server(&id, &ServerMsg::VoiceEnded { reason: "channel-deleted".into() }, &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Left { reason: "channel-deleted".into() })]);
        assert!(core.on_opus(b"x", t).is_empty());
        // Superseded before the join reply came.
        let (mut early, _) = VoiceCore::start(&id, "a".into(), &channel(false), t);
        let out = early.on_server(&id, &ServerMsg::VoiceEnded { reason: "superseded".into() }, &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Left { reason: "superseded".into() })]);
        // The member no longer sees the channel: the same end, with its reason.
        let (id, mut core) = joined_core(t);
        let out = core.on_server(&id, &ServerMsg::VoiceEnded { reason: "no-access".into() }, &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Left { reason: "no-access".into() })]);
        assert!(core.on_opus(b"x", t).is_empty());
    }

    #[test]
    fn after_the_end_nothing_is_emitted() {
        let t = Instant::now();
        let mut net = Net::with(false, &["a", "b"]);
        net.node("b").inbox.push_back(ServerMsg::VoiceEnded { reason: "reset".into() });
        net.pump();
        let n = net.node("b");
        assert_eq!(n.events.last(), Some(&VoiceEvent::Left { reason: "reset".into() }));
        let (sid, info) = (n.core.sid(), n.info.clone());
        let session = VoiceSession { sid: hex::encode(sid), key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let msgs = [
            ServerMsg::VoiceEnded { reason: "reset".into() },
            ServerMsg::VoicePeerJoined { peer: info.clone() },
            ServerMsg::VoicePeerLeft { user_id: "a".into() },
            ServerMsg::VoiceSecret { secret: VoiceSecretInfo { epoch: epoch(5, 0), secret: B64.encode([1u8; 32]) } },
            ServerMsg::VoiceKeyRequested { by: "a".into(), slot: 0 },
            ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: true, by: OP.into() },
            ServerMsg::ChannelUpserted { channel: channel(true) },
        ];
        for m in &msgs {
            assert!(n.core.on_server(&n.identity, m, &|_| None, t).is_empty(), "{m:?}");
        }
        assert!(n.core.on_joined(&n.identity, &session, &[info], None, &|_| None, t).is_empty());
        assert!(n.core.on_opus(b"x", t).is_empty());
        assert!(n.core.tick(&n.identity, t + ms(10_000)).is_empty());
        // a still sends; b's core stays silent.
        let events = n.events.len();
        net.run(ms(400), &["a"]);
        let n = net.node("b");
        assert!(n.plays.is_empty());
        assert_eq!(n.events.len(), events);
        assert!(n.controls.is_empty() && n.bitrates.is_empty());
    }

    // ------------------------------------------------------------ whispers

    use singularity_protocol::VoiceRemote;
    use WhisperKind::{Announce, Command, Direct};

    /// One member alone in its own standard channel, with the test playing
    /// the server: it hands over targets, sources, keys and frames by hand.
    struct WNode {
        user: Id,
        identity: Identity,
        core: VoiceCore,
        channel: Id,
        sid: String,
        index: u16,
        kem_pub: String,
        kem_sig: String,
        events: Vec<VoiceEvent>,
        plays: Vec<(Id, Option<Vec<u8>>)>,
        controls: Vec<ClientMsg>,
        frames: Vec<Vec<u8>>,
        bitrates: usize,
    }

    struct W {
        t: Instant,
        nodes: Vec<WNode>,
        sign_pubs: HashMap<Id, [u8; 32]>,
        commanders: Vec<Id>,
        /// channel -> category, for channels not in "cat".
        categories: HashMap<Id, Id>,
    }

    impl W {
        fn new(members: &[(&str, &str)]) -> W {
            let mut w = W { t: Instant::now(), nodes: Vec::new(), sign_pubs: HashMap::new(), commanders: Vec::new(), categories: HashMap::new() };
            for (name, ch) in members {
                w.add(name, ch);
            }
            w
        }

        fn chan(&self, id: &str) -> Channel {
            let category_id = self.categories.get(id).cloned().unwrap_or_else(|| "cat".into());
            Channel { id: id.into(), category_id, kind: ChannelKind::Voice, name: id.into(), position: 0, e2e: false, restricted: false }
        }

        fn add(&mut self, name: &str, ch: &str) {
            let identity = Identity::generate();
            self.sign_pubs.insert(name.into(), identity.sign_pub());
            let (mut core, msg) = VoiceCore::start(&identity, name.into(), &self.chan(ch), self.t);
            let _ = core.set_distrusted(&identity, &[], self.t);
            let ClientMsg::VoiceJoin { sid, kem_pub, kem_sig, .. } = msg else { panic!("not a join") };
            let index = 100 + self.nodes.len() as u16;
            let session = VoiceSession { sid: sid.clone(), key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index };
            let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([3u8; 32]) };
            let sign_pubs = &self.sign_pubs;
            let out = core.on_joined(&identity, &session, &[], Some(&secret), &|u| sign_pubs.get(u).copied(), self.t);
            self.nodes.push(WNode {
                user: name.into(),
                identity,
                core,
                channel: ch.into(),
                sid,
                index,
                kem_pub,
                kem_sig,
                events: Vec::new(),
                plays: Vec::new(),
                controls: Vec::new(),
                frames: Vec::new(),
                bitrates: 0,
            });
            let i = self.nodes.len() - 1;
            self.absorb(i, out);
        }

        fn i(&self, name: &str) -> usize {
            self.nodes.iter().position(|n| n.user == name).unwrap_or_else(|| panic!("no node {name}"))
        }

        fn n(&mut self, name: &str) -> &mut WNode {
            let i = self.i(name);
            &mut self.nodes[i]
        }

        fn absorb(&mut self, i: usize, outs: Vec<Out>) {
            let n = &mut self.nodes[i];
            for o in outs {
                match o {
                    Out::Control(c) => n.controls.push(c),
                    Out::Frame(f) => n.frames.push(f),
                    Out::Play { user_id, opus } => n.plays.push((user_id, opus)),
                    Out::Event(e) => n.events.push(e),
                    Out::Bitrate(_) => n.bitrates += 1,
                }
            }
        }

        /// `about` as the server describes it, with or without its keys.
        fn member(&self, about: &str, kind: WhisperKind, remote: bool) -> VoiceTargetMember {
            let n = &self.nodes[self.i(about)];
            let remote = remote.then(|| VoiceRemote { index: n.index, channel_id: n.channel.clone(), kem_pub: n.kem_pub.clone(), kem_sig: n.kem_sig.clone() });
            VoiceTargetMember { user_id: n.user.clone(), sid: n.sid.clone(), kind, remote }
        }

        fn deliver(&mut self, to: &str, msg: ServerMsg) {
            let (i, t) = (self.i(to), self.t);
            let sign_pubs = &self.sign_pubs;
            let n = &mut self.nodes[i];
            let out = n.core.on_server(&n.identity, &msg, &|u| sign_pubs.get(u).copied(), t);
            self.absorb(i, out);
        }

        /// The channel list as the server shows it to everyone.
        fn states(&self) -> Vec<VoiceStateInfo> {
            self.nodes
                .iter()
                .map(|n| VoiceStateInfo { user_id: n.user.clone(), channel_id: n.channel.clone(), muted: false, deafened: false, commander: self.commanders.contains(&n.user), server_muted: false })
                .collect()
        }

        /// Hands `name` the snapshot view.
        fn show(&mut self, name: &str) {
            let (i, t) = (self.i(name), self.t);
            let voice = self.states();
            let mut ids: Vec<Id> = self.nodes.iter().map(|n| n.channel.clone()).collect();
            ids.sort();
            ids.dedup();
            let channels: Vec<Channel> = ids.iter().map(|c| self.chan(c)).collect();
            let n = &mut self.nodes[i];
            let out = n.core.set_view(&n.identity, &voice, &channels, t);
            self.absorb(i, out);
        }

        fn set_list(&mut self, name: &str, slot: u8, channels: &[&str], users: &[&str]) {
            let (i, t) = (self.i(name), self.t);
            let n = &mut self.nodes[i];
            let out = n.core.set_list(&n.identity, slot, channels.iter().map(|s| s.to_string()).collect(), users.iter().map(|s| s.to_string()).collect(), t);
            self.absorb(i, out);
        }

        /// The server's answer to a list: the whole target.
        fn target(&mut self, sender: &str, slot: u8, members: Vec<VoiceTargetMember>) {
            self.deliver(sender, ServerMsg::VoiceTarget { req: Some(1), slot, members, dropped: vec![] });
        }

        /// Tells `to` that `from` has it in target `slot`.
        fn source(&mut self, to: &str, from: &str, slot: u8, kind: WhisperKind, on: bool) {
            let from = self.member(from, kind, on);
            self.deliver(to, ServerMsg::VoiceSource { slot, from, on });
        }

        /// Takes the key messages `from` has produced so far.
        fn keys(&mut self, from: &str) -> Vec<VoiceKeyOut> {
            let n = self.n(from);
            let mut keys = Vec::new();
            n.controls.retain(|c| match c {
                ClientMsg::VoiceKeys { keys: k } => {
                    keys.extend(k.iter().cloned());
                    false
                }
                _ => true,
            });
            keys
        }

        /// Relays them as the server would; returns how many there were.
        fn relay_keys(&mut self, from: &str) -> usize {
            let keys = self.keys(from);
            self.give(from, keys)
        }

        /// Delivers key messages of `from` taken earlier.
        fn give(&mut self, from: &str, keys: Vec<VoiceKeyOut>) -> usize {
            let n = keys.len();
            for k in keys {
                if self.nodes.iter().any(|x| x.user == k.to) {
                    let to = k.to.clone();
                    self.deliver(&to, ServerMsg::VoiceKey { from: from.into(), slot: k.slot, epoch: k.epoch, kem: k.kem, wrapped: k.wrapped, sig: k.sig });
                }
            }
            n
        }

        /// One captured frame of `from` for `slot`, delivered to every
        /// name in `to`; false if the core sent nothing.
        fn say(&mut self, from: &str, slot: u8, opus: &[u8], to: &[&str]) -> bool {
            let (i, t) = (self.i(from), self.t);
            let out = self.nodes[i].core.on_opus_to(slot, opus, t);
            let idx = self.nodes[i].index;
            let mut sent = false;
            for o in &out {
                let Out::Frame(body) = o else { continue };
                sent = true;
                let Some(Body::Frame { target, inner }) = parse_body(body) else { panic!("not a frame body") };
                assert_eq!(target, slot, "a frame never goes to another slot than the one asked for");
                let mut ib = Vec::new();
                encode_inner(&inner, &mut ib);
                for name in to {
                    let j = self.i(name);
                    for b in pack_bundles(std::iter::once((idx, target, ib.as_slice())), MAX_BODY) {
                        let got = self.nodes[j].core.on_body(&b, t);
                        self.absorb(j, got);
                    }
                }
            }
            self.absorb(i, out);
            sent
        }

        /// 20 ms ticks for `d`; `from` whispers a frame on `slot` to `to` each tick.
        fn run(&mut self, d: Duration, speaking: Option<(&str, u8, &[&str])>) {
            for n in 0..(d.as_millis() / TICK.as_millis()) {
                self.t += TICK;
                if let Some((from, slot, to)) = speaking {
                    self.say(from, slot, format!("f{n}").as_bytes(), to);
                }
                for i in 0..self.nodes.len() {
                    let t = self.t;
                    let n = &mut self.nodes[i];
                    let out = n.core.tick(&n.identity, t);
                    self.absorb(i, out);
                }
            }
        }

        fn heard(&mut self, listener: &str, speaker: &str) -> usize {
            self.n(listener).plays.iter().filter(|(u, o)| u == speaker && o.is_some()).count()
        }

        /// The last `Target` event of `slot`: (user, kind, held).
        fn target_of(&mut self, name: &str, slot: u8) -> Vec<(Id, WhisperKind, Option<String>)> {
            self.n(name)
                .events
                .iter()
                .rev()
                .find_map(|e| match e {
                    VoiceEvent::Target { slot: s, recipients, .. } if *s == slot => Some(recipients.iter().map(|r| (r.user_id.clone(), r.kind, r.held.clone())).collect()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no Target event for slot {slot}"))
        }

        fn whisper_events(&mut self, name: &str) -> Vec<(Id, WhisperKind, bool)> {
            self.n(name).events.iter().filter_map(|e| if let VoiceEvent::Whisper { user_id, kind, on } = e { Some((user_id.clone(), *kind, *on)) } else { None }).collect()
        }

        /// `a` whispers directly to `b` on `slot`: list, view, target,
        /// source and keys, as an honest server would arrange it.
        fn direct(&mut self, a: &str, b: &str, slot: u8) {
            self.set_list(a, slot, &[], &[b]);
            self.show(a);
            self.show(b);
            let m = self.member(b, Direct, true);
            self.target(a, slot, vec![m]);
            self.source(b, a, slot, Direct, true);
            self.relay_keys(a);
        }
    }

    fn released(user: &str, kind: WhisperKind) -> (Id, WhisperKind, Option<String>) {
        (user.into(), kind, None)
    }

    fn held(user: &str, kind: WhisperKind, why: &str) -> (Id, WhisperKind, Option<String>) {
        (user.into(), kind, Some(why.into()))
    }

    #[test]
    fn list_is_announced_after_join_and_again_after_rejoin() {
        let identity = Identity::generate();
        let t = Instant::now();
        let ch = Channel { id: CH.into(), category_id: "cat".into(), kind: ChannelKind::Voice, name: "Funk".into(), position: 0, e2e: false, restricted: false };
        let lists = |out: &[Out]| -> Vec<(u8, Vec<Id>, Vec<Id>)> {
            out.iter().filter_map(|o| if let Out::Control(ClientMsg::VoiceTargetSet { slot, channels, users }) = o { Some((*slot, channels.clone(), users.clone())) } else { None }).collect()
        };
        for _session in 0..2 {
            // A rejoin is a new core that is given the same lists.
            let (mut core, join) = VoiceCore::start(&identity, "me".into(), &ch, t);
            let _ = core.set_distrusted(&identity, &[], t);
            let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
            // Before the join is answered nothing is sent.
            assert!(core.set_list(&identity, 2, vec!["h".into()], vec![], t).is_empty());
            assert!(core.set_list(&identity, 1, vec![], vec!["b".into()], t).is_empty());
            assert!(core.set_list(&identity, 0, vec![], vec!["b".into()], t).is_empty(), "slot 0 is no list");
            assert!(core.set_list(&identity, 9, vec![], vec!["b".into()], t).is_empty(), "nor is the circle");
            let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
            let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([3u8; 32]) };
            let out = core.on_joined(&identity, &session, &[], Some(&secret), &|_| None, t);
            assert!(matches!(out[0], Out::Event(VoiceEvent::Joined { .. })), "the part-2 outputs come first");
            assert_eq!(lists(&out), vec![(1, vec![], vec!["b".to_string()]), (2, vec!["h".to_string()], vec![])]);
            // Once joined a change goes out at once; an empty one deletes.
            assert_eq!(lists(&core.set_list(&identity, 1, vec![], vec!["c".into()], t)), vec![(1, vec![], vec!["c".to_string()])]);
            assert_eq!(lists(&core.set_list(&identity, 2, vec![], vec![], t)), vec![(2, vec![], vec![])]);
        }
    }

    #[test]
    fn keys_go_out_before_the_first_frame() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2")]);
        w.set_list("a", 1, &[], &["b"]);
        w.show("a");
        let m = w.member("b", Direct, true);
        w.target("a", 1, vec![m]);
        assert_eq!(w.target_of("a", 1), vec![released("b", Direct)]);
        let keys = w.keys("a");
        assert_eq!(keys.len(), 1, "distributed with the target, not at the first key press");
        assert_eq!((keys[0].to.as_str(), keys[0].slot), ("b", 1));
        assert!(keys[0].kem.is_some());
        assert!(w.n("a").frames.is_empty());
    }

    #[test]
    fn whisper_plays_and_is_reported_with_its_kind() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2"), ("c", "h2")]);
        w.direct("a", "b", 1);
        assert!(w.say("a", 1, b"eins", &["b", "c"]));
        w.run(ms(200), Some(("a", 1, &["b", "c"])));
        assert!(w.heard("b", "a") >= 5);
        assert_eq!(w.whisper_events("b"), vec![("a".to_string(), Direct, true)], "reported once");
        // Someone the frames are delivered to without being a recipient hears nothing.
        assert_eq!(w.heard("c", "a"), 0);
        assert!(w.whisper_events("c").is_empty());
        // Silence ends the display after the hold.
        w.run(WHISPER_HOLD + ms(60), None);
        assert_eq!(w.whisper_events("b"), vec![("a".to_string(), Direct, true), ("a".to_string(), Direct, false)]);
        // The source goes: nothing more is played.
        w.source("b", "a", 1, Direct, false);
        let before = w.heard("b", "a");
        w.run(ms(100), Some(("a", 1, &["b"])));
        assert_eq!(w.heard("b", "a"), before);
    }

    #[test]
    fn whisper_does_not_touch_slot_0_speaking() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2")]);
        w.direct("a", "b", 1);
        w.run(ms(300), Some(("a", 1, &["b"])));
        assert!(w.heard("b", "a") > 0);
        let n = w.n("b");
        assert!(!n.events.iter().any(|e| matches!(e, VoiceEvent::Speaking { .. } | VoiceEvent::Peer { .. } | VoiceEvent::KeyMissing { .. })), "{:?}", n.events);
        assert_eq!(n.bitrates, 0, "the bitrate ladder counts channel speakers only");
        // The sender's own channel got nothing, and its channel key still works.
        assert!(w.n("a").frames.iter().all(|f| matches!(parse_body(f), Some(Body::Frame { target: 1, .. }))));
        assert!(w.say("a", 0, b"kanal", &[]));
        assert!(matches!(parse_body(w.n("a").frames.last().unwrap()), Some(Body::Frame { target: 0, inner }) if !inner.e2e));
    }

    #[test]
    fn nothing_is_sealed_for_an_empty_target() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2")]);
        // The channel has a key (the server's secret); no whisper slot may fall back to it.
        assert!(w.say("a", 0, b"kanal", &[]));
        let sent = w.n("a").frames.len();
        // No list at all, a slot that does not exist.
        for slot in [1, 5, 9, 10, 200] {
            assert!(!w.say("a", slot, b"x", &["b"]), "slot {slot}");
        }
        // A list whose target is empty.
        w.set_list("a", 1, &[], &["b"]);
        w.show("a");
        w.target("a", 1, vec![]);
        assert!(!w.say("a", 1, b"x", &["b"]));
        // A target whose only recipient is held back.
        w.set_list("a", 2, &[], &["c"]);
        let m = w.member("b", Direct, true);
        w.target("a", 2, vec![m]);
        assert_eq!(w.target_of("a", 2), vec![held("b", Direct, HELD_NOT_LISTED)]);
        assert!(!w.say("a", 2, b"x", &["b"]));
        // A target that lost its recipient.
        let m = w.member("b", Direct, true);
        w.target("a", 1, vec![m.clone()]);
        assert!(w.say("a", 1, b"x", &["b"]));
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: m, on: false });
        assert!(w.target_of("a", 1).is_empty());
        assert!(!w.say("a", 1, b"x", &["b"]));
        // A deleted list.
        let m = w.member("b", Direct, true);
        w.target("a", 1, vec![m]);
        w.set_list("a", 1, &[], &[]);
        assert!(!w.say("a", 1, b"x", &["b"]), "cut off before the server answers");
        assert_eq!(w.n("a").frames.len(), sent + 1, "exactly the one whisper frame, and none of it into the channel");
    }

    #[test]
    fn an_injected_recipient_shows_in_the_target_event() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2"), ("x", "h3")]);
        w.set_list("a", 1, &[], &["b"]);
        w.show("a");
        // The server answers with one recipient more than the list explains.
        let members = vec![w.member("b", Direct, true), w.member("x", Direct, true)];
        w.target("a", 1, members);
        assert_eq!(w.target_of("a", 1), vec![released("b", Direct), held("x", Direct, HELD_NOT_LISTED)]);
        // Shown, but not keyed: no key message exists for it.
        let keys = w.keys("a");
        assert!(keys.iter().all(|k| k.to == "b"), "{:?}", keys.iter().map(|k| &k.to).collect::<Vec<_>>());
        // The server names it again, and as part of an announcement: still held.
        let again = w.member("x", Direct, true);
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: again, on: true });
        let as_announce = w.member("x", Announce, false);
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: as_announce, on: true });
        assert_eq!(w.target_of("a", 1), vec![released("b", Direct), held("x", Announce, HELD_NOT_IN_CHANNEL)]);
        assert!(w.keys("a").is_empty());
        // Even told that A is its source, and handed every frame, it hears nothing.
        w.source("x", "a", 1, Direct, true);
        w.source("b", "a", 1, Direct, true);
        w.give("a", keys);
        w.run(ms(200), Some(("a", 1, &["b", "x"])));
        assert_eq!(w.heard("x", "a"), 0);
        assert!(w.heard("b", "a") > 0);
        // Key requests of the held one are not answered either.
        w.deliver("a", ServerMsg::VoiceKeyRequested { by: "x".into(), slot: 1 });
        assert!(w.keys("a").is_empty());
    }

    #[test]
    fn a_person_list_keys_only_the_chosen() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2"), ("c", "h2"), ("d", "h2")]);
        w.set_list("a", 1, &[], &["b", "c"]);
        w.show("a");
        // The server claims the whole channel is in the target.
        let members = vec![w.member("b", Direct, true), w.member("c", Announce, true), w.member("d", Announce, true)];
        w.target("a", 1, members);
        assert_eq!(w.target_of("a", 1), vec![released("b", Direct), held("c", Announce, HELD_NOT_IN_CHANNEL), held("d", Announce, HELD_NOT_IN_CHANNEL)]);
        let to: Vec<Id> = w.keys("a").into_iter().map(|k| k.to).collect();
        assert_eq!(to, vec!["b".to_string()], "a list of persons reaches the persons it names, as persons");
    }

    #[test]
    fn held_back_recipient_is_released_when_it_becomes_explainable() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2"), ("x", "h3")]);
        w.set_list("a", 1, &["h2"], &[]);
        w.show("a");
        let members = vec![w.member("b", Announce, true), w.member("x", Announce, true)];
        w.target("a", 1, members);
        assert_eq!(w.target_of("a", 1), vec![released("b", Announce), held("x", Announce, HELD_NOT_IN_CHANNEL)]);
        assert!(w.keys("a").iter().all(|k| k.to == "b"));
        // The channel list now shows X in the listed channel.
        let st = VoiceStateInfo { user_id: "x".into(), channel_id: "h2".into(), muted: false, deafened: false, commander: false, server_muted: false };
        w.deliver("a", ServerMsg::VoiceState { user_id: "x".into(), state: Some(st) });
        assert_eq!(w.target_of("a", 1), vec![released("b", Announce), released("x", Announce)]);
        let keys = w.keys("a");
        assert!(keys.iter().any(|k| k.to == "x"), "released: now it gets the key");
        // The user changes the list: who it no longer explains is cut off at once.
        w.set_list("a", 1, &[], &["b"]);
        assert_eq!(w.target_of("a", 1), vec![held("b", Announce, HELD_NOT_IN_CHANNEL), held("x", Announce, HELD_NOT_IN_CHANNEL)]);
        assert!(!w.say("a", 1, b"x", &["b", "x"]));
        // The channel list shows B leaving the channel while it is listed again.
        w.set_list("a", 1, &["h2"], &[]);
        assert_eq!(w.target_of("a", 1), vec![released("b", Announce), released("x", Announce)]);
        w.deliver("a", ServerMsg::VoiceState { user_id: "b".into(), state: None });
        assert_eq!(w.target_of("a", 1), vec![held("b", Announce, HELD_NOT_IN_CHANNEL), released("x", Announce)]);
    }

    #[test]
    fn a_contact_whose_confirmed_identity_changed_is_held_back() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2"), ("c", "h2")]);
        w.set_list("a", 1, &["h2"], &["b"]);
        w.show("a");
        w.show("b");
        // B's keys are not the ones A once confirmed: told before the target arrives.
        let (i, t) = (w.i("a"), w.t);
        let n = &mut w.nodes[i];
        assert!(n.core.set_distrusted(&n.identity, &["b".to_string()], t).is_empty());
        let members = vec![w.member("b", Direct, true), w.member("c", Announce, true)];
        w.target("a", 1, members);
        assert_eq!(w.target_of("a", 1), vec![held("b", Direct, HELD_CHANGED), released("c", Announce)]);
        assert!(w.keys("a").iter().all(|k| k.to == "c"), "no key for the changed identity");
        w.source("b", "a", 1, Direct, true);
        w.run(ms(200), Some(("a", 1, &["b"])));
        assert_eq!(w.heard("b", "a"), 0);
        // Confirmed again: released, keyed, audible.
        let n = &mut w.nodes[i];
        let out = n.core.set_distrusted(&n.identity, &[], w.t);
        w.absorb(i, out);
        assert_eq!(w.target_of("a", 1), vec![released("b", Direct), released("c", Announce)]);
        assert!(w.relay_keys("a") >= 1);
        w.run(ms(200), Some(("a", 1, &["b"])));
        assert!(w.heard("b", "a") > 0);
        // Marked while already a recipient: cut off at once, the slot re-keys later.
        let n = &mut w.nodes[i];
        let out = n.core.set_distrusted(&n.identity, &["b".to_string()], w.t);
        w.absorb(i, out);
        assert_eq!(w.target_of("a", 1)[0], held("b", Direct, HELD_CHANGED));
        let before = w.heard("b", "a");
        w.run(Duration::from_secs(7), Some(("a", 1, &["b", "c"])));
        assert!(w.heard("b", "a") <= before + 300, "at most what was sealed under the old key until the rotation");
        let after_rotation = w.heard("b", "a");
        w.run(ms(500), Some(("a", 1, &["b", "c"])));
        assert_eq!(w.heard("b", "a"), after_rotation, "the rotated key never went to the changed identity");
    }

    #[test]
    fn nobody_is_keyed_before_the_trust_set_is_known() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2"), ("c", "h2")]);
        // As a session starts: nobody said yet whom the user trusts.
        let (i, t) = (w.i("a"), w.t);
        let n = &mut w.nodes[i];
        let _ = n.core.clear_trust(&n.identity, t);
        w.set_list("a", 1, &["h2"], &["b"]);
        w.show("a");
        w.show("b");
        let members = vec![w.member("b", Direct, true), w.member("c", Announce, true)];
        w.target("a", 1, members);
        assert_eq!(w.target_of("a", 1), vec![held("b", Direct, HELD_NO_TRUST), held("c", Announce, HELD_NO_TRUST)]);
        assert!(w.keys("a").is_empty());
        assert!(!w.say("a", 1, b"x", &["b", "c"]));
        // Handed in: released. Forgotten again: cut off at once.
        let n = &mut w.nodes[i];
        let out = n.core.set_distrusted(&n.identity, &[], w.t);
        w.absorb(i, out);
        assert_eq!(w.target_of("a", 1), vec![released("b", Direct), released("c", Announce)]);
        assert_eq!(w.keys("a").len(), 2);
        let n = &mut w.nodes[i];
        let out = n.core.clear_trust(&n.identity, w.t);
        w.absorb(i, out);
        assert_eq!(w.target_of("a", 1), vec![held("b", Direct, HELD_NO_TRUST), held("c", Announce, HELD_NO_TRUST)]);
    }

    #[test]
    fn nobody_is_keyed_before_the_snapshot() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2"), ("c", "h2")]);
        w.set_list("a", 1, &["h2"], &["b"]);
        // The target arrives before the channel list (a reconnect).
        let members = vec![w.member("b", Direct, true), w.member("c", Announce, true)];
        w.target("a", 1, members);
        assert_eq!(w.target_of("a", 1), vec![held("b", Direct, HELD_NO_VIEW), held("c", Announce, HELD_NO_VIEW)]);
        assert!(w.keys("a").is_empty());
        assert!(!w.say("a", 1, b"x", &["b", "c"]));
        w.show("a");
        assert_eq!(w.target_of("a", 1), vec![released("b", Direct), released("c", Announce)]);
        assert_eq!(w.keys("a").len(), 2);
        assert!(w.say("a", 1, b"x", &[]));
    }

    #[test]
    fn kind_change_needs_a_matching_key() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2")]);
        w.set_list("a", 1, &["h2"], &["b"]);
        w.show("a");
        w.show("b");
        let m = w.member("b", Direct, true);
        w.target("a", 1, vec![m]);
        w.source("b", "a", 1, Direct, true);
        w.relay_keys("a");
        w.run(ms(100), Some(("a", 1, &["b"])));
        let direct = w.heard("b", "a");
        assert!(direct > 0);
        // The server now says: announcement (same sessions). B hears of it first.
        w.source("b", "a", 1, Announce, true);
        w.run(ms(100), Some(("a", 1, &["b"])));
        assert_eq!(w.heard("b", "a"), direct, "nothing opens under the key signed for the other kind");
        // A hears of it and re-keys the slot for the new kind.
        let m = w.member("b", Announce, false);
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: m, on: true });
        assert_eq!(w.target_of("a", 1), vec![released("b", Announce)]);
        assert_eq!(w.relay_keys("a"), 1);
        w.run(ms(700), Some(("a", 1, &["b"])));
        assert!(w.heard("b", "a") > direct, "audio resumes without anyone doing anything");
        assert!(w.whisper_events("b").contains(&("a".to_string(), Announce, true)));
        // The gap was far below three seconds: nothing was reported missing.
        assert!(!w.n("b").events.iter().any(|e| matches!(e, VoiceEvent::WhisperKeyMissing { .. })));
    }

    #[test]
    fn leaves_are_bundled_into_one_rotation() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2"), ("c", "h2"), ("d", "h2")]);
        w.set_list("a", 1, &[], &["b", "c", "d"]);
        w.show("a");
        let members = vec![w.member("b", Direct, true), w.member("c", Direct, true), w.member("d", Direct, true)];
        w.target("a", 1, members);
        for n in ["b", "c", "d"] {
            w.show(n);
            w.source(n, "a", 1, Direct, true);
        }
        let first = w.keys("a");
        let first_epoch = first[0].epoch;
        for k in first {
            let to = k.to.clone();
            w.deliver(&to, ServerMsg::VoiceKey { from: "a".into(), slot: 1, epoch: k.epoch, kem: k.kem, wrapped: k.wrapped, sig: k.sig });
        }
        w.run(ms(100), Some(("a", 1, &["b", "c", "d"])));
        // B and C leave the target one second apart. They are not told
        // (the worst case): they keep their keys.
        let gone_b = w.member("b", Direct, false);
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: gone_b, on: false });
        w.run(Duration::from_secs(1), None);
        let gone_c = w.member("c", Direct, false);
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: gone_c, on: false });
        assert_eq!(w.target_of("a", 1), vec![released("d", Direct)]);
        // Until the debounce ends nothing is re-keyed.
        w.run(WHISPER_REKEY_AFTER_LEAVE - Duration::from_secs(1) - ms(100), None);
        assert!(w.keys("a").is_empty());
        w.run(ms(200), None);
        let rotated = w.keys("a");
        assert_eq!(rotated.len(), 1, "one rotation for both leaves");
        assert_eq!(rotated[0].to, "d");
        assert!(gen_of(rotated[0].epoch) > gen_of(first_epoch));
        let k = rotated[0].clone();
        w.deliver("d", ServerMsg::VoiceKey { from: "a".into(), slot: 1, epoch: k.epoch, kem: k.kem, wrapped: k.wrapped, sig: k.sig });
        // Once the new key is in use, those who left open nothing even if
        // the server keeps handing them the frames.
        w.run(ms(700), Some(("a", 1, &["d"])));
        let (b, c, d) = (w.heard("b", "a"), w.heard("c", "a"), w.heard("d", "a"));
        w.run(ms(300), Some(("a", 1, &["b", "c", "d"])));
        assert_eq!((w.heard("b", "a"), w.heard("c", "a")), (b, c));
        assert!(w.heard("d", "a") > d);
        w.run(Duration::from_secs(6), None);
        assert!(w.keys("a").is_empty(), "and no second rotation follows");
    }

    #[test]
    fn missing_whisper_key_is_requested_with_its_slot_and_reported() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2")]);
        w.set_list("a", 3, &[], &["b"]);
        w.show("a");
        w.show("b");
        let m = w.member("b", Direct, true);
        w.target("a", 3, vec![m]);
        w.source("b", "a", 3, Direct, true);
        // The key message is lost.
        assert_eq!(w.keys("a").len(), 1);
        w.run(KEY_REQUEST_AFTER - ms(200), Some(("a", 3, &["b"])));
        assert!(!w.n("b").events.iter().any(|e| matches!(e, VoiceEvent::WhisperKeyMissing { .. })), "not before three seconds");
        w.run(ms(400), Some(("a", 3, &["b"])));
        let request = ClientMsg::VoiceKeyRequest { from: "a".into(), slot: 3 };
        assert_eq!(w.n("b").controls.iter().filter(|c| **c == request).count(), 1);
        assert!(w.n("b").events.contains(&VoiceEvent::WhisperKeyMissing { user_id: "a".into(), kind: Direct, missing: true }));
        assert_eq!(w.heard("b", "a"), 0);
        // The sender answers with the key and the key exchange again.
        w.deliver("a", ServerMsg::VoiceKeyRequested { by: "b".into(), slot: 3 });
        let answer = w.keys("a");
        assert!(!answer.is_empty() && answer.iter().all(|k| k.slot == 3 && k.kem.is_some()));
        // A second request right away costs nothing more.
        w.deliver("a", ServerMsg::VoiceKeyRequested { by: "b".into(), slot: 3 });
        assert!(w.keys("a").is_empty());
        for k in answer {
            w.deliver("b", ServerMsg::VoiceKey { from: "a".into(), slot: 3, epoch: k.epoch, kem: k.kem, wrapped: k.wrapped, sig: k.sig });
        }
        w.run(ms(200), Some(("a", 3, &["b"])));
        assert!(w.heard("b", "a") > 0);
        assert!(w.n("b").events.contains(&VoiceEvent::WhisperKeyMissing { user_id: "a".into(), kind: Direct, missing: false }));
        // A request of someone who is no recipient is not answered.
        w.deliver("a", ServerMsg::VoiceKeyRequested { by: "c".into(), slot: 3 });
        w.deliver("a", ServerMsg::VoiceKeyRequested { by: "b".into(), slot: 4 });
        assert!(w.keys("a").is_empty());
    }

    #[test]
    fn command_whisper_from_a_non_commander_is_not_played() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2"), ("o", "h9")]);
        w.categories.insert("h9".into(), "other".into());
        w.commanders = vec!["a".into(), "b".into(), "o".into()];
        w.show("a");
        w.show("b");
        // The circle arrives whole; a commander of another category is not explained.
        let circle = vec![w.member("b", Command, true), w.member("o", Command, true)];
        w.deliver("a", ServerMsg::VoiceTarget { req: None, slot: 9, members: circle, dropped: vec![] });
        assert_eq!(w.target_of("a", 9), vec![released("b", Command), held("o", Command, HELD_NOT_COMMANDER)]);
        w.source("b", "a", 9, Command, true);
        w.relay_keys("a");
        w.run(ms(100), Some(("a", 9, &["b"])));
        let heard = w.heard("b", "a");
        assert!(heard > 0);
        assert!(w.whisper_events("b").contains(&("a".to_string(), Command, true)));
        // B's channel list says A is no commander any more.
        let plain = VoiceStateInfo { user_id: "a".into(), channel_id: "h1".into(), muted: false, deafened: false, commander: false, server_muted: false };
        w.deliver("b", ServerMsg::VoiceState { user_id: "a".into(), state: Some(plain) });
        w.run(ms(200), Some(("a", 9, &["b"])));
        assert_eq!(w.heard("b", "a"), heard, "dropped: not a commander of my category");
        // And A's own list says B is none: B is held back, the circle is empty for A.
        let plain = VoiceStateInfo { user_id: "b".into(), channel_id: "h2".into(), muted: false, deafened: false, commander: false, server_muted: false };
        w.deliver("a", ServerMsg::VoiceState { user_id: "b".into(), state: Some(plain) });
        assert_eq!(w.target_of("a", 9), vec![held("b", Command, HELD_NOT_COMMANDER), held("o", Command, HELD_NOT_COMMANDER)]);
        assert!(!w.say("a", 9, b"x", &["b"]));
        // A list kind has no place in the circle, nor the circle's kind in a list.
        let wrong = w.member("b", Direct, false);
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 9, member: wrong, on: true });
        assert_eq!(w.target_of("a", 9)[0], held("b", Direct, HELD_WRONG_KIND));
    }

    #[test]
    fn blocked_direct_whisper_is_dropped_even_if_delivered() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2")]);
        w.n("b").core.set_blocked("a", true);
        w.set_list("a", 1, &[], &["b"]);
        w.set_list("a", 2, &["h2"], &[]);
        w.show("a");
        w.show("b");
        // A server that ignores the block delivers everything.
        let m = w.member("b", Direct, true);
        w.target("a", 1, vec![m]);
        let m = w.member("b", Announce, false);
        w.target("a", 2, vec![m]);
        w.source("b", "a", 1, Direct, true);
        w.source("b", "a", 2, Announce, true);
        assert_eq!(w.relay_keys("a"), 2);
        w.run(Duration::from_secs(4), Some(("a", 1, &["b"])));
        assert_eq!(w.heard("b", "a"), 0);
        assert!(w.whisper_events("b").is_empty());
        let n = w.n("b");
        assert!(!n.controls.iter().any(|c| matches!(c, ClientMsg::VoiceKeyRequest { .. })), "no key is asked for either");
        assert!(!n.events.iter().any(|e| matches!(e, VoiceEvent::WhisperKeyMissing { .. })));
        // An announcement of the same member is not a direct whisper.
        w.run(ms(100), Some(("a", 2, &["b"])));
        assert!(w.heard("b", "a") > 0);
        assert_eq!(w.whisper_events("b"), vec![("a".to_string(), Announce, true)]);
        // The server's own `WhisperBlock` answer sets the same switch.
        w.deliver("b", ServerMsg::WhisperBlock { req: 1, user_id: "a".into(), on: false });
        w.deliver("b", ServerMsg::WhisperBlock { req: 2, user_id: "a".into(), on: true });
        let before = w.heard("b", "a");
        w.run(ms(100), Some(("a", 1, &["b"])));
        assert_eq!(w.heard("b", "a"), before);
    }

    #[test]
    fn unknown_sid_without_remote_is_ignored() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2")]);
        w.set_list("a", 1, &[], &["b"]);
        w.show("a");
        w.show("b");
        // A recipient named without its keys, never seen before: unusable.
        let m = w.member("b", Direct, false);
        w.target("a", 1, vec![m]);
        assert_eq!(w.target_of("a", 1), vec![held("b", Direct, HELD_UNUSABLE)]);
        assert!(w.keys("a").is_empty());
        // A source named the same way is no source.
        let from = w.member("a", Direct, false);
        w.deliver("b", ServerMsg::VoiceSource { slot: 1, from, on: true });
        // With the keys it works, and a later mention by sid alone is enough.
        let m = w.member("b", Direct, true);
        w.target("a", 1, vec![m]);
        assert_eq!(w.relay_keys("a"), 1);
        w.run(ms(100), Some(("a", 1, &["b"])));
        assert_eq!(w.heard("b", "a"), 0, "B never accepted A as a source");
        w.source("b", "a", 1, Direct, true);
        let m = w.member("b", Direct, false);
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: m, on: true });
        assert_eq!(w.target_of("a", 1), vec![released("b", Direct)]);
        // It falls out of the target and comes back (a block lifted, say):
        // the server does not send its keys a second time.
        let m = w.member("b", Direct, false);
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: m.clone(), on: false });
        w.source("b", "a", 1, Direct, false);
        assert!(w.target_of("a", 1).is_empty());
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: m, on: true });
        assert_eq!(w.target_of("a", 1), vec![released("b", Direct)], "still known by its sid");
        let from = w.member("a", Direct, false);
        w.deliver("b", ServerMsg::VoiceSource { slot: 1, from, on: true });
        w.relay_keys("a");
        let before = w.heard("b", "a");
        w.run(ms(100), Some(("a", 1, &["b"])));
        assert!(w.heard("b", "a") > before, "and audible again");
        // A known sid under another user's name is refused.
        let mut liar = w.member("b", Direct, false);
        liar.user_id = "c".into();
        w.deliver("a", ServerMsg::VoiceTargetPeer { slot: 1, member: liar, on: true });
        assert!(w.target_of("a", 1).contains(&held("c", Direct, HELD_UNUSABLE)));
    }

    #[test]
    fn remote_with_a_bad_kem_signature_is_refused() {
        let mut w = W::new(&[("a", "h1"), ("b", "h2")]);
        w.set_list("a", 1, &[], &["b"]);
        w.show("a");
        w.show("b");
        // A bent signature.
        let mut m = w.member("b", Direct, true);
        let mut sig = B64.decode(&m.remote.as_ref().unwrap().kem_sig).unwrap();
        sig[0] ^= 1;
        m.remote.as_mut().unwrap().kem_sig = B64.encode(sig);
        w.target("a", 1, vec![m]);
        assert_eq!(w.target_of("a", 1), vec![held("b", Direct, HELD_UNUSABLE)]);
        // The server's own KEM key in place of B's.
        let mut m = w.member("b", Direct, true);
        m.remote.as_mut().unwrap().kem_pub = B64.encode(SessionKem::generate().public());
        w.target("a", 1, vec![m]);
        assert_eq!(w.target_of("a", 1), vec![held("b", Direct, HELD_UNUSABLE)]);
        // A true key, but claimed for another channel than it was signed for.
        let mut m = w.member("b", Direct, true);
        m.remote.as_mut().unwrap().channel_id = "h1".into();
        w.target("a", 1, vec![m]);
        assert_eq!(w.target_of("a", 1), vec![held("b", Direct, HELD_UNUSABLE)]);
        assert!(w.keys("a").is_empty(), "no key ever went to a session that did not verify");
        // The same as a source: not accepted, nothing plays.
        let mut from = w.member("a", Direct, true);
        from.remote.as_mut().unwrap().kem_pub = B64.encode(SessionKem::generate().public());
        w.deliver("b", ServerMsg::VoiceSource { slot: 1, from, on: true });
        let m = w.member("b", Direct, true);
        w.target("a", 1, vec![m]);
        w.relay_keys("a");
        w.run(ms(100), Some(("a", 1, &["b"])));
        assert_eq!(w.heard("b", "a"), 0);
        // A member the connection has no identity key for cannot be verified at all.
        w.sign_pubs.remove("b");
        let mut w2 = W::new(&[("a", "h1")]);
        w2.set_list("a", 1, &[], &["b"]);
        w2.show("a");
        let m = w.member("b", Direct, true);
        w2.target("a", 1, vec![m]);
        assert_eq!(w2.target_of("a", 1), vec![held("b", Direct, HELD_UNUSABLE)]);
    }

    #[test]
    fn a_channel_peer_that_leaves_is_no_recipient_and_no_source() {
        // Two members in one end-to-end channel whisper to each other on a slot.
        let mut net = Net::with(true, &["a", "b"]);
        let (ia, ib) = (net.i("a"), net.i("b"));
        let t = net.t;
        let voice: Vec<VoiceStateInfo> = ["a", "b"].iter().map(|u| VoiceStateInfo { user_id: u.to_string(), channel_id: CH.into(), muted: false, deafened: false, commander: false, server_muted: false }).collect();
        let b_member = VoiceTargetMember { user_id: "b".into(), sid: net.nodes[ib].info.sid.clone(), kind: Direct, remote: None };
        let a = &mut net.nodes[ia];
        let _ = a.core.set_list(&a.identity, 1, vec![], vec!["b".into()], t);
        let _ = a.core.set_view(&a.identity, &voice, &[channel(true)], t);
        let sign_pubs = net.sign_pubs.clone();
        let out = a.core.on_server(&a.identity, &ServerMsg::VoiceTarget { req: Some(1), slot: 1, members: vec![b_member], dropped: vec![] }, &|u| sign_pubs.get(u).copied(), t);
        // A channel peer is known by its sid: no remote needed, and the
        // pair key of the channel is reused (no key exchange in the message
        // beyond the cached ciphertext).
        let target = out.iter().find_map(|o| if let Out::Event(VoiceEvent::Target { recipients, .. }) = o { Some(recipients.clone()) } else { None }).unwrap();
        assert_eq!(target, vec![TargetRecipient { user_id: "b".into(), kind: Direct, held: None }]);
        assert!(out.iter().any(|o| matches!(o, Out::Control(ClientMsg::VoiceKeys { keys }) if keys.iter().all(|k| k.to == "b" && k.slot == 1))));
        assert!(!a.core.on_opus_to(1, b"x", t).is_empty());
        // B leaves the channel: the whisper target is empty at once.
        let out = a.core.on_server(&a.identity, &ServerMsg::VoicePeerLeft { user_id: "b".into() }, &|u| sign_pubs.get(u).copied(), t);
        assert!(out.iter().any(|o| matches!(o, Out::Event(VoiceEvent::Target { slot: 1, recipients, .. }) if recipients.is_empty())), "{out:?}");
        assert!(a.core.on_opus_to(1, b"x", t).is_empty());
    }
}
