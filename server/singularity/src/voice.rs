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

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rand::RngCore;
use singularity_protocol::voice::{epoch, parse_body, Body, TARGET_CHANNEL};
use singularity_protocol::{
    Channel, ChannelKind, Id, VoicePeerInfo, VoiceSecretInfo, VoiceSession, VoiceStateInfo, ERR_CHANNEL_FULL, ERR_INVALID, ERR_LIMIT,
};
use zeroize::Zeroizing;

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

/// A 32-byte key, wiped on drop.
pub type Key = Zeroizing<[u8; 32]>;

fn random_key() -> Key {
    let mut k = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng.fill_bytes(&mut *k);
    k
}

/// One person in a voice channel. No `Debug`: it carries the session keys.
#[derive(Clone)]
pub struct Occupant {
    pub user_id: Id,
    pub index: u16,
    pub sid: [u8; 8],
    pub can_speak: bool,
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
    pub left: Option<LeaveOutcome>,
}

/// What a secret renewal (rotation, or E2E turned off) did to a room.
pub enum Renewal {
    /// A fresh secret one generation up, for these occupants.
    Secret { secret: VoiceSecretInfo, occupants: Vec<Id> },
    /// The generation could not advance: the room was dropped and these
    /// users are out of voice. An epoch is never reused with another secret.
    Reset { removed: Vec<Id> },
}

pub struct LeaveOutcome {
    pub channel_id: Id,
    pub remaining: Vec<Id>,
}

struct Seat {
    channel_id: Id,
    occ: Occupant,
    media: Media,
    /// Whisper frames of the running tick addressed to this listener:
    /// positions in `Inner::whispers`.
    whispers: Vec<u32>,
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
    fn new(e2e: bool) -> Self {
        let mut r =
            Room { e2e, seats: BTreeMap::new(), gen: 0, secret: None, rotate_at: None, mode_since: None, frames: VecDeque::new(), whisper_pending: false };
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
}

impl Inner {
    /// Queues a `Frame` body from `user_id` for the next tick if every
    /// routing rule allows it; true if it was queued.
    fn route(&mut self, user_id: &str, body: Vec<u8>, now: Instant) -> bool {
        let Inner { seats, rooms, .. } = self;
        let Some(seat) = seats.get_mut(user_id) else { return false };
        let Some(room) = rooms.get_mut(&seat.channel_id) else { return false };
        let Some(Body::Frame { target, inner }) = parse_body(&body) else { return false };
        let in_grace = room.mode_since.is_some_and(|t| now.saturating_duration_since(t) < MODE_GRACE);
        if !seat.occ.can_speak || target != TARGET_CHANNEL || (inner.e2e != room.e2e && !in_grace) {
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
        true
    }

    fn leave(&mut self, user_id: &str, now: Instant) -> Option<LeaveOutcome> {
        let seat = self.seats.remove(user_id)?;
        self.sids.remove(&seat.occ.sid);
        self.indices.release(seat.occ.index, now);
        seat.media.ws.reset(0);
        let mut remaining = Vec::new();
        if let Some(room) = self.rooms.get_mut(&seat.channel_id) {
            room.seats.remove(&seat.occ.index);
            if room.seats.is_empty() {
                self.rooms.remove(&seat.channel_id);
            } else {
                if room.secret.is_some() && room.rotate_at.is_none() {
                    room.rotate_at = Some(now + ROTATE_AFTER_LEAVE);
                }
                remaining = room.seats.values().cloned().collect();
            }
        }
        Some(LeaveOutcome { channel_id: seat.channel_id, remaining })
    }

    /// Removes the room and everyone in it; returns who was in it.
    fn drop_room(&mut self, channel_id: &str) -> Vec<Id> {
        let Some(room) = self.rooms.remove(channel_id) else { return Vec::new() };
        let users: Vec<Id> = room.seats.into_values().collect();
        let now = Instant::now();
        for u in &users {
            if let Some(seat) = self.seats.remove(u) {
                self.sids.remove(&seat.occ.sid);
                self.indices.release(seat.occ.index, now);
                seat.media.ws.reset(0);
            }
        }
        users
    }

    /// Renews the room's secret, or drops the room when its generation is exhausted.
    fn renew(&mut self, channel_id: &str) -> Option<Renewal> {
        let room = self.rooms.get_mut(channel_id)?;
        if room.renew() {
            let secret = room.secret_info()?;
            Some(Renewal::Secret { secret, occupants: room.seats.values().cloned().collect() })
        } else {
            Some(Renewal::Reset { removed: self.drop_room(channel_id) })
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

    fn state_of(&self, seat: &Seat) -> VoiceStateInfo {
        VoiceStateInfo {
            user_id: seat.occ.user_id.clone(),
            channel_id: seat.channel_id.clone(),
            muted: seat.occ.muted,
            deafened: seat.occ.deafened,
            commander: false,
        }
    }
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
        VoiceHub {
            inner: Arc::default(),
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
        can_speak: bool,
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
        let room = rooms.entry(channel.id.clone()).or_insert_with(|| Room::new(channel.e2e));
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
            can_speak,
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
        seats.insert(user_id.to_string(), Seat { channel_id: channel.id.clone(), occ, media, whispers: Vec::new() });
        sids.insert(sid, user_id.to_string());
        let out = JoinOutcome { session, peers, secret, me, left };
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

    pub fn set_can_speak(&self, user_id: &str, can: bool) {
        if let Some(seat) = self.lock().seats.get_mut(user_id) {
            seat.occ.can_speak = can;
        }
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

    /// Removes everyone from the channel (it was deleted); returns who was in it.
    pub fn drop_channel(&self, channel_id: &str) -> Vec<Id> {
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
            body.drain(..FRAME_HEAD);
            let mut r = self.shared.recorded.lock().unwrap();
            if r.frames.len() >= TAP_KEEP {
                r.frames.pop_front();
            }
            r.frames.push_back(TappedFrame { channel_id, speaker: speaker.to_string(), inner: body });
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

    fn chan(id: &str, e2e: bool) -> Channel {
        Channel { id: id.into(), category_id: "c".into(), kind: ChannelKind::Voice, name: id.into(), position: 0, e2e }
    }

    fn sid(n: u8) -> [u8; 8] {
        [n; 8]
    }

    fn join(hub: &VoiceHub, user: &str, ch: &Channel, s: u8) -> JoinOutcome {
        hub.join(user, ch, true, sid(s), "kem".into(), "sig".into(), q()).unwrap()
    }

    fn q() -> Arc<VoiceQueue> {
        Arc::new(VoiceQueue::default())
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
        assert_eq!(hub.join("d", &ch, true, sid(4), "kem".into(), "sig".into(), q()).err(), Some(ERR_LIMIT));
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
        assert_eq!(hub.join("c", &h1, true, sid(3), "kem".into(), "sig".into(), q()).err(), Some(ERR_LIMIT));
        assert_eq!(hub.join("a", &h2, true, sid(4), "kem".into(), "sig".into(), q()).err(), Some(ERR_LIMIT));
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
        assert_eq!(hub.join("b", &ch, true, sid(2), "kem".into(), "sig".into(), q()).err(), Some(ERR_LIMIT));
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
        assert_eq!(hub.join("b", &ch, true, sid(1), "k".into(), "s".into(), q()).err(), Some(ERR_INVALID));
        assert_eq!(hub.join("b", &chan("other", false), true, sid(1), "k".into(), "s".into(), q()).err(), Some(ERR_INVALID));
        assert_eq!(hub.join("a", &ch, true, sid(1), "k".into(), "s".into(), q()).err(), Some(ERR_INVALID), "no reuse of one's own sid");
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
            (id, Renewal::Reset { removed }) => {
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
        assert!(matches!(hub.mode_changed("e", false), Some(Renewal::Reset { removed }) if removed == vec!["x".to_string()]));
        assert!(hub.channel_of("x").is_none());
    }

    #[test]
    fn a_full_channel_refuses_but_a_member_may_rejoin_it() {
        let hub = VoiceHub::new(2, 9000);
        let ch = chan("h", false);
        join(&hub, "a", &ch, 1);
        join(&hub, "b", &ch, 2);
        assert_eq!(hub.join("c", &ch, true, sid(3), "k".into(), "s".into(), q()).err(), Some(ERR_CHANNEL_FULL));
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
        let mut gone = hub.drop_channel("h");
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
        assert_eq!(st, VoiceStateInfo { user_id: "a".into(), channel_id: "h".into(), muted: true, deafened: false, commander: false });
        assert_eq!(hub.states(), vec![st]);
        assert!(hub.set_state("b", true, true).is_none());
        hub.set_can_speak("a", false);
        assert!(!hub.session(&sid(1)).unwrap().can_speak);
    }
}
