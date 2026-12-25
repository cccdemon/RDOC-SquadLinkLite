# Singularity: visibility of categories and channels — implementation plan

Spec: `docs/superpowers/specs/2026-12-25-singularity-sichtbarkeit-design.md` (German; read it first, it holds the decisions). Register entry B1 in `2026-12-25-anforderungen.md`.

## Global constraints

- Branch `feat/singularity-fluestern`, starting from the commit that adds this plan. Protocol **12**, schema **11** (migration `0011_visibility.sql`). No `#[serde(default)]` on wire types.
- Allow lists only, no denies. A member sees a channel if it holds `MANAGE_CHANNELS`, or the access in force (the channel's own, else its category's) is "everyone", or it names one of the member's roles or the member. `SEE_CHANNEL` from roles stays a precondition as today.
- **One function decides.** The server has exactly one function answering "does this member see this channel" and one answering "who receives an event about this channel / category". Every place below calls them; none decides on its own. A test should make it hard to add a broadcast that bypasses them (see Task 3).
- A command on a channel or category the member does not see is answered `not-found`, never `forbidden`.
- The UI only shows what the server sent. `src/lib/*.ts` decides what is offered.
- Code, comments, commits English; UI strings, CHANGELOG, deploy README German.
- Build commands, the shared target volume, the frontend `node_modules` symlink, the `[workspace]` workaround for src-tauri inside a worktree: as in the briefs of 2026-12-25 (see the addendum "moderation 2" of `2026-12-23-singularity-4a-text.md` and CLAUDE.md "Build hosts"). Always `--offline`, no new dependencies.

## Task 1: protocol (crates/singularity-protocol)

- [x] `Access` enum (serde-tagged): `Everyone`, `Inherit` (channels only), `Only { roles: Vec<Id>, users: Vec<Id> }`. `AccessTarget`: `Category { id }` | `Channel { id }`. Limits `MAX_ACCESS_USERS = 200`, roles bounded by `MAX_ROLES`.
- [x] `Category.restricted: bool`, `Channel.restricted: bool` (true when the access in force for it is `Only`; for a channel inheriting a restricted category too).
- [x] `ClientMsg::SetAccess { target, access }`, `ClientMsg::GetAccess { target }`, `ServerMsg::Access { req, target, access }`; `ClientMsg::CreateChannel` gains `access: Access`.
- [x] Pure rule `sees(member_roles, user_id, manage: bool, channel_access, category_access) -> bool` with tests: everyone; only roles; only users; both; channel overrides category in both directions; manager sees all; two roles add up (the Warcrafter / Citizen example: categories WoW and SC, three members, one with both roles).
- [x] `Snapshot::apply` is unchanged in kind: hidden things arrive as `ChannelDeleted` / `CategoryDeleted`, newly visible ones as upserts. Add tests that an upsert with `restricted` round-trips.
- [x] Version 12, wire-shape tests for every new variant.

**Done.** As planned, with these additions: the rule is split into three pure functions, `admits` (one access against one member), `access_in_force` (channel, else category) and `sees`; `sees` takes the category's access as `Option` (a channel without a category inherits nothing and is closed to everyone but a manager). `Access` and `AccessTarget` are tagged with `kind` (`{"kind":"only","roles":[…],"users":[…]}`), since `t` is taken by the message tag. 68 tests.

## Task 2: store (server/singularity/src/store.rs, db.rs, migration)

- [x] Migration 0011: `categories.access` and `channels.access` (text: `everyone` | `only` | for channels also `inherit`; default `everyone` for categories, `inherit` for channels), tables `access_roles(target_kind, target_id, role_id)` and `access_users(target_kind, target_id, user_id)` with cascades on role and user deletion and on the target's deletion; `DROP TABLE channel_overrides`.
- [x] `access_of(c, target)`, `set_access(c, actor, target, access, at)` (`MANAGE_CHANNELS` checked inside the transaction; unknown role or member: `NotFound`; `Inherit` on a category: `Invalid`; audit line `access`).
- [x] `visibility(c) -> Visibility`: everything needed to answer `sees` for all members in one read (roles and `MANAGE_CHANNELS` per live member, access per category and channel). Methods `sees_channel(user, channel_id)`, `sees_category(user, category_id)` (a category is seen if its own access admits the member **or** the member sees at least one channel in it), `viewers_of_channel(channel_id) -> Vec<user>`, `viewers_of_category(category_id)`.
- [x] `snapshot` filters categories, channels, `text_heads` by it and sets `restricted`.
- [x] `may_text`, `search`, `file_begin`/`file_for_download`, `members_with` callers for text events, `voice_move`: add the visibility check; not seen means `NotFound`.
- [x] A leaver or kicked member: its `access_users` rows go.
- [x] Tests for each of the above, plus the migration test (schema number, `channel_overrides` gone, defaults).

**Done.** Deviations:

- The answer lives in a module of its own, `server/singularity/src/view.rs` (`Visibility`, pure, no database): `sees_channel`, `sees_category`, `viewers_of_channel`, `viewers_of_category`, `visible(user)` and `shift(old, new, user)` (what a member is told when the view changed). `store::visibility(c)` reads it in one go. The store needs it from the voice plane and from `ws.rs` as well, so it could not stay inside `store.rs`.
- A command's own check does not load every member: `store::sees_channel(c, user, channel)` builds the same `Visibility` for that one member and asks the same method, so there is still one rule. `store::seen_channel` (the channel, or `NotFound`) is what `may_text`, `delete_message`, `voice_move`, `VoiceJoin` and `SetVoiceEncryption` start with. A test checks that the whole view and the one-member view agree.
- **Positions are counted per viewer** (not in the plan): `visible(user)` numbers what the member sees 0, 1, 2 … without holes. A hole would give away that something hidden stands there, and a hidden channel that moves would otherwise send position updates to members that do not see it. For who sees everything these are the stored positions, and only they can move things.
- The target's deletion removes its lists by two triggers (`access_category_deleted`, `access_channel_deleted`): the lists name their target by kind and id, so a foreign key cannot do it. Roles and users cascade by foreign key; a leaver's and a kicked member's rows are deleted by hand (leaving is a soft delete).
- `voice_move`: a destination the actor does not see is `NotFound`; one the moved member does not see is `Forbidden` (like a member that may not join). The plan left the second code open.
- The audit line `access` counts the listed roles and members and names none: the log is read by members (`VIEW_AUDIT`) that may not read the lists.
- `create_channel` stays (access `Inherit`) for the many tests; `create_channel_with` takes the access.
- `text_readers` moved from `ws.rs` into the store: members with the rights, cut with `viewers_of_channel`.
- `SEE_CHANNEL` is untouched: as before it gates text and the text heads, not the tree.

## Task 3: server events and commands (ws.rs, hub.rs, voice.rs)

- [x] `Hub::send_to_many(users, msg)`; replace **every** `hub.broadcast` of a message that names a channel or category (`ChannelUpserted`, `ChannelDeleted`, `CategoryUpserted`, `CategoryDeleted`, `VoiceState`, `VoiceModeChanged`, and whatever else the grep finds) by a send to the viewers. List in the plan's "Done" note which broadcasts remain and why each is safe (`ServerRenamed`, `MemberUpserted`, `MemberLeft`, `Presence`, `RoleUpserted`, `RoleDeleted`, `ServerPasswordChanged`).
- [x] `VoiceState { state: Some }` for a channel a recipient does not see is sent to that recipient as `state: None` only if it had been told an earlier state of that member in a channel it does see (a move from a visible into a hidden channel must look like leaving voice); otherwise nothing. Simplest correct form: on every voice state change send to each member either the state (sees the new channel) or `None` (does not).
- [x] `Welcome`: the snapshot's `voice` list holds only states in visible channels.
- [x] Structure commands (`RenameChannel`, `MoveChannel`, `DeleteChannel`, category ones, `SetVoiceEncryption`), `VoiceJoin`, `VoiceCommander`, whisper lists naming channels (`VoiceTargetSet`, `voice_targets.rs`): a target the actor does not see is `not-found`; recipients of a channel whisper are only occupants anyway, so no further filter there, but the command circle of a category must only be offered for categories the member sees.
- [x] **Resync on change of view.** After `SetAccess`, `SetMemberRoles`, `UpdateRole` (when `MANAGE_CHANNELS` changes), `DeleteRole`, `MoveChannel` (category change), `TransferOwner`, and `ClaimOwner`: compute each affected online member's visible set before and after, send `CategoryUpserted`/`ChannelUpserted` (+ current `VoiceState`s and nothing else) for what appeared and `ChannelDeleted`/`CategoryDeleted` for what disappeared. A member standing in a voice channel it no longer sees is taken out (`VoiceEnded { reason: "no-access" }`, like `ENDED_CHANNEL_DELETED`).
- [x] `SetAccess`, `GetAccess` handlers; `CreateChannel` with access stores it in the same transaction as the channel, so the channel is never announced wider than its access.
- [x] Tests over real connections (helpers `world`, `ask`, `voice_join`, `next_voice`, `settle` in `ws.rs`): a member without access receives nothing about the channel while it is written in, spoken in (voice state), renamed, moved, deleted; every command on it answers `not-found`; giving and taking access produces upsert and delete; losing access while in the voice channel ends the session; the Warcrafter / Citizen example end to end with three members; a manager sees everything; search and history of a hidden channel are `not-found`.

**Done.** The plan's "replace every broadcast by a send to the viewers" was not enough to be safe, so the server part is built differently:

- **No command sends a category or a channel any more.** A command changes the database. `ws::view(st)` (under `mutate`) reads the visibility fresh, compares it with the one the members were last told, and `resync` sends every connected member the difference of its own tree (`view::shift`): hidden = `ChannelDeleted` / `CategoryDeleted`, shown or changed = upsert, plus the voice states of a channel that appeared. Rename, move, delete, the voice mode and the lock mark are differences of the same kind. So "resync on change of view" is not a list of commands that must remember it; it is the only way the tree leaves the server after the snapshot. `moderate` and `mutate` call `view` before they release the lock, whatever the command was; `ClaimOwner`, `Leave` and a registration do too.
- `view` reads the database every time, so a change made past the WebSocket layer (the tests edit roles in the database directly) heals at the next call.
- `VoiceState` has one sender, `tell_voice_state`: the state to the viewers of the channel, and `None` only to who saw the member in the channel it left and does not see where it is now. The plan's "simplest correct form" (`None` to everyone that does not see the new channel) would tell a member that someone it never saw in voice did something in a hidden channel; that is not done.
- `resync` also ends the voice session of anyone standing in a channel it no longer sees (`VoiceEnded { reason: "no-access" }`) and hands the view to the voice plane (`VoiceHub::set_view`), whose whisper targets follow at once.
- **Whisper:** `World::sees` in `voice_targets.rs`. A listed channel the sender does not see matches nobody (and is not reported as dropped); it counts again once the sender sees it. **Command circle:** two commanders of one category reach each other only if each sees the other's channel. The plan said "only offered for categories the member sees"; that would still have told a commander of a commander in a hidden channel of the same category.
- `VoiceMove` and `VoiceCommander` on a member that stands in a channel the actor does not see answer `not-in-voice`, as for a member that is not in voice. Before, `VoiceMove` answered that before it checked any right, so any member could ask who is in voice.
- Structure commands need `MANAGE_CHANNELS`, and who holds it sees everything, so there is nothing to hide: without the right the answer is `forbidden` for every id, existing or not (`SetAccess` and `GetAccess` check the right in the store before they look at the target).
- **Guard against a forgotten path:** `Hub::broadcast` and `broadcast_except` refuse everything `hub::for_everyone` does not list (a `match` without a catch-all: a new `ServerMsg` does not compile until someone decides). The test `the_tree_and_voice_states_leave_through_one_door` reads `ws.rs` and fails when a tree event or a `VoiceState` is built outside `resync` / `tell_voice_state`.
- Broadcasts that remain, each for every member: `ServerRenamed`, `ServerPasswordChanged`, `RoleUpserted`, `RoleDeleted` (server and roles), `MemberUpserted`, `MemberLeft`, `Presence` (the member list is the same for all, decision 6).
- Sent to chosen members and unchanged: `VoicePeerJoined/Left`, `VoiceSecret`, `VoiceModeChanged`, `VoiceKey`, `VoiceKeyRequested` (occupants of one channel, who see it or are taken out), `VoiceMoved` (the destination is checked to be visible to the moved member), the whisper messages (see below), every reply.
- **Left as the spec says ("Flüstern zwischen Personen … bleibt, wie es ist"):** a whisper list of persons still reaches a member in a channel the sender does not see. The sender's `VoiceTarget` then names that member's voice session with the id of its channel (needed to check the session key's signature), so a member can learn that someone is in voice, and group people by an opaque channel id. Not the name. Documented in the deploy README and the changelog; closing it would mean that persons in hidden channels cannot be whispered to.

## Task 4: client core and shell

- [x] `apps/singularity-client`: `reply_req` knows `Access`; `VoiceEnded { reason: "no-access" }` ends the session like the other reasons; nothing else should be needed (hidden things arrive as deletions). `sg-smoke`: `create-channel --only-roles/--only-users`, `set-access`, so `e2e/text.sh` can use it.
- [x] `src-tauri`: `valid_request` for `SetAccess`, `GetAccess`, the new `CreateChannel` shape; tests.

**Done.** As planned. `sg-smoke` additionally got `get-access` and takes a channel as `id:<channel id>` for `say`, `history`, `search`, `fetch`, `edit`, `unsay`: without that a tool that looks channels up in its own snapshot could never ask the server about a channel it does not see, and the e2e test would prove nothing. The shell refuses `Inherit` on a category and a list that names an id twice.

## Task 5: frontend

- [x] Types in `src/lib/singularity.ts` (`Access`, `restricted`, new messages, exhaustive switch), `voiceLeftText("no-access")` = "Du hast keinen Zugang mehr zu diesem Kanal."
- [x] `src/lib/access.ts` (pure, tested): the draft of the dialog (everyone / inherit / only + chosen roles and members), what to send, a one-line summary ("Nur für: Warcrafter, 2 Mitglieder").
- [x] `ChannelTree.tsx`: a lock mark on restricted categories and channels; menu entry "Sichtbarkeit" for holders of `MANAGE_CHANNELS`; the create-channel dialog offers the access.
- [x] `AccessDialog` (new file): loads with `GetAccess`, role checklist, member picker (search by name, shows the fingerprint next to equal names, stores ids), the fixed line "Wer Kanäle verwalten darf, sieht jeden Kanal.", for a channel the option "Wie die Kategorie".
- [x] When the selected channel disappears (deleted or hidden), the view falls back to no selection (check that `ServerView` already does this for deletions).

**Done.** `AccessDialog.tsx` holds the dialog, the fields shared with "Kanal anlegen" (`AccessFields`, `NewChannelDialog`) and the lock. `NameDialog` got an `extra` slot for them. The role "Mitglied" is not offered in the checklist (everyone holds it: that is "Für alle sichtbar"); roles that manage channels are marked "sieht ohnehin jeden Kanal". Listed members that have left are dropped when the dialog saves (the server refuses a list that names one). `ServerView` already fell back to the member list when the selected channel is gone (`channel = snap.channels.find(…) ?? null`); nothing to change. **Nobody has looked at the UI:** it compiles and its pure part is tested, the dialog itself was never opened.

## Task 6: docs and checks

- [x] `e2e/text.sh`: a private channel and a member that does not see it (history, search, file ticket all refused; the member's snapshot does not list it).
- [x] CHANGELOG (Breaking: protocol 12 / schema 11; Neu), `deploy/singularity/README.md` update note, CLAUDE.md (protocol number, counts, a rules paragraph "Singularity visibility rules": the two deciding functions, `not-found`, resync, managers see all, known limits from the spec).
- [x] All checks: protocol, server (+ test-hooks), client, src-tauri, vitest, clippy in both roots, `IMG=subraum-rust-local bash e2e/text.sh`.
- [x] Tick these boxes and add a "Done" note per task with what deviated.

**Done (2026-12-25).** On the final state:

- `cargo test --offline -p singularity-protocol -p singularity-client`: protocol 68, client 283, sg-load 30, all passed.
- `cargo test --offline -p subraum-singularity --features test-hooks`: 373 + 4, all passed.
- `cargo clippy --offline --workspace --all-targets --features subraum-singularity/test-hooks -- -D warnings`: clean.
- src-tauri (macOS, native): `cargo test --offline` 130 passed; `cargo clippy --offline --all-targets -- -D warnings` clean.
- Frontend: `pnpm build` passes, `pnpm test` 358 passed in 14 files.
- `IMG=subraum-rust-local bash e2e/text.sh`: PASS, 24 checks (10 of them new: the private channel, before and after the restart).

Not done: `e2e/test-all.sh`, `e2e/singularity.sh` and `e2e/whisper.sh` were not run (the order was text.sh only); the status table of the web site (`server/init/src/i18n.rs`) was not touched, because nothing is rolled out; nobody has seen the UI. `e2e/text.sh` covers visibility by a named member only; visibility by role and in voice is covered by the server tests over real connections.

## Rollout

Not part of the build. After review: back up the volume on LXC 115, build the image, switch (schema 11 is one-way), note it here.

## Review and rollout (coordinator)

- Review 2026-12-25: the agent's report and its list of every place a channel reaches a member were read; `view.rs` and the rule `sees` were read in full; the rest by diff overview. The branch was merged by cherry-pick (one conflict, in the register) and **every check was rerun on the merged state**: protocol 68, server 373 + 4, client 283 + 30, src-tauri 130, vitest 358, clippy clean in both roots, `e2e/text.sh` PASS (24 checks, with the private channel), `e2e/whisper.sh` PASS over UDP and the fallback (run because `voice_targets.rs` changed). Not run: `e2e/test-all.sh`, `e2e/singularity.sh`.
- Decided by the user on 2026-12-25 after the build: whispering to a person in a channel the sender does not see stays possible (register B14); admins see every private channel.

> **Rolled out 2026-12-25, 09:55 UTC** (standing permission for LXC 115): `subraum-singularity:vis-389c59c` (also `latest`), protocol 12 / schema 11. Volume saved before the switch to `/root/backups/singularity-data-20261225-095534.tgz`; the previous image is tagged `before-vis-20261225-095534` (= `mod2-d1c30a0`). Checked: same server id, `healthz` 200, a headless member (plain member, no channel restricted yet) logged in with protocol 12 and sees 3 categories and 12 channels as before. Not checked there: restricting anything, the dialog, voice after the switch. Matching app: `test-build/0.5.0-vis-389c59c`.
