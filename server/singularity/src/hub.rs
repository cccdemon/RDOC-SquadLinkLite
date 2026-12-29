//! In-memory registry of authenticated connections: one per user.
//!
//! Every method takes the lock briefly and never across an `.await`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use singularity_protocol::{Member, ServerMsg, Snapshot, ERR_LEFT};
use tokio::sync::{mpsc, Notify};

/// Identifies one connection, so a superseded connection's cleanup cannot
/// remove its successor.
pub type ConnId = u64;

/// How many replies and events may wait for one connection's socket. Far
/// above anything a reading client builds up (a mass rejoin of a full
/// server included); a connection that falls this far behind is closed and
/// gets a fresh snapshot when it reconnects.
pub const CONN_QUEUE_MAX: usize = 8192;

struct Backlog {
    max: usize,
    queued: AtomicUsize,
    over: AtomicBool,
    wake: Notify,
}

/// The sending side of a connection's queue of replies and events. Sending
/// never waits (it happens under the hub lock): when the queue is full the
/// connection is marked overflowed, which its task notices and closes on,
/// and everything sent from then on is dropped.
#[derive(Clone)]
pub struct Outbox {
    tx: mpsc::UnboundedSender<ServerMsg>,
    backlog: Arc<Backlog>,
}

/// The receiving side, owned by the connection's task.
pub struct Inbox {
    rx: mpsc::UnboundedReceiver<ServerMsg>,
    backlog: Arc<Backlog>,
}

/// Resolves when a connection's queue has overflowed. One waiter at a time.
pub struct Overflow(Arc<Backlog>);

impl Overflow {
    pub async fn overflowed(&self) {
        while !self.0.over.load(Ordering::Acquire) {
            self.0.wake.notified().await;
        }
    }
}

/// A connection's queue holding at most `max` messages.
pub fn outbox(max: usize) -> (Outbox, Inbox) {
    let (tx, rx) = mpsc::unbounded_channel();
    let backlog = Arc::new(Backlog { max, queued: AtomicUsize::new(0), over: AtomicBool::new(false), wake: Notify::new() });
    (Outbox { tx, backlog: backlog.clone() }, Inbox { rx, backlog })
}

impl Outbox {
    /// Queues `msg`; false if it was dropped (overflowed, or the connection
    /// is gone).
    pub fn send(&self, msg: ServerMsg) -> bool {
        let b = &self.backlog;
        if b.over.load(Ordering::Acquire) {
            return false;
        }
        if b.queued.fetch_add(1, Ordering::AcqRel) >= b.max {
            b.queued.fetch_sub(1, Ordering::AcqRel);
            b.over.store(true, Ordering::Release);
            b.wake.notify_one();
            return false;
        }
        if self.tx.send(msg).is_err() {
            b.queued.fetch_sub(1, Ordering::AcqRel);
            return false;
        }
        true
    }
}

impl Inbox {
    pub async fn recv(&mut self) -> Option<ServerMsg> {
        let msg = self.rx.recv().await;
        if msg.is_some() {
            self.backlog.queued.fetch_sub(1, Ordering::AcqRel);
        }
        msg
    }

    pub fn try_recv(&mut self) -> Result<ServerMsg, mpsc::error::TryRecvError> {
        let msg = self.rx.try_recv();
        if msg.is_ok() {
            self.backlog.queued.fetch_sub(1, Ordering::AcqRel);
        }
        msg
    }

    /// Whether the queue overflowed: the connection must be closed.
    pub fn is_over(&self) -> bool {
        self.backlog.over.load(Ordering::Acquire)
    }

    /// A handle to wait for the overflow while the inbox itself is read.
    pub fn overflow(&self) -> Overflow {
        Overflow(self.backlog.clone())
    }

    /// Messages waiting right now.
    #[cfg(test)]
    pub fn queued(&self) -> usize {
        self.backlog.queued.load(Ordering::Acquire)
    }
}

type Tx = Outbox;

struct Entry {
    id: ConnId,
    tx: Tx,
    /// The others have been told this user is online. Carried over on a
    /// supersede, so exactly one connection per stay owes the announcement.
    announced: bool,
    /// The address this connection came from, once its task has said so.
    ip: Option<String>,
    /// The member waits for its admission: it gets nothing that is meant
    /// for everyone (no broadcast, no other member's arrival, departure or
    /// presence), only what is sent to it alone and its own
    /// `MemberUpserted`.
    pending: bool,
}

#[derive(Default)]
struct Inner {
    next: ConnId,
    conns: HashMap<String, Entry>,
}

impl Inner {
    fn online(&self, user_id: &str) -> bool {
        self.conns.get(user_id).is_some_and(|e| e.announced)
    }

    /// To every admitted connection but `user_id`'s.
    fn send_except(&self, user_id: &str, msg: &ServerMsg) {
        for (uid, e) in &self.conns {
            if uid != user_id && !e.pending {
                e.tx.send(msg.clone());
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct Hub {
    inner: Arc<Mutex<Inner>>,
}

impl Hub {
    pub fn new() -> Self {
        Self::default()
    }

    /// The presence other members are told about: an entry exists AND its
    /// arrival has been announced. The single definition of "online" for
    /// everything reported to others (events and snapshots).
    pub fn is_online(&self, user_id: &str) -> bool {
        self.inner.lock().unwrap().online(user_id)
    }

    /// Whether any connection is attached for the user, announced or not.
    pub fn is_attached(&self, user_id: &str) -> bool {
        self.inner.lock().unwrap().conns.contains_key(user_id)
    }

    /// Whether `id` is the user's current connection (attached and not superseded).
    pub fn is_current(&self, user_id: &str, id: ConnId) -> bool {
        self.inner.lock().unwrap().conns.get(user_id).is_some_and(|e| e.id == id)
    }

    /// Registers a connection; returns the previous connection's kill handle if one existed.
    /// Nothing is announced here: the new connection calls [`Hub::announce`]
    /// after its Welcome, so it never sees an event before its Welcome.
    #[cfg(test)]
    pub fn attach(&self, user_id: &str, tx: Tx) -> (ConnId, Option<Tx>) {
        self.attach_as(user_id, tx, false)
    }

    /// Like `attach`, but the connection starts as waiting
    /// ([`Hub::set_pending`]): it receives nothing meant for everyone
    /// until the job that reads its snapshot has set the mark from the
    /// database. A connection never gets an event about others before it
    /// is known to be admitted.
    pub fn attach_held(&self, user_id: &str, tx: Tx) -> (ConnId, Option<Tx>) {
        self.attach_as(user_id, tx, true)
    }

    fn attach_as(&self, user_id: &str, tx: Tx, pending: bool) -> (ConnId, Option<Tx>) {
        let mut g = self.inner.lock().unwrap();
        g.next += 1;
        let id = g.next;
        let announced = g.conns.get(user_id).is_some_and(|e| e.announced);
        let old = g.conns.insert(user_id.to_string(), Entry { id, tx, announced, ip: None, pending }).map(|e| e.tx);
        (id, old)
    }

    /// Marks the user's connection as waiting for its admission (`on`) or
    /// as admitted.
    pub fn set_pending(&self, user_id: &str, on: bool) {
        if let Some(e) = self.inner.lock().unwrap().conns.get_mut(user_id) {
            e.pending = on;
        }
    }

    /// Lets the waiting member in and queues its `snapshot`, under one
    /// lock: `online` of every member in it is read here (the member
    /// itself counts as online in its own view), and the mark is cleared
    /// in the same step. So nothing the hub sends can fall between them:
    /// what was sent before is reflected in the snapshot, what is sent
    /// after is queued behind it. False if the member is not connected.
    pub fn admit_with(&self, user_id: &str, mut snapshot: Snapshot) -> bool {
        let mut g = self.inner.lock().unwrap();
        if !g.conns.contains_key(user_id) {
            return false;
        }
        for m in &mut snapshot.members {
            m.online = m.user_id == user_id || g.online(&m.user_id);
        }
        let Some(e) = g.conns.get_mut(user_id) else { return false };
        e.pending = false;
        e.tx.send(ServerMsg::Snapshot { snapshot });
        true
    }

    /// Whether the user's connection waits for its admission; false when
    /// it is not connected.
    pub fn is_pending(&self, user_id: &str) -> bool {
        self.inner.lock().unwrap().conns.get(user_id).is_some_and(|e| e.pending)
    }

    /// Notes the address connection `id` came from, if it is still current.
    pub fn set_ip(&self, user_id: &str, id: ConnId, ip: &str) {
        if let Some(e) = self.inner.lock().unwrap().conns.get_mut(user_id).filter(|e| e.id == id) {
            e.ip = Some(ip.to_string());
        }
    }

    /// The address the user is connected from right now; `None` when it is
    /// not connected. Nothing is kept once the connection is gone.
    pub fn ip_of(&self, user_id: &str) -> Option<String> {
        self.inner.lock().unwrap().conns.get(user_id).and_then(|e| e.ip.clone())
    }

    /// Sends `msg` to everyone else if `id` is still the current connection
    /// and the user's arrival has not been announced yet; returns whether it did.
    pub fn announce(&self, user_id: &str, id: ConnId, msg: &ServerMsg) -> bool {
        let mut g = self.inner.lock().unwrap();
        match g.conns.get_mut(user_id) {
            Some(e) if e.id == id && !e.announced => e.announced = true,
            _ => return false,
        }
        g.send_except(user_id, msg);
        true
    }

    /// Tells everyone else about a newly registered member, under one lock.
    /// If `id` is current and unannounced this is the user's arrival: sent
    /// with `online: true` and the entry is marked announced (returns true).
    /// Otherwise it is [`Hub::upsert_member`] (returns false).
    pub fn announce_member(&self, id: ConnId, mut member: Member) -> bool {
        let mut g = self.inner.lock().unwrap();
        let arrival = match g.conns.get_mut(&member.user_id) {
            Some(e) if e.id == id && !e.announced => {
                e.announced = true;
                true
            }
            _ => false,
        };
        member.online = arrival || g.online(&member.user_id);
        let user_id = member.user_id.clone();
        g.send_except(&user_id, &ServerMsg::MemberUpserted { member });
        arrival
    }

    /// Sends `MemberUpserted` to everyone else with `online` = [`Hub::is_online`]
    /// read under the same lock; never announces an arrival.
    pub fn upsert_member(&self, mut member: Member) {
        let g = self.inner.lock().unwrap();
        member.online = g.online(&member.user_id);
        let user_id = member.user_id.clone();
        g.send_except(&user_id, &ServerMsg::MemberUpserted { member });
    }

    /// Sends `MemberUpserted` to every admitted connection and to the
    /// member's own (waiting or not), with `online` = [`Hub::is_online`]
    /// read under the same lock (never a value the hub has not announced).
    pub fn broadcast_member(&self, mut member: Member) {
        let g = self.inner.lock().unwrap();
        member.online = g.online(&member.user_id);
        let own = member.user_id.clone();
        let msg = ServerMsg::MemberUpserted { member };
        for (uid, e) in &g.conns {
            if !e.pending || *uid == own {
                e.tx.send(msg.clone());
            }
        }
    }

    /// The member left for good (called right after the departure committed):
    /// removes the user's entry, so no later broadcast reaches it and the
    /// disconnect that follows reports nothing (no `Presence{false}` after
    /// `MemberLeft`), and sends `MemberLeft` to everyone else. If the entry is
    /// not `own` (the leaving connection was superseded while its `Leave` was
    /// in flight), that other connection is sent the terminal `left` error,
    /// so it closes: a departed user keeps no authenticated socket. One
    /// critical section.
    pub fn member_left(&self, user_id: &str, own: ConnId) {
        let mut g = self.inner.lock().unwrap();
        if let Some(e) = g.conns.remove(user_id) {
            if e.id != own {
                e.tx.send(ServerMsg::Error { req: None, code: ERR_LEFT.to_string(), text: "left the server".to_string() });
            }
        }
        g.send_except(user_id, &ServerMsg::MemberLeft { user_id: user_id.to_string() });
    }

    /// A moderator removed `user_id`: its connection, if any, gets the
    /// terminal error `code` and closes; everyone else gets `MemberLeft`.
    /// One critical section, like [`Hub::member_left`].
    pub fn member_removed(&self, user_id: &str, code: &str, text: &str) {
        let mut g = self.inner.lock().unwrap();
        if let Some(e) = g.conns.remove(user_id) {
            e.tx.send(ServerMsg::Error { req: None, code: code.to_string(), text: text.to_string() });
        }
        g.send_except(user_id, &ServerMsg::MemberLeft { user_id: user_id.to_string() });
    }

    /// Removes the entry if `id` is still current, announcing nothing even if
    /// it was announced (or inherited the announcement). For a connection
    /// refused because its user has left: the departure is reported once, by
    /// [`Hub::member_left`]. Returns whether it removed the entry.
    pub fn detach_silent(&self, user_id: &str, id: ConnId) -> bool {
        Self::remove(&mut self.inner.lock().unwrap(), user_id, id).is_some()
    }

    /// Removes it only if `id` is still the current connection. Returns true if the user went offline.
    /// Tests only: it never announces, so a production caller would drop an
    /// announced user silently. Production code uses [`Hub::detach_offline`].
    #[cfg(test)]
    pub fn detach(&self, user_id: &str, id: ConnId) -> bool {
        Self::remove(&mut self.inner.lock().unwrap(), user_id, id).is_some()
    }

    /// Removes the entry like a plain detach, and if the user went offline after having been
    /// announced, broadcasts `Presence{online: false}` to everyone else under
    /// the same lock, so it can never overtake a reconnect's online event.
    pub fn detach_offline(&self, user_id: &str, id: ConnId) -> bool {
        let mut g = self.inner.lock().unwrap();
        let Some(announced) = Self::remove(&mut g, user_id, id) else { return false };
        if announced {
            g.send_except(user_id, &ServerMsg::Presence { user_id: user_id.to_string(), online: false });
        }
        true
    }

    /// Removes the entry if `id` is current; returns its `announced` flag.
    fn remove(g: &mut Inner, user_id: &str, id: ConnId) -> Option<bool> {
        match g.conns.get(user_id) {
            Some(e) if e.id == id => g.conns.remove(user_id).map(|e| e.announced),
            _ => None,
        }
    }

    /// To every admitted connection (a waiting one gets nothing of it).
    /// Only for what every member may know ([`for_everyone`]): anything
    /// else is refused here, so a message about a channel can never reach
    /// someone who does not see it by this way.
    pub fn broadcast(&self, msg: &ServerMsg) {
        if !for_everyone(msg) {
            return refuse(msg);
        }
        for e in self.inner.lock().unwrap().conns.values().filter(|e| !e.pending) {
            e.tx.send(msg.clone());
        }
    }

    /// To every admitted connection except `user_id`'s; like `broadcast`.
    pub fn broadcast_except(&self, user_id: &str, msg: &ServerMsg) {
        if !for_everyone(msg) {
            return refuse(msg);
        }
        self.inner.lock().unwrap().send_except(user_id, msg);
    }

    pub fn send_to(&self, user_id: &str, msg: ServerMsg) {
        if let Some(e) = self.inner.lock().unwrap().conns.get(user_id) {
            e.tx.send(msg);
        }
    }

    /// To those of `users` that are attached. The caller chose them: for a
    /// message about a channel or a category, with `Visibility`.
    pub fn send_to_many(&self, users: &[String], msg: &ServerMsg) {
        let g = self.inner.lock().unwrap();
        for e in users.iter().filter_map(|u| g.conns.get(u)) {
            e.tx.send(msg.clone());
        }
    }

    /// Every user with an attached connection, sorted.
    pub fn attached(&self) -> Vec<String> {
        let mut out: Vec<String> = self.inner.lock().unwrap().conns.keys().cloned().collect();
        out.sort();
        out
    }
}

fn refuse(msg: &ServerMsg) {
    let kind = serde_json::to_value(msg).ok().and_then(|v| v.get("t").and_then(|t| t.as_str().map(String::from))).unwrap_or_default();
    tracing::error!("refused to broadcast `{kind}`: it is not for every member");
    debug_assert!(false, "`{kind}` must not be broadcast: send it to the members that see its channel");
}

/// Whether every member may get `msg`, whatever it sees: the server, the
/// members, the roles. Everything that names a channel or a category, and
/// every reply, goes to chosen recipients only and is `false` here.
///
/// "Everyone" means every **admitted** member: a member that waits for
/// its admission gets none of these ([`Hub::broadcast`] skips it).
///
/// No catch-all on purpose: a new `ServerMsg` is a compile error here
/// until someone has decided where it belongs.
pub fn for_everyone(msg: &ServerMsg) -> bool {
    match msg {
        ServerMsg::ServerRenamed { .. }
        | ServerMsg::ServerPasswordChanged { .. }
        | ServerMsg::MemberUpserted { .. }
        | ServerMsg::MemberLeft { .. }
        | ServerMsg::RoleUpserted { .. }
        | ServerMsg::RoleDeleted { .. }
        | ServerMsg::Presence { .. } => true,
        // The tree and what happens in a channel: to who sees it.
        ServerMsg::CategoryUpserted { .. }
        | ServerMsg::CategoryDeleted { .. }
        | ServerMsg::ChannelUpserted { .. }
        | ServerMsg::ChannelDeleted { .. }
        | ServerMsg::VoiceState { .. }
        | ServerMsg::VoiceModeChanged { .. }
        | ServerMsg::MsgPosted { .. }
        | ServerMsg::MsgChanged { .. }
        | ServerMsg::MsgReaction { .. }
        // Names the start channel: per member, with what it sees.
        | ServerMsg::OnboardingChanged { .. } => false,
        // To one member, or to the members of one voice session.
        ServerMsg::Challenge { .. }
        | ServerMsg::Welcome { .. }
        | ServerMsg::Ok { .. }
        | ServerMsg::Error { .. }
        | ServerMsg::InviteCreated { .. }
        | ServerMsg::Invites { .. }
        | ServerMsg::Pong { .. }
        | ServerMsg::Bans { .. }
        | ServerMsg::Audit { .. }
        | ServerMsg::Access { .. }
        | ServerMsg::VoiceMoved { .. }
        | ServerMsg::VoiceJoined { .. }
        | ServerMsg::VoicePeerJoined { .. }
        | ServerMsg::VoicePeerLeft { .. }
        | ServerMsg::VoiceSecret { .. }
        | ServerMsg::VoiceKey { .. }
        | ServerMsg::VoiceKeyRequested { .. }
        | ServerMsg::VoiceEnded { .. }
        | ServerMsg::VoiceTarget { .. }
        | ServerMsg::VoiceTargetPeer { .. }
        | ServerMsg::VoiceTargetDropped { .. }
        | ServerMsg::VoiceSource { .. }
        | ServerMsg::WhisperBlock { .. }
        | ServerMsg::MsgSent { .. }
        | ServerMsg::Mentioned { .. }
        | ServerMsg::MentionsChanged { .. }
        | ServerMsg::Viewers { .. }
        | ServerMsg::ViewersChanged { .. }
        | ServerMsg::MsgFound { .. }
        | ServerMsg::FileTicket { .. }
        | ServerMsg::MsgPage { .. }
        | ServerMsg::Questions { .. }
        | ServerMsg::RoleOpens { .. }
        | ServerMsg::Rules { .. }
        | ServerMsg::Onboarding { .. }
        | ServerMsg::Consents { .. }
        | ServerMsg::ConsentDue { .. }
        | ServerMsg::Snapshot { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chan() -> (Outbox, Inbox) {
        outbox(CONN_QUEUE_MAX)
    }

    /// Something every member may get, to tell broadcasts apart by.
    fn renamed(n: u32) -> ServerMsg {
        ServerMsg::ServerRenamed { name: n.to_string() }
    }

    #[test]
    fn a_full_queue_overflows_instead_of_growing() {
        let hub = Hub::new();
        let (slow, mut slow_rx) = outbox(3);
        let (fast, mut fast_rx) = chan();
        let (slow_id, _) = hub.attach("slow", slow);
        hub.attach("fast", fast);
        let event = renamed;
        for n in 0..10 {
            hub.broadcast(&event(n));
            // The reader that keeps up is not affected by the one that does not.
            assert_eq!(fast_rx.try_recv().unwrap(), event(n));
        }
        assert!(slow_rx.is_over());
        assert_eq!(slow_rx.queued(), 3, "the backlog stops at the limit");
        // What was queued before the overflow is still there, nothing after it.
        for n in 0..3 {
            assert_eq!(slow_rx.try_recv().unwrap(), event(n));
        }
        assert!(slow_rx.try_recv().is_err());
        // Draining does not revive it: the connection is to be closed.
        hub.broadcast(&event(99));
        assert!(slow_rx.try_recv().is_err() && slow_rx.is_over());
        assert_eq!(fast_rx.try_recv().unwrap(), event(99));
        // Its task closes it through the normal path.
        assert!(hub.detach_offline("slow", slow_id));
        assert!(!hub.is_attached("slow"));
    }

    #[tokio::test]
    async fn overflow_wakes_the_connection_task() {
        let (tx, rx) = outbox(1);
        let waiter = tokio::spawn(async move {
            rx.overflow().overflowed().await;
            rx.queued()
        });
        tokio::task::yield_now().await;
        assert!(tx.send(ServerMsg::Ok { req: 1 }));
        assert!(!tx.send(ServerMsg::Ok { req: 2 }));
        assert!(!tx.send(ServerMsg::Ok { req: 3 }), "dropped from then on");
        let queued = tokio::time::timeout(std::time::Duration::from_secs(5), waiter).await.expect("woken").unwrap();
        assert_eq!(queued, 1);
    }

    #[test]
    fn attach_twice_returns_the_first_sender() {
        let hub = Hub::new();
        let (tx1, mut rx1) = chan();
        let (tx2, _rx2) = chan();
        let (_id1, old) = hub.attach("a", tx1);
        assert!(old.is_none());
        assert!(hub.is_attached("a"));
        assert!(!hub.is_online("a"), "online for others only once announced");
        let (_id2, old) = hub.attach("a", tx2);
        let old = old.expect("first sender is handed back");
        assert!(old.send(ServerMsg::Pong { req: 9 }));
        assert_eq!(rx1.try_recv().unwrap(), ServerMsg::Pong { req: 9 });
    }

    #[test]
    fn detach_with_a_stale_id_leaves_the_user_online() {
        let hub = Hub::new();
        let (tx1, _rx1) = chan();
        let (tx2, mut rx2) = chan();
        let (id1, _) = hub.attach("a", tx1);
        let (id2, _) = hub.attach("a", tx2);
        assert!(!hub.is_current("a", id1), "superseded");
        assert!(hub.is_current("a", id2));
        assert!(!hub.detach("a", id1));
        assert!(hub.is_attached("a"));
        hub.send_to("a", ServerMsg::Pong { req: 1 });
        assert_eq!(rx2.try_recv().unwrap(), ServerMsg::Pong { req: 1 });
        assert!(hub.detach("a", id2));
        assert!(!hub.is_attached("a"));
        assert!(!hub.is_current("a", id2), "detached");
        assert!(!hub.detach("a", id2));
    }

    #[test]
    fn broadcast_reaches_everyone_and_except_skips_one() {
        let hub = Hub::new();
        let (ta, mut ra) = chan();
        let (tb, mut rb) = chan();
        hub.attach("a", ta);
        hub.attach("b", tb);
        hub.broadcast(&renamed(1));
        assert_eq!(ra.try_recv().unwrap(), renamed(1));
        assert_eq!(rb.try_recv().unwrap(), renamed(1));
        hub.broadcast_except("a", &renamed(2));
        assert!(ra.try_recv().is_err());
        assert_eq!(rb.try_recv().unwrap(), renamed(2));
    }

    #[test]
    fn send_to_many_reaches_the_named_and_attached_only() {
        let hub = Hub::new();
        let ((ta, mut ra), (tb, mut rb), (tc, mut rc)) = (chan(), chan(), chan());
        hub.attach("a", ta);
        hub.attach("b", tb);
        hub.attach("c", tc);
        let msg = ServerMsg::ChannelDeleted { id: "x".into() };
        hub.send_to_many(&["a".to_string(), "c".to_string(), "offline".to_string()], &msg);
        assert_eq!(ra.try_recv().unwrap(), msg);
        assert_eq!(rc.try_recv().unwrap(), msg);
        assert!(rb.try_recv().is_err());
        assert_eq!(hub.attached(), ["a", "b", "c"]);
    }

    /// One message of every kind that names a channel or a category, or
    /// answers one member.
    fn not_for_everyone() -> Vec<ServerMsg> {
        use singularity_protocol::{Category, Channel, ChannelKind, VoiceStateInfo};
        let channel = Channel { id: "c".into(), category_id: "k".into(), kind: ChannelKind::Text, name: "n".into(), position: 0, e2e: false, restricted: true };
        vec![
            ServerMsg::CategoryUpserted { category: Category { id: "k".into(), name: "n".into(), position: 0, restricted: true } },
            ServerMsg::CategoryDeleted { id: "k".into() },
            ServerMsg::ChannelUpserted { channel },
            ServerMsg::ChannelDeleted { id: "c".into() },
            ServerMsg::VoiceState { user_id: "u".into(), state: None },
            ServerMsg::VoiceState {
                user_id: "u".into(),
                state: Some(VoiceStateInfo { user_id: "u".into(), channel_id: "c".into(), muted: false, deafened: false, commander: false, server_muted: false }),
            },
            ServerMsg::VoiceModeChanged { channel_id: "c".into(), e2e: true, by: "u".into() },
            ServerMsg::VoiceMoved { channel_id: "c".into(), by: "u".into() },
            ServerMsg::VoiceEnded { reason: "no-access".into() },
            ServerMsg::Pong { req: 1 },
            ServerMsg::Questions { req: 1, rev: 0, questions: vec![], chosen: vec![] },
            ServerMsg::RoleOpens { req: 1, categories: vec!["k".into()], channels: vec![], more: false },
            // Names the start channel, which not every member sees.
            ServerMsg::OnboardingChanged { info: singularity_protocol::OnboardingInfo { questions_rev: 1, has_questions: true, rules_version: None, start_channel: Some("c".into()) } },
        ]
    }

    #[test]
    fn only_what_every_member_may_know_is_for_everyone() {
        for msg in not_for_everyone() {
            assert!(!for_everyone(&msg), "{msg:?}");
        }
        for msg in [renamed(1), ServerMsg::ServerPasswordChanged { set: true }, ServerMsg::MemberLeft { user_id: "u".into() }, ServerMsg::RoleDeleted { id: "r".into() }, online("u")] {
            assert!(for_everyone(&msg), "{msg:?}");
        }
    }

    /// The guard itself: a broadcast of something about a channel reaches
    /// nobody (and trips the debug assertion, which is what a test build is).
    #[test]
    fn a_channel_event_cannot_be_broadcast() {
        for msg in not_for_everyone() {
            let hub = Hub::new();
            let (ta, mut ra) = chan();
            hub.attach("a", ta);
            let h = hub.clone();
            let m = msg.clone();
            let tripped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || h.broadcast(&m))).is_err();
            assert!(tripped || !cfg!(debug_assertions), "{msg:?}");
            let h = hub.clone();
            let m = msg.clone();
            let tripped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || h.broadcast_except("b", &m))).is_err();
            assert!(tripped || !cfg!(debug_assertions), "{msg:?}");
            assert!(ra.try_recv().is_err(), "{msg:?} reached a member by broadcast");
        }
    }

    fn online(id: &str) -> ServerMsg {
        ServerMsg::Presence { user_id: id.into(), online: true }
    }

    #[test]
    fn detach_offline_announces_only_a_real_departure() {
        let hub = Hub::new();
        let (ta, _ra) = chan();
        let (ta2, _ra2) = chan();
        let (tb, mut rb) = chan();
        hub.attach("b", tb);
        let (stale, _) = hub.attach("a", ta);
        assert!(hub.announce("a", stale, &online("a")));
        assert_eq!(rb.try_recv().unwrap(), online("a"));
        let (cur, _) = hub.attach("a", ta2);
        assert!(!hub.announce("a", cur, &online("a")), "a supersede after the announcement is no presence change");
        assert!(!hub.detach_offline("a", stale));
        assert!(rb.try_recv().is_err());
        assert!(hub.is_online("a"));
        assert!(hub.detach_offline("a", cur));
        assert_eq!(rb.try_recv().unwrap(), ServerMsg::Presence { user_id: "a".into(), online: false });
    }

    /// A2 attaches but is superseded by A3 before it announced, then goes away
    /// without announcing: A3 owes the announcement, and it is made exactly once.
    #[test]
    fn announcement_duty_moves_to_the_successor() {
        let hub = Hub::new();
        let (tw, mut rw) = chan();
        hub.attach("w", tw);
        let (t2, _r2) = chan();
        let (t3, _r3) = chan();
        let (a2, old) = hub.attach("a", t2);
        assert!(old.is_none());
        let (a3, old) = hub.attach("a", t3);
        assert!(old.is_some());
        // A2's Welcome failed: it never announces and its cleanup is stale.
        assert!(!hub.detach_offline("a", a2));
        assert!(rw.try_recv().is_err());
        assert!(hub.announce("a", a3, &online("a")));
        assert!(!hub.announce("a", a3, &online("a")), "only once");
        assert!(!hub.announce("a", a2, &online("a")), "a stale connection never announces");
        assert_eq!(rw.try_recv().unwrap(), online("a"));
        assert!(rw.try_recv().is_err());
        assert!(hub.is_online("a"));
    }

    fn member(id: &str) -> Member {
        Member { user_id: id.into(), name: id.into(), sign_pub: String::new(), kem_pub: String::new(), online: false, roles: vec![], server_muted: false, pending: false }
    }

    fn upserted_online(rx: &mut Inbox) -> bool {
        match rx.try_recv().unwrap() {
            ServerMsg::MemberUpserted { member } => member.online,
            other => panic!("expected MemberUpserted, got {other:?}"),
        }
    }

    #[test]
    fn announce_member_is_the_arrival_when_current() {
        let hub = Hub::new();
        let (tw, mut rw) = chan();
        hub.attach("w", tw);
        let (ta, mut ra) = chan();
        let (id, _) = hub.attach("a", ta);
        assert!(hub.announce_member(id, member("a")));
        assert!(upserted_online(&mut rw));
        assert!(ra.try_recv().is_err(), "not sent to the member itself");
        assert!(!hub.announce("a", id, &online("a")), "the arrival is announced once");
        assert!(hub.detach_offline("a", id));
        assert_eq!(rw.try_recv().unwrap(), ServerMsg::Presence { user_id: "a".into(), online: false });
    }

    /// A superseded registration's MemberUpserted carries the hub state at
    /// the moment it is sent: online while a successor is attached ...
    #[test]
    fn superseded_registration_reports_online_while_a_successor_is_attached() {
        let hub = Hub::new();
        let (tw, mut rw) = chan();
        hub.attach("w", tw);
        let (t2, _r2) = chan();
        let (t3, _r3) = chan();
        let (a2, _) = hub.attach("a", t2);
        let (a3, _) = hub.attach("a", t3);
        assert!(hub.announce("a", a3, &online("a")));
        assert_eq!(rw.try_recv().unwrap(), online("a"));
        assert!(!hub.announce_member(a2, member("a")));
        assert!(upserted_online(&mut rw));
        // ... and the successor leaving afterwards still ends offline, in order.
        assert!(hub.detach_offline("a", a3));
        assert_eq!(rw.try_recv().unwrap(), ServerMsg::Presence { user_id: "a".into(), online: false });
    }

    /// ... and offline once the successor is gone.
    #[test]
    fn superseded_registration_reports_offline_after_the_successor_left() {
        let hub = Hub::new();
        let (tw, mut rw) = chan();
        hub.attach("w", tw);
        let (t2, _r2) = chan();
        let (t3, _r3) = chan();
        let (a2, _) = hub.attach("a", t2);
        let (a3, _) = hub.attach("a", t3);
        assert!(hub.announce("a", a3, &online("a")));
        assert!(hub.detach_offline("a", a3));
        assert_eq!(rw.try_recv().unwrap(), online("a"));
        assert_eq!(rw.try_recv().unwrap(), ServerMsg::Presence { user_id: "a".into(), online: false });
        assert!(!hub.announce_member(a2, member("a")));
        assert!(!upserted_online(&mut rw));
        assert!(rw.try_recv().is_err());
    }

    /// Folds what a watcher received into its view of `user`'s presence.
    fn view(rx: &mut Inbox, user: &str) -> Option<bool> {
        let mut seen = None;
        while let Ok(m) = rx.try_recv() {
            match m {
                ServerMsg::MemberUpserted { member } if member.user_id == user => seen = Some(member.online),
                ServerMsg::Presence { user_id, online } if user_id == user => seen = Some(online),
                _ => {}
            }
        }
        seen
    }

    /// R registered, L logged in on top before announcing; R's upsert must
    /// not count L's unannounced entry, or L's silent departure leaves the
    /// others with the member online for good.
    #[test]
    fn unannounced_successor_does_not_count_as_online() {
        let hub = Hub::new();
        let (tw, mut rw) = chan();
        hub.attach("w", tw);
        let (tr, _rr) = chan();
        let (tl, _rl) = chan();
        let (r, _) = hub.attach("a", tr);
        let (l, _) = hub.attach("a", tl);
        assert!(!hub.announce_member(r, member("a")));
        assert!(hub.detach_offline("a", l));
        assert_eq!(view(&mut rw, "a"), Some(false));
    }

    /// R's Welcome failed while R is current: the member becomes known as
    /// offline, stays unannounced, and its departure is silent.
    #[test]
    fn upsert_member_without_arrival_is_offline_and_silent() {
        let hub = Hub::new();
        let (tw, mut rw) = chan();
        hub.attach("w", tw);
        let (tr, _rr) = chan();
        let (r, _) = hub.attach("a", tr);
        hub.upsert_member(member("a"));
        assert!(!upserted_online(&mut rw));
        assert!(!hub.is_online("a"));
        assert!(hub.detach_offline("a", r));
        assert!(rw.try_recv().is_err());
    }

    #[test]
    fn unannounced_departure_is_silent() {
        let hub = Hub::new();
        let (tw, mut rw) = chan();
        hub.attach("w", tw);
        let (ta, _ra) = chan();
        let (id, _) = hub.attach("a", ta);
        assert!(hub.detach_offline("a", id), "still reported as gone, for last_seen");
        assert!(rw.try_recv().is_err(), "nobody was told it was online");
    }

    #[test]
    fn broadcast_member_reports_only_announced_presence_and_reaches_everyone() {
        let hub = Hub::new();
        let (tx_w, mut w) = chan();
        let (tx_a, mut a_rx) = chan();
        hub.attach("w", tx_w);
        let (a1, _) = hub.attach("a", tx_a);
        let member = |online| Member { user_id: "a".into(), name: "A".into(), sign_pub: String::new(), kem_pub: String::new(), online, roles: vec![], server_muted: false, pending: false };
        let online_of = |m: ServerMsg| match m {
            ServerMsg::MemberUpserted { member } => member.online,
            other => panic!("{other:?}"),
        };
        // Attached but not announced: reported offline whatever the caller passes, to everyone incl. the member.
        hub.broadcast_member(member(true));
        assert!(!online_of(w.try_recv().unwrap()));
        assert!(!online_of(a_rx.try_recv().unwrap()));
        // Announced: online. A successor that attached but has not announced inherits the flag.
        assert!(hub.announce("a", a1, &ServerMsg::Pong { req: 0 }));
        let _ = w.try_recv();
        hub.broadcast_member(member(false));
        assert!(online_of(w.try_recv().unwrap()));
        assert!(online_of(a_rx.try_recv().unwrap()));
        // Gone: nobody to tell about presence of an entry that does not exist.
        hub.detach_offline("a", a1);
        let _ = w.try_recv();
        hub.broadcast_member(member(true));
        assert!(!online_of(w.try_recv().unwrap()));
    }

    #[test]
    fn member_left_is_not_followed_by_offline_presence() {
        let hub = Hub::new();
        let (tx_w, mut w) = chan();
        let (tx_a, mut a_rx) = chan();
        let (wid, _) = hub.attach("w", tx_w);
        let (a, _) = hub.attach("a", tx_a);
        hub.announce("w", wid, &ServerMsg::Pong { req: 0 });
        hub.announce("a", a, &ServerMsg::Pong { req: 0 });
        let _ = w.try_recv();
        let _ = a_rx.try_recv();
        hub.member_left("a", a);
        assert_eq!(w.try_recv().unwrap(), ServerMsg::MemberLeft { user_id: "a".into() });
        assert!(a_rx.try_recv().is_err(), "the leaver gets no event about itself");
        assert!(!hub.is_attached("a"), "the entry is gone at once");
        assert!(!hub.detach_offline("a", a), "the leaver's own cleanup finds nothing");
        assert!(w.try_recv().is_err(), "no Presence after MemberLeft");
        hub.broadcast(&renamed(1));
        assert!(a_rx.try_recv().is_err(), "a departed user receives no broadcast");
    }

    fn left_error(m: ServerMsg) -> bool {
        matches!(m, ServerMsg::Error { req: None, code, .. } if code == ERR_LEFT)
    }

    /// Path A: A1 is superseded by A2 while A1's `Leave` is already being
    /// handled. `member_left` from A1 must remove A2's entry and tell A2 to
    /// close; A2's late announcement and cleanup do nothing.
    #[test]
    fn member_left_from_a_superseded_connection_kicks_the_successor() {
        let hub = Hub::new();
        let (tw, mut w) = chan();
        let (wid, _) = hub.attach("w", tw);
        hub.announce("w", wid, &ServerMsg::Pong { req: 0 });
        let (t1, mut r1) = chan();
        let (t2, mut r2) = chan();
        let (a1, _) = hub.attach("a", t1);
        assert!(hub.announce("a", a1, &online("a")));
        assert_eq!(w.try_recv().unwrap(), online("a"));
        let (a2, old) = hub.attach("a", t2);
        assert!(old.is_some());
        // A1's Leave committed; A1 reports the departure.
        hub.member_left("a", a1);
        assert!(left_error(r2.try_recv().unwrap()), "the successor is told it has left");
        assert!(r1.try_recv().is_err(), "the leaving connection gets its reply elsewhere");
        assert_eq!(w.try_recv().unwrap(), ServerMsg::MemberLeft { user_id: "a".into() });
        assert!(!hub.is_attached("a"));
        // A2 had not announced yet: it never does now, and its cleanup is silent.
        assert!(!hub.announce("a", a2, &online("a")));
        assert!(!hub.detach_offline("a", a2));
        assert!(!hub.detach_offline("a", a1));
        hub.broadcast(&renamed(5));
        assert!(r2.try_recv().is_err(), "no broadcast reaches the successor");
        assert_eq!(w.try_recv().unwrap(), renamed(5));
        assert!(w.try_recv().is_err(), "the watcher saw exactly one MemberLeft and nothing more about a");
    }

    /// A waiting member's connection gets nothing about the others: no
    /// broadcast, no arrival, no departure, no presence, no other member.
    /// What is meant for it alone (`send_to`) and its own `MemberUpserted`
    /// still reach it; once let in, everything does.
    #[test]
    fn a_waiting_connection_is_skipped_by_everything_meant_for_everyone() {
        let hub = Hub::new();
        let (tw, mut w) = chan();
        let (wid, _) = hub.attach("w", tw);
        let (tp, mut p) = chan();
        let (pid, _) = hub.attach_held("p", tp);
        assert!(hub.is_pending("p"), "a connection starts held until its snapshot job decides");
        assert!(!hub.is_pending("w") && !hub.is_pending("nobody"));
        hub.broadcast(&renamed(1));
        hub.broadcast_except("w", &renamed(2));
        hub.broadcast_member(member("w"));
        hub.upsert_member(member("w"));
        let (tx, _x) = chan();
        let (xid, _) = hub.attach("x", tx);
        assert!(hub.announce("x", xid, &online("x")));
        hub.announce_member(xid, member("x"));
        assert!(hub.detach_offline("x", xid));
        hub.member_removed("gone", ERR_LEFT, "x");
        hub.member_left("gone2", 0);
        assert!(p.try_recv().is_err(), "the waiting connection heard of others");
        // The others hear the waiting member arrive, as anyone.
        while w.try_recv().is_ok() {}
        assert!(hub.announce("p", pid, &online("p")));
        assert_eq!(w.try_recv().unwrap(), online("p"));
        // Its own MemberUpserted and what is sent to it alone reach it.
        hub.broadcast_member(member("p"));
        assert!(matches!(p.try_recv().unwrap(), ServerMsg::MemberUpserted { member } if member.user_id == "p"));
        assert!(matches!(w.try_recv().unwrap(), ServerMsg::MemberUpserted { .. }));
        hub.send_to("p", ServerMsg::Pong { req: 3 });
        assert_eq!(p.try_recv().unwrap(), ServerMsg::Pong { req: 3 });
        // Let in: from now on it is one of everyone.
        hub.set_pending("p", false);
        assert!(!hub.is_pending("p"));
        hub.broadcast(&renamed(4));
        assert_eq!(p.try_recv().unwrap(), renamed(4));
        let _ = wid;
    }

    /// The snapshot of an admission carries the presence of the moment it
    /// is queued, and what is sent after it comes after it.
    #[test]
    fn admit_with_reads_presence_under_the_lock_and_lets_in_in_one_step() {
        let hub = Hub::new();
        let (tp, mut p) = chan();
        hub.attach_held("p", tp);
        let (tx, _x) = chan();
        let (xid, _) = hub.attach("x", tx);
        // Read while "x" was not online yet ...
        let mut snap = singularity_protocol::Snapshot {
            server_id: "s".into(),
            server_name: "S".into(),
            me: "p".into(),
            categories: vec![],
            channels: vec![],
            roles: vec![],
            members: vec![member("p"), member("x")],
            voice: vec![],
            whisper_blocks: vec![],
            text_heads: vec![],
            mentions: vec![],
            gif_key: None,
            password_set: false,
            onboarding: singularity_protocol::OnboardingInfo { questions_rev: 0, has_questions: false, rules_version: None, start_channel: None },
            consent_due: None,
        };
        // ... and "x" is announced before the snapshot is queued: the
        // waiting connection does not get the Presence, the snapshot has it.
        assert!(hub.announce("x", xid, &online("x")));
        assert!(p.try_recv().is_err());
        assert!(hub.admit_with("p", snap.clone()));
        assert!(!hub.is_pending("p"));
        hub.broadcast(&renamed(1));
        for m in &mut snap.members {
            m.online = true;
        }
        assert_eq!(p.try_recv().unwrap(), ServerMsg::Snapshot { snapshot: snap.clone() });
        assert_eq!(p.try_recv().unwrap(), renamed(1), "what comes after, after it");
        assert!(!hub.admit_with("gone", snap));
    }

    #[test]
    fn detach_silent_never_announces() {
        let hub = Hub::new();
        let (tw, mut w) = chan();
        hub.attach("w", tw);
        let (t1, _r1) = chan();
        let (t2, _r2) = chan();
        let (a1, _) = hub.attach("a", t1);
        assert!(hub.announce("a", a1, &online("a")));
        let _ = w.try_recv();
        let (a2, _) = hub.attach("a", t2);
        assert!(hub.is_online("a"), "a2 inherited the announcement");
        assert!(!hub.detach_silent("a", a1), "stale id");
        assert!(hub.detach_silent("a", a2));
        assert!(!hub.is_attached("a"));
        assert!(w.try_recv().is_err(), "no Presence");
    }
}
