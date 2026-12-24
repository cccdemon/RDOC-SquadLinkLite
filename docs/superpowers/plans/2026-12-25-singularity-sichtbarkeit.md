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

- [ ] Migration 0011: `categories.access` and `channels.access` (text: `everyone` | `only` | for channels also `inherit`; default `everyone` for categories, `inherit` for channels), tables `access_roles(target_kind, target_id, role_id)` and `access_users(target_kind, target_id, user_id)` with cascades on role and user deletion and on the target's deletion; `DROP TABLE channel_overrides`.
- [ ] `access_of(c, target)`, `set_access(c, actor, target, access, at)` (`MANAGE_CHANNELS` checked inside the transaction; unknown role or member: `NotFound`; `Inherit` on a category: `Invalid`; audit line `access`).
- [ ] `visibility(c) -> Visibility`: everything needed to answer `sees` for all members in one read (roles and `MANAGE_CHANNELS` per live member, access per category and channel). Methods `sees_channel(user, channel_id)`, `sees_category(user, category_id)` (a category is seen if its own access admits the member **or** the member sees at least one channel in it), `viewers_of_channel(channel_id) -> Vec<user>`, `viewers_of_category(category_id)`.
- [ ] `snapshot` filters categories, channels, `text_heads` by it and sets `restricted`.
- [ ] `may_text`, `search`, `file_begin`/`file_for_download`, `members_with` callers for text events, `voice_move`: add the visibility check; not seen means `NotFound`.
- [ ] A leaver or kicked member: its `access_users` rows go.
- [ ] Tests for each of the above, plus the migration test (schema number, `channel_overrides` gone, defaults).

## Task 3: server events and commands (ws.rs, hub.rs, voice.rs)

- [ ] `Hub::send_to_many(users, msg)`; replace **every** `hub.broadcast` of a message that names a channel or category (`ChannelUpserted`, `ChannelDeleted`, `CategoryUpserted`, `CategoryDeleted`, `VoiceState`, `VoiceModeChanged`, and whatever else the grep finds) by a send to the viewers. List in the plan's "Done" note which broadcasts remain and why each is safe (`ServerRenamed`, `MemberUpserted`, `MemberLeft`, `Presence`, `RoleUpserted`, `RoleDeleted`, `ServerPasswordChanged`).
- [ ] `VoiceState { state: Some }` for a channel a recipient does not see is sent to that recipient as `state: None` only if it had been told an earlier state of that member in a channel it does see (a move from a visible into a hidden channel must look like leaving voice); otherwise nothing. Simplest correct form: on every voice state change send to each member either the state (sees the new channel) or `None` (does not).
- [ ] `Welcome`: the snapshot's `voice` list holds only states in visible channels.
- [ ] Structure commands (`RenameChannel`, `MoveChannel`, `DeleteChannel`, category ones, `SetVoiceEncryption`), `VoiceJoin`, `VoiceCommander`, whisper lists naming channels (`VoiceTargetSet`, `voice_targets.rs`): a target the actor does not see is `not-found`; recipients of a channel whisper are only occupants anyway, so no further filter there, but the command circle of a category must only be offered for categories the member sees.
- [ ] **Resync on change of view.** After `SetAccess`, `SetMemberRoles`, `UpdateRole` (when `MANAGE_CHANNELS` changes), `DeleteRole`, `MoveChannel` (category change), `TransferOwner`, and `ClaimOwner`: compute each affected online member's visible set before and after, send `CategoryUpserted`/`ChannelUpserted` (+ current `VoiceState`s and nothing else) for what appeared and `ChannelDeleted`/`CategoryDeleted` for what disappeared. A member standing in a voice channel it no longer sees is taken out (`VoiceEnded { reason: "no-access" }`, like `ENDED_CHANNEL_DELETED`).
- [ ] `SetAccess`, `GetAccess` handlers; `CreateChannel` with access stores it in the same transaction as the channel, so the channel is never announced wider than its access.
- [ ] Tests over real connections (helpers `world`, `ask`, `voice_join`, `next_voice`, `settle` in `ws.rs`): a member without access receives nothing about the channel while it is written in, spoken in (voice state), renamed, moved, deleted; every command on it answers `not-found`; giving and taking access produces upsert and delete; losing access while in the voice channel ends the session; the Warcrafter / Citizen example end to end with three members; a manager sees everything; search and history of a hidden channel are `not-found`.

## Task 4: client core and shell

- [ ] `apps/singularity-client`: `reply_req` knows `Access`; `VoiceEnded { reason: "no-access" }` ends the session like the other reasons; nothing else should be needed (hidden things arrive as deletions). `sg-smoke`: `create-channel --only-roles/--only-users`, `set-access`, so `e2e/text.sh` can use it.
- [ ] `src-tauri`: `valid_request` for `SetAccess`, `GetAccess`, the new `CreateChannel` shape; tests.

## Task 5: frontend

- [ ] Types in `src/lib/singularity.ts` (`Access`, `restricted`, new messages, exhaustive switch), `voiceLeftText("no-access")` = "Du hast keinen Zugang mehr zu diesem Kanal."
- [ ] `src/lib/access.ts` (pure, tested): the draft of the dialog (everyone / inherit / only + chosen roles and members), what to send, a one-line summary ("Nur für: Warcrafter, 2 Mitglieder").
- [ ] `ChannelTree.tsx`: a lock mark on restricted categories and channels; menu entry "Sichtbarkeit" for holders of `MANAGE_CHANNELS`; the create-channel dialog offers the access.
- [ ] `AccessDialog` (new file): loads with `GetAccess`, role checklist, member picker (search by name, shows the fingerprint next to equal names, stores ids), the fixed line "Wer Kanäle verwalten darf, sieht jeden Kanal.", for a channel the option "Wie die Kategorie".
- [ ] When the selected channel disappears (deleted or hidden), the view falls back to no selection (check that `ServerView` already does this for deletions).

## Task 6: docs and checks

- [ ] `e2e/text.sh`: a private channel and a member that does not see it (history, search, file ticket all refused; the member's snapshot does not list it).
- [ ] CHANGELOG (Breaking: protocol 12 / schema 11; Neu), `deploy/singularity/README.md` update note, CLAUDE.md (protocol number, counts, a rules paragraph "Singularity visibility rules": the two deciding functions, `not-found`, resync, managers see all, known limits from the spec).
- [ ] All checks: protocol, server (+ test-hooks), client, src-tauri, vitest, clippy in both roots, `IMG=subraum-rust-local bash e2e/text.sh`.
- [ ] Tick these boxes and add a "Done" note per task with what deviated.

## Rollout

Not part of the build. After review: back up the volume on LXC 115, build the image, switch (schema 11 is one-way), note it here.
