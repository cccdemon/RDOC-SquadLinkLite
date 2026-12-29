//! Voice control plane: who is in which voice channel, each occupant's voice
//! session (id, transport keys, speaker index), the channel mode and the
//! standard-mode channel secret with its rotation.
//!
//! Everything here lives in memory only: after a restart nobody is in voice
//! and every key is gone.
//!
//! Each seat also carries the session's media state ([`Media`]: address
//! validation, replay window, rate bucket, outbound counter) and each room
//! the frames waiting for the next tick, so all of it ends with the session
//! or the room. The media plane itself (sockets, sealing, sending) is in
//! [`crate::voice_udp`]; it reads and updates this state only through the
//! short `udp_*`/`ws_frame`/`take_tick` methods below.
//!
//! Locking: every method takes the hub's own lock briefly and never calls
//! out while holding it (it knows nothing of [`crate::hub::Hub`]). Callers
//! act on the returned outcome afterwards. The order of the resulting events
//! is kept by `AppState::mutate`, which the WebSocket layer holds across
//! "change voice state, then send" for every membership, mode or secret
//! change. Lock order: `mutate` -> `VoiceHub` (released) -> `Hub`; the
//! `VoiceHub` and `Hub` locks are never held at the same time.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rand::RngCore;
use singularity_protocol::voice::{epoch, parse_body, Body, TARGET_CHANNEL, TARGET_COMMAND};
use singularity_protocol::{
    perm, Channel, ChannelKind, Id, ServerMsg, VoicePeerInfo, VoiceRemote, VoiceSecretInfo, VoiceSession, VoiceStateInfo, VoiceTargetMember, WhisperKind,
    ERR_CHANNEL_FULL, ERR_INVALID, ERR_LIMIT, ERR_NOT_IN_VOICE,
};
use zeroize::Zeroizing;

use crate::view::Visibility;
use crate::voice_targets::{Changes, ListSpec, Targets, World};
use crate::voice_udp::{Dest, Media, Outbound, VoiceQueue, MODE_GRACE, ROOM_FRAMES_MAX};

/// A standard-mode secret rotates this long after the first leave of a burst.
pub const ROTATE_AFTER_LEAVE: Duration = Duration::from_secs(3);
/// How often the server checks for due rotations.
pub const ROTATION_TICK: Duration = Duration::from_secs(1);
/// How long a released speaker index stays unused. A listener maps an index
/// to the session it was announced with; frames of the old session still in
/// flight (bundle tick, reorder buffer, a slow fallback queue) must be long
/// gone before another session may carry the same number.
pub const INDEX_QUARANTINE: Duration = Duration::from_secs(30);
/// `VoiceEnded.reason` values.
pub const ENDED_SUPERSEDED: &str = "superseded";
pub const ENDED_CHANNEL_DELETED: &str = "channel-deleted";
/// The channel's secret generation is exhausted: everyone was taken out of
/// voice, the next join starts a fresh room.
pub const ENDED_RESET: &str = "reset";
/// The member no longer sees the channel it was in.
pub const ENDED_NO_ACCESS: &str = "no-access";
/// A moderator moved the member; `VoiceMoved` follows.
pub const ENDED_MOVED: &str = "moved";
/// The member has to consent to the rules again and waits for its
/// admission from now on.
pub const ENDED_RULES: &str = "rules";

/// A 32-byte key, wiped on drop.
pub type Key = Zeroizing<[u8; 32]>;

fn random_key() -> Key {
    let mut k = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng.fill_bytes(&mut *k);
    k
}

/// The rights the voice plane acts on. Read from the roles at join and again
/// whenever the member's roles may have changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Perms {
    pub speak: bool,
    /// May whisper into channels (`WHISPER_CHANNEL`).
    pub whisper_channel: bool,
    /// May take the commander status itself (`CHANNEL_COMMANDER`).
    pub commander: bool,
}

impl Perms {
    pub fn from_bits(bits: u64) -> Perms {
        Perms {
            speak: bits & perm::SPEAK != 0,
            whisper_channel: bits & perm::WHISPER_CHANNEL != 0,
            commander: bits & perm::CHANNEL_COMMANDER != 0,
        }
    }
}

/// A channel's commander. `self_taken`: it took the status under its own
/// `CHANNEL_COMMANDER` right and loses it with that right; an appointed
/// commander needs no right of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Commander {
    user_id: Id,
    self_taken: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommanderError {
    /// The user to be commander is in no voice channel.
    NotInVoice,
    /// The channel has another commander (only for taking it oneself).
    Taken,
    /// Taking it oneself without `CHANNEL_COMMANDER`.
    Forbidden,
}

/// What a change did to the whisper targets, and the messages that tell the
/// affected sessions. The messages are made under the hub lock at the moment
/// of the change, while the voice sessions they name still exist; send them
/// in order.
#[derive(Debug, Clone, PartialEq, Default)]
#[must_use]
pub struct TargetNews {
    pub changes: Changes,
    /// (recipient user, message): `VoiceTarget` (a new command circle),
    /// `VoiceTargetPeer` and `VoiceTargetDropped` to senders, `VoiceSource`
    /// to recipients.
    pub msgs: Vec<(Id, ServerMsg)>,
}

/// The answer to a `VoiceTargetSet`.
#[derive(Debug, Clone, PartialEq)]
pub struct ListSet {
    /// The target's recipients, sorted by user id.
    pub members: Vec<VoiceTargetMember>,
    pub dropped: Vec<Id>,
    /// For everyone else; the sender's own view is `members`.
    pub news: TargetNews,
}

/// What a commander command changed. Both `None`: nothing (already so).
#[derive(Debug, Clone, PartialEq)]
pub struct CommanderChange {
    pub channel_id: Id,
    pub gained: Option<Id>,
    pub lost: Option<Id>,
    /// What it did to the command circles.
    pub targets: TargetNews,
}

/// What new rights did to a user's voice session.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PermOutcome {
    /// A self-taken commander status ended with the right.
    pub lost_commander: bool,
    /// What it did to the whisper targets.
    pub targets: TargetNews,
}

/// One person in a voice channel. No `Debug`: it carries the session keys.
#[derive(Clone)]
pub struct Occupant {
    pub user_id: Id,
    pub index: u16,
    pub sid: [u8; 8],
    pub can_speak: bool,
    pub can_whisper_channel: bool,
    pub can_commander: bool,
    pub key_c2s: Key,
    pub key_s2c: Key,
    pub kem_pub: String,
    pub kem_sig: String,
    pub muted: bool,
    pub deafened: bool,
}

impl Occupant {
    fn peer_info(&self) -> VoicePeerInfo {
        VoicePeerInfo {
            user_id: self.user_id.clone(),
            index: self.index,
            sid: hex::encode(self.sid),
            kem_pub: self.kem_pub.clone(),
            kem_sig: self.kem_sig.clone(),
        }
    }
}

/// What the media plane needs to know about a voice session.
#[derive(Clone)]
pub struct SessionRef {
    pub user_id: Id,
    pub channel_id: Id,
    pub index: u16,
    pub key_c2s: Key,
    pub key_s2c: Key,
    pub can_speak: bool,
}

pub struct JoinOutcome {
    pub session: VoiceSession,
    /// The other occupants, in index order.
    pub peers: Vec<VoicePeerInfo>,
    /// Standard mode only.
    pub secret: Option<VoiceSecretInfo>,
    pub me: VoicePeerInfo,
    /// The channel the user was in before, when this join was a switch.
    /// Its target changes come before `targets`.
    pub left: Option<LeaveOutcome>,
    /// What the new voice session did to the whisper targets of others.
    pub targets: TargetNews,
}

/// What a secret renewal (rotation, or E2E turned off) did to a room.
pub enum Renewal {
    /// A fresh secret one generation up, for these occupants.
    Secret { secret: VoiceSecretInfo, occupants: Vec<Id> },
    /// The generation could not advance: the room was dropped and these
    /// users are out of voice. An epoch is never reused with another secret.
    Reset { removed: Vec<Id>, targets: TargetNews },
}

pub struct LeaveOutcome {
    pub channel_id: Id,
    pub remaining: Vec<Id>,
    /// The leaver was the channel's commander; the channel has none now.
    pub was_commander: bool,
    /// The leaver's own targets ended, and it left those of others.
    pub targets: TargetNews,
}

struct Seat {
    channel_id: Id,
    occ: Occupant,
    media: Media,
    /// Whisper frames of the running tick addressed to this listener:
    /// positions in `Inner::whispers`.
    whispers: Vec<u32>,
    /// The voice sessions outside its channel whose [`VoiceRemote`] this
    /// session has been sent.
    told: HashSet<[u8; 8]>,
}

/// Speaker indices, unique over the whole server: a whisper reaches
/// listeners outside the sender's channel, so a number must name one voice
/// session for every listener.
#[derive(Default)]
struct Indices {
    /// The next never-used index; past `u16::MAX` the space was used once.
    next: u32,
    /// Released indices, oldest first, with the moment of their release.
    free: VecDeque<(u16, Instant)>,
}

impl Indices {
    /// A fresh index while there is one, then the longest-released one if
    /// its quarantine is over. `None`: every index is taken or quarantined.
    fn take(&mut self, now: Instant) -> Option<u16> {
        if let Ok(i) = u16::try_from(self.next) {
            self.next += 1;
            return Some(i);
        }
        let &(i, at) = self.free.front()?;
        if now.saturating_duration_since(at) < INDEX_QUARANTINE {
            return None;
        }
        self.free.pop_front();
        Some(i)
    }

    fn release(&mut self, i: u16, now: Instant) {
        self.free.push_back((i, now));
    }
}

/// A reply the media plane must seal with `out` and send to `to`.
pub(crate) struct Reply {
    pub to: SocketAddr,
    pub body: Vec<u8>,
    pub out: Arc<Outbound>,
}

/// One occupant as the tick sees it.
pub(crate) struct Listener {
    pub index: u16,
    pub out: Arc<Outbound>,
    pub dest: Dest,
    /// The whisper frames for this listener: positions in [`Tick::whispers`].
    pub whispers: Vec<u32>,
}

/// A room's frames of one tick and who hears them. Frames are whole
/// `Frame` bodies, byte-identical to what the sender sent; the inner frame
/// starts at [`crate::voice_udp::FRAME_HEAD`]. Without room frames only the
/// listeners that have whisper frames are listed.
pub(crate) struct TickRoom {
    pub frames: VecDeque<(u16, Vec<u8>)>,
    pub listeners: Vec<Listener>,
}

/// One whisper frame of a tick, stored once however many listeners get it.
pub(crate) struct TickWhisper {
    pub index: u16,
    pub slot: u8,
    /// The whole `Frame` body, like a room frame.
    pub body: Vec<u8>,
}

/// Everything to send in one tick. Each listener hears its room's frames
/// (but its own) and the whisper frames addressed to it.
#[derive(Default)]
pub(crate) struct Tick {
    pub rooms: Vec<TickRoom>,
    pub whispers: Vec<TickWhisper>,
}

#[cfg(test)]
impl Tick {
    pub(crate) fn is_empty(&self) -> bool {
        self.rooms.is_empty()
    }
}

/// A voice channel with at least one occupant.
struct Room {
    e2e: bool,
    /// The channel's category: commanders of one category form a circle.
    category_id: Id,
    commander: Option<Commander>,
    /// index -> user
    seats: BTreeMap<u16, Id>,
    /// Generation of the standard-mode secret; never goes back while the room exists.
    gen: u16,
    secret: Option<Key>,
    rotate_at: Option<Instant>,
    /// When the mode last changed; frames with the old mode's flag are still
    /// accepted for [`MODE_GRACE`] after it.
    mode_since: Option<Instant>,
    /// Frames accepted since the last tick: (sender index, Frame body). At
    /// most [`ROOM_FRAMES_MAX`]; the oldest is dropped beyond.
    frames: VecDeque<(u16, Vec<u8>)>,
    /// An occupant has whisper frames waiting for the next tick.
    whisper_pending: bool,
}

impl Room {
    fn new(e2e: bool, category_id: Id) -> Self {
        let mut r =
            Room { e2e, category_id, commander: None, seats: BTreeMap::new(), gen: 0, secret: None, rotate_at: None, mode_since: None, frames: VecDeque::new(), whisper_pending: false };
        if !e2e {
            let renewed = r.renew();
            debug_assert!(renewed, "generation 0 -> 1");
        }
        r
    }

    /// A fresh secret one generation up. False (and nothing changed) when
    /// the generation is at `u16::MAX`: the caller must drop the room rather
    /// than reuse an epoch with another secret.
    #[must_use]
    fn renew(&mut self) -> bool {
        let Some(gen) = self.gen.checked_add(1) else { return false };
        self.gen = gen;
        self.secret = Some(random_key());
        self.rotate_at = None;
        true
    }

    fn rotation_due(&self, now: Instant) -> bool {
        !self.e2e && self.rotate_at.is_some_and(|t| t <= now)
    }

    fn secret_info(&self) -> Option<VoiceSecretInfo> {
        self.secret.as_ref().map(|s| VoiceSecretInfo { epoch: epoch(self.gen, 0), secret: B64.encode(s.as_slice()) })
    }

}

#[derive(Default)]
struct Inner {
    seats: HashMap<Id, Seat>,
    sids: HashMap<[u8; 8], Id>,
    rooms: HashMap<Id, Room>,
    /// Numbers every voice session, so a datagram opened with one session's
    /// key is never applied to a later session that reused its sid.
    next_serial: u64,
    indices: Indices,
    /// Whisper frames accepted since the last tick; seats point into it.
    whispers: Vec<TickWhisper>,
    targets: Targets,
    /// Members a moderator muted, in voice or not: `route` drops every
    /// frame of theirs. Kept by user, not by seat, so leaving voice and
    /// coming back changes nothing.
    server_muted: HashSet<Id>,
    /// Who sees which channel, as of the last [`VoiceHub::set_view`]. The
    /// empty view of a new hub hides everything from everyone.
    view: Arc<Visibility>,
}

/// The seats and rooms as the target rules read them.
struct View<'a> {
    seats: &'a HashMap<Id, Seat>,
    rooms: &'a HashMap<Id, Room>,
    view: &'a Visibility,
}

impl World for View<'_> {
    fn channel_of(&self, user: &str) -> Option<&Id> {
        self.seats.get(user).map(|s| &s.channel_id)
    }

    fn occupants(&self, channel: &str) -> Vec<&Id> {
        self.rooms.get(channel).map(|r| r.seats.values().collect()).unwrap_or_default()
    }

    fn can_whisper_channel(&self, user: &str) -> bool {
        self.seats.get(user).is_some_and(|s| s.occ.can_whisper_channel)
    }

    fn commanders(&self, category: &str) -> Vec<&Id> {
        self.rooms.values().filter(|r| r.category_id == category).filter_map(|r| r.commander.as_ref().map(|c| &c.user_id)).collect()
    }

    fn category_of(&self, channel: &str) -> Option<&Id> {
        self.rooms.get(channel).map(|r| &r.category_id)
    }

    fn sees(&self, user: &str, channel: &str) -> bool {
        self.view.sees_channel(user, channel)
    }
}

impl Inner {
    /// Queues a `Frame` body from `user_id` for the next tick if every
    /// routing rule allows it; true if it was queued.
    ///
    /// Slot 0 goes to the sender's room. A whisper slot goes to the
    /// recipients the target has at this moment and to nobody else: it must
    /// be end-to-end, the target must exist and reach someone, and slot 9
    /// needs the commander status. A refused frame never falls back to the
    /// room. Every slot draws on the same rate bucket.
    ///
    /// A member a moderator muted reaches nobody on any slot. Both
    /// transports end here (`udp_in`, `ws_frame`), so this is the one place
    /// that rule is enforced.
    fn route(&mut self, user_id: &str, body: Vec<u8>, now: Instant) -> bool {
        if self.server_muted.contains(user_id) {
            return false;
        }
        let Inner { seats, rooms, targets, whispers, .. } = self;
        let Some(seat) = seats.get_mut(user_id) else { return false };
        let Some(room) = rooms.get_mut(&seat.channel_id) else { return false };
        let Some(Body::Frame { target, inner }) = parse_body(&body) else { return false };
        if !seat.occ.can_speak {
            return false;
        }
        if target == TARGET_CHANNEL {
            let in_grace = room.mode_since.is_some_and(|t| now.saturating_duration_since(t) < MODE_GRACE);
            if inner.e2e != room.e2e && !in_grace {
                return false;
            }
            // Last, so a refused frame costs no token.
            if !seat.media.take_token(now) {
                return false;
            }
            if room.frames.len() >= ROOM_FRAMES_MAX {
                room.frames.pop_front();
            }
            room.frames.push_back((seat.occ.index, body));
            return true;
        }
        if !inner.e2e {
            return false;
        }
        if target == TARGET_COMMAND && !room.commander.as_ref().is_some_and(|c| c.user_id == user_id) {
            return false;
        }
        let Some(recipients) = targets.recipients(user_id, target).filter(|r| !r.is_empty()) else { return false };
        if !seat.media.take_token(now) {
            return false;
        }
        let at = whispers.len() as u32;
        whispers.push(TickWhisper { index: seat.occ.index, slot: target, body });
        for to in recipients.keys() {
            let Some(listener) = seats.get_mut(to) else { continue };
            listener.whispers.push(at);
            if let Some(r) = rooms.get_mut(&listener.channel_id) {
                r.whisper_pending = true;
            }
        }
        true
    }

    /// The target changes after `user_id` joined, left or got new rights.
    fn user_changed(&mut self, user_id: &str) -> Changes {
        let Inner { seats, rooms, targets, view, .. } = self;
        targets.user_changed(&View { seats, rooms, view }, user_id)
    }

    /// The target changes after a commander status or a channel's category
    /// changed.
    fn refresh_command(&mut self, category_id: &str) -> Changes {
        let Inner { seats, rooms, targets, view, .. } = self;
        targets.refresh_command(&View { seats, rooms, view }, category_id)
    }

    /// The messages for `changes`. `gone`: the voice sessions that have
    /// just ended (no seat any more), so the others can still be told which
    /// session went. `answered`: a (sender, slot) whose sender gets the
    /// whole target as the reply to its command and no single updates.
    fn news(&mut self, changes: Changes, gone: &[(Id, [u8; 8])], answered: Option<(&str, u8)>) -> TargetNews {
        let Inner { seats, targets, .. } = self;
        let mut msgs = Vec::new();
        for sender in &changes.circles {
            if let Some((members, dropped)) = target_snapshot(seats, targets, sender, TARGET_COMMAND) {
                msgs.push((sender.clone(), ServerMsg::VoiceTarget { req: None, slot: TARGET_COMMAND, members, dropped }));
            }
        }
        for d in &changes.deltas {
            let on = d.kind.is_some();
            // A removal names the session; its kind carries no meaning.
            let kind = d.kind.unwrap_or(if d.slot == TARGET_COMMAND { WhisperKind::Command } else { WhisperKind::Direct });
            let in_whole = answered == Some((d.sender.as_str(), d.slot)) || (on && d.slot == TARGET_COMMAND && changes.circles.contains(&d.sender));
            if !in_whole && seats.contains_key(&d.sender) {
                if let Some(member) = describe(seats, gone, &d.sender, &d.user, kind, on) {
                    msgs.push((d.sender.clone(), ServerMsg::VoiceTargetPeer { slot: d.slot, member, on }));
                }
            }
            if seats.contains_key(&d.user) {
                if let Some(from) = describe(seats, gone, &d.user, &d.sender, kind, on) {
                    msgs.push((d.user.clone(), ServerMsg::VoiceSource { slot: d.slot, from, on }));
                }
            }
        }
        for (sender, slot) in &changes.dropped {
            if seats.contains_key(sender) {
                msgs.push((sender.clone(), ServerMsg::VoiceTargetDropped { slot: *slot, dropped: targets.dropped(sender, *slot).to_vec() }));
            }
        }
        TargetNews { changes, msgs }
    }

    fn leave(&mut self, user_id: &str, now: Instant) -> Option<LeaveOutcome> {
        let seat = self.seats.remove(user_id)?;
        self.sids.remove(&seat.occ.sid);
        self.indices.release(seat.occ.index, now);
        seat.media.ws.reset(0);
        let mut remaining = Vec::new();
        let mut was_commander = false;
        let mut category = None;
        if let Some(room) = self.rooms.get_mut(&seat.channel_id) {
            category = Some(room.category_id.clone());
            room.seats.remove(&seat.occ.index);
            if room.commander.as_ref().is_some_and(|c| c.user_id == user_id) {
                room.commander = None;
                was_commander = true;
            }
            if room.seats.is_empty() {
                self.rooms.remove(&seat.channel_id);
            } else {
                if room.secret.is_some() && room.rotate_at.is_none() {
                    room.rotate_at = Some(now + ROTATE_AFTER_LEAVE);
                }
                remaining = room.seats.values().cloned().collect();
            }
        }
        let mut targets = self.targets.sender_gone(user_id);
        targets.extend(self.user_changed(user_id));
        if let Some(category) = category.filter(|_| was_commander) {
            targets.extend(self.refresh_command(&category));
        }
        let targets = self.news(targets, &[(user_id.to_string(), seat.occ.sid)], None);
        Some(LeaveOutcome { channel_id: seat.channel_id, remaining, was_commander, targets })
    }

    /// Removes the room and everyone in it; returns who was in it and what
    /// that did to the whisper targets.
    fn drop_room(&mut self, channel_id: &str) -> (Vec<Id>, TargetNews) {
        let Some(room) = self.rooms.remove(channel_id) else { return Default::default() };
        let had_commander = room.commander.is_some();
        let category = room.category_id;
        let users: Vec<Id> = room.seats.into_values().collect();
        let now = Instant::now();
        let mut gone = Vec::with_capacity(users.len());
        for u in &users {
            if let Some(seat) = self.seats.remove(u) {
                gone.push((u.clone(), seat.occ.sid));
                self.sids.remove(&seat.occ.sid);
                self.indices.release(seat.occ.index, now);
                seat.media.ws.reset(0);
            }
        }
        let mut targets = Changes::default();
        for u in &users {
            targets.extend(self.targets.sender_gone(u));
        }
        for u in &users {
            targets.extend(self.user_changed(u));
        }
        if had_commander {
            targets.extend(self.refresh_command(&category));
        }
        let targets = self.news(targets, &gone, None);
        (users, targets)
    }

    /// Renews the room's secret, or drops the room when its generation is exhausted.
    fn renew(&mut self, channel_id: &str) -> Option<Renewal> {
        let room = self.rooms.get_mut(channel_id)?;
        if room.renew() {
            let secret = room.secret_info()?;
            Some(Renewal::Secret { secret, occupants: room.seats.values().cloned().collect() })
        } else {
            let (removed, targets) = self.drop_room(channel_id);
            Some(Renewal::Reset { removed, targets })
        }
    }

    /// See [`VoiceHub::mode_changed`].
    fn mode_changed(&mut self, channel_id: &str, e2e: bool) -> Option<Renewal> {
        let room = self.rooms.get_mut(channel_id)?;
        if room.e2e == e2e {
            return None;
        }
        room.e2e = e2e;
        room.mode_since = Some(Instant::now());
        if e2e {
            room.secret = None;
            room.rotate_at = None;
            None
        } else {
            self.renew(channel_id)
        }
    }

    fn commanders_in(&self, category_id: &str) -> Vec<Id> {
        let mut out: Vec<Id> =
            self.rooms.values().filter(|r| r.category_id == category_id).filter_map(|r| r.commander.as_ref().map(|c| c.user_id.clone())).collect();
        out.sort();
        out
    }

    fn state_of(&self, seat: &Seat) -> VoiceStateInfo {
        VoiceStateInfo {
            user_id: seat.occ.user_id.clone(),
            channel_id: seat.channel_id.clone(),
            muted: seat.occ.muted,
            deafened: seat.occ.deafened,
            commander: self.rooms.get(&seat.channel_id).is_some_and(|r| r.commander.as_ref().is_some_and(|c| c.user_id == seat.occ.user_id)),
            server_muted: self.server_muted.contains(&seat.occ.user_id),
        }
    }
}

fn member_for(seats: &mut HashMap<Id, Seat>, viewer: &str, about: &str, kind: WhisperKind) -> Option<VoiceTargetMember> {
    let a = seats.get(about)?;
    let sid = a.occ.sid;
    let remote =
        VoiceRemote { index: a.occ.index, channel_id: a.channel_id.clone(), kem_pub: a.occ.kem_pub.clone(), kem_sig: a.occ.kem_sig.clone() };
    let v = seats.get_mut(viewer)?;
    let news = v.channel_id != remote.channel_id && v.told.insert(sid);
    Some(VoiceTargetMember { user_id: about.to_string(), sid: hex::encode(sid), kind, remote: news.then_some(remote) })
}

fn target_snapshot(seats: &mut HashMap<Id, Seat>, targets: &Targets, sender: &str, slot: u8) -> Option<(Vec<VoiceTargetMember>, Vec<Id>)> {
    let mut recipients: Vec<(Id, WhisperKind)> = targets.recipients(sender, slot)?.iter().map(|(u, k)| (u.clone(), *k)).collect();
    recipients.sort_by(|a, b| a.0.cmp(&b.0));
    let members = recipients.into_iter().filter_map(|(u, kind)| member_for(seats, sender, &u, kind)).collect();
    Some((members, targets.dropped(sender, slot).to_vec()))
}

/// `about` as `viewer` is told of it in a target update. Coming (`on`): as
/// [`member_for`], both must be in voice. Going: the session by its id only,
/// also when it has just ended (`gone`).
fn describe(seats: &mut HashMap<Id, Seat>, gone: &[(Id, [u8; 8])], viewer: &str, about: &str, kind: WhisperKind, on: bool) -> Option<VoiceTargetMember> {
    if on {
        return member_for(seats, viewer, about, kind);
    }
    let sid = seats.get(about).map(|s| s.occ.sid).or_else(|| gone.iter().find(|(u, _)| u == about).map(|(_, sid)| *sid))?;
    Some(VoiceTargetMember { user_id: about.to_string(), sid: hex::encode(sid), kind, remote: None })
}

#[derive(Clone)]
pub struct VoiceHub {
    inner: Arc<Mutex<Inner>>,
    channel_max: usize,
    public_port: u16,
    #[cfg(feature = "test-hooks")]
    hooks: test_hooks::VoiceHooks,
}

impl VoiceHub {
    pub fn new(channel_max: usize, public_port: u16) -> Self {
        #[allow(unused_mut)]
        let mut inner = Inner::default();
        // The unit tests of this crate drive the hub without a channel
        // tree: there everyone sees every channel until a test (or the
        // server it starts) says otherwise with `set_view`. Outside tests
        // a new hub hides everything until the server hands in the view.
        #[cfg(test)]
        {
            inner.view = Arc::new(Visibility::open());
        }
        VoiceHub {
            inner: Arc::new(Mutex::new(inner)),
            channel_max,
            public_port,
            #[cfg(feature = "test-hooks")]
            hooks: test_hooks::VoiceHooks::default(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    #[cfg(feature = "test-hooks")]
    pub(crate) fn hooks(&self) -> &test_hooks::VoiceHooks {
        &self.hooks
    }

    /// Records a routed frame: reads the speaker's channel, releases the
    /// hub lock, then takes the (leaf) hooks lock.
    #[cfg(feature = "test-hooks")]
    fn tap(&self, g: std::sync::MutexGuard<'_, Inner>, user_id: &str, routed: bool, body: Vec<u8>) {
        let channel_id = if routed { g.seats.get(user_id).map(|s| s.channel_id.clone()) } else { None };
        drop(g);
        if let Some(channel_id) = channel_id {
            self.hooks.record_frame(channel_id, user_id, body);
        }
    }

    /// Puts `user_id` into `channel` with a new voice session. Leaves any
    /// previous channel first (also when it is the same channel). Refused
    /// before anything changes: `channel-full`, or `invalid` for a sid that
    /// is in use (the user's own current one included) or a non-voice channel.
    ///
    /// `ws_out` is the joining connection's voice queue: the fallback path
    /// for this session, and the proof that a WebSocket frame comes from the
    /// connection that joined.
    #[allow(clippy::too_many_arguments)]
    pub fn join(
        &self,
        user_id: &str,
        channel: &Channel,
        perms: Perms,
        sid: [u8; 8],
        kem_pub: String,
        kem_sig: String,
        ws_out: Arc<VoiceQueue>,
    ) -> Result<JoinOutcome, &'static str> {
        if channel.kind != ChannelKind::Voice {
            return Err(ERR_INVALID);
        }
        let mut g = self.lock();
        if g.sids.contains_key(&sid) {
            return Err(ERR_INVALID);
        }
        let present = g.rooms.get(&channel.id).map_or(0, |r| r.seats.len());
        let already_here = g.seats.get(user_id).is_some_and(|s| s.channel_id == channel.id);
        if present - usize::from(already_here) >= self.channel_max {
            return Err(ERR_CHANNEL_FULL);
        }
        // Before anything changes: a refused join leaves the old session alone.
        let now = Instant::now();
        let index = g.indices.take(now).ok_or(ERR_LIMIT)?;
        let left = g.leave(user_id, now);
        g.next_serial += 1;
        let serial = g.next_serial;

        let Inner { seats, sids, rooms, .. } = &mut *g;
        let room = rooms.entry(channel.id.clone()).or_insert_with(|| Room::new(channel.e2e, channel.category_id.clone()));
        let peers = room.seats.values().filter_map(|u| seats.get(u)).map(|s| s.occ.peer_info()).collect();
        room.seats.insert(index, user_id.to_string());
        let secret = room.secret_info();

        let key_c2s = random_key();
        let mut key_s2c = random_key();
        while *key_s2c == *key_c2s {
            key_s2c = random_key();
        }
        let session = VoiceSession {
            sid: hex::encode(sid),
            key_c2s: B64.encode(key_c2s.as_slice()),
            key_s2c: B64.encode(key_s2c.as_slice()),
            udp_port: self.public_port,
            index,
        };
        let occ = Occupant {
            user_id: user_id.to_string(),
            index,
            sid,
            can_speak: perms.speak,
            can_whisper_channel: perms.whisper_channel,
            can_commander: perms.commander,
            key_c2s,
            key_s2c,
            kem_pub,
            kem_sig,
            muted: false,
            deafened: false,
        };
        let me = occ.peer_info();
        ws_out.reset(serial);
        let media = Media::new(serial, sid, occ.key_s2c.clone(), ws_out);
        seats.insert(user_id.to_string(), Seat { channel_id: channel.id.clone(), occ, media, whispers: Vec::new(), told: HashSet::new() });
        sids.insert(sid, user_id.to_string());
        let changed = g.user_changed(user_id);
        let targets = g.news(changed, &[], None);
        let out = JoinOutcome { session, peers, secret, me, left, targets };
        #[cfg(feature = "test-hooks")]
        {
            drop(g);
            self.hooks.record_join(user_id, sid, &channel.id, out.secret.as_ref());
        }
        Ok(out)
    }

    /// None if the user is not in voice.
    pub fn leave(&self, user_id: &str) -> Option<LeaveOutcome> {
        self.lock().leave(user_id, Instant::now())
    }

    pub fn set_state(&self, user_id: &str, muted: bool, deafened: bool) -> Option<VoiceStateInfo> {
        let mut g = self.lock();
        let seat = g.seats.get_mut(user_id)?;
        seat.occ.muted = muted;
        seat.occ.deafened = deafened;
        let seat = g.seats.get(user_id)?;
        Some(g.state_of(seat))
    }

    /// New rights for a user in voice (no-op otherwise). A commander status
    /// the user took itself ends with `CHANNEL_COMMANDER`; an appointed one
    /// stays.
    pub fn set_perms(&self, user_id: &str, p: Perms) -> PermOutcome {
        let mut g = self.lock();
        let Inner { seats, rooms, .. } = &mut *g;
        let Some(seat) = seats.get_mut(user_id) else { return PermOutcome::default() };
        seat.occ.can_speak = p.speak;
        seat.occ.can_whisper_channel = p.whisper_channel;
        seat.occ.can_commander = p.commander;
        let mut out = PermOutcome::default();
        let mut category = None;
        if !p.commander {
            if let Some(room) = rooms.get_mut(&seat.channel_id) {
                if room.commander.as_ref().is_some_and(|c| c.user_id == user_id && c.self_taken) {
                    room.commander = None;
                    out.lost_commander = true;
                    category = Some(room.category_id.clone());
                }
            }
        }
        let mut changed = g.user_changed(user_id);
        if let Some(category) = category {
            changed.extend(g.refresh_command(&category));
        }
        out.targets = g.news(changed, &[], None);
        out
    }

    /// `by == user_id`: take the status of one's own channel (needs
    /// `CHANNEL_COMMANDER` and a channel without another commander) or give
    /// it up (the holder always may).
    ///
    /// `by != user_id`: the caller has checked `MANAGE_COMMANDERS`. `on`
    /// makes `user_id` the commander of the channel it is in, replacing
    /// whoever was; `!on` removes its status. The appointed needs no right.
    ///
    /// A command that finds things already as asked succeeds without a change.
    pub fn set_commander(&self, by: &str, user_id: &str, on: bool) -> Result<CommanderChange, CommanderError> {
        let mut g = self.lock();
        let Inner { seats, rooms, .. } = &mut *g;
        let seat = seats.get(user_id).ok_or(CommanderError::NotInVoice)?;
        let room = rooms.get_mut(&seat.channel_id).ok_or(CommanderError::NotInVoice)?;
        let own = by == user_id;
        let holds = room.commander.as_ref().is_some_and(|c| c.user_id == user_id);
        let mut change = CommanderChange { channel_id: seat.channel_id.clone(), gained: None, lost: None, targets: TargetNews::default() };
        match (on, holds) {
            (true, true) | (false, false) => {}
            (false, true) => {
                room.commander = None;
                change.lost = Some(user_id.to_string());
            }
            (true, false) => {
                if own {
                    if !seat.occ.can_commander {
                        return Err(CommanderError::Forbidden);
                    }
                    if room.commander.is_some() {
                        return Err(CommanderError::Taken);
                    }
                }
                change.lost = room.commander.take().map(|c| c.user_id);
                room.commander = Some(Commander { user_id: user_id.to_string(), self_taken: own });
                change.gained = Some(user_id.to_string());
            }
        }
        if change.gained.is_some() || change.lost.is_some() {
            let category = room.category_id.clone();
            let changed = g.refresh_command(&category);
            change.targets = g.news(changed, &[], None);
        }
        Ok(change)
    }

    /// The channel now belongs to `category_id`. Returns what that did to
    /// the command circles of the old and the new category (nothing if the
    /// channel has no room or did not change category).
    pub fn channel_moved(&self, channel_id: &str, category_id: &str) -> TargetNews {
        let mut g = self.lock();
        let Some(room) = g.rooms.get_mut(channel_id) else { return TargetNews::default() };
        if room.category_id == category_id {
            return TargetNews::default();
        }
        room.category_id = category_id.to_string();
        let changed = g.refresh_command(category_id);
        g.news(changed, &[], None)
    }

    /// Who sees which channel changed (or is known for the first time).
    /// The whisper lists and command circles follow at once: a channel a
    /// sender no longer sees leaves its targets. Returns what that did.
    pub fn set_view(&self, view: Arc<Visibility>) -> TargetNews {
        let mut g = self.lock();
        g.view = view;
        let changed = {
            let Inner { seats, rooms, targets, view, .. } = &mut *g;
            targets.view_changed(&View { seats, rooms, view })
        };
        g.news(changed, &[], None)
    }

    /// Sets, replaces or (empty `spec`) deletes the whisper list in `slot`
    /// of `sender`'s voice session. `not-in-voice` without one; `invalid`
    /// as [`Targets::set_list`] says.
    pub fn set_list(&self, sender: &str, slot: u8, spec: ListSpec) -> Result<ListSet, &'static str> {
        let mut g = self.lock();
        let changed = {
            let Inner { seats, rooms, targets, view, .. } = &mut *g;
            if !seats.contains_key(sender) {
                return Err(ERR_NOT_IN_VOICE);
            }
            targets.set_list(&View { seats, rooms, view }, sender, slot, spec)?
        };
        let (members, dropped) = {
            let Inner { seats, targets, .. } = &mut *g;
            target_snapshot(seats, targets, sender, slot).unwrap_or_default()
        };
        let news = g.news(changed, &[], Some((sender, slot)));
        Ok(ListSet { members, dropped, news })
    }

    /// `blocker` does (not) want direct whispers from `blocked`.
    pub fn set_block(&self, blocker: &str, blocked: &str, on: bool) -> TargetNews {
        let mut g = self.lock();
        let changed = {
            let Inner { seats, rooms, targets, view, .. } = &mut *g;
            targets.set_block(&View { seats, rooms, view }, blocker, blocked, on)
        };
        g.news(changed, &[], None)
    }

    /// The stored block list at start: (blocker, blocked).
    pub fn load_blocks(&self, blocks: Vec<(Id, Id)>) {
        self.lock().targets.load_blocks(blocks);
    }

    /// A member left the server: its blocks and those against it are gone,
    /// and so is a moderator's mute (it belonged to that membership).
    pub fn forget_blocks(&self, user_id: &str) {
        let mut g = self.lock();
        g.targets.forget_member(user_id);
        g.server_muted.remove(user_id);
    }

    /// The members a moderator muted, as stored, at start.
    pub fn load_server_mutes(&self, users: Vec<Id>) {
        self.lock().server_muted.extend(users);
    }

    /// A moderator muted `user_id` or lifted that. From this call on every
    /// frame of a muted member is dropped. Returns the member's voice state
    /// if it is in voice, for everyone's channel list.
    pub fn set_server_mute(&self, user_id: &str, on: bool) -> Option<VoiceStateInfo> {
        let mut g = self.lock();
        if on {
            g.server_muted.insert(user_id.to_string());
        } else {
            g.server_muted.remove(user_id);
        }
        g.seats.get(user_id).map(|s| g.state_of(s))
    }

    /// Whether a frame of `sender` to `slot` reaches `user_id` right now.
    pub fn in_target(&self, sender: &str, slot: u8, user_id: &str) -> bool {
        self.lock().targets.contains(sender, slot, user_id)
    }

    /// The whole target as its sender sees it: the recipients sorted by
    /// user id, and the listed channels a limit keeps out. `None`: no such
    /// target.
    pub fn target_snapshot(&self, sender: &str, slot: u8) -> Option<(Vec<VoiceTargetMember>, Vec<Id>)> {
        let mut g = self.lock();
        let Inner { seats, targets, .. } = &mut *g;
        target_snapshot(seats, targets, sender, slot)
    }

    /// `about`'s voice session as `viewer` is told of it, as a recipient of
    /// one of `viewer`'s targets or as the sender of a target `viewer` is
    /// in. The heavy part is filled only the first time this session of
    /// `viewer` hears of that session of `about`, and never for someone in
    /// its own channel (it has that as a channel peer). `None` if either is
    /// not in voice.
    pub fn member_for(&self, viewer: &str, about: &str, kind: WhisperKind) -> Option<VoiceTargetMember> {
        member_for(&mut self.lock().seats, viewer, about, kind)
    }

    pub fn commander_of(&self, channel_id: &str) -> Option<Id> {
        self.lock().rooms.get(channel_id).and_then(|r| r.commander.as_ref().map(|c| c.user_id.clone()))
    }

    /// The commanders of the occupied channels of one category, sorted.
    pub fn commanders_in(&self, category_id: &str) -> Vec<Id> {
        self.lock().commanders_in(category_id)
    }

    /// The voice state of one user, as every member sees it.
    pub fn state(&self, user_id: &str) -> Option<VoiceStateInfo> {
        let g = self.lock();
        g.seats.get(user_id).map(|s| g.state_of(s))
    }

    pub fn channel_of(&self, user_id: &str) -> Option<Id> {
        self.lock().seats.get(user_id).map(|s| s.channel_id.clone())
    }

    /// In index order.
    pub fn occupants(&self, channel_id: &str) -> Vec<Occupant> {
        let g = self.lock();
        let Some(room) = g.rooms.get(channel_id) else { return Vec::new() };
        room.seats.values().filter_map(|u| g.seats.get(u)).map(|s| s.occ.clone()).collect()
    }

    /// The occupants' user ids, in index order.
    pub fn occupant_ids(&self, channel_id: &str) -> Vec<Id> {
        self.lock().rooms.get(channel_id).map(|r| r.seats.values().cloned().collect()).unwrap_or_default()
    }

    /// Everyone in voice, for `Snapshot.voice`.
    pub fn states(&self) -> Vec<VoiceStateInfo> {
        let g = self.lock();
        g.seats.values().map(|s| g.state_of(s)).collect()
    }

    /// The channel's mode changed. Turning E2E on drops the secret and any
    /// pending rotation (None); turning it off renews the secret. None as
    /// well when nobody is in the channel or the mode did not change.
    pub fn mode_changed(&self, channel_id: &str, e2e: bool) -> Option<Renewal> {
        let renewal = self.lock().mode_changed(channel_id, e2e);
        #[cfg(feature = "test-hooks")]
        self.hooks.record_renewal(channel_id, renewal.as_ref());
        renewal
    }

    /// Removes everyone from the channel (it was deleted); returns who was
    /// in it and what that did to the whisper targets.
    pub fn drop_channel(&self, channel_id: &str) -> (Vec<Id>, TargetNews) {
        self.lock().drop_room(channel_id)
    }

    /// Whether any rotation is due; lets the driver skip the global lock.
    pub fn any_rotation_due(&self, now: Instant) -> bool {
        self.lock().rooms.values().any(|r| r.rotation_due(now))
    }

    /// Renews every standard-mode secret whose rotation is due.
    pub fn rotate_due(&self, now: Instant) -> Vec<(Id, Renewal)> {
        let renewed: Vec<(Id, Renewal)> = {
            let mut g = self.lock();
            let due: Vec<Id> = g.rooms.iter().filter(|(_, r)| r.rotation_due(now)).map(|(id, _)| id.clone()).collect();
            due.into_iter().filter_map(|id| g.renew(&id).map(|r| (id, r))).collect()
        };
        #[cfg(feature = "test-hooks")]
        for (id, r) in &renewed {
            self.hooks.record_renewal(id, Some(r));
        }
        renewed
    }

    /// Test only: puts the room's secret generation at `gen`.
    #[cfg(test)]
    pub(crate) fn set_gen(&self, channel_id: &str, gen: u16) {
        if let Some(room) = self.lock().rooms.get_mut(channel_id) {
            room.gen = gen;
        }
    }

    /// The voice session with this id.
    pub fn session(&self, sid: &[u8; 8]) -> Option<SessionRef> {
        let g = self.lock();
        let seat = g.seats.get(g.sids.get(sid)?)?;
        Some(SessionRef {
            user_id: seat.occ.user_id.clone(),
            channel_id: seat.channel_id.clone(),
            index: seat.occ.index,
            key_c2s: seat.occ.key_c2s.clone(),
            key_s2c: seat.occ.key_s2c.clone(),
            can_speak: seat.occ.can_speak,
        })
    }

    /// The session's serial and client-to-server key, to open a datagram
    /// outside the lock.
    pub(crate) fn udp_key(&self, sid: &[u8; 8]) -> Option<(u64, Key)> {
        let g = self.lock();
        let seat = g.seats.get(g.sids.get(sid)?)?;
        Some((seat.media.serial, seat.occ.key_c2s.clone()))
    }

    /// An authenticated datagram body of session `sid` (still the session
    /// with `serial`) with outer counter `ctr` from `from`. Replays are
    /// dropped; a frame from an unconfirmed address is dropped; a control
    /// body may yield a reply.
    ///
    /// `Frame` and `Ping` are only good from the confirmed address, so for
    /// them the address is checked before the replay window is touched: a
    /// copy raced from elsewhere must not use up the counter of the
    /// original. `Probe` and `CookieEcho` are how a new address gets
    /// confirmed, so they come from unconfirmed addresses by design and the
    /// replay check comes first, as for anything that may cause a reply.
    pub(crate) fn udp_in(&self, sid: &[u8; 8], serial: u64, ctr: u64, from: SocketAddr, body: Vec<u8>, now: Instant) -> Option<Reply> {
        #[cfg(feature = "test-hooks")]
        let tap = body.clone();
        let mut g = self.lock();
        let user_id = g.sids.get(sid)?.clone();
        let seat = g.seats.get_mut(&user_id)?;
        let media = &mut seat.media;
        if media.serial != serial {
            return None;
        }
        if media.expire(now) {
            tracing::debug!(user = %user_id, channel = %seat.channel_id, "voice to the fallback: udp address went silent");
        }
        let parsed = parse_body(&body)?;
        let only_confirmed = matches!(parsed, Body::Frame { .. } | Body::Ping);
        if only_confirmed && !media.is_confirmed(from, now) {
            return None;
        }
        if !media.replay_ok(ctr) {
            return None;
        }
        media.seen(from, now);
        if matches!(parsed, Body::Frame { .. }) {
            let _routed = g.route(&user_id, body, now);
            #[cfg(feature = "test-hooks")]
            self.tap(g, &user_id, _routed, tap);
            return None;
        }
        let was = media.live_confirmed(now);
        let (to, reply) = media.control(from, &parsed, now)?;
        if was != Some(from) && media.is_confirmed(from, now) {
            tracing::debug!(user = %user_id, channel = %seat.channel_id, "voice on udp: address confirmed");
        }
        Some(Reply { to, body: reply, out: media.out.clone() })
    }

    /// A `Frame` body that arrived over the WebSocket of the connection
    /// owning `conn`. Dropped unless that connection's session is the
    /// user's current one and the routing rules allow it.
    pub(crate) fn ws_frame(&self, user_id: &str, conn: &Arc<VoiceQueue>, body: Vec<u8>, now: Instant) -> bool {
        #[cfg(feature = "test-hooks")]
        let tap = body.clone();
        let mut g = self.lock();
        if !g.seats.get(user_id).is_some_and(|s| Arc::ptr_eq(&s.media.ws, conn)) {
            return false;
        }
        let routed = g.route(user_id, body, now);
        #[cfg(feature = "test-hooks")]
        self.tap(g, user_id, routed, tap);
        routed
    }

    /// The connection owning `conn` says its UDP path is gone: if it owns
    /// the user's voice session, voice goes over its WebSocket until an
    /// address is confirmed again. Otherwise nothing happens.
    pub(crate) fn ws_unbind(&self, user_id: &str, conn: &Arc<VoiceQueue>) {
        if let Some(seat) = self.lock().seats.get_mut(user_id).filter(|s| Arc::ptr_eq(&s.media.ws, conn)) {
            if seat.media.unbind() {
                tracing::debug!(user = %user_id, channel = %seat.channel_id, "voice to the fallback: the client gave up udp");
            }
        }
    }

    /// Test only: makes the user's confirmed UDP address look silent for
    /// `by` longer than it was.
    #[cfg(test)]
    pub(crate) fn backdate_udp(&self, user_id: &str, by: Duration) {
        if let Some(seat) = self.lock().seats.get_mut(user_id) {
            seat.media.backdate(by);
        }
    }

    /// Takes every room's queued frames with a snapshot of its occupants
    /// (an expired UDP address is dropped here). Rooms without frames are
    /// skipped.
    pub(crate) fn take_tick(&self) -> Tick {
        let now = Instant::now();
        let mut g = self.lock();
        let Inner { seats, rooms, whispers, .. } = &mut *g;
        let mut out = Vec::new();
        for (channel_id, r) in rooms.iter_mut().filter(|(_, r)| !r.frames.is_empty() || r.whisper_pending) {
            let everyone = !r.frames.is_empty();
            let mut listeners = Vec::with_capacity(if everyone { r.seats.len() } else { 0 });
            for u in r.seats.values() {
                if let Some(s) = seats.get_mut(u) {
                    if !everyone && s.whispers.is_empty() {
                        continue;
                    }
                    if s.media.expire(now) {
                        tracing::debug!(user = %u, channel = %channel_id, "voice to the fallback: udp address went silent");
                    }
                    listeners.push(Listener {
                        index: s.occ.index,
                        out: s.media.out.clone(),
                        dest: s.media.dest(now),
                        whispers: std::mem::take(&mut s.whispers),
                    });
                }
            }
            r.whisper_pending = false;
            out.push(TickRoom { frames: std::mem::take(&mut r.frames), listeners });
        }
        Tick { rooms: out, whispers: std::mem::take(whispers) }
    }

    /// Queues a whisper frame for `to` as if it had been routed.
    #[cfg(test)]
    pub(crate) fn inject_whisper(&self, to: &[&str], index: u16, slot: u8, body: Vec<u8>) {
        let mut g = self.lock();
        let Inner { seats, rooms, whispers, .. } = &mut *g;
        let at = whispers.len() as u32;
        whispers.push(TickWhisper { index, slot, body });
        for u in to {
            let seat = seats.get_mut(*u).expect("a seated listener");
            seat.whispers.push(at);
            rooms.get_mut(&seat.channel_id).expect("its room").whisper_pending = true;
        }
    }

    /// Pretends `used` indices were handed out already.
    #[cfg(test)]
    pub(crate) fn set_next_index(&self, used: u32) {
        self.lock().indices.next = used;
    }

    /// Makes every released index look released `by` ago.
    #[cfg(test)]
    pub(crate) fn backdate_released_indices(&self, by: Duration) {
        for (_, at) in &mut self.lock().indices.free {
            if let Some(t) = at.checked_sub(by) {
                *at = t;
            }
        }
    }

    /// For relaying key messages from `from`: None if `from` is not in voice,
    /// else the channel's E2E flag and, per candidate, whether it is another
    /// occupant of the same channel.
    pub fn peers_among(&self, from: &str, candidates: &[&str]) -> Option<(bool, Vec<bool>)> {
        let g = self.lock();
        let ch = &g.seats.get(from)?.channel_id;
        let e2e = g.rooms.get(ch).is_some_and(|r| r.e2e);
        let here = candidates.iter().map(|c| *c != from && g.seats.get(*c).is_some_and(|s| &s.channel_id == ch)).collect();
        Some((e2e, here))
    }
}

#[cfg(feature = "test-hooks")]
pub use test_hooks::{TappedFrame, VoiceHooks};

/// Observation and fault-injection points on the voice path, for tests in
/// other crates (feature `test-hooks`; absent from a default build).
///
/// Lock order: the hooks lock is a leaf. It is only taken after the
/// `VoiceHub` lock has been released and nothing else is ever locked while
/// it is held. The pause flag is an atomic and takes no lock at all.
#[cfg(feature = "test-hooks")]
mod test_hooks {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    use singularity_protocol::VoiceSecretInfo;
    use zeroize::Zeroizing;

    use super::Renewal;
    use crate::voice_udp::FRAME_HEAD;

    /// Frames kept by the tap; the oldest are dropped beyond this.
    pub const TAP_KEEP: usize = 10_000;

    /// A frame the router accepted for forwarding.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TappedFrame {
        pub channel_id: String,
        /// The speaker's user id.
        pub speaker: String,
        /// The slot it was sent to: 0 the channel, 1..=9 a whisper target.
        pub slot: u8,
        /// The encoded inner frame, exactly as routed.
        pub inner: Vec<u8>,
    }

    #[derive(Default)]
    struct Recorded {
        frames: VecDeque<TappedFrame>,
        /// (channel_id, epoch, secret); test data, but still wiped on drop.
        secrets: Vec<(String, u32, Zeroizing<[u8; 32]>)>,
        joins: Vec<(String, [u8; 8])>,
    }

    #[derive(Default)]
    struct Shared {
        udp_paused: AtomicBool,
        recorded: Mutex<Recorded>,
    }

    /// Handle to the server's voice hooks. No `Debug`: it holds the
    /// channel secrets the server issued.
    #[derive(Clone, Default)]
    pub struct VoiceHooks {
        shared: Arc<Shared>,
    }

    impl VoiceHooks {
        /// Every frame the router accepted for forwarding since the last call
        /// (drains). At most [`TAP_KEEP`] are kept, oldest dropped.
        pub fn take_frames(&self) -> Vec<TappedFrame> {
            self.shared.recorded.lock().unwrap().frames.drain(..).collect()
        }

        /// Every standard-mode secret the server ever issued: (channel_id, epoch, secret).
        pub fn secrets(&self) -> Vec<(String, u32, [u8; 32])> {
            self.shared.recorded.lock().unwrap().secrets.iter().map(|(c, e, s)| (c.clone(), *e, **s)).collect()
        }

        /// Every accepted `VoiceJoin` in order: (user_id, sid).
        pub fn joins(&self) -> Vec<(String, [u8; 8])> {
            self.shared.recorded.lock().unwrap().joins.clone()
        }

        /// While true the server sends no UDP datagram at all (cookies,
        /// `Ready`, `Pong`, voice); they are discarded instead. WebSocket
        /// delivery is unaffected.
        pub fn set_udp_paused(&self, paused: bool) {
            self.shared.udp_paused.store(paused, Ordering::SeqCst);
        }

        pub(crate) fn udp_paused(&self) -> bool {
            self.shared.udp_paused.load(Ordering::SeqCst)
        }

        /// `body` is the whole `Frame` body; the inner frame is kept.
        pub(crate) fn record_frame(&self, channel_id: String, speaker: &str, mut body: Vec<u8>) {
            // A routed body is a parsed `Frame`: kind, slot, inner.
            let slot = body[1];
            body.drain(..FRAME_HEAD);
            let mut r = self.shared.recorded.lock().unwrap();
            if r.frames.len() >= TAP_KEEP {
                r.frames.pop_front();
            }
            r.frames.push_back(TappedFrame { channel_id, speaker: speaker.to_string(), slot, inner: body });
        }

        pub(crate) fn record_join(&self, user_id: &str, sid: [u8; 8], channel_id: &str, secret: Option<&VoiceSecretInfo>) {
            self.shared.recorded.lock().unwrap().joins.push((user_id.to_string(), sid));
            if let Some(s) = secret {
                self.record_secret(channel_id, s);
            }
        }

        pub(crate) fn record_renewal(&self, channel_id: &str, renewal: Option<&Renewal>) {
            if let Some(Renewal::Secret { secret, .. }) = renewal {
                self.record_secret(channel_id, secret);
            }
        }

        /// Once per (channel, epoch): later joiners get the same secret.
        fn record_secret(&self, channel_id: &str, s: &VoiceSecretInfo) {
            let bytes = Zeroizing::new(B64.decode(&s.secret).expect("the server encodes its own secret"));
            let mut key = Zeroizing::new([0u8; 32]);
            key.copy_from_slice(&bytes);
            let mut r = self.shared.recorded.lock().unwrap();
            if !r.secrets.iter().any(|(c, e, k)| c == channel_id && *e == s.epoch && **k == *key) {
                r.secrets.push((channel_id.to_string(), s.epoch, key));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice_targets::Delta;

    fn chan(id: &str, e2e: bool) -> Channel {
        Channel { id: id.into(), category_id: "c".into(), kind: ChannelKind::Voice, name: id.into(), position: 0, e2e, restricted: false }
    }

    fn sid(n: u8) -> [u8; 8] {
        [n; 8]
    }

    fn join(hub: &VoiceHub, user: &str, ch: &Channel, s: u8) -> JoinOutcome {
        hub.join(user, ch, SPEAK, sid(s), "kem".into(), "sig".into(), q()).unwrap()
    }

    const SPEAK: Perms = Perms { speak: true, whisper_channel: false, commander: false };
    const COMMANDER: Perms = Perms { speak: true, whisper_channel: false, commander: true };

    fn chan_in(id: &str, category: &str) -> Channel {
        Channel { category_id: category.into(), ..chan(id, false) }
    }

    fn join_as(hub: &VoiceHub, user: &str, ch: &Channel, s: u8, p: Perms) -> JoinOutcome {
        hub.join(user, ch, p, sid(s), "kem".into(), "sig".into(), q()).unwrap()
    }

    fn change(ch: &str, gained: Option<&str>, lost: Option<&str>) -> CommanderChange {
        CommanderChange { channel_id: ch.into(), gained: gained.map(Into::into), lost: lost.map(Into::into), targets: TargetNews::default() }
    }

    /// `set_commander` without its target changes (they have their own tests).
    fn cmd(hub: &VoiceHub, by: &str, user: &str, on: bool) -> Result<CommanderChange, CommanderError> {
        hub.set_commander(by, user, on).map(|c| CommanderChange { targets: TargetNews::default(), ..c })
    }

    #[test]
    fn perms_come_from_the_role_bits() {
        assert_eq!(Perms::from_bits(perm::MEMBER_DEFAULT), SPEAK);
        assert_eq!(Perms::from_bits(perm::ALL), Perms { speak: true, whisper_channel: true, commander: true });
        assert_eq!(Perms::from_bits(perm::SEE_CHANNEL | perm::JOIN), Perms { speak: false, whisper_channel: false, commander: false });
    }

    #[test]
    fn self_take_needs_the_right_and_a_free_seat() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        join(&hub, "a", &ch, 1);
        join_as(&hub, "b", &ch, 2, COMMANDER);
        assert_eq!(cmd(&hub, "x", "x", true), Err(CommanderError::NotInVoice));
        assert_eq!(cmd(&hub, "a", "a", true), Err(CommanderError::Forbidden));
        assert_eq!(hub.commander_of("h"), None);
        assert_eq!(cmd(&hub, "b", "b", true), Ok(change("h", Some("b"), None)));
        assert_eq!(hub.commander_of("h").as_deref(), Some("b"));
        // Asking again changes nothing and is no error.
        assert_eq!(cmd(&hub, "b", "b", true), Ok(change("h", None, None)));
        // Giving up something one does not hold is no error either.
        assert_eq!(cmd(&hub, "a", "a", false), Ok(change("h", None, None)));
        assert_eq!(hub.commander_of("h").as_deref(), Some("b"));
    }

    #[test]
    fn second_commander_in_a_channel_is_refused() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        join_as(&hub, "a", &ch, 1, COMMANDER);
        join_as(&hub, "b", &ch, 2, COMMANDER);
        cmd(&hub, "a", "a", true).unwrap();
        assert_eq!(cmd(&hub, "b", "b", true), Err(CommanderError::Taken));
        assert_eq!(hub.commander_of("h").as_deref(), Some("a"));
        // Another channel is another seat.
        join_as(&hub, "c", &chan("h2", false), 3, COMMANDER);
        assert_eq!(cmd(&hub, "c", "c", true), Ok(change("h2", Some("c"), None)));
    }

    #[test]
    fn two_takes_at_once_give_one_commander() {
        for _ in 0..50 {
            let hub = VoiceHub::new(100, 9000);
            let ch = chan("h", false);
            join_as(&hub, "a", &ch, 1, COMMANDER);
            join_as(&hub, "b", &ch, 2, COMMANDER);
            let results: Vec<_> = std::thread::scope(|s| {
                let takes: Vec<_> = ["a", "b"].into_iter().map(|u| { let hub = &hub; s.spawn(move || cmd(hub, u, u, true)) }).collect();
                takes.into_iter().map(|t| t.join().unwrap()).collect()
            });
            assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "{results:?}");
            assert_eq!(results.iter().filter(|r| **r == Err(CommanderError::Taken)).count(), 1, "{results:?}");
            let holder = hub.commander_of("h").unwrap();
            assert_eq!(hub.states().iter().filter(|s| s.commander).map(|s| s.user_id.clone()).collect::<Vec<_>>(), vec![holder]);
        }
    }

    #[test]
    fn appointing_moves_the_status() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        join(&hub, "a", &ch, 1);
        join(&hub, "b", &ch, 2);
        // "o" appoints from outside voice; the caller has checked its right.
        assert_eq!(cmd(&hub, "o", "a", true), Ok(change("h", Some("a"), None)));
        assert_eq!(cmd(&hub, "o", "b", true), Ok(change("h", Some("b"), Some("a"))), "re-hanging is one step");
        assert_eq!(hub.commander_of("h").as_deref(), Some("b"));
        assert_eq!(cmd(&hub, "o", "b", true), Ok(change("h", None, None)));
        assert_eq!(cmd(&hub, "o", "a", false), Ok(change("h", None, None)), "a holds nothing");
        assert_eq!(cmd(&hub, "o", "b", false), Ok(change("h", None, Some("b"))));
        assert_eq!(hub.commander_of("h"), None);
        assert_eq!(cmd(&hub, "o", "nobody", true), Err(CommanderError::NotInVoice));
    }

    #[test]
    fn an_appointed_commander_needs_no_right_and_may_resign() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        join(&hub, "a", &ch, 1);
        cmd(&hub, "o", "a", true).unwrap();
        assert_eq!(cmd(&hub, "a", "a", false), Ok(change("h", None, Some("a"))));
        // Resigned, it cannot take the status back on its own.
        assert_eq!(cmd(&hub, "a", "a", true), Err(CommanderError::Forbidden));
    }

    #[test]
    fn status_ends_on_leave_and_on_switch() {
        let hub = VoiceHub::new(100, 9000);
        let (h1, h2) = (chan("h1", false), chan("h2", false));
        join(&hub, "a", &h1, 1);
        join(&hub, "b", &h1, 2);
        cmd(&hub, "o", "a", true).unwrap();
        assert!(!hub.leave("b").unwrap().was_commander);
        let switched = join(&hub, "a", &h2, 3);
        assert!(switched.left.unwrap().was_commander);
        assert_eq!((hub.commander_of("h1"), hub.commander_of("h2")), (None, None), "the status does not travel");
        assert!(!hub.state("a").unwrap().commander);
        cmd(&hub, "o", "a", true).unwrap();
        assert!(hub.leave("a").unwrap().was_commander);
        // A room that comes back starts without a commander.
        join(&hub, "c", &h2, 4);
        assert_eq!(hub.commander_of("h2"), None);
        // So does a dropped room.
        cmd(&hub, "o", "c", true).unwrap();
        let _ = hub.drop_channel("h2");
        join(&hub, "d", &h2, 5);
        assert_eq!(hub.commander_of("h2"), None);
    }

    #[test]
    fn losing_the_right_ends_a_self_taken_status_only() {
        let hub = VoiceHub::new(100, 9000);
        join_as(&hub, "a", &chan("h1", false), 1, COMMANDER);
        join(&hub, "b", &chan("h2", false), 2);
        cmd(&hub, "a", "a", true).unwrap();
        cmd(&hub, "o", "b", true).unwrap();
        assert!(!hub.set_perms("a", COMMANDER).lost_commander);
        assert!(hub.set_perms("a", SPEAK).lost_commander);
        assert_eq!(hub.commander_of("h1"), None);
        assert!(!hub.set_perms("a", SPEAK).lost_commander);
        // The appointed one never had the right and keeps the status.
        assert!(!hub.set_perms("b", SPEAK).lost_commander);
        assert_eq!(hub.commander_of("h2").as_deref(), Some("b"));
        assert_eq!(hub.set_perms("nobody", SPEAK), PermOutcome::default());
    }

    #[test]
    fn set_perms_updates_every_right() {
        let hub = VoiceHub::new(100, 9000);
        join(&hub, "a", &chan("h", false), 1);
        let all = Perms { speak: false, whisper_channel: true, commander: true };
        hub.set_perms("a", all);
        let o = &hub.occupants("h")[0];
        assert_eq!((o.can_speak, o.can_whisper_channel, o.can_commander), (false, true, true));
        assert!(!hub.session(&sid(1)).unwrap().can_speak);
    }

    #[test]
    fn commanders_in_lists_one_category_only() {
        let hub = VoiceHub::new(100, 9000);
        join(&hub, "a", &chan_in("h1", "x"), 1);
        join(&hub, "b", &chan_in("h2", "x"), 2);
        join(&hub, "c", &chan_in("h3", "y"), 3);
        join(&hub, "d", &chan_in("h4", "x"), 4);
        for u in ["b", "a", "c"] {
            cmd(&hub, "o", u, true).unwrap();
        }
        assert_eq!(hub.commanders_in("x"), vec!["a".to_string(), "b".to_string()]);
        assert_eq!(hub.commanders_in("y"), vec!["c".to_string()]);
        assert!(hub.commanders_in("z").is_empty());
    }

    #[test]
    fn channel_moved_reports_both_circles() {
        let hub = VoiceHub::new(100, 9000);
        join(&hub, "a", &chan_in("h1", "x"), 1);
        join(&hub, "b", &chan_in("h2", "x"), 2);
        join(&hub, "c", &chan_in("h3", "y"), 3);
        for u in ["a", "b", "c"] {
            cmd(&hub, "o", u, true).unwrap();
        }
        assert!(hub.channel_moved("h1", "x").msgs.is_empty(), "same category");
        assert!(hub.channel_moved("nope", "y").msgs.is_empty(), "no room");
        // "a" leaves the circle of "b" and joins the one of "c".
        let moved = hub.channel_moved("h1", "y").changes;
        assert_eq!(
            moved.deltas,
            vec![delta("a", 9, "b", None), delta("a", 9, "c", Some(WhisperKind::Command)), delta("b", 9, "a", None), delta("c", 9, "a", Some(WhisperKind::Command))]
        );
        assert!(moved.circles.is_empty(), "nobody became a commander");
        assert_eq!(hub.commanders_in("x"), vec!["b".to_string()]);
        assert_eq!(hub.commanders_in("y"), vec!["a".to_string(), "c".to_string()]);
    }

    #[test]
    fn state_carries_the_commander_flag() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        join(&hub, "a", &ch, 1);
        join(&hub, "b", &ch, 2);
        cmd(&hub, "o", "a", true).unwrap();
        let flags = |hub: &VoiceHub| {
            let mut v: Vec<(Id, bool)> = hub.states().into_iter().map(|s| (s.user_id, s.commander)).collect();
            v.sort();
            v
        };
        assert_eq!(flags(&hub), vec![("a".to_string(), true), ("b".to_string(), false)]);
        assert!(hub.set_state("a", true, false).unwrap().commander, "muting keeps the flag");
        cmd(&hub, "o", "b", true).unwrap();
        assert_eq!(flags(&hub), vec![("a".to_string(), false), ("b".to_string(), true)]);
        assert!(hub.state("nobody").is_none());
    }

    fn q() -> Arc<VoiceQueue> {
        Arc::new(VoiceQueue::default())
    }

    const WHISPER: Perms = Perms { speak: true, whisper_channel: true, commander: false };

    fn delta(sender: &str, slot: u8, user: &str, kind: Option<WhisperKind>) -> Delta {
        Delta { sender: sender.into(), slot, user: user.into(), kind }
    }

    fn list(channels: &[&str], users: &[&str]) -> ListSpec {
        ListSpec { channels: channels.iter().map(|s| s.to_string()).collect(), users: users.iter().map(|s| s.to_string()).collect() }
    }

    /// Joins and returns the connection's voice queue, which a frame over
    /// the WebSocket must come with.
    fn join_conn(hub: &VoiceHub, user: &str, ch: &Channel, s: u8, p: Perms) -> Arc<VoiceQueue> {
        let conn = q();
        hub.join(user, ch, p, sid(s), format!("kem-{user}"), format!("sig-{user}"), conn.clone()).unwrap();
        conn
    }

    fn frame(slot: u8, e2e: bool) -> Vec<u8> {
        use singularity_protocol::voice::{encode_body, Inner as Sealed};
        let mut b = Vec::new();
        encode_body(&Body::Frame { target: slot, inner: Sealed { e2e, epoch: epoch(1, 0), counter: 1, sealed: &[7; 40] } }, &mut b);
        b
    }

    /// Per listener index, the positions of the whisper frames it hears.
    type Heard = Vec<(u16, Vec<u32>)>;

    /// The tick's whisper frames as (speaker, slot) and, sorted, who hears
    /// which of them; asserts that no room frame is in it.
    fn whisper_tick(hub: &VoiceHub) -> (Vec<(u16, u8)>, Heard) {
        let tick = hub.take_tick();
        assert!(tick.rooms.iter().all(|r| r.frames.is_empty()), "a whisper never lands in a room");
        let mut heard: Heard = tick.rooms.iter().flat_map(|r| r.listeners.iter().map(|l| (l.index, l.whispers.clone()))).collect();
        heard.sort();
        (tick.whispers.iter().map(|w| (w.index, w.slot)).collect(), heard)
    }

    fn index_of(hub: &VoiceHub, s: u8) -> u16 {
        hub.session(&sid(s)).unwrap().index
    }

    #[test]
    fn whisper_frame_reaches_exactly_the_recipients() {
        let hub = VoiceHub::new(100, 9000);
        let now = Instant::now();
        let conn = join_conn(&hub, "s", &chan("home", false), 1, WHISPER);
        join(&hub, "h", &chan("home", false), 2);
        join(&hub, "a", &chan("x", false), 3);
        join(&hub, "b", &chan("x", true), 4);
        join(&hub, "c", &chan("y", false), 5);
        join(&hub, "e", &chan("z", false), 6);
        let _ = hub.set_list("s", 1, list(&["x"], &["c"])).unwrap();
        let _ = hub.set_list("s", 2, list(&[], &["e"])).unwrap();
        assert!(hub.ws_frame("s", &conn, frame(1, true), now));
        let (frames, heard) = whisper_tick(&hub);
        let s = index_of(&hub, 1);
        assert_eq!(frames, vec![(s, 1)]);
        let mut want: Vec<(u16, Vec<u32>)> = [3, 4, 5].into_iter().map(|n| (index_of(&hub, n), vec![0])).collect();
        want.sort();
        assert_eq!(heard, want, "not the own channel, not the other list, not the sender");
        // The other slot has its own recipients; a room frame goes its usual way.
        assert!(hub.ws_frame("s", &conn, frame(2, true), now));
        assert!(hub.ws_frame("s", &conn, frame(TARGET_CHANNEL, false), now));
        let tick = hub.take_tick();
        assert_eq!(tick.whispers.iter().map(|w| (w.index, w.slot)).collect::<Vec<_>>(), vec![(s, 2)]);
        let home = tick.rooms.iter().find(|r| !r.frames.is_empty()).expect("the room frame");
        assert_eq!(home.frames.len(), 1);
        assert!(home.listeners.iter().all(|l| l.whispers.is_empty()));
        let e = index_of(&hub, 6);
        assert!(tick.rooms.iter().flat_map(|r| &r.listeners).any(|l| l.index == e && l.whispers == vec![0]));
        // A recipient that left hears nothing more, at once.
        hub.leave("c").unwrap();
        hub.leave("a").unwrap();
        assert!(hub.ws_frame("s", &conn, frame(1, true), now));
        assert_eq!(whisper_tick(&hub).1, vec![(index_of(&hub, 4), vec![0])]);
    }

    #[test]
    fn a_server_mute_drops_every_slot_and_stays_with_the_member() {
        let hub = VoiceHub::new(100, 9000);
        let now = Instant::now();
        let home = chan_in("home", "cat");
        let conn = join_conn(&hub, "s", &home, 1, Perms { commander: true, ..WHISPER });
        join(&hub, "h", &home, 2);
        join(&hub, "a", &chan("x", false), 3);
        join_as(&hub, "k", &chan_in("y", "cat"), 4, Perms { commander: true, ..SPEAK });
        let _ = hub.set_list("s", 1, list(&[], &["a"])).unwrap();
        cmd(&hub, "s", "s", true).unwrap();
        cmd(&hub, "k", "k", true).unwrap();
        let all = |conn: &Arc<VoiceQueue>| [hub.ws_frame("s", conn, frame(TARGET_CHANNEL, false), now), hub.ws_frame("s", conn, frame(1, true), now), hub.ws_frame("s", conn, frame(TARGET_COMMAND, true), now)];
        assert_eq!(all(&conn), [true, true, true], "unmuted, every slot is routed");
        let _ = hub.take_tick();
        // Muted: the channel, a whisper list and the command circle are all shut.
        let st = hub.set_server_mute("s", true).expect("in voice");
        assert!(st.server_muted && st.commander);
        assert_eq!(all(&conn), [false, false, false]);
        assert!(hub.take_tick().is_empty(), "nothing waits for anyone");
        assert!(hub.states().iter().all(|v| v.server_muted == (v.user_id == "s")));
        // Others are not affected, and the muted member still hears.
        let other = join_conn(&hub, "h", &home, 5, SPEAK);
        assert!(hub.ws_frame("h", &other, frame(TARGET_CHANNEL, false), now));
        let _ = hub.take_tick();
        // Leaving voice and coming back, also elsewhere, changes nothing.
        hub.leave("s").unwrap();
        assert!(hub.set_server_mute("s", true).is_none(), "not in voice: nothing to show, still muted");
        let conn = join_conn(&hub, "s", &chan("x", false), 6, WHISPER);
        assert!(hub.state("s").unwrap().server_muted);
        assert!(!hub.ws_frame("s", &conn, frame(TARGET_CHANNEL, false), now));
        // Only the unmute ends it.
        assert!(!hub.set_server_mute("s", false).unwrap().server_muted);
        assert!(hub.ws_frame("s", &conn, frame(TARGET_CHANNEL, false), now));
        // A mute stored before the start applies to a member that joins later.
        hub.load_server_mutes(vec!["late".into()]);
        let late = join_conn(&hub, "late", &chan("x", false), 7, SPEAK);
        assert!(!hub.ws_frame("late", &late, frame(TARGET_CHANNEL, false), now));
        // It ends with the membership.
        hub.forget_blocks("late");
        assert!(hub.ws_frame("late", &late, frame(TARGET_CHANNEL, false), now));
    }

    #[test]
    fn whisper_frame_without_the_e2e_flag_is_dropped() {
        let hub = VoiceHub::new(100, 9000);
        let now = Instant::now();
        let conn = join_conn(&hub, "s", &chan("home", false), 1, WHISPER);
        join(&hub, "a", &chan("x", false), 2);
        let _ = hub.set_list("s", 1, list(&["x"], &[])).unwrap();
        assert!(!hub.ws_frame("s", &conn, frame(1, false), now));
        assert!(hub.take_tick().is_empty() && hub.take_tick().whispers.is_empty(), "it does not fall back to the room either");
        // The channel's mode does not matter: standard room, E2E whisper.
        assert!(hub.ws_frame("s", &conn, frame(1, true), now));
        assert_eq!(whisper_tick(&hub).0.len(), 1);
    }

    #[test]
    fn frame_to_slot_9_without_the_status_is_dropped() {
        let hub = VoiceHub::new(100, 9000);
        let now = Instant::now();
        let conn = join_conn(&hub, "s", &chan("home", false), 1, WHISPER);
        join(&hub, "a", &chan("x", false), 2);
        join(&hub, "b", &chan("y", false), 3);
        hub.set_commander("o", "a", true).unwrap();
        assert!(!hub.ws_frame("s", &conn, frame(TARGET_COMMAND, true), now), "no commander");
        let took = hub.set_commander("o", "s", true).unwrap();
        assert_eq!(took.targets.changes.circles, vec!["s".to_string()]);
        assert_eq!(took.targets.changes.deltas, vec![delta("a", 9, "s", Some(WhisperKind::Command)), delta("s", 9, "a", Some(WhisperKind::Command))]);
        assert!(hub.ws_frame("s", &conn, frame(TARGET_COMMAND, true), now));
        let (frames, heard) = whisper_tick(&hub);
        assert_eq!(frames, vec![(index_of(&hub, 1), TARGET_COMMAND)]);
        assert_eq!(heard, vec![(index_of(&hub, 2), vec![0])], "only the other commander");
        // Without the E2E flag not even a commander's frame passes.
        assert!(!hub.ws_frame("s", &conn, frame(TARGET_COMMAND, false), now));
        // The status ends: the next frame is dropped.
        let gave = hub.set_commander("s", "s", false).unwrap();
        assert_eq!(gave.targets.changes.deltas, vec![delta("a", 9, "s", None), delta("s", 9, "a", None)]);
        assert!(!hub.ws_frame("s", &conn, frame(TARGET_COMMAND, true), now));
        assert!(hub.take_tick().whispers.is_empty());
    }

    #[test]
    fn frame_to_an_unknown_or_empty_slot_is_dropped() {
        let hub = VoiceHub::new(100, 9000);
        let now = Instant::now();
        let conn = join_conn(&hub, "s", &chan("home", false), 1, WHISPER);
        join(&hub, "h", &chan("home", false), 2);
        join(&hub, "a", &chan("x", false), 3);
        let _ = hub.set_list("s", 1, list(&["empty"], &["ghost"])).unwrap();
        let _ = hub.set_list("s", 3, list(&["x"], &[])).unwrap();
        assert!(!hub.ws_frame("s", &conn, frame(1, true), now), "a list that reaches nobody");
        assert!(!hub.ws_frame("s", &conn, frame(2, true), now), "no list in the slot");
        // A lone commander's circle is empty too.
        hub.set_commander("o", "s", true).unwrap();
        assert!(!hub.ws_frame("s", &conn, frame(TARGET_COMMAND, true), now));
        let tick = hub.take_tick();
        assert!(tick.is_empty() && tick.whispers.is_empty(), "none of them went into the own channel");
        // Without SPEAK nothing is routed, whatever the slot.
        hub.set_perms("s", Perms { speak: false, ..WHISPER });
        assert!(!hub.ws_frame("s", &conn, frame(3, true), now));
        hub.set_perms("s", WHISPER);
        assert!(hub.ws_frame("s", &conn, frame(3, true), now));
        // Losing WHISPER_CHANNEL empties the channel target while it stands.
        let lost = hub.set_perms("s", SPEAK);
        assert_eq!(lost.targets.changes.deltas, vec![delta("s", 3, "a", None)]);
        assert!(!hub.ws_frame("s", &conn, frame(3, true), now));
        // A deleted list is an unknown slot again.
        hub.set_perms("s", WHISPER);
        let _ = hub.set_list("s", 3, ListSpec::default()).unwrap();
        assert!(!hub.ws_frame("s", &conn, frame(3, true), now));
    }

    #[test]
    fn all_slots_share_one_rate_bucket() {
        use crate::voice_udp::RATE_BURST;
        let hub = VoiceHub::new(100, 9000);
        let now = Instant::now();
        let conn = join_conn(&hub, "s", &chan("home", false), 1, WHISPER);
        join(&hub, "a", &chan("x", false), 2);
        let _ = hub.set_list("s", 1, list(&["x"], &[])).unwrap();
        // Refused frames cost nothing.
        for _ in 0..10 {
            assert!(!hub.ws_frame("s", &conn, frame(1, false), now));
            assert!(!hub.ws_frame("s", &conn, frame(2, true), now));
        }
        for i in 0..RATE_BURST as u32 {
            let slot = if i % 2 == 0 { TARGET_CHANNEL } else { 1 };
            assert!(hub.ws_frame("s", &conn, frame(slot, slot != TARGET_CHANNEL), now), "frame {i}");
        }
        assert!(!hub.ws_frame("s", &conn, frame(1, true), now), "the bucket is empty for a whisper");
        assert!(!hub.ws_frame("s", &conn, frame(TARGET_CHANNEL, false), now), "and for the channel");
    }

    #[test]
    fn remote_is_sent_once_per_session_pair() {
        let hub = VoiceHub::new(100, 9000);
        let (home, x) = (chan("home", false), chan("x", false));
        join_conn(&hub, "s", &home, 1, WHISPER);
        join_conn(&hub, "h", &home, 2, SPEAK);
        join_conn(&hub, "a", &x, 3, SPEAK);
        let first = hub.member_for("s", "a", WhisperKind::Direct).unwrap();
        assert_eq!((first.user_id.as_str(), first.sid.as_str(), first.kind), ("a", hex::encode(sid(3)).as_str(), WhisperKind::Direct));
        assert_eq!(
            first.remote,
            Some(VoiceRemote { index: index_of(&hub, 3), channel_id: "x".into(), kem_pub: "kem-a".into(), kem_sig: "sig-a".into() })
        );
        // Later mentions name the session only, whatever the kind or slot.
        let again = hub.member_for("s", "a", WhisperKind::Announce).unwrap();
        assert_eq!((again.sid, again.kind, again.remote), (first.sid.clone(), WhisperKind::Announce, None));
        // The other direction is its own telling.
        assert!(hub.member_for("a", "s", WhisperKind::Direct).unwrap().remote.is_some());
        assert!(hub.member_for("a", "s", WhisperKind::Direct).unwrap().remote.is_none());
        // Someone in the own channel is known as a channel peer.
        assert!(hub.member_for("s", "h", WhisperKind::Announce).unwrap().remote.is_none());
        assert!(hub.member_for("s", "nobody", WhisperKind::Direct).is_none());
        assert!(hub.member_for("nobody", "s", WhisperKind::Direct).is_none());
        // A new session of the other side is news again.
        join_conn(&hub, "a", &x, 4, SPEAK);
        let fresh = hub.member_for("s", "a", WhisperKind::Direct).unwrap();
        assert_eq!(fresh.sid, hex::encode(sid(4)));
        assert!(fresh.remote.is_some());
        // And so is everything for a new session of one's own.
        join_conn(&hub, "s", &home, 5, WHISPER);
        assert!(hub.member_for("s", "a", WhisperKind::Direct).unwrap().remote.is_some());
        // The snapshot of a target tells the same way.
        let _ = hub.set_list("s", 1, list(&["x"], &["h"])).unwrap();
        let set = hub.set_list("s", 1, list(&["x"], &["h"])).unwrap();
        let (members, dropped) = (set.members, set.dropped);
        assert!(dropped.is_empty());
        assert_eq!(members.iter().map(|m| (m.user_id.as_str(), m.kind, m.remote.is_some())).collect::<Vec<_>>(), vec![
            ("a", WhisperKind::Announce, false),
            ("h", WhisperKind::Direct, false)
        ]);
        assert!(hub.target_snapshot("s", 2).is_none());
    }

    #[test]
    fn targets_follow_join_leave_switch_and_deletion() {
        let hub = VoiceHub::new(100, 9000);
        let (home, x, y) = (chan("home", false), chan("x", false), chan("y", false));
        assert_eq!(hub.set_list("s", 1, list(&["x"], &[])).unwrap_err(), ERR_NOT_IN_VOICE);
        join_as(&hub, "s", &home, 1, WHISPER);
        assert_eq!(hub.set_list("s", 0, list(&["x"], &[])).unwrap_err(), ERR_INVALID);
        assert!(hub.set_list("s", 1, list(&["x"], &["p"])).unwrap().news.msgs.is_empty(), "nobody there yet");
        // Join, leave.
        assert_eq!(join(&hub, "a", &x, 2).targets.changes.deltas, vec![delta("s", 1, "a", Some(WhisperKind::Announce))]);
        assert!(hub.in_target("s", 1, "a"));
        assert_eq!(hub.leave("a").unwrap().targets.changes.deltas, vec![delta("s", 1, "a", None)]);
        assert!(!hub.in_target("s", 1, "a"));
        // A switch ends the old session and starts a new recipient.
        assert_eq!(join(&hub, "p", &y, 3).targets.changes.deltas, vec![delta("s", 1, "p", Some(WhisperKind::Direct))]);
        let switched = join(&hub, "p", &x, 4);
        assert_eq!(switched.left.unwrap().targets.changes.deltas, vec![delta("s", 1, "p", None)]);
        assert_eq!(switched.targets.changes.deltas, vec![delta("s", 1, "p", Some(WhisperKind::Announce))]);
        // The same channel again is a new session too.
        let rejoined = join(&hub, "p", &x, 5);
        assert_eq!(rejoined.left.unwrap().targets.changes.deltas, vec![delta("s", 1, "p", None)]);
        assert_eq!(rejoined.targets.changes.deltas, vec![delta("s", 1, "p", Some(WhisperKind::Announce))]);
        // A block applies to the direct kind only.
        assert!(hub.set_block("p", "s", true).msgs.is_empty(), "announced, not direct");
        let back = join(&hub, "p", &y, 6);
        assert_eq!(back.left.unwrap().targets.changes.deltas, vec![delta("s", 1, "p", None)]);
        assert!(back.targets.changes.is_empty(), "blocked as a direct recipient");
        assert_eq!(hub.set_block("p", "s", false).changes.deltas, vec![delta("s", 1, "p", Some(WhisperKind::Direct))]);
        hub.load_blocks(vec![("p".into(), "s".into())]);
        hub.forget_blocks("p");
        assert!(hub.in_target("s", 1, "p"));
        // A deleted channel takes its occupants out of every target.
        join(&hub, "a", &x, 7);
        let (_, gone) = hub.drop_channel("x");
        assert_eq!(gone.changes.deltas, vec![delta("s", 1, "a", None)]);
        // The sender's own switch ends its lists: the client announces them again.
        let moved = join_as(&hub, "s", &y, 8, WHISPER);
        assert_eq!(moved.left.unwrap().targets.changes.deltas, vec![delta("s", 1, "p", None)]);
        assert!(moved.targets.changes.is_empty());
        assert!(hub.target_snapshot("s", 1).is_none());
    }

    /// Each message as "to: what about-user/sid-byte on|off [+remote]".
    fn brief(news: &TargetNews) -> Vec<String> {
        let m = |m: &VoiceTargetMember, on: bool| {
            format!("{}/{} {}{}", m.user_id, &m.sid[..2], if on { "on" } else { "off" }, if m.remote.is_some() { " +remote" } else { "" })
        };
        news.msgs
            .iter()
            .map(|(to, msg)| match msg {
                ServerMsg::VoiceTarget { req, slot, members, dropped } => {
                    let who: Vec<String> = members.iter().map(|x| m(x, true)).collect();
                    format!("{to}: target {slot} req={req:?} [{}] dropped={dropped:?}", who.join(", "))
                }
                ServerMsg::VoiceTargetPeer { slot, member, on } => format!("{to}: peer {slot} {}", m(member, *on)),
                ServerMsg::VoiceSource { slot, from, on } => format!("{to}: source {slot} {}", m(from, *on)),
                ServerMsg::VoiceTargetDropped { slot, dropped } => format!("{to}: dropped {slot} {dropped:?}"),
                other => panic!("not a target message: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn target_messages_name_the_session_and_carry_the_remote_once() {
        let hub = VoiceHub::new(100, 9000);
        let (home, x, y) = (chan("home", false), chan("x", false), chan("y", false));
        join_as(&hub, "s", &home, 1, WHISPER);
        join(&hub, "a", &x, 2);
        // The sender's view is the reply; the recipient hears of its source.
        let set = hub.set_list("s", 1, list(&["x"], &[])).unwrap();
        assert_eq!(set.members.len(), 1);
        assert!(set.members[0].remote.is_some());
        assert_eq!(brief(&set.news), ["a: source 1 s/01 on +remote"]);
        // A new recipient: both ends are told, each with the other's keys.
        assert_eq!(brief(&join(&hub, "b", &x, 3).targets), ["s: peer 1 b/03 on +remote", "b: source 1 s/01 on +remote"]);
        // A recipient that left: the sender learns which session; the leaver nothing.
        assert_eq!(brief(&hub.leave("a").unwrap().targets), ["s: peer 1 a/02 off"]);
        // A switch names the old session, though the user has a new one by now.
        let switched = join(&hub, "b", &y, 4);
        assert_eq!(brief(&switched.left.unwrap().targets), ["s: peer 1 b/03 off"]);
        assert!(switched.targets.msgs.is_empty());
        // Back in: a new session, so the remote is sent again; the sender's is known... to the old session only.
        assert_eq!(brief(&join(&hub, "b", &x, 5).targets), ["s: peer 1 b/05 on +remote", "b: source 1 s/01 on +remote"]);
        // Replacing the list tells only the recipients; the reply is the whole target.
        let set = hub.set_list("s", 1, list(&["x"], &["b"])).unwrap();
        assert!(set.news.msgs.is_empty(), "same recipient, same kind");
        let set = hub.set_list("s", 1, list(&[], &["b"])).unwrap();
        assert_eq!(brief(&set.news), ["b: source 1 s/01 on"], "the kind changed: told again, without the keys");
        assert_eq!(set.members[0].kind, WhisperKind::Direct);
        // The sender leaves: its recipients learn that the source is gone.
        assert_eq!(brief(&hub.leave("s").unwrap().targets), ["b: source 1 s/01 off"]);
    }

    #[test]
    fn a_new_commander_gets_its_circle_whole() {
        let hub = VoiceHub::new(100, 9000);
        join(&hub, "a", &chan("h1", false), 1);
        join(&hub, "b", &chan("h2", false), 2);
        assert_eq!(brief(&hub.set_commander("o", "a", true).unwrap().targets), ["a: target 9 req=None [] dropped=[]"]);
        assert_eq!(
            brief(&hub.set_commander("o", "b", true).unwrap().targets),
            ["b: target 9 req=None [a/01 on +remote] dropped=[]", "a: peer 9 b/02 on +remote", "b: source 9 a/01 on", "a: source 9 b/02 on"]
        );
        // The status ends: both ends hear it, nobody gets a new circle.
        assert_eq!(
            brief(&hub.set_commander("b", "b", false).unwrap().targets),
            ["a: peer 9 b/02 off", "b: source 9 a/01 off", "b: peer 9 a/01 off", "a: source 9 b/02 off"]
        );
        // A deleted channel takes its commander out of the others' circle.
        let _ = hub.set_commander("o", "b", true).unwrap();
        let (_, news) = hub.drop_channel("h2");
        assert_eq!(brief(&news), ["a: source 9 b/02 off", "a: peer 9 b/02 off"], "its circle ended, and it left the other one");
    }

    #[test]
    fn a_leaving_commander_leaves_every_circle() {
        let hub = VoiceHub::new(100, 9000);
        join(&hub, "a", &chan("h1", false), 1);
        join(&hub, "b", &chan("h2", false), 2);
        join(&hub, "c", &chan("h3", false), 3);
        for u in ["a", "b", "c"] {
            let _ = hub.set_commander("o", u, true).unwrap();
        }
        let left = hub.leave("a").unwrap();
        assert!(left.was_commander);
        let mut deltas = left.targets.changes.deltas;
        deltas.sort_by(|x, y| (&x.sender, &x.user).cmp(&(&y.sender, &y.user)));
        assert_eq!(deltas, vec![delta("a", 9, "b", None), delta("a", 9, "c", None), delta("b", 9, "a", None), delta("c", 9, "a", None)]);
        assert!(hub.target_snapshot("a", 9).is_none());
        assert_eq!(hub.target_snapshot("b", 9).unwrap().0.len(), 1);
        // A reset room does the same for its commander.
        hub.set_gen("h2", u16::MAX);
        match hub.mode_changed("h2", true).or_else(|| hub.mode_changed("h2", false)) {
            Some(Renewal::Reset { removed, targets }) => {
                assert_eq!(removed, vec!["b".to_string()]);
                assert!(targets.changes.deltas.contains(&delta("c", 9, "b", None)) && targets.changes.deltas.contains(&delta("b", 9, "c", None)));
            }
            _ => panic!("expected a reset"),
        }
    }

    fn secret_of(r: Option<Renewal>) -> (VoiceSecretInfo, Vec<Id>) {
        match r {
            Some(Renewal::Secret { secret, occupants }) => (secret, occupants),
            Some(Renewal::Reset { .. }) => panic!("unexpected reset"),
            None => panic!("no renewal"),
        }
    }

    #[test]
    fn indices_are_unique_across_rooms() {
        let hub = VoiceHub::new(100, 9000);
        let (h1, h2) = (chan("h1", false), chan("h2", true));
        let a = join(&hub, "a", &h1, 1);
        let b = join(&hub, "b", &h2, 2);
        let c = join(&hub, "c", &h1, 3);
        let d = join(&hub, "d", &h2, 4);
        let mut all = vec![a.me.index, b.me.index, c.me.index, d.me.index];
        assert_eq!(a.session.index, a.me.index);
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 4, "one number per voice session on the whole server");
        // Peers are listed in index order.
        let e = join(&hub, "e", &h1, 5);
        let idx: Vec<u16> = e.peers.iter().map(|p| p.index).collect();
        assert_eq!(idx, vec![a.me.index, c.me.index]);
        assert!(idx.is_sorted());
    }

    #[test]
    fn a_released_index_is_quarantined() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        let a = join(&hub, "a", &ch, 1).me.index;
        let b = join(&hub, "b", &ch, 2).me.index;
        hub.leave("b").unwrap();
        // Fresh numbers first: the gap is not filled.
        let c = join(&hub, "c", &ch, 3).me.index;
        assert!(c != a && c != b);
        // The space is used up: only the released index is left, and it is quarantined.
        hub.set_next_index(u32::from(u16::MAX) + 1);
        assert_eq!(hub.join("d", &ch, SPEAK, sid(4), "kem".into(), "sig".into(), q()).err(), Some(ERR_LIMIT));
        hub.backdate_released_indices(INDEX_QUARANTINE);
        assert_eq!(join(&hub, "d", &ch, 4).me.index, b, "after the quarantine it comes back");
    }

    #[test]
    fn index_space_exhausted_refuses_the_join() {
        let hub = VoiceHub::new(100, 9000);
        let (h1, h2) = (chan("h1", false), chan("h2", false));
        let a = join(&hub, "a", &h1, 1);
        join(&hub, "b", &h1, 2);
        hub.set_next_index(u32::from(u16::MAX) + 1);
        // A newcomer and a switch are both refused, and the refused switch
        // leaves the old session exactly as it was.
        assert_eq!(hub.join("c", &h1, SPEAK, sid(3), "kem".into(), "sig".into(), q()).err(), Some(ERR_LIMIT));
        assert_eq!(hub.join("a", &h2, SPEAK, sid(4), "kem".into(), "sig".into(), q()).err(), Some(ERR_LIMIT));
        assert_eq!(hub.channel_of("a").as_deref(), Some("h1"));
        assert_eq!(hub.session(&sid(1)).unwrap().index, a.me.index);
        assert!(hub.session(&sid(4)).is_none());
        assert_eq!(hub.occupant_ids("h1").len(), 2);
    }

    #[test]
    fn a_switch_gets_a_new_index() {
        let hub = VoiceHub::new(100, 9000);
        let first = join(&hub, "a", &chan("h1", false), 1).me.index;
        let second = join(&hub, "a", &chan("h2", false), 2).me.index;
        let back = join(&hub, "a", &chan("h1", false), 3).me.index;
        assert!(first != second && second != back && first != back, "a new voice session never reuses a live number");
    }

    #[test]
    fn the_last_index_is_handed_out_once() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        hub.set_next_index(u32::from(u16::MAX));
        assert_eq!(join(&hub, "a", &ch, 1).me.index, u16::MAX);
        assert_eq!(hub.join("b", &ch, SPEAK, sid(2), "kem".into(), "sig".into(), q()).err(), Some(ERR_LIMIT));
    }

    #[test]
    fn whisper_frames_reach_only_their_listeners_in_the_tick() {
        let hub = VoiceHub::new(100, 9000);
        let (h1, h2) = (chan("h1", false), chan("h2", false));
        let a = join(&hub, "a", &h1, 1).me.index;
        let b = join(&hub, "b", &h1, 2).me.index;
        let c = join(&hub, "c", &h2, 3).me.index;
        assert!(hub.take_tick().is_empty());
        hub.inject_whisper(&["b", "c"], a, 3, vec![1, 2, 3]);
        let tick = hub.take_tick();
        assert_eq!(tick.whispers.len(), 1);
        assert_eq!((tick.whispers[0].index, tick.whispers[0].slot), (a, 3));
        // No room frames: only the two addressed listeners appear, one per room.
        let mut got: Vec<(u16, Vec<u32>)> = tick.rooms.iter().flat_map(|r| r.listeners.iter().map(|l| (l.index, l.whispers.clone()))).collect();
        got.sort();
        let mut want = vec![(b, vec![0]), (c, vec![0])];
        want.sort();
        assert_eq!(got, want);
        assert!(tick.rooms.iter().all(|r| r.frames.is_empty()));
        assert!(hub.take_tick().is_empty(), "taken once");
        // A listener that left before the tick takes its pending frames along.
        hub.inject_whisper(&["c"], a, 3, vec![4]);
        hub.leave("c").unwrap();
        assert!(hub.take_tick().is_empty());
    }

    #[test]
    fn sid_collision_is_refused() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        join(&hub, "a", &ch, 1);
        assert_eq!(hub.join("b", &ch, SPEAK, sid(1), "k".into(), "s".into(), q()).err(), Some(ERR_INVALID));
        assert_eq!(hub.join("b", &chan("other", false), SPEAK, sid(1), "k".into(), "s".into(), q()).err(), Some(ERR_INVALID));
        assert_eq!(hub.join("a", &ch, SPEAK, sid(1), "k".into(), "s".into(), q()).err(), Some(ERR_INVALID), "no reuse of one's own sid");
        assert_eq!(hub.channel_of("a").as_deref(), Some("h"), "a refused join changes nothing");
        assert!(hub.channel_of("b").is_none());
        // Once the session is gone the sid is free again (the server only refuses live collisions).
        hub.leave("a").unwrap();
        assert!(hub.session(&sid(1)).is_none());
        join(&hub, "b", &ch, 1);
    }

    #[test]
    fn rotate_due_fires_once_per_burst_of_leaves() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        let first = join(&hub, "a", &ch, 1).secret.unwrap();
        assert_eq!(first.epoch, epoch(1, 0));
        join(&hub, "b", &ch, 2);
        join(&hub, "c", &ch, 3);
        join(&hub, "d", &ch, 4);
        let t0 = Instant::now();
        hub.leave("b").unwrap();
        hub.leave("c").unwrap();
        assert!(!hub.any_rotation_due(t0));
        assert!(hub.rotate_due(t0).is_empty(), "not before the debounce");
        let later = t0 + ROTATE_AFTER_LEAVE + Duration::from_millis(500);
        assert!(hub.any_rotation_due(later));
        let mut rotated = hub.rotate_due(later);
        assert_eq!(rotated.len(), 1, "one rotation for the burst");
        let (id, renewal) = rotated.remove(0);
        assert_eq!(id, "h");
        let (secret, occupants) = secret_of(Some(renewal));
        assert_eq!(secret.epoch, epoch(2, 0));
        assert_ne!(secret.secret, first.secret);
        assert_eq!(occupants, vec!["a".to_string(), "d".to_string()]);
        assert!(!hub.any_rotation_due(later + Duration::from_secs(10)));
        assert!(hub.rotate_due(later + Duration::from_secs(10)).is_empty(), "and only one");
    }

    #[test]
    fn e2e_rooms_have_no_secret_and_never_rotate() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", true);
        assert!(join(&hub, "a", &ch, 1).secret.is_none());
        join(&hub, "b", &ch, 2);
        hub.leave("b").unwrap();
        assert!(hub.rotate_due(Instant::now() + Duration::from_secs(60)).is_empty());
        // Turning e2e off issues a secret; turning it on again drops it.
        assert!(!hub.any_rotation_due(Instant::now() + Duration::from_secs(60)));
        let (s, occupants) = secret_of(hub.mode_changed("h", false));
        assert_eq!(s.epoch, epoch(1, 0));
        assert_eq!(occupants, vec!["a".to_string()]);
        assert!(hub.mode_changed("h", false).is_none(), "no change, no secret");
        assert!(hub.mode_changed("h", true).is_none());
        assert!(join(&hub, "c", &ch, 3).secret.is_none());
        let (s2, _) = secret_of(hub.mode_changed("h", false));
        assert!(s2.epoch > s.epoch, "generations never go back while the room lives");
    }

    #[test]
    fn an_exhausted_generation_resets_the_room_instead_of_reusing_an_epoch() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        join(&hub, "a", &ch, 1);
        join(&hub, "b", &ch, 2);
        join(&hub, "c", &ch, 3);
        // One step below the limit: the rotation still works.
        hub.set_gen("h", u16::MAX - 1);
        hub.leave("c").unwrap();
        let later = Instant::now() + ROTATE_AFTER_LEAVE + Duration::from_secs(1);
        let mut rotated = hub.rotate_due(later);
        let (secret, _) = secret_of(Some(rotated.remove(0).1));
        assert_eq!(secret.epoch, epoch(u16::MAX, 0));
        // At the limit: everyone is taken out and the room is gone.
        hub.leave("b").unwrap();
        let mut rotated = hub.rotate_due(later + Duration::from_secs(10));
        assert_eq!(rotated.len(), 1);
        match rotated.remove(0) {
            (id, Renewal::Reset { removed, .. }) => {
                assert_eq!(id, "h");
                assert_eq!(removed, vec!["a".to_string()]);
            }
            _ => panic!("expected a reset"),
        }
        assert!(hub.channel_of("a").is_none());
        assert!(hub.session(&sid(1)).is_none());
        assert!(hub.states().is_empty());
        // The next join starts a fresh room at generation 1.
        assert_eq!(join(&hub, "a", &ch, 4).secret.unwrap().epoch, epoch(1, 0));
        // Turning e2e off at the limit resets as well.
        let e = chan("e", true);
        join(&hub, "x", &e, 5);
        hub.set_gen("e", u16::MAX);
        assert!(matches!(hub.mode_changed("e", false), Some(Renewal::Reset { removed, .. }) if removed == vec!["x".to_string()]));
        assert!(hub.channel_of("x").is_none());
    }

    #[test]
    fn a_full_channel_refuses_but_a_member_may_rejoin_it() {
        let hub = VoiceHub::new(2, 9000);
        let ch = chan("h", false);
        join(&hub, "a", &ch, 1);
        join(&hub, "b", &ch, 2);
        assert_eq!(hub.join("c", &ch, SPEAK, sid(3), "k".into(), "s".into(), q()).err(), Some(ERR_CHANNEL_FULL));
        let again = join(&hub, "a", &ch, 4);
        let left = again.left.expect("the old session ended");
        assert_eq!(left.remaining, vec!["b".to_string()]);
        assert!(hub.session(&sid(1)).is_none(), "the old session is gone");
    }

    #[test]
    fn switching_reports_the_old_channel_and_keys_are_fresh() {
        let hub = VoiceHub::new(100, 9000);
        let a1 = join(&hub, "a", &chan("h1", false), 1);
        join(&hub, "b", &chan("h1", false), 2);
        let a2 = join(&hub, "a", &chan("h2", false), 3);
        let left = a2.left.expect("left h1");
        assert_eq!(left.channel_id, "h1");
        assert_eq!(left.remaining, vec!["b".to_string()]);
        assert!(a2.peers.is_empty());
        assert_ne!(a1.session.key_c2s, a2.session.key_c2s);
        assert_ne!(a2.session.key_c2s, a2.session.key_s2c, "one key per direction");
        let s = hub.session(&sid(3)).unwrap();
        assert_eq!((s.user_id.as_str(), s.channel_id.as_str(), s.index), ("a", "h2", a2.session.index));
        assert_ne!(a1.session.index, a2.session.index, "a switch is a new voice session");
        assert_eq!(B64.encode(s.key_c2s.as_slice()), a2.session.key_c2s);
        assert_eq!(a2.session.udp_port, 9000);
        assert_eq!(a2.session.sid, "0303030303030303");
    }

    #[test]
    fn drop_channel_removes_everyone_and_their_sessions() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        join(&hub, "a", &ch, 1);
        join(&hub, "b", &ch, 2);
        join(&hub, "c", &chan("other", false), 3);
        let (mut gone, _) = hub.drop_channel("h");
        gone.sort();
        assert_eq!(gone, vec!["a".to_string(), "b".to_string()]);
        assert!(hub.session(&sid(1)).is_none());
        assert!(hub.channel_of("a").is_none());
        assert_eq!(hub.states().len(), 1);
        assert!(hub.leave("a").is_none());
    }

    #[test]
    fn peers_among_reports_mode_and_channel() {
        let hub = VoiceHub::new(100, 9000);
        join(&hub, "a", &chan("h", true), 1);
        join(&hub, "b", &chan("h", true), 2);
        join(&hub, "c", &chan("x", false), 3);
        assert_eq!(hub.peers_among("a", &["b", "c", "a", "nobody"]), Some((true, vec![true, false, false, false])));
        assert_eq!(hub.peers_among("c", &["a"]), Some((false, vec![false])));
        assert_eq!(hub.peers_among("nobody", &["a"]), None);
    }

    #[test]
    fn state_and_speak_flags() {
        let hub = VoiceHub::new(100, 9000);
        join(&hub, "a", &chan("h", false), 1);
        let st = hub.set_state("a", true, false).unwrap();
        assert_eq!(st, VoiceStateInfo { user_id: "a".into(), channel_id: "h".into(), muted: true, deafened: false, commander: false, server_muted: false });
        assert_eq!(hub.states(), vec![st]);
        assert!(hub.set_state("b", true, true).is_none());
        hub.set_perms("a", Perms { speak: false, ..SPEAK });
        assert!(!hub.session(&sid(1)).unwrap().can_speak);
    }
}
