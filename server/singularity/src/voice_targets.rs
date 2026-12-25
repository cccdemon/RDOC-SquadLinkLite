//! Whisper targets: for every voice session that set whisper lists or holds
//! a commander status, who its frames to each slot reach.
//!
//! The recipient sets are maintained, never computed per frame: every change
//! of the world (join, leave, switch, rights, commander status, category of
//! a channel, block list) recomputes the targets of the senders it can
//! affect and reports exactly what changed. The frame path is the lookup
//! [`Targets::recipients`].
//!
//! Pure data and rules. [`crate::voice`] owns the one instance, calls it
//! under the hub lock and supplies the [`World`] it reads.

use std::collections::{HashMap, HashSet};

use singularity_protocol::voice::{is_list_slot, TARGET_COMMAND, TARGET_LIST_FIRST, TARGET_LIST_LAST};
use singularity_protocol::{
    Id, WhisperKind, ERR_INVALID, MAX_LIST_CHANNELS, MAX_LIST_USERS, MAX_SENDER_RECIPIENTS, MAX_TARGET_RECIPIENTS, MAX_WHISPER_LISTS,
};

const SLOTS: usize = TARGET_COMMAND as usize + 1;
const _: () = assert!(MAX_WHISPER_LISTS == (TARGET_LIST_LAST - TARGET_LIST_FIRST + 1) as usize);

/// What the rules need to know about who is in voice.
pub trait World {
    fn channel_of(&self, user: &str) -> Option<&Id>;
    /// In a stable order.
    fn occupants(&self, channel: &str) -> Vec<&Id>;
    fn can_whisper_channel(&self, user: &str) -> bool;
    /// The commanders of the occupied channels of one category.
    fn commanders(&self, category: &str) -> Vec<&Id>;
    fn category_of(&self, channel: &str) -> Option<&Id>;
    /// Whether `user` sees `channel` (`Visibility::sees_channel`). A
    /// channel the sender does not see is, to its lists, one that does
    /// not exist.
    fn sees(&self, user: &str, channel: &str) -> bool;
}

/// A whisper list as the client set it. Ids that name no channel, a
/// channel the sender does not see, or nobody in voice stay in it and
/// match nobody (a channel that becomes visible later matches from then on).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListSpec {
    pub channels: Vec<Id>,
    pub users: Vec<Id>,
}

/// One recipient of one target changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delta {
    pub sender: Id,
    pub slot: u8,
    pub user: Id,
    /// The recipient's kind now; `None`: no longer a recipient. A recipient
    /// whose kind changed is one delta with the new kind.
    pub kind: Option<WhisperKind>,
}

/// Everything a change of the world did to the targets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[must_use]
pub struct Changes {
    /// Sorted by sender, slot, user.
    pub deltas: Vec<Delta>,
    /// Targets whose list of dropped channels changed: (sender, slot).
    pub dropped: Vec<(Id, u8)>,
    /// Senders whose command circle (slot 9) came into being. Its first
    /// recipients are in `deltas` as well.
    pub circles: Vec<Id>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.deltas.is_empty() && self.dropped.is_empty() && self.circles.is_empty()
    }

    pub fn extend(&mut self, other: Changes) {
        self.deltas.extend(other.deltas);
        self.dropped.extend(other.dropped);
        self.circles.extend(other.circles);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Target {
    recipients: HashMap<Id, WhisperKind>,
    /// Listed channels left out whole because of a limit, in list order.
    dropped: Vec<Id>,
}

#[derive(Default)]
struct Sender {
    /// Slots 1..=8.
    lists: [Option<ListSpec>; MAX_WHISPER_LISTS],
    /// By slot. Slot 0 is never set; slot 9 exists while the sender is a
    /// commander; a list slot exists while its list does.
    targets: [Option<Target>; SLOTS],
}

impl Sender {
    fn is_idle(&self) -> bool {
        self.lists.iter().all(Option::is_none) && self.targets.iter().all(Option::is_none)
    }
}

#[derive(Default)]
pub struct Targets {
    senders: HashMap<Id, Sender>,
    /// channel -> the senders that list it.
    by_channel: HashMap<Id, HashSet<Id>>,
    /// user -> the senders that list it as a person.
    by_user: HashMap<Id, HashSet<Id>>,
    /// recipient -> the senders that reach it in any slot.
    reached: HashMap<Id, HashSet<Id>>,
    /// user -> the channel it was in when last looked at, so the senders
    /// listing the channel it left are found.
    at: HashMap<Id, Id>,
    /// (blocker, blocked): `blocked` does not reach `blocker` directly.
    blocks: HashSet<(Id, Id)>,
}

fn index_add(index: &mut HashMap<Id, HashSet<Id>>, key: &str, sender: &str) {
    index.entry(key.to_string()).or_default().insert(sender.to_string());
}

fn index_remove(index: &mut HashMap<Id, HashSet<Id>>, key: &str, sender: &str) {
    if let Some(set) = index.get_mut(key) {
        set.remove(sender);
        if set.is_empty() {
            index.remove(key);
        }
    }
}

fn has_duplicates(ids: &[Id]) -> bool {
    let mut seen = HashSet::with_capacity(ids.len());
    !ids.iter().all(|id| seen.insert(id))
}

impl Targets {
    /// Sets, replaces or (with an empty `spec`) deletes the sender's list in
    /// `slot`. `invalid` for a slot outside 1..=8, more than
    /// [`MAX_LIST_CHANNELS`] channels or [`MAX_LIST_USERS`] persons, or an
    /// id listed twice; nothing changes then. The caller makes sure the
    /// sender is in voice.
    ///
    /// The result does not list the slot itself under `dropped`: the caller
    /// answers the command with the whole target anyway.
    pub fn set_list(&mut self, w: &dyn World, sender: &str, slot: u8, spec: ListSpec) -> Result<Changes, &'static str> {
        if !is_list_slot(slot)
            || spec.channels.len() > MAX_LIST_CHANNELS
            || spec.users.len() > MAX_LIST_USERS
            || has_duplicates(&spec.channels)
            || has_duplicates(&spec.users)
        {
            return Err(ERR_INVALID);
        }
        let at = usize::from(slot - TARGET_LIST_FIRST);
        let new = (!spec.channels.is_empty() || !spec.users.is_empty()).then_some(spec);
        let entry = self.senders.entry(sender.to_string()).or_default();
        let old = std::mem::replace(&mut entry.lists[at], new);
        self.reindex(sender, old.as_ref());
        let mut out = Changes::default();
        self.recompute(w, sender, &mut out);
        out.dropped.retain(|(s, n)| !(s == sender && *n == slot));
        Ok(out)
    }

    /// The commander status of someone in `category_id` changed, or a
    /// channel moved into or out of it.
    pub fn refresh_command(&mut self, w: &dyn World, category_id: &str) -> Changes {
        // Those that have a circle (one of them may have just lost the
        // status, or its channel the category) and those that should.
        let mut senders: Vec<Id> = self.senders.iter().filter(|(_, s)| s.targets[usize::from(TARGET_COMMAND)].is_some()).map(|(id, _)| id.clone()).collect();
        senders.extend(w.commanders(category_id).into_iter().cloned());
        self.recompute_all(w, senders)
    }

    /// Who sees which channel changed: every target is looked at again.
    pub fn view_changed(&mut self, w: &dyn World) -> Changes {
        let senders = self.senders.keys().cloned().collect();
        self.recompute_all(w, senders)
    }

    /// `user` joined, left or switched voice, or its rights changed. On a
    /// switch call it once while the user is out and once when it is in
    /// again: the second voice session is a new recipient for every sender.
    pub fn user_changed(&mut self, w: &dyn World, user: &str) -> Changes {
        let now = w.channel_of(user).cloned();
        let before = match &now {
            Some(ch) => self.at.insert(user.to_string(), ch.clone()),
            None => self.at.remove(user),
        };
        let mut senders = vec![user.to_string()];
        for index in [&self.reached, &self.by_user] {
            senders.extend(index.get(user).into_iter().flatten().cloned());
        }
        for ch in before.iter().chain(now.iter()) {
            senders.extend(self.by_channel.get(ch).into_iter().flatten().cloned());
        }
        self.recompute_all(w, senders)
    }

    /// The sender's voice session ended: its lists and targets are gone.
    pub fn sender_gone(&mut self, sender: &str) -> Changes {
        let mut out = Changes::default();
        let Some(old) = self.senders.remove(sender) else { return out };
        for spec in old.lists.iter().flatten() {
            for ch in &spec.channels {
                index_remove(&mut self.by_channel, ch, sender);
            }
            for u in &spec.users {
                index_remove(&mut self.by_user, u, sender);
            }
        }
        for (slot, target) in old.targets.iter().enumerate() {
            for user in target.iter().flat_map(|t| t.recipients.keys()) {
                index_remove(&mut self.reached, user, sender);
                out.deltas.push(Delta { sender: sender.to_string(), slot: slot as u8, user: user.clone(), kind: None });
            }
        }
        out.deltas.sort_by(|a, b| (a.slot, &a.user).cmp(&(b.slot, &b.user)));
        out
    }

    /// `blocker` does (not) want direct whispers from `blocked`.
    pub fn set_block(&mut self, w: &dyn World, blocker: &str, blocked: &str, on: bool) -> Changes {
        let pair = (blocker.to_string(), blocked.to_string());
        let changed = if on { self.blocks.insert(pair) } else { self.blocks.remove(&pair) };
        let mut out = Changes::default();
        if changed {
            self.recompute(w, blocked, &mut out);
        }
        out
    }

    /// The stored block list at start: (blocker, blocked). Nobody is in
    /// voice yet.
    pub fn load_blocks(&mut self, blocks: impl IntoIterator<Item = (Id, Id)>) {
        self.blocks.extend(blocks);
    }

    /// A member left the server (it is out of voice already): its blocks
    /// and the blocks against it are gone.
    pub fn forget_member(&mut self, user: &str) {
        self.blocks.retain(|(a, b)| a != user && b != user);
    }

    /// Who a frame of `sender` to `slot` reaches. `None`: no such target.
    pub fn recipients(&self, sender: &str, slot: u8) -> Option<&HashMap<Id, WhisperKind>> {
        self.target(sender, slot).map(|t| &t.recipients)
    }

    /// The listed channels a limit keeps out of the target, in list order.
    pub fn dropped(&self, sender: &str, slot: u8) -> &[Id] {
        self.target(sender, slot).map_or(&[], |t| &t.dropped)
    }

    pub fn contains(&self, sender: &str, slot: u8, user: &str) -> bool {
        self.recipients(sender, slot).is_some_and(|r| r.contains_key(user))
    }

    fn target(&self, sender: &str, slot: u8) -> Option<&Target> {
        self.senders.get(sender)?.targets.get(usize::from(slot))?.as_ref()
    }

    /// Brings the reverse indexes in line with the sender's lists after one
    /// of them was replaced (`old` is what it was).
    fn reindex(&mut self, sender: &str, old: Option<&ListSpec>) {
        let Some(s) = self.senders.get(sender) else { return };
        let listed = |pick: fn(&ListSpec) -> &Vec<Id>| -> HashSet<&Id> { s.lists.iter().flatten().flat_map(pick).collect() };
        let (channels, users) = (listed(|l| &l.channels), listed(|l| &l.users));
        for ch in old.iter().flat_map(|l| &l.channels).filter(|ch| !channels.contains(ch)) {
            index_remove(&mut self.by_channel, ch, sender);
        }
        for u in old.iter().flat_map(|l| &l.users).filter(|u| !users.contains(u)) {
            index_remove(&mut self.by_user, u, sender);
        }
        for ch in channels {
            index_add(&mut self.by_channel, ch, sender);
        }
        for u in users {
            index_add(&mut self.by_user, u, sender);
        }
    }

    fn recompute_all(&mut self, w: &dyn World, mut senders: Vec<Id>) -> Changes {
        senders.sort();
        senders.dedup();
        let mut out = Changes::default();
        for s in &senders {
            self.recompute(w, s, &mut out);
        }
        out
    }

    /// The targets `sender` should have, by the rules and the limits. Slot
    /// 9 is filled first, then the lists in slot order; within a list the
    /// channels in list order, then the persons. What does not fit is left
    /// out whole.
    fn compute(&self, w: &dyn World, sender: &str) -> [Option<Target>; SLOTS] {
        let mut out: [Option<Target>; SLOTS] = Default::default();
        // Out of voice nobody is a sender.
        let Some(channel) = w.channel_of(sender) else { return out };
        let mut total = 0usize;
        let fits = |target: &Target, total: usize, n: usize| target.recipients.len() + n <= MAX_TARGET_RECIPIENTS && total + n <= MAX_SENDER_RECIPIENTS;

        if let Some(category) = w.category_of(channel) {
            let mut circle = w.commanders(category);
            if circle.iter().any(|c| *c == sender) {
                circle.sort();
                let mut t = Target::default();
                for c in circle.into_iter().filter(|c| *c != sender) {
                    // Only commanders that see each other's channel form a
                    // circle: neither learns of a channel hidden from it.
                    let mutual = w.channel_of(c).is_some_and(|theirs| w.sees(sender, theirs) && w.sees(c, channel));
                    if mutual && fits(&t, total, 1) {
                        t.recipients.insert(c.clone(), WhisperKind::Command);
                        total += 1;
                    }
                }
                out[usize::from(TARGET_COMMAND)] = Some(t);
            }
        }

        let Some(s) = self.senders.get(sender) else { return out };
        let channels_allowed = w.can_whisper_channel(sender);
        for (i, spec) in s.lists.iter().enumerate() {
            let Some(spec) = spec else { continue };
            let mut t = Target::default();
            for ch in spec.channels.iter().filter(|ch| channels_allowed && w.sees(sender, ch)) {
                let there: Vec<&Id> = w.occupants(ch).into_iter().filter(|u| *u != sender).collect();
                if there.is_empty() {
                    continue;
                }
                if !fits(&t, total, there.len()) {
                    t.dropped.push(ch.clone());
                    continue;
                }
                total += there.len();
                t.recipients.extend(there.into_iter().map(|u| (u.clone(), WhisperKind::Announce)));
            }
            for u in &spec.users {
                // Reached through its channel already: the channel wins.
                if u == sender || t.recipients.contains_key(u) || w.channel_of(u).is_none() {
                    continue;
                }
                if self.blocks.contains(&(u.clone(), sender.to_string())) || !fits(&t, total, 1) {
                    continue;
                }
                t.recipients.insert(u.clone(), WhisperKind::Direct);
                total += 1;
            }
            out[i + usize::from(TARGET_LIST_FIRST)] = Some(t);
        }
        out
    }

    fn recompute(&mut self, w: &dyn World, sender: &str, out: &mut Changes) {
        let new = self.compute(w, sender);
        let empty: [Option<Target>; SLOTS] = Default::default();
        let old = self.senders.get(sender).map_or(&empty, |s| &s.targets);
        if *old == new {
            return;
        }
        let none = Target::default();
        let mut deltas = Vec::new();
        for (slot, (was, is)) in old.iter().zip(&new).enumerate() {
            let slot = slot as u8;
            let (a, b) = (was.as_ref().unwrap_or(&none), is.as_ref().unwrap_or(&none));
            for (user, kind) in &b.recipients {
                if a.recipients.get(user) != Some(kind) {
                    deltas.push(Delta { sender: sender.to_string(), slot, user: user.clone(), kind: Some(*kind) });
                }
            }
            for user in a.recipients.keys().filter(|u| !b.recipients.contains_key(*u)) {
                deltas.push(Delta { sender: sender.to_string(), slot, user: user.clone(), kind: None });
            }
            if a.dropped != b.dropped {
                out.dropped.push((sender.to_string(), slot));
            }
            if slot == TARGET_COMMAND && was.is_none() && is.is_some() {
                out.circles.push(sender.to_string());
            }
        }
        deltas.sort_by(|a, b| (a.slot, &a.user).cmp(&(b.slot, &b.user)));
        out.deltas.extend(deltas);

        let reached = |targets: &[Option<Target>; SLOTS]| -> HashSet<Id> { targets.iter().flatten().flat_map(|t| t.recipients.keys().cloned()).collect() };
        let (before, after) = (reached(old), reached(&new));
        for user in before.difference(&after) {
            index_remove(&mut self.reached, user, sender);
        }
        for user in after.difference(&before) {
            index_add(&mut self.reached, user, sender);
        }
        let entry = self.senders.entry(sender.to_string()).or_default();
        entry.targets = new;
        if entry.is_idle() {
            self.senders.remove(sender);
        }
    }

    /// Test only: no index points at a sender or user that is gone.
    #[cfg(test)]
    fn assert_consistent(&self) {
        for (user, senders) in &self.reached {
            for s in senders {
                assert!((0..SLOTS as u8).any(|slot| self.contains(s, slot, user)), "{s} does not reach {user}");
            }
        }
        for (s, sender) in &self.senders {
            assert!(!sender.is_idle(), "{s} is kept without lists or targets");
            for user in sender.targets.iter().flatten().flat_map(|t| t.recipients.keys()) {
                assert!(self.reached.get(user).is_some_and(|set| set.contains(s)), "{user} is not indexed for {s}");
            }
        }
        for (index, pick) in [(&self.by_channel, (|l| &l.channels) as fn(&ListSpec) -> &Vec<Id>), (&self.by_user, |l| &l.users)] {
            for (key, senders) in index {
                assert!(!senders.is_empty());
                for s in senders {
                    assert!(self.senders[s].lists.iter().flatten().any(|l| pick(l).contains(key)), "{s} does not list {key}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use WhisperKind::{Announce, Command, Direct};

    /// A voice world in a few maps.
    #[derive(Default)]
    struct Fake {
        /// user -> channel
        users: BTreeMap<Id, Id>,
        /// channel -> category
        categories: HashMap<Id, Id>,
        /// channel -> commander
        commanders: BTreeMap<Id, Id>,
        whisperers: HashSet<Id>,
        /// (user, channel) pairs the user does not see.
        hidden: HashSet<(Id, Id)>,
    }

    impl Fake {
        /// Puts `user` into `channel` (category "k" unless set otherwise).
        fn put(&mut self, user: &str, channel: &str) {
            self.users.insert(user.into(), channel.into());
            self.categories.entry(channel.into()).or_insert_with(|| "k".into());
        }

        fn fill(&mut self, channel: &str, prefix: &str, n: usize) {
            for i in 0..n {
                self.put(&format!("{prefix}{i:03}"), channel);
            }
        }

        fn take_out(&mut self, user: &str) {
            if let Some(ch) = self.users.remove(user) {
                if self.commanders.get(&ch).is_some_and(|c| c == user) {
                    self.commanders.remove(&ch);
                }
            }
        }

        fn command(&mut self, user: &str) {
            let ch = self.users[user].clone();
            self.commanders.insert(ch, user.into());
        }
    }

    impl World for Fake {
        fn channel_of(&self, user: &str) -> Option<&Id> {
            self.users.get(user)
        }
        fn occupants(&self, channel: &str) -> Vec<&Id> {
            self.users.iter().filter(|(_, c)| *c == channel).map(|(u, _)| u).collect()
        }
        fn can_whisper_channel(&self, user: &str) -> bool {
            self.whisperers.contains(user)
        }
        fn commanders(&self, category: &str) -> Vec<&Id> {
            self.commanders.iter().filter(|(ch, _)| self.categories.get(*ch).is_some_and(|k| k == category)).map(|(_, u)| u).collect()
        }
        fn category_of(&self, channel: &str) -> Option<&Id> {
            self.categories.get(channel)
        }
        fn sees(&self, user: &str, channel: &str) -> bool {
            !self.hidden.contains(&(user.to_string(), channel.to_string()))
        }
    }

    #[test]
    fn a_channel_the_sender_does_not_see_matches_nobody() {
        let mut w = world();
        w.put("a", "x");
        w.put("b", "secret");
        w.hidden.insert(("s".into(), "secret".into()));
        let mut t = Targets::default();
        let ch = t.set_list(&w, "s", 1, spec(&["x", "secret"], &[])).unwrap();
        assert_eq!(ch.deltas, vec![d("s", 1, "a", Some(Announce))]);
        assert_eq!(got(&t, "s", 1), pairs(&[("a", Announce)]));
        assert!(t.dropped("s", 1).is_empty(), "not even as a dropped channel");
        // Someone joining the hidden channel changes nothing for the sender.
        w.put("c", "secret");
        assert!(t.user_changed(&w, "c").is_empty());
        // The list keeps the id: once the sender sees the channel, it counts.
        w.hidden.clear();
        let ch = t.view_changed(&w);
        assert_eq!(ch.deltas, vec![d("s", 1, "b", Some(Announce)), d("s", 1, "c", Some(Announce))]);
        // And when it is hidden again, its occupants are gone from the target.
        w.hidden.insert(("s".into(), "secret".into()));
        let ch = t.view_changed(&w);
        assert_eq!(ch.deltas, vec![d("s", 1, "b", None), d("s", 1, "c", None)]);
        assert_eq!(got(&t, "s", 1), pairs(&[("a", Announce)]));
        assert!(t.view_changed(&w).is_empty());
        t.assert_consistent();
    }

    #[test]
    fn a_command_circle_is_only_among_commanders_that_see_each_other() {
        let mut w = Fake::default();
        w.put("a", "x");
        w.put("b", "y");
        w.put("c", "secret");
        for u in ["a", "b", "c"] {
            w.command(u);
        }
        // "a" does not see the channel of "c"; "c" sees everything.
        w.hidden.insert(("a".into(), "secret".into()));
        let mut t = Targets::default();
        let _ = t.refresh_command(&w, "k");
        assert_eq!(got(&t, "a", TARGET_COMMAND), pairs(&[("b", Command)]));
        assert_eq!(got(&t, "b", TARGET_COMMAND), pairs(&[("a", Command), ("c", Command)]));
        // Not from the other side either: "c" would give itself away.
        assert_eq!(got(&t, "c", TARGET_COMMAND), pairs(&[("b", Command)]));
        w.hidden.clear();
        let ch = t.view_changed(&w);
        assert_eq!(ch.deltas, vec![d("a", TARGET_COMMAND, "c", Some(Command)), d("c", TARGET_COMMAND, "a", Some(Command))]);
        t.assert_consistent();
    }

    fn spec(channels: &[&str], users: &[&str]) -> ListSpec {
        ListSpec { channels: channels.iter().map(|s| s.to_string()).collect(), users: users.iter().map(|s| s.to_string()).collect() }
    }

    fn d(sender: &str, slot: u8, user: &str, kind: Option<WhisperKind>) -> Delta {
        Delta { sender: sender.into(), slot, user: user.into(), kind }
    }

    /// The target as sorted (user, kind) pairs.
    fn got(t: &Targets, sender: &str, slot: u8) -> Vec<(String, WhisperKind)> {
        let mut v: Vec<_> = t.recipients(sender, slot).expect("the target exists").iter().map(|(u, k)| (u.clone(), *k)).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    fn pairs(want: &[(&str, WhisperKind)]) -> Vec<(String, WhisperKind)> {
        want.iter().map(|(u, k)| (u.to_string(), *k)).collect()
    }

    /// "s" in "home" with the right to whisper into channels.
    fn world() -> Fake {
        let mut w = Fake::default();
        w.put("s", "home");
        w.whisperers.insert("s".into());
        w
    }

    #[test]
    fn list_reaches_channels_and_persons() {
        let mut w = world();
        w.put("a", "x");
        w.put("b", "x");
        w.put("c", "y");
        w.put("e", "z");
        let mut t = Targets::default();
        let ch = t.set_list(&w, "s", 1, spec(&["x", "nowhere"], &["c", "ghost"])).unwrap();
        assert_eq!(ch.deltas, vec![d("s", 1, "a", Some(Announce)), d("s", 1, "b", Some(Announce)), d("s", 1, "c", Some(Direct))]);
        assert!(ch.dropped.is_empty() && ch.circles.is_empty());
        assert_eq!(got(&t, "s", 1), pairs(&[("a", Announce), ("b", Announce), ("c", Direct)]));
        assert!(t.contains("s", 1, "a") && !t.contains("s", 1, "e") && !t.contains("s", 2, "a"));
        assert!(t.recipients("s", 2).is_none() && t.recipients("a", 1).is_none());
        t.assert_consistent();
        // A second list is its own target; replacing and deleting report the difference.
        let ch = t.set_list(&w, "s", 2, spec(&[], &["a", "e"])).unwrap();
        assert_eq!(ch.deltas, vec![d("s", 2, "a", Some(Direct)), d("s", 2, "e", Some(Direct))]);
        let ch = t.set_list(&w, "s", 1, spec(&["y"], &["a"])).unwrap();
        assert_eq!(ch.deltas, vec![d("s", 1, "a", Some(Direct)), d("s", 1, "b", None), d("s", 1, "c", Some(Announce))]);
        t.assert_consistent();
        let ch = t.set_list(&w, "s", 1, ListSpec::default()).unwrap();
        assert_eq!(ch.deltas, vec![d("s", 1, "a", None), d("s", 1, "c", None)]);
        assert!(t.recipients("s", 1).is_none());
        assert_eq!(got(&t, "s", 2), pairs(&[("a", Direct), ("e", Direct)]));
        t.assert_consistent();
        let _ = t.set_list(&w, "s", 2, ListSpec::default()).unwrap();
        assert!(t.senders.is_empty() && t.by_user.is_empty() && t.by_channel.is_empty() && t.reached.is_empty());
    }

    #[test]
    fn without_the_right_only_persons_are_reached() {
        let mut w = world();
        w.whisperers.clear();
        w.put("a", "x");
        w.put("b", "x");
        let mut t = Targets::default();
        let ch = t.set_list(&w, "s", 1, spec(&["x"], &["b"])).unwrap();
        // "b" is listed as a person too: reached, and directly.
        assert_eq!(ch.deltas, vec![d("s", 1, "b", Some(Direct))]);
        assert!(t.dropped("s", 1).is_empty());
    }

    #[test]
    fn channel_wins_over_a_person_entry() {
        let mut w = world();
        w.put("a", "x");
        let mut t = Targets::default();
        let _ = t.set_list(&w, "s", 1, spec(&["x"], &["a"])).unwrap();
        assert_eq!(got(&t, "s", 1), pairs(&[("a", Announce)]));
    }

    #[test]
    fn blocked_direct_recipient_is_left_out() {
        let mut w = world();
        w.put("a", "x");
        w.put("b", "x");
        let mut t = Targets::default();
        t.load_blocks([("a".to_string(), "s".to_string())]);
        let _ = t.set_list(&w, "s", 1, spec(&[], &["a", "b"])).unwrap();
        assert_eq!(got(&t, "s", 1), pairs(&[("b", Direct)]));
        // Blocking and unblocking while the list stands.
        assert_eq!(t.set_block(&w, "b", "s", true).deltas, vec![d("s", 1, "b", None)]);
        assert!(t.set_block(&w, "b", "s", true).is_empty(), "already blocked");
        assert_eq!(t.set_block(&w, "a", "s", false).deltas, vec![d("s", 1, "a", Some(Direct))]);
        // The block is one-way and per sender.
        assert!(t.set_block(&w, "s", "a", true).is_empty());
        assert_eq!(got(&t, "s", 1), pairs(&[("a", Direct)]));
        // A member that left the server takes its blocks along.
        t.forget_member("b");
        assert_eq!(t.user_changed(&w, "b").deltas, vec![d("s", 1, "b", Some(Direct))]);
        t.assert_consistent();
    }

    #[test]
    fn a_block_does_not_touch_announcements_or_the_circle() {
        let mut w = world();
        w.put("a", "x");
        w.command("s");
        w.command("a");
        let mut t = Targets::default();
        t.load_blocks([("a".to_string(), "s".to_string())]);
        let ch = t.refresh_command(&w, "k");
        assert_eq!(ch.deltas, vec![d("a", 9, "s", Some(Command)), d("s", 9, "a", Some(Command))]);
        let _ = t.set_list(&w, "s", 1, spec(&["x"], &["a"])).unwrap();
        assert_eq!(got(&t, "s", 1), pairs(&[("a", Announce)]));
        assert_eq!(got(&t, "s", 9), pairs(&[("a", Command)]));
    }

    #[test]
    fn the_sender_is_never_a_recipient() {
        let mut w = world();
        w.put("a", "home");
        w.command("s");
        let mut t = Targets::default();
        let _ = t.refresh_command(&w, "k");
        let _ = t.set_list(&w, "s", 1, spec(&["home"], &["s"])).unwrap();
        assert_eq!(got(&t, "s", 1), pairs(&[("a", Announce)]));
        assert_eq!(got(&t, "s", 9), pairs(&[]));
    }

    #[test]
    fn join_leave_and_switch_update_the_set() {
        let mut w = world();
        let mut t = Targets::default();
        let _ = t.set_list(&w, "s", 1, spec(&["x"], &["p"])).unwrap();
        assert_eq!(got(&t, "s", 1), pairs(&[]));
        // A listed person and a channel occupant come into voice.
        w.put("p", "y");
        assert_eq!(t.user_changed(&w, "p").deltas, vec![d("s", 1, "p", Some(Direct))]);
        w.put("a", "x");
        assert_eq!(t.user_changed(&w, "a").deltas, vec![d("s", 1, "a", Some(Announce))]);
        // Someone the list does not name changes nothing.
        w.put("e", "y");
        assert!(t.user_changed(&w, "e").is_empty());
        // The occupant leaves for an unlisted channel: out, then nothing.
        w.take_out("a");
        assert_eq!(t.user_changed(&w, "a").deltas, vec![d("s", 1, "a", None)]);
        w.put("a", "y");
        assert!(t.user_changed(&w, "a").is_empty());
        w.take_out("p");
        assert_eq!(t.user_changed(&w, "p").deltas, vec![d("s", 1, "p", None)]);
        t.assert_consistent();
        // The sender's session ends: everything it had is reported gone.
        w.put("p", "y");
        w.put("b", "x");
        let _ = t.user_changed(&w, "p");
        let _ = t.user_changed(&w, "b");
        w.take_out("s");
        assert_eq!(t.sender_gone("s").deltas, vec![d("s", 1, "b", None), d("s", 1, "p", None)]);
        assert!(t.user_changed(&w, "s").is_empty());
        assert!(t.recipients("s", 1).is_none());
        assert!(t.senders.is_empty() && t.by_user.is_empty() && t.by_channel.is_empty() && t.reached.is_empty());
    }

    #[test]
    fn switch_moves_the_recipient_between_kinds() {
        let mut w = world();
        w.put("p", "y");
        let mut t = Targets::default();
        let _ = t.set_list(&w, "s", 1, spec(&["x"], &["p"])).unwrap();
        assert_eq!(got(&t, "s", 1), pairs(&[("p", Direct)]));
        // A switch is a leave and a join: the new voice session is a new
        // recipient, here with the other kind.
        w.take_out("p");
        assert_eq!(t.user_changed(&w, "p").deltas, vec![d("s", 1, "p", None)]);
        w.put("p", "x");
        assert_eq!(t.user_changed(&w, "p").deltas, vec![d("s", 1, "p", Some(Announce))]);
        w.take_out("p");
        assert_eq!(t.user_changed(&w, "p").deltas, vec![d("s", 1, "p", None)]);
        w.put("p", "z");
        assert_eq!(t.user_changed(&w, "p").deltas, vec![d("s", 1, "p", Some(Direct))]);
        // Also when the kind stays, the sender hears of the new session.
        w.take_out("p");
        assert_eq!(t.user_changed(&w, "p").deltas, vec![d("s", 1, "p", None)]);
        w.put("p", "y");
        assert_eq!(t.user_changed(&w, "p").deltas, vec![d("s", 1, "p", Some(Direct))]);
        // Without a leave in between, a kind change is one delta.
        w.put("p", "x");
        assert_eq!(t.user_changed(&w, "p").deltas, vec![d("s", 1, "p", Some(Announce))]);
        t.assert_consistent();
    }

    #[test]
    fn a_channel_over_the_limit_drops_whole() {
        let mut w = world();
        w.fill("x", "a", 200);
        w.fill("y", "b", 51);
        w.fill("z", "c", 50);
        w.put("p", "q");
        let mut t = Targets::default();
        let ch = t.set_list(&w, "s", 1, spec(&["x", "y", "z"], &["p", "b000"])).unwrap();
        // "y" does not fit after "x" and is left out whole; "z" still fits;
        // the target is full, so the persons are not reached either.
        assert_eq!(t.recipients("s", 1).unwrap().len(), MAX_TARGET_RECIPIENTS);
        assert_eq!(t.dropped("s", 1), ["y".to_string()]);
        assert!(t.contains("s", 1, "c049") && !t.contains("s", 1, "b000") && !t.contains("s", 1, "p"));
        assert_eq!(ch.deltas.len(), 250);
        assert!(ch.dropped.is_empty(), "the answer to the command carries the list");
        t.assert_consistent();
    }

    #[test]
    fn sender_total_limit_drops_later_slots_first_after_slot_9() {
        let mut w = world();
        w.fill("x", "a", 250);
        w.fill("y", "b", 249);
        w.put("p", "q");
        let mut t = Targets::default();
        let _ = t.set_list(&w, "s", 1, spec(&["x"], &[])).unwrap();
        let _ = t.set_list(&w, "s", 2, spec(&["y"], &[])).unwrap();
        let _ = t.set_list(&w, "s", 3, spec(&[], &["p"])).unwrap();
        assert_eq!((got(&t, "s", 1).len(), got(&t, "s", 2).len(), got(&t, "s", 3).len()), (250, 249, 1));
        // The circle takes its place first: the last list no longer fits.
        w.put("k1", "q");
        w.command("s");
        w.command("k1");
        let ch = t.refresh_command(&w, "k");
        assert_eq!(got(&t, "s", 9), pairs(&[("k1", Command)]));
        assert_eq!(got(&t, "s", 3), pairs(&[]));
        assert!(ch.deltas.contains(&d("s", 3, "p", None)) && ch.deltas.contains(&d("s", 9, "k1", Some(Command))));
        assert_eq!(ch.circles, vec!["k1".to_string(), "s".to_string()]);
        // A channel in a later slot that no longer fits is dropped whole and reported.
        w.put("b249", "y");
        let ch = t.user_changed(&w, "b249");
        assert_eq!(t.dropped("s", 2), ["y".to_string()]);
        assert_eq!(ch.dropped, vec![("s".to_string(), 2)]);
        assert_eq!(got(&t, "s", 2), pairs(&[]));
        // Its place goes to the person of the slot after it.
        assert_eq!(got(&t, "s", 3), pairs(&[("p", Direct)]));
        t.assert_consistent();
    }

    #[test]
    fn a_growing_channel_falls_out_and_is_reported() {
        let mut w = world();
        w.fill("x", "a", 250);
        let mut t = Targets::default();
        let _ = t.set_list(&w, "s", 1, spec(&["x"], &[])).unwrap();
        assert_eq!(got(&t, "s", 1).len(), 250);
        w.put("late", "x");
        let ch = t.user_changed(&w, "late");
        assert_eq!(ch.deltas.len(), 250);
        assert!(ch.deltas.iter().all(|x| x.kind.is_none()));
        assert_eq!(ch.dropped, vec![("s".to_string(), 1)]);
        assert_eq!(t.dropped("s", 1), ["x".to_string()]);
        assert_eq!(got(&t, "s", 1), pairs(&[]));
        // It comes back when it fits again, though the one who left was no recipient.
        w.take_out("late");
        let ch = t.user_changed(&w, "late");
        assert_eq!(ch.deltas.len(), 250);
        assert_eq!(ch.dropped, vec![("s".to_string(), 1)]);
        assert!(t.dropped("s", 1).is_empty());
        t.assert_consistent();
    }

    #[test]
    fn circle_is_commanders_of_one_category() {
        let mut w = Fake::default();
        for (u, ch) in [("a", "h1"), ("b", "h2"), ("c", "o1"), ("x", "h1")] {
            w.put(u, ch);
        }
        w.categories.insert("o1".into(), "other".into());
        let mut t = Targets::default();
        w.command("a");
        let ch = t.refresh_command(&w, "k");
        assert_eq!(ch.circles, vec!["a".to_string()]);
        assert!(ch.deltas.is_empty());
        assert_eq!(got(&t, "a", 9), pairs(&[]));
        w.command("b");
        w.command("c");
        let mut ch = t.refresh_command(&w, "k");
        ch.extend(t.refresh_command(&w, "other"));
        assert_eq!(ch.deltas, vec![d("a", 9, "b", Some(Command)), d("b", 9, "a", Some(Command))]);
        assert_eq!(ch.circles, vec!["b".to_string(), "c".to_string()]);
        assert_eq!(got(&t, "c", 9), pairs(&[]));
        assert!(t.recipients("x", 9).is_none());
        // The channel of "c" moves into the category.
        w.categories.insert("o1".into(), "k".into());
        let ch = t.refresh_command(&w, "k");
        assert_eq!(ch.deltas.len(), 4);
        assert_eq!(got(&t, "c", 9), pairs(&[("a", Command), ("b", Command)]));
        assert_eq!(got(&t, "a", 9), pairs(&[("b", Command), ("c", Command)]));
        // Re-hanging in h1: "x" replaces "a".
        w.command("x");
        let ch = t.refresh_command(&w, "k");
        assert_eq!(ch.circles, vec!["x".to_string()]);
        assert!(t.recipients("a", 9).is_none());
        assert_eq!(got(&t, "b", 9), pairs(&[("c", Command), ("x", Command)]));
        assert!(ch.deltas.contains(&d("a", 9, "b", None)) && ch.deltas.contains(&d("b", 9, "a", None)));
        // A commander leaves voice: gone from every circle.
        w.take_out("b");
        let mut ch = t.sender_gone("b");
        ch.extend(t.user_changed(&w, "b"));
        assert_eq!(got(&t, "x", 9), pairs(&[("c", Command)]));
        assert!(t.recipients("b", 9).is_none());
        assert!(ch.deltas.contains(&d("x", 9, "b", None)) && ch.deltas.contains(&d("b", 9, "x", None)));
        t.assert_consistent();
    }

    #[test]
    fn losing_whisper_channel_drops_the_channel_parts() {
        let mut w = world();
        w.put("a", "x");
        w.put("b", "x");
        let mut t = Targets::default();
        let _ = t.set_list(&w, "s", 1, spec(&["x"], &["b"])).unwrap();
        w.whisperers.clear();
        assert_eq!(t.user_changed(&w, "s").deltas, vec![d("s", 1, "a", None), d("s", 1, "b", Some(Direct))]);
        w.whisperers.insert("s".into());
        assert_eq!(t.user_changed(&w, "s").deltas, vec![d("s", 1, "a", Some(Announce)), d("s", 1, "b", Some(Announce))]);
    }

    #[test]
    fn oversized_or_bad_specs_are_refused() {
        let w = world();
        let mut t = Targets::default();
        let ids = |n: usize| -> Vec<Id> { (0..n).map(|i| format!("id{i}")).collect() };
        for slot in [0, 9, 10, 255] {
            assert_eq!(t.set_list(&w, "s", slot, spec(&[], &["a"])), Err(ERR_INVALID), "slot {slot}");
        }
        assert_eq!(t.set_list(&w, "s", 1, ListSpec { channels: ids(MAX_LIST_CHANNELS + 1), users: vec![] }), Err(ERR_INVALID));
        assert_eq!(t.set_list(&w, "s", 1, ListSpec { channels: vec![], users: ids(MAX_LIST_USERS + 1) }), Err(ERR_INVALID));
        assert_eq!(t.set_list(&w, "s", 1, spec(&["x", "x"], &[])), Err(ERR_INVALID));
        assert_eq!(t.set_list(&w, "s", 1, spec(&[], &["a", "b", "a"])), Err(ERR_INVALID));
        assert!(t.senders.is_empty(), "a refused list leaves nothing behind");
        // Exactly at the limits, in the first and the last slot.
        for slot in [1, 8] {
            assert!(t.set_list(&w, "s", slot, ListSpec { channels: ids(MAX_LIST_CHANNELS), users: ids(MAX_LIST_USERS) }).is_ok());
        }
        // A refused replacement keeps the list that was there.
        let mut w = w;
        w.put("id0", "id1");
        let _ = t.user_changed(&w, "id0");
        assert_eq!(t.set_list(&w, "s", 1, spec(&["x", "x"], &[])), Err(ERR_INVALID));
        assert!(t.contains("s", 1, "id0"));
        t.assert_consistent();
    }
}
