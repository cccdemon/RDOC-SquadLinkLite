//! In-memory registry of authenticated connections: one per user.
//!
//! Every method takes the lock briefly and never across an `.await`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use singularity_protocol::ServerMsg;
use tokio::sync::mpsc;

/// Identifies one connection, so a superseded connection's cleanup cannot
/// remove its successor.
pub type ConnId = u64;

type Tx = mpsc::UnboundedSender<ServerMsg>;

#[derive(Default)]
struct Inner {
    next: ConnId,
    conns: HashMap<String, (ConnId, Tx)>,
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
    pub fn attach(&self, user_id: &str, tx: Tx) -> (ConnId, Option<Tx>) {
        let mut g = self.inner.lock().unwrap();
        g.next += 1;
        let id = g.next;
        let old = g.conns.insert(user_id.to_string(), (id, tx)).map(|(_, tx)| tx);
        (id, old)
    }

    /// Removes it only if `id` is still the current connection. Returns true if the user went offline.
    pub fn detach(&self, user_id: &str, id: ConnId) -> bool {
        Self::remove(&mut self.inner.lock().unwrap(), user_id, id)
    }

    /// [`Hub::detach`], and if the user went offline, broadcasts
    /// `Presence{online: false}` to everyone else under the same lock, so a
    /// concurrent reconnect's online event can never be overtaken by it.
    pub fn detach_offline(&self, user_id: &str, id: ConnId) -> bool {
        let mut g = self.inner.lock().unwrap();
        if !Self::remove(&mut g, user_id, id) {
            return false;
        }
        let msg = ServerMsg::Presence { user_id: user_id.to_string(), online: false };
        for (_, tx) in g.conns.values() {
            let _ = tx.send(msg.clone());
        }
        true
    }

    fn remove(g: &mut Inner, user_id: &str, id: ConnId) -> bool {
        match g.conns.get(user_id) {
            Some((cur, _)) if *cur == id => {
                g.conns.remove(user_id);
                true
            }
            _ => false,
        }
    }

    /// To every attached connection.
    pub fn broadcast(&self, msg: &ServerMsg) {
        for (_, tx) in self.inner.lock().unwrap().conns.values() {
            let _ = tx.send(msg.clone());
        }
    }

    /// To every attached connection except `user_id`'s.
    pub fn broadcast_except(&self, user_id: &str, msg: &ServerMsg) {
        for (uid, (_, tx)) in self.inner.lock().unwrap().conns.iter() {
            if uid != user_id {
                let _ = tx.send(msg.clone());
            }
        }
    }

    pub fn send_to(&self, user_id: &str, msg: ServerMsg) {
        if let Some((_, tx)) = self.inner.lock().unwrap().conns.get(user_id) {
            let _ = tx.send(msg);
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

    #[test]
    fn detach_offline_announces_only_a_real_departure() {
        let hub = Hub::new();
        let (ta, _ra) = chan();
        let (ta2, _ra2) = chan();
        let (tb, mut rb) = chan();
        hub.attach("b", tb);
        let (stale, _) = hub.attach("a", ta);
        let (cur, _) = hub.attach("a", ta2);
        assert!(!hub.detach_offline("a", stale));
        assert!(rb.try_recv().is_err());
        assert!(hub.detach_offline("a", cur));
        assert_eq!(rb.try_recv().unwrap(), ServerMsg::Presence { user_id: "a".into(), online: false });
    }
}
