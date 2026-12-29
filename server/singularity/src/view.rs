//! Who sees which category and channel.
//!
//! [`Visibility`] is the whole answer for one moment: every live member
//! with its roles, every category and channel with its access. It is read
//! from the database in one go ([`crate::store::visibility`]) and is the
//! ONLY place the server decides visibility:
//!
//! - [`Visibility::sees_channel`] / [`Visibility::sees_category`]: does
//!   this member see it (the rule itself is `singularity_protocol::sees`);
//! - [`Visibility::viewers_of_channel`] / [`Visibility::viewers_of_category`]:
//!   who receives an event about it;
//! - [`shift`]: what a member must be told when the answer changed.
//!
//! Pure data and rules, no database and no sockets.

use std::collections::{HashMap, HashSet};

use singularity_protocol::{access_in_force, admits, sees, Access, Category, Channel, ChannelKind, Id, ServerMsg};

/// What the rule needs to know about one member.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Seer {
    pub roles: Vec<Id>,
    /// Holds `MANAGE_CHANNELS`: sees everything.
    pub manage: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Visibility {
    members: HashMap<Id, Seer>,
    /// In position order, `restricted` filled in.
    categories: Vec<(Category, Access)>,
    /// By category, then position, `restricted` filled in.
    channels: Vec<(Channel, Access)>,
    /// Everyone sees everything, known or not. Only [`Visibility::open`]
    /// sets it, and that exists in this crate's unit tests only.
    open: bool,
}

impl Visibility {
    /// `restricted` of the categories and channels handed in is ignored and
    /// set here from the access.
    pub fn new(members: HashMap<Id, Seer>, mut categories: Vec<(Category, Access)>, mut channels: Vec<(Channel, Access)>) -> Self {
        categories.sort_by(|a, b| (a.0.position, &a.0.id).cmp(&(b.0.position, &b.0.id)));
        channels.sort_by(|a, b| (&a.0.category_id, a.0.position, &a.0.id).cmp(&(&b.0.category_id, b.0.position, &b.0.id)));
        for (category, access) in &mut categories {
            category.restricted = matches!(access, Access::Only { .. });
        }
        for (channel, access) in &mut channels {
            let of_category = categories.iter().find(|(k, _)| k.id == channel.category_id).map(|(_, a)| a);
            // Nothing to inherit from is closed, so it is marked as well.
            channel.restricted = !matches!(access_in_force(access, of_category), Some(Access::Everyone));
        }
        Visibility { members, categories, channels, open: false }
    }

    /// For the unit tests of the voice plane, which know no channel tree:
    /// everyone sees every channel.
    #[cfg(test)]
    pub fn open() -> Self {
        Visibility { open: true, ..Default::default() }
    }

    fn category_access(&self, id: &str) -> Option<&Access> {
        self.categories.iter().find(|(k, _)| k.id == id).map(|(_, a)| a)
    }

    fn sees_entry(&self, user: &str, seer: &Seer, channel: &Channel, access: &Access) -> bool {
        sees(&seer.roles, user, seer.manage, access, self.category_access(&channel.category_id))
    }

    /// A live member this view knows.
    pub fn knows(&self, user: &str) -> bool {
        self.members.contains_key(user)
    }

    /// THE question "does this member see this channel". False for an
    /// unknown member and for an unknown channel.
    pub fn sees_channel(&self, user: &str, channel_id: &str) -> bool {
        if self.open {
            return true;
        }
        let Some(seer) = self.members.get(user) else { return false };
        self.channels.iter().find(|(c, _)| c.id == channel_id).is_some_and(|(c, a)| self.sees_entry(user, seer, c, a))
    }

    /// A category is seen by who its own access admits, and by who sees at
    /// least one channel in it (that channel would hang in the air otherwise).
    pub fn sees_category(&self, user: &str, category_id: &str) -> bool {
        if self.open {
            return true;
        }
        let Some(seer) = self.members.get(user) else { return false };
        let Some(access) = self.category_access(category_id) else { return false };
        seer.manage
            || admits(&seer.roles, user, access)
            || self.channels.iter().any(|(c, a)| c.category_id == category_id && self.sees_entry(user, seer, c, a))
    }

    /// THE question "who receives an event about this channel", sorted.
    pub fn viewers_of_channel(&self, channel_id: &str) -> Vec<Id> {
        // The same answer as `sees_channel` for every member, with the
        // channel looked up once.
        let Some((channel, access)) = self.channels.iter().find(|(c, _)| c.id == channel_id) else { return Vec::new() };
        let mut out: Vec<Id> = self.members.iter().filter(|(user, seer)| self.sees_entry(user, seer, channel, access)).map(|(user, _)| user.clone()).collect();
        out.sort();
        out
    }

    /// Who receives an event about this category, sorted.
    pub fn viewers_of_category(&self, category_id: &str) -> Vec<Id> {
        let mut out: Vec<Id> = self.members.keys().filter(|u| self.sees_category(u, category_id)).cloned().collect();
        out.sort();
        out
    }

    /// The channel as it is told to who sees it.
    pub fn channel(&self, channel_id: &str) -> Option<&Channel> {
        self.channels.iter().find(|(c, _)| c.id == channel_id).map(|(c, _)| c)
    }

    /// Everything `user` sees: the categories in position order, the
    /// channels by category and position.
    ///
    /// The positions are counted among what the member sees (0, 1, 2 ...
    /// without holes): a hole would give away that something hidden stands
    /// there, and a hidden channel that moves would move the visible ones.
    /// For who sees everything these are the stored positions.
    pub fn visible(&self, user: &str) -> (Vec<Category>, Vec<Channel>) {
        let Some(seer) = self.members.get(user) else { return (Vec::new(), Vec::new()) };
        let mut channels: Vec<Channel> = self.channels.iter().filter(|(c, a)| self.sees_entry(user, seer, c, a)).map(|(c, _)| c.clone()).collect();
        let mut next = 0;
        for i in 0..channels.len() {
            if i > 0 && channels[i - 1].category_id != channels[i].category_id {
                next = 0;
            }
            channels[i].position = next;
            next += 1;
        }
        let with_channel: HashSet<&Id> = channels.iter().map(|c| &c.category_id).collect();
        let mut categories: Vec<Category> = self
            .categories
            .iter()
            .filter(|(k, a)| seer.manage || admits(&seer.roles, user, a) || with_channel.contains(&k.id))
            .map(|(k, _)| k.clone())
            .collect();
        for (i, k) in categories.iter_mut().enumerate() {
            k.position = i as u32;
        }
        (categories, channels)
    }

    /// THE start channel of `user`: the channel the admission names
    /// (`configured`, as stored) if it is a text channel the member sees;
    /// otherwise the default, the first text channel the member sees in
    /// the order of its tree (category position, then channel position).
    /// `None` when it sees no text channel, and for a member this view
    /// does not know (one that waits for its admission).
    pub fn start_channel(&self, user: &str, configured: Option<&str>) -> Option<Id> {
        let (categories, channels) = self.visible(user);
        let text = |c: &&Channel| c.kind == ChannelKind::Text;
        if let Some(id) = configured {
            if channels.iter().filter(text).any(|c| c.id == id) {
                return Some(id.to_string());
            }
        }
        categories.iter().find_map(|k| channels.iter().filter(text).filter(|c| c.category_id == k.id).min_by_key(|c| c.position)).map(|c| c.id.clone())
    }
}

/// What one member must be told after the view changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shift {
    /// In the order to send: channels that are gone, categories that are
    /// gone, categories that came or changed, channels that came or changed.
    pub msgs: Vec<ServerMsg>,
    /// Channels the member did not see before and sees now: it knows
    /// nothing about who is in voice there.
    pub appeared: Vec<Id>,
}

/// The difference between what `user` saw in `old` and sees in `new`, as
/// the events that carry its client from the one to the other. A category
/// or channel that is hidden from now on is a deletion, one that is shown
/// from now on an upsert: for the member it is the same as one that never
/// existed or was just made. Renaming, moving, the lock mark and the voice
/// mode are differences of the same kind.
pub fn shift(old: &Visibility, new: &Visibility, user: &str) -> Shift {
    let (old_cats, old_chans) = old.visible(user);
    let (new_cats, new_chans) = new.visible(user);
    let mut out = Shift::default();
    for c in old_chans.iter().filter(|c| !new_chans.iter().any(|n| n.id == c.id)) {
        out.msgs.push(ServerMsg::ChannelDeleted { id: c.id.clone() });
    }
    for k in old_cats.iter().filter(|k| !new_cats.iter().any(|n| n.id == k.id)) {
        out.msgs.push(ServerMsg::CategoryDeleted { id: k.id.clone() });
    }
    for k in &new_cats {
        if old_cats.iter().find(|o| o.id == k.id) != Some(k) {
            out.msgs.push(ServerMsg::CategoryUpserted { category: k.clone() });
        }
    }
    for c in &new_chans {
        match old_chans.iter().find(|o| o.id == c.id) {
            Some(o) if o == c => {}
            Some(_) => out.msgs.push(ServerMsg::ChannelUpserted { channel: c.clone() }),
            None => {
                out.msgs.push(ServerMsg::ChannelUpserted { channel: c.clone() });
                out.appeared.push(c.id.clone());
            }
        }
    }
    out
}

/// The restricted channels whose set of viewers differs between `old` and
/// `new`, each with the members that see it in both: they are the ones to
/// tell that who else has access changed. (Who sees it only now learns of
/// the channel itself, who no longer does of its "deletion".)
///
/// A channel that is restricted in neither view is left out, whoever came
/// or went: everyone sees it, and the member list says who everyone is.
/// A channel that exists in only one of the views is left out as well.
pub fn viewer_changes(old: &Visibility, new: &Visibility) -> Vec<(Id, Vec<Id>)> {
    let mut out = Vec::new();
    for (before, _) in &old.channels {
        let Some(after) = new.channel(&before.id) else { continue };
        if !before.restricted && !after.restricted {
            continue;
        }
        let (was, is) = (old.viewers_of_channel(&before.id), new.viewers_of_channel(&before.id));
        if was != is {
            out.push((before.id.clone(), was.into_iter().filter(|u| is.contains(u)).collect()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use singularity_protocol::ChannelKind;

    fn ids(v: &[&str]) -> Vec<Id> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn only(roles: &[&str], users: &[&str]) -> Access {
        Access::Only { roles: ids(roles), users: ids(users) }
    }

    fn cat(id: &str, position: u32, access: Access) -> (Category, Access) {
        (Category { id: id.into(), name: id.to_uppercase(), position, restricted: false }, access)
    }

    fn chan(id: &str, category: &str, position: u32, access: Access) -> (Channel, Access) {
        (Channel { id: id.into(), category_id: category.into(), kind: ChannelKind::Text, name: id.into(), position, e2e: false, restricted: false }, access)
    }

    fn members(list: &[(&str, &[&str], bool)]) -> HashMap<Id, Seer> {
        list.iter().map(|(id, roles, manage)| (id.to_string(), Seer { roles: ids(roles), manage: *manage })).collect()
    }

    /// Two games, one role each; "b" plays both, "n" neither, "o" manages.
    fn games() -> Visibility {
        Visibility::new(
            members(&[("w", &["member", "warcrafter"], false), ("c", &["member", "citizen"], false), ("b", &["member", "warcrafter", "citizen"], false), ("n", &["member"], false), ("o", &["owner"], true)]),
            vec![cat("wow", 0, only(&["warcrafter"], &[])), cat("sc", 1, only(&["citizen"], &[])), cat("lobby", 2, Access::Everyone)],
            vec![chan("raid", "wow", 0, Access::Inherit), chan("hangar", "sc", 0, Access::Inherit), chan("talk", "lobby", 0, Access::Inherit)],
        )
    }

    fn seen(v: &Visibility, user: &str) -> (Vec<String>, Vec<String>) {
        let (k, c) = v.visible(user);
        (k.into_iter().map(|k| k.id).collect(), c.into_iter().map(|c| c.id).collect())
    }

    #[test]
    fn warcrafter_and_citizen() {
        let v = games();
        assert_eq!(seen(&v, "w"), (ids(&["wow", "lobby"]), ids(&["talk", "raid"])));
        assert_eq!(seen(&v, "c"), (ids(&["sc", "lobby"]), ids(&["talk", "hangar"])));
        assert_eq!(seen(&v, "b"), (ids(&["wow", "sc", "lobby"]), ids(&["talk", "hangar", "raid"])));
        assert_eq!(seen(&v, "n"), (ids(&["lobby"]), ids(&["talk"])));
        assert_eq!(seen(&v, "o"), (ids(&["wow", "sc", "lobby"]), ids(&["talk", "hangar", "raid"])));
        assert_eq!(v.viewers_of_channel("raid"), ids(&["b", "o", "w"]));
        assert_eq!(v.viewers_of_channel("hangar"), ids(&["b", "c", "o"]));
        assert_eq!(v.viewers_of_channel("talk"), ids(&["b", "c", "n", "o", "w"]));
        assert_eq!(v.viewers_of_category("wow"), ids(&["b", "o", "w"]));
        assert!(v.sees_channel("w", "raid") && !v.sees_channel("w", "hangar"));
        assert!(v.sees_category("c", "sc") && !v.sees_category("c", "wow"));
    }

    #[test]
    fn the_start_channel_is_the_set_one_if_seen_else_the_first_text_channel_in_tree_order() {
        let mut v = games();
        // The default: first by category position (not by id), then channel position.
        assert_eq!(v.start_channel("w", None).as_deref(), Some("raid"));
        assert_eq!(v.start_channel("c", None).as_deref(), Some("hangar"));
        assert_eq!(v.start_channel("b", None).as_deref(), Some("raid"));
        // Set: who sees it gets it, who does not gets its default.
        assert_eq!(v.start_channel("b", Some("talk")).as_deref(), Some("talk"));
        assert_eq!(v.start_channel("w", Some("hangar")).as_deref(), Some("raid"));
        // Gone, or not a text channel: the default.
        assert_eq!(v.start_channel("n", Some("nope")).as_deref(), Some("talk"));
        v.channels.iter_mut().find(|(c, _)| c.id == "talk").unwrap().0.kind = ChannelKind::Voice;
        assert_eq!(v.start_channel("b", Some("talk")).as_deref(), Some("raid"));
        // No text channel in sight, or not known (waiting): none.
        assert_eq!(v.start_channel("n", None), None);
        assert_eq!(v.start_channel("stranger", Some("raid")), None);
        // Within a category the lowest position counts.
        let v = Visibility::new(members(&[("a", &["member"], false)]), vec![cat("k", 0, Access::Everyone)], vec![chan("late", "k", 3, Access::Inherit), chan("early", "k", 1, Access::Inherit)]);
        assert_eq!(v.start_channel("a", None).as_deref(), Some("early"));
    }

    #[test]
    fn sees_and_visible_and_viewers_agree() {
        let v = Visibility::new(
            members(&[("a", &["member"], false), ("b", &["member", "r"], false), ("m", &["admin"], true)]),
            vec![cat("k1", 0, Access::Everyone), cat("k2", 1, only(&["r"], &[])), cat("k3", 2, only(&[], &[]))],
            vec![
                chan("open", "k1", 0, Access::Inherit),
                chan("priv", "k1", 1, only(&[], &["a"])),
                chan("in", "k2", 0, Access::Inherit),
                chan("out", "k2", 1, Access::Everyone),
                chan("none", "k3", 0, Access::Inherit),
                chan("lost", "gone", 0, Access::Inherit),
            ],
        );
        for user in ["a", "b", "m", "stranger"] {
            let (cats, chans) = v.visible(user);
            for id in ["open", "priv", "in", "out", "none", "lost", "nope"] {
                assert_eq!(chans.iter().any(|c| c.id == id), v.sees_channel(user, id), "{user} {id}");
                assert_eq!(v.viewers_of_channel(id).iter().any(|u| u == user), v.sees_channel(user, id), "{user} {id}");
            }
            for id in ["k1", "k2", "k3", "nope"] {
                assert_eq!(cats.iter().any(|k| k.id == id), v.sees_category(user, id), "{user} {id}");
                assert_eq!(v.viewers_of_category(id).iter().any(|u| u == user), v.sees_category(user, id), "{user} {id}");
            }
        }
        assert_eq!(seen(&v, "a"), (ids(&["k1", "k2"]), ids(&["open", "priv", "out"])), "k2 only for its open channel");
        assert_eq!(seen(&v, "b"), (ids(&["k1", "k2"]), ids(&["open", "in", "out"])));
        assert_eq!(seen(&v, "m").1.len(), 6, "a manager sees everything, the orphan included");
        assert_eq!(seen(&v, "stranger"), (vec![], vec![]));
        // Unknown ids and unknown members see nothing and are seen by nobody.
        assert!(!v.sees_channel("m", "nope") && !v.sees_category("m", "nope"));
        assert!(v.viewers_of_channel("nope").is_empty());
        assert!(v.knows("a") && !v.knows("stranger"));
    }

    #[test]
    fn the_lock_mark_follows_the_access_in_force() {
        let v = Visibility::new(
            members(&[("m", &[], true)]),
            vec![cat("k1", 0, Access::Everyone), cat("k2", 1, only(&["r"], &[]))],
            vec![
                chan("a", "k1", 0, Access::Inherit),
                chan("b", "k1", 1, only(&["r"], &[])),
                chan("c", "k2", 0, Access::Inherit),
                chan("d", "k2", 1, Access::Everyone),
                chan("e", "gone", 0, Access::Inherit),
            ],
        );
        let (cats, chans) = v.visible("m");
        assert_eq!(cats.iter().map(|k| (k.id.as_str(), k.restricted)).collect::<Vec<_>>(), vec![("k1", false), ("k2", true)]);
        let mut marks: Vec<(&str, bool)> = chans.iter().map(|c| (c.id.as_str(), c.restricted)).collect();
        marks.sort();
        assert_eq!(marks, vec![("a", false), ("b", true), ("c", true), ("d", false), ("e", true)]);
        assert_eq!(v.channel("b").map(|c| c.restricted), Some(true));
    }

    #[test]
    fn shift_tells_what_came_went_and_changed() {
        let old = games();
        // "w" loses its role; the hangar opens for everyone; talk is renamed.
        let mut new = games();
        new.members.get_mut("w").unwrap().roles = ids(&["member"]);
        new = Visibility::new(
            new.members.clone(),
            vec![cat("wow", 0, only(&["warcrafter"], &[])), cat("sc", 1, only(&["citizen"], &[])), cat("lobby", 2, Access::Everyone)],
            vec![chan("raid", "wow", 0, Access::Inherit), chan("hangar", "sc", 0, Access::Everyone), {
                let mut t = chan("talk", "lobby", 0, Access::Inherit);
                t.0.name = "Gerede".into();
                t
            }],
        );
        let s = shift(&old, &new, "w");
        let kinds: Vec<String> = s
            .msgs
            .iter()
            .map(|m| match m {
                ServerMsg::ChannelDeleted { id } => format!("-ch {id}"),
                ServerMsg::CategoryDeleted { id } => format!("-cat {id}"),
                ServerMsg::CategoryUpserted { category } => format!("+cat {}", category.id),
                ServerMsg::ChannelUpserted { channel } => format!("+ch {} {}", channel.id, channel.name),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(kinds, vec!["-ch raid", "-cat wow", "+cat sc", "+ch talk Gerede", "+ch hangar hangar"]);
        assert_eq!(s.appeared, ids(&["hangar"]));
        // Someone whose view did not change hears of the rename and of the
        // hangar's lock coming off, and nothing else.
        let s = shift(&old, &new, "c");
        assert_eq!(s.msgs.len(), 2);
        assert!(s.msgs.iter().any(|m| matches!(m, ServerMsg::ChannelUpserted { channel } if channel.id == "hangar" && !channel.restricted)));
        assert!(s.appeared.is_empty());
        // Nothing changed: nothing to say. An unknown member: nothing either.
        assert_eq!(shift(&old, &old, "b"), Shift::default());
        assert_eq!(shift(&old, &new, "stranger"), Shift::default());
    }

    #[test]
    fn viewer_changes_name_the_restricted_channels_and_who_stayed() {
        // "k1" is open with a private channel in it, "k2" is for role "r".
        let world = |who: &[(&str, &[&str], bool)], k2: Access, priv_access: Access, talk: Access| {
            Visibility::new(
                members(who),
                vec![cat("k1", 0, Access::Everyone), cat("k2", 1, k2)],
                vec![chan("talk", "k1", 0, talk), chan("priv", "k1", 1, priv_access), chan("club", "k2", 0, Access::Inherit)],
            )
        };
        let people: &[(&str, &[&str], bool)] = &[("a", &["member"], false), ("b", &["member"], false), ("c", &["member", "r"], false), ("o", &["owner"], true)];
        let base = || world(people, only(&["r"], &[]), only(&[], &["a"]), Access::Inherit);
        let changes = |new: &Visibility| viewer_changes(&base(), new);
        assert!(changes(&base()).is_empty(), "nothing changed");
        // A member is added to the list: those that saw it before are told, the newcomer is not.
        assert_eq!(changes(&world(people, only(&["r"], &[]), only(&[], &["a", "b"]), Access::Inherit)), vec![("priv".to_string(), ids(&["a", "o"]))]);
        // Removed from it: the one that left is not among those told.
        assert_eq!(changes(&world(people, only(&["r"], &[]), only(&[], &[]), Access::Inherit)), vec![("priv".to_string(), ids(&["o"]))]);
        // A role gained: the channel that follows its category's list.
        let gained: &[(&str, &[&str], bool)] = &[("a", &["member"], false), ("b", &["member", "r"], false), ("c", &["member", "r"], false), ("o", &["owner"], true)];
        assert_eq!(changes(&world(gained, only(&["r"], &[]), only(&[], &["a"]), Access::Inherit)), vec![("club".to_string(), ids(&["c", "o"]))]);
        // The role is deleted: nobody holds it, the category lists a role that is gone.
        let deleted: &[(&str, &[&str], bool)] = &[("a", &["member"], false), ("b", &["member"], false), ("c", &["member"], false), ("o", &["owner"], true)];
        assert_eq!(changes(&world(deleted, only(&[], &[]), only(&[], &["a"]), Access::Inherit)), vec![("club".to_string(), ids(&["o"]))]);
        // The category's access changes under the channel that inherits it.
        assert_eq!(changes(&world(people, only(&["r"], &["a"]), only(&[], &["a"]), Access::Inherit)), vec![("club".to_string(), ids(&["c", "o"]))]);
        // From "only" to "everyone" and back: restricted in one of the two views is enough.
        let open = world(people, only(&["r"], &[]), Access::Everyone, Access::Inherit);
        assert_eq!(viewer_changes(&base(), &open), vec![("priv".to_string(), ids(&["a", "o"]))]);
        assert_eq!(viewer_changes(&open, &base()), vec![("priv".to_string(), ids(&["a", "o"]))]);
        // Someone becomes a manager: it sees every restricted channel from now on.
        let manager: &[(&str, &[&str], bool)] = &[("a", &["member"], false), ("b", &["member", "admin"], true), ("c", &["member", "r"], false), ("o", &["owner"], true)];
        assert_eq!(changes(&world(manager, only(&["r"], &[]), only(&[], &["a"]), Access::Inherit)), vec![("priv".to_string(), ids(&["a", "o"])), ("club".to_string(), ids(&["c", "o"]))]);
        // A new member, and one that left: an open channel has no entry
        // (the member list says it), a restricted one only if the
        // newcomer is admitted.
        let joined: &[(&str, &[&str], bool)] = &[("a", &["member"], false), ("b", &["member"], false), ("c", &["member", "r"], false), ("n", &["member"], false), ("o", &["owner"], true)];
        assert!(changes(&world(joined, only(&["r"], &[]), only(&[], &["a"]), Access::Inherit)).is_empty());
        let left: &[(&str, &[&str], bool)] = &[("a", &["member"], false), ("c", &["member", "r"], false), ("o", &["owner"], true)];
        assert!(changes(&world(left, only(&["r"], &[]), only(&[], &["a"]), Access::Inherit)).is_empty());
        let listed_left: &[(&str, &[&str], bool)] = &[("b", &["member"], false), ("c", &["member", "r"], false), ("o", &["owner"], true)];
        assert_eq!(changes(&world(listed_left, only(&["r"], &[]), only(&[], &[]), Access::Inherit)), vec![("priv".to_string(), ids(&["o"]))]);
        // The same list written differently, a rename, a move: no change of who sees it.
        let mut renamed = base();
        renamed.channels.iter_mut().for_each(|(c, _)| c.name = format!("{}!", c.name));
        assert!(changes(&renamed).is_empty());
        // A channel that exists on one side only is the tree's business (an upsert or a deletion).
        let without = Visibility::new(members(people), vec![cat("k1", 0, Access::Everyone), cat("k2", 1, only(&["r"], &[]))], vec![chan("talk", "k1", 0, Access::Inherit), chan("club", "k2", 0, Access::Inherit)]);
        assert!(viewer_changes(&base(), &without).is_empty() && viewer_changes(&without, &base()).is_empty());
        // Whoever is told saw the channel before and sees it now.
        for (channel, told) in changes(&world(manager, only(&["r"], &["a"]), only(&[], &["b"]), only(&[], &["c"]))) {
            for user in told {
                assert!(base().sees_channel(&user, &channel), "{user} {channel}");
            }
        }
    }

    #[test]
    fn positions_have_no_holes_for_anyone() {
        let build = |hidden_at: u32| {
            let mut chans = vec![chan("a", "k1", 0, Access::Inherit), chan("b", "k1", 1, Access::Inherit), chan("c", "k1", 2, Access::Inherit)];
            chans.insert(hidden_at as usize, chan("secret", "k1", 0, only(&[], &[])));
            for (i, c) in chans.iter_mut().enumerate() {
                c.0.position = i as u32;
            }
            Visibility::new(
                members(&[("u", &["member"], false), ("m", &[], true)]),
                vec![cat("k0", 0, only(&[], &[])), cat("k1", 1, Access::Everyone), cat("k2", 2, Access::Everyone)],
                chans,
            )
        };
        let v = build(1);
        let (cats, chans) = v.visible("u");
        assert_eq!(cats.iter().map(|k| (k.id.as_str(), k.position)).collect::<Vec<_>>(), vec![("k1", 0), ("k2", 1)]);
        assert_eq!(chans.iter().map(|c| (c.id.as_str(), c.position)).collect::<Vec<_>>(), vec![("a", 0), ("b", 1), ("c", 2)]);
        // Who sees everything gets the stored positions.
        let (cats, chans) = v.visible("m");
        assert_eq!(cats.iter().map(|k| k.position).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert_eq!(chans.iter().map(|c| (c.id.as_str(), c.position)).collect::<Vec<_>>(), vec![("a", 0), ("secret", 1), ("b", 2), ("c", 3)]);
        // The hidden channel moves: nothing changes for who does not see it.
        assert_eq!(shift(&v, &build(3), "u"), Shift::default());
        assert_eq!(shift(&v, &build(3), "m").msgs.len(), 3);
    }

    #[test]
    fn the_empty_view_is_closed_and_the_open_one_is_for_tests() {
        let v = Visibility::default();
        assert!(!v.sees_channel("a", "x") && !v.sees_category("a", "k") && v.viewers_of_channel("x").is_empty());
        assert!(Visibility::open().sees_channel("a", "x"));
    }
}
