//! In-memory registry of authenticated connections: one per user.
//!
//! Every method takes the lock briefly and never across an `.await`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use singularity_protocol::{Member, ServerMsg};
use tokio::sync::mpsc;

/// Identifies one connection, so a superseded connection's cleanup cannot
/// remove its successor.
pub type ConnId = u64;

type Tx = mpsc::UnboundedSender<ServerMsg>;

struct Entry {
    id: ConnId,
    tx: Tx,
    /// The others have been told this user is online. Carried over on a
    /// supersede, so exactly one connection per stay owes the announcement.
    announced: bool,
}

#[derive(Default)]
struct Inner {
    next: ConnId,
    conns: HashMap<String, Entry>,
}

impl Inner {
    fn send_except(&self, user_id: &str, msg: &ServerMsg) {
        for (uid, e) in &self.conns {
            if uid != user_id {
                let _ = e.tx.send(msg.clone());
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

    pub fn is_online(&self, user_id: &str) -> bool {
        self.inner.lock().unwrap().conns.contains_key(user_id)
    }

    /// Registers a connection; returns the previous connection's kill handle if one existed.
    /// Nothing is announced here: the new connection calls [`Hub::announce`]
    /// after its Welcome, so it never sees an event before its Welcome.
    pub fn attach(&self, user_id: &str, tx: Tx) -> (ConnId, Option<Tx>) {
        let mut g = self.inner.lock().unwrap();
        g.next += 1;
        let id = g.next;
        let announced = g.conns.get(user_id).is_some_and(|e| e.announced);
        let old = g.conns.insert(user_id.to_string(), Entry { id, tx, announced }).map(|e| e.tx);
        (id, old)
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
    /// Otherwise the member still has to become known, so it is sent with
    /// `online` = whatever the hub holds at this moment (returns false).
    pub fn announce_member(&self, id: ConnId, mut member: Member) -> bool {
        let mut g = self.inner.lock().unwrap();
        let arrival = match g.conns.get_mut(&member.user_id) {
            Some(e) if e.id == id && !e.announced => {
                e.announced = true;
                true
            }
            _ => false,
        };
        member.online = arrival || g.conns.contains_key(&member.user_id);
        let user_id = member.user_id.clone();
        g.send_except(&user_id, &ServerMsg::MemberUpserted { member });
        arrival
    }

    /// Removes it only if `id` is still the current connection. Returns true if the user went offline.
    pub fn detach(&self, user_id: &str, id: ConnId) -> bool {
        Self::remove(&mut self.inner.lock().unwrap(), user_id, id).is_some()
    }

    /// [`Hub::detach`], and if the user went offline after having been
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

    /// To every attached connection.
    pub fn broadcast(&self, msg: &ServerMsg) {
        for e in self.inner.lock().unwrap().conns.values() {
            let _ = e.tx.send(msg.clone());
        }
    }

    /// To every attached connection except `user_id`'s.
    pub fn broadcast_except(&self, user_id: &str, msg: &ServerMsg) {
        self.inner.lock().unwrap().send_except(user_id, msg);
    }

    pub fn send_to(&self, user_id: &str, msg: ServerMsg) {
        if let Some(e) = self.inner.lock().unwrap().conns.get(user_id) {
            let _ = e.tx.send(msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chan() -> (mpsc::UnboundedSender<ServerMsg>, mpsc::UnboundedReceiver<ServerMsg>) {
        mpsc::unbounded_channel()
    }

    #[test]
    fn attach_twice_returns_the_first_sender() {
        let hub = Hub::new();
        let (tx1, mut rx1) = chan();
        let (tx2, _rx2) = chan();
        let (_id1, old) = hub.attach("a", tx1);
        assert!(old.is_none());
        assert!(hub.is_online("a"));
        let (_id2, old) = hub.attach("a", tx2);
        let old = old.expect("first sender is handed back");
        old.send(ServerMsg::Pong { req: 9 }).unwrap();
        assert_eq!(rx1.try_recv().unwrap(), ServerMsg::Pong { req: 9 });
    }

    #[test]
    fn detach_with_a_stale_id_leaves_the_user_online() {
        let hub = Hub::new();
        let (tx1, _rx1) = chan();
        let (tx2, mut rx2) = chan();
        let (id1, _) = hub.attach("a", tx1);
        let (id2, _) = hub.attach("a", tx2);
        assert!(!hub.detach("a", id1));
        assert!(hub.is_online("a"));
        hub.send_to("a", ServerMsg::Pong { req: 1 });
        assert_eq!(rx2.try_recv().unwrap(), ServerMsg::Pong { req: 1 });
        assert!(hub.detach("a", id2));
        assert!(!hub.is_online("a"));
        assert!(!hub.detach("a", id2));
    }

    #[test]
    fn broadcast_reaches_everyone_and_except_skips_one() {
        let hub = Hub::new();
        let (ta, mut ra) = chan();
        let (tb, mut rb) = chan();
        hub.attach("a", ta);
        hub.attach("b", tb);
        hub.broadcast(&ServerMsg::Pong { req: 1 });
        assert_eq!(ra.try_recv().unwrap(), ServerMsg::Pong { req: 1 });
        assert_eq!(rb.try_recv().unwrap(), ServerMsg::Pong { req: 1 });
        hub.broadcast_except("a", &ServerMsg::Pong { req: 2 });
        assert!(ra.try_recv().is_err());
        assert_eq!(rb.try_recv().unwrap(), ServerMsg::Pong { req: 2 });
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
        Member { user_id: id.into(), name: id.into(), sign_pub: String::new(), kem_pub: String::new(), online: false, roles: vec![] }
    }

    fn upserted_online(rx: &mut mpsc::UnboundedReceiver<ServerMsg>) -> bool {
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
        let _ = rw.try_recv();
        let _ = rw.try_recv();
        assert!(!hub.announce_member(a2, member("a")));
        assert!(!upserted_online(&mut rw));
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
}
