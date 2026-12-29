# Singularity: admission of new members (rules, interests, welcome), implementation plan

Spec: `docs/superpowers/specs/2026-12-25-singularity-onboarding-design.md` (German; read it first, the section "Entschieden" holds the decisions and goes before the rest). Register entry B9 in `2026-12-25-anforderungen.md`.

Built on the branch `worktree-b9-onboarding` (2026-12-29), all three parts on protocol 14 and schema 15, up to the UI; not rolled out. Each task has a "Done" note with what deviated.

## Global constraints

- **Protocol number: not fixed here.** Each of the three parts below changes the wire format and takes **the next protocol version** at the moment it is built (`SINGULARITY_PROTOCOL_VERSION` in `crates/singularity-protocol/src/lib.rs`, 12 on `main`). Protocol 13 is being planned separately (mentions stage 2, reactions, the member column), and **only one protocol change is built at a time**: a part of this plan starts when no other protocol change is in work, and the other plan then takes the number after it. The same holds for the schema number (`SCHEMA_VERSION` in `server/singularity/src/db.rs`, 11 on `main`; the next migration file is `0012_*.sql` only if nothing else landed first) and for the bit of the new right (bit 20 is free today; the bot spec counts on the same bit for `MANAGE_BOTS`: whoever is built first takes it).
- Three parts, in the decided order (decision 1): **Part 1** self-assignable roles and interests (spec delivery A1), **Part 2** rules, the waiting mark, welcome, the proof, the clean-up (A2), **Part 3** asking existing members again with a deadline (A3). Each part is usable alone and is rolled out with its own app build. If two parts are built back to back without a rollout between them they may share one protocol number; they keep one migration file each.
- No `#[serde(default)]` on wire types, no compatibility with the previous protocol.
- **The server enforces, the app shows.** Every check lives in a store function inside the transaction that makes the change (`store.rs`), as for moderation. `src/lib/*.ts` only decides what is offered.
- **Visibility goes through the two functions of `view.rs` and nothing else.** This plan adds no sender of the tree. A waiting member is left out of `Visibility` (Task 6); what it sees after admission reaches it as a whole snapshot.
- `hub::for_everyone` has no catch-all: every new `ServerMsg` is placed there before it compiles. The same idiom is used for the new list of commands a waiting member may send.
- A server that uses none of this behaves as today: no rules, no questions, no role marked, nobody ever waits. Every existing test passes unchanged except where a struct gained a field.
- Code, comments, commits English; UI strings, CHANGELOG, deploy README German. No new dependencies, `--offline`. Build commands and the target volumes: CLAUDE.md "Build hosts".
- Checks after every task that touches Rust: `cargo test --offline -p singularity-protocol -p singularity-client`, `cargo test --offline -p subraum-singularity --features test-hooks`, `cargo clippy --offline --workspace --all-targets --features subraum-singularity/test-hooks -- -D warnings`; for src-tauri `cargo test --offline` and clippy from its own directory; for the frontend `pnpm build` and `pnpm test`.

## Set in this plan, not decided by the owner

**Decided by Torsten on 2026-12-25 (evening, by dialog); these override the list below:**

- Point 1: confirmed. A waiting member gets nothing: no member list, no roles, no presence.
- Point 2: confirmed. The mark "frei wählbar" needs the new right and a higher rank, not `MANAGE_ROLES`. The consequence (a holder can mark a harmless role, take it and reach what it opens) stays a documented known limit.
- Point 3: **changed.** The proof of consent is seen by the member itself and by holders of `VIEW_AUDIT`, stored by signing key and fingerprint, and is **deleted one year after the member left the server** (not kept without expiry). Tasks 6 and 10 need a sweep for it next to `sweep_pending`, with a test over a moved clock; a member that never left keeps its proof.
- Point 4 follows from that: the fixed sentence becomes "Der Server merkt sich, dass und wann du zugestimmt hast, und bewahrt das noch ein Jahr auf, nachdem du ihn verlassen hast." The deploy README and `docs/PRIVACY-POLICY.md` (Task 12) name the one year.
- Point 5 was not asked and stays as set.
- The right's bit: protocol 13 takes bit 20 (`MENTION_ROLES`); this plan takes the next free bit when it is built.


The decisions leave these open; the plan needs an answer to be buildable. Each can be changed before its task is built. They are listed in the spec too ("Im Plan gesetzt").

1. **A waiting member gets no member list, no roles and no presence** (decision 2 taken literally: "nichts außer den Regeln"). The spec's earlier text let it see the member list. This costs Task 7. If the lenient reading was meant, Task 7 shrinks to the command list and the snapshot stays whole.
2. **The mark "frei wählbar" is set with the new right alone** (`MANAGE_ONBOARDING` and a higher rank than the role), without `MANAGE_ROLES` (decision 6: "getrennt vergebbar", rank rule stays).
3. **The proof of consent:** seen by the member itself and by holders of `VIEW_AUDIT`; ~~kept without expiry~~ (superseded: deleted one year after leaving, owner decision); stored by signing key and fingerprint, never by name or user id (decision 8 asked the plan to settle these three).
4. **The fixed sentence on the consent page:** "Der Server merkt sich, dass und wann du zugestimmt hast, auch wenn du ihn später verlässt." (Superseded by the owner's sentence, see Task 9.)
5. **`RoleOpens` tells one bit about hidden channels** (`more`) to a holder of `MANAGE_ONBOARDING` that does not manage channels (Task 1). Without it the app cannot warn before a role that opens a private channel is made self-assignable.

---

# Part 1: self-assignable roles and interests

One protocol step, one migration (`00NN_interests.sql`). No change to how rights are read.

## Task 1: protocol (crates/singularity-protocol/src/lib.rs)

- [x] `perm::MANAGE_ONBOARDING: u64 = 1 << 20` (or the next free bit), `perm::ALL` grows by that bit, `perm::SELF_ASSIGN_ALLOWED = SEE_CHANNEL | JOIN | SPEAK | WRITE | ATTACH | OPEN_THREAD`. `MODERATOR_DEFAULT` and `MEMBER_DEFAULT` unchanged.
- [x] `Role.self_assign: bool`. Pure rule `may_self_assign(role: &Role) -> bool`: not `builtin`, `rank == 0`, `perms & !perm::SELF_ASSIGN_ALLOWED == 0`. Next to `may_shape_role`.
- [x] Types `Question { id, title, hint, multi, at_join, answers: Vec<Answer> }`, `Answer { id, title, hint, roles: Vec<Id> }`, and the drafts an editor sends: `QuestionDraft` / `AnswerDraft` with `id: Option<Id>` (`None` = new; a kept id keeps the members' choice). Limits as constants: `MAX_QUESTIONS = 10`, `MAX_ANSWERS = 12`, `MAX_ANSWER_ROLES = 5`, `HINT_MAX = 140`, `MAX_QUESTIONS_BYTES = 48 * 1024`. `clean_hint(raw) -> Option<String>` beside `clean_name`.
- [x] `OnboardingInfo { questions_rev: u64, has_questions: bool }`; `Snapshot.onboarding: OnboardingInfo`; `Snapshot::apply` takes `OnboardingChanged`.
- [x] `ClientMsg`: `SetRoleSelfAssign { id, on }`, `RoleOpens { id }`, `GetQuestions`, `SetQuestions { rev, questions: Vec<QuestionDraft> }`, `SetAnswers { answers: Vec<Id> }` (my whole choice), `DropSelfRole { role_id }`.
- [x] `ServerMsg`: `Questions { req, rev, questions, chosen: Vec<Id> }`, `RoleOpens { req, categories: Vec<Id>, channels: Vec<Id>, more: bool }`, event `OnboardingChanged { info: OnboardingInfo }`. Error code `ERR_STALE = "stale"` (the draft was made from an older state), not terminal.
- [x] `AuditEntry.action` doc comment: `"role-self-assign"`, `"role-self-assign-off"`, `"questions"`.
- [x] The next protocol version; wire-shape tests for every new variant and field.
- [x] Tests: `may_self_assign` for a built-in role, rank 1, every single right outside the list; **a test that walks every bit of `perm::ALL` and requires it to be in `SELF_ASSIGN_ALLOWED` or in an explicit forbidden list**, so a new right breaks the test until someone has sorted it; `MANAGE_ONBOARDING` is in the forbidden list.

Commit: `feat(sg-protocol): self-assignable roles, questions and the onboarding right`

**Done (96b8311).** Protocol 14 for all three parts (they were built back to back without a rollout between them). `perm::MANAGE_ONBOARDING = 1 << 21`, not bit 20: protocol 13 took bit 20 for `MENTION_ROLES`; `perm::ALL = (1 << 22) - 1`. The forbidden list of the bit walk is `NEVER_SELF_ASSIGNED` (test `every_right_is_sorted_into_allowed_or_forbidden`). `clean_hint` returns an empty hint for a blank one (a hint is optional). src-tauri refused the six commands until Task 4.

## Task 2: store and migration (server/singularity/src/store.rs, db.rs)

- [x] Migration: `ALTER TABLE roles ADD COLUMN self_assign INTEGER NOT NULL DEFAULT 0`; `UPDATE roles SET perms = perms | 1048576 WHERE id IN ('owner', 'admin')` (the new bit, 1048576 if it is bit 20; as 0009 did for two rights); tables `questions(id, position, title, hint, multi, at_join)`, `answers(id, question_id REFERENCES questions ON DELETE CASCADE, position, title, hint)`, `answer_roles(answer_id REFERENCES answers ON DELETE CASCADE, role_id REFERENCES roles ON DELETE CASCADE, PRIMARY KEY (answer_id, role_id))`, `user_answers(user_id REFERENCES users ON DELETE CASCADE, answer_id REFERENCES answers ON DELETE CASCADE, PRIMARY KEY (user_id, answer_id))`; `meta.questions_rev` starts at 0. `SCHEMA_VERSION` + 1.
- [x] `roles()` reads `self_assign`; `create_role` stores `0`.
- [x] `update_role`: while `old.self_assign`, a change to a rank or to rights outside `may_self_assign` is `Invalid` (the mark binds the role; take the mark off first).
- [x] New section "onboarding" in `store.rs`:
  - `set_role_self_assign(c, actor_id, id, on, at) -> R<Role>`: `actor(.., perm::MANAGE_ONBOARDING)`, the role's rank below the actor's (`Forbidden` otherwise), `may_self_assign` when switching on (`Invalid` otherwise); audit `role-self-assign` / `role-self-assign-off`.
  - `role_opens(c, actor_id, id) -> R<(Vec<Id>, Vec<Id>, bool)>`: needs `MANAGE_ONBOARDING`; the categories and channels whose access (`access_roles`) lists the role, **cut with `visibility(c)?.visible(actor_id)`**; `more` = it lists the role somewhere the actor does not see.
  - `questions(c) -> R<(u64, Vec<Question>)>`, `chosen(c, user) -> R<Vec<Id>>`.
  - `set_questions(c, actor_id, rev, drafts, at) -> R<(u64, Vec<Member>)>`: `MANAGE_ONBOARDING`; `rev` must be the stored one (`StoreError::Stale`, code `stale`); the limits; `MAX_QUESTIONS_BYTES` on the serialized result; every role named exists and is `self_assign` (`Invalid`). Replaces the whole state. Choices of answers that are gone go with them; **roles stay with who holds them** (decision 7). For members who chose an answer whose roles changed, the roles are worked out again (below). Returns the members whose roles changed. Audit line `questions` with the roles added to and taken from answers as detail.
  - `set_answers(c, user, answers) -> R<Member>`: every id exists (`NotFound`); at most one answer of a question that is not `multi` (`Invalid`); stores the choice; then for every role that is `self_assign`, still passes `may_self_assign` (checked a second time, spec "geprüft wird zweimal") and is named by at least one answer: the member holds it exactly if one of its chosen answers names it. No other role is touched, neither given nor taken.
  - `drop_self_role(c, user, role_id) -> R<Member>`: the role is `self_assign` and named by no answer (`Invalid` otherwise: change the answer instead); takes it from the member. This is the spec's "Weitere".
- [x] `leave` and `remove_member`: `DELETE FROM user_answers WHERE user_id = ?1` (leaving is a soft delete, nothing cascades).
- [x] `snapshot` fills `onboarding`.
- [x] Tests: the migration (schema number, owner and admin hold the new bit, moderator and member do not, no role marked); marking needs the right and the rank and refuses each role `may_self_assign` refuses; a marked role cannot be edited out of the allowed range; a holder of `MANAGE_ROLES` without the new right cannot mark; `set_questions` with a stale `rev`, an unmarked role, each limit; `set_answers` gives and takes exactly the answer roles, leaves a hand-given moderator role and `ROLE_MEMBER` alone, refuses two answers of a single-choice question; an answer whose role lost the mark gives nothing; deleting an answer keeps the role and `drop_self_role` then takes it; deleting a role empties the answers that named it; a leaver's choice is gone; `role_opens` names only what the asker sees and sets `more`.

Commit: `feat(singularity): questions, answers and self-assignable roles in the store`

**Done (4826e88, fix a6fafe3).** Migration `0013_interests.sql`, schema 13; the grant is `perms | 2097152` (bit 21). Deviations and settled details:

- One rule gives and takes answer roles (`fit_answer_roles`): a member holds a marked role an answer names exactly if one of its answers names it; a role no answer names (any more) is never touched, so the role of a deleted answer stays until the member drops it (`drop_self_role`). After `set_questions` it runs for who chose a kept answer whose roles changed (review: the first version took roles from members who never chose the changed answer).
- `set_questions` refuses an unmarked role even if the answer named it before (the editor strips such roles); a kept answer must stay under its own question; a question switched from multiple to single choice keeps existing multiple choices until the member saves again.
- The `questions` audit detail is cut at 200 characters.

## Task 3: server commands (server/singularity/src/ws.rs, hub.rs)

- [x] `dispatch`: `SetRoleSelfAssign`, `SetQuestions`, `SetAnswers`, `DropSelfRole` join the list that goes to `moderate` (roles change, and `moderate` calls `view` before it releases the lock, so the tree follows by `resync`); `GetQuestions` and `RoleOpens` are plain reads.
- [x] `moderate_locked`: `SetRoleSelfAssign` → `Ok`, `hub.broadcast(RoleUpserted)`. `SetQuestions` → `Ok`, `broadcast_member` for each changed member, `refresh_voice_perms` for each, `hub.broadcast(OnboardingChanged)`. `SetAnswers` / `DropSelfRole` → `Ok`, `broadcast_member`, `refresh_voice_perms`. A member that loses sight of the voice channel it stands in is taken out by `resync` with `no-access`; nothing to add.
- [x] `AnswerBucket` beside `TextBucket` (`ANSWER_BURST = 10.0`, `ANSWER_EVERY = 6 s`, so ten changes a minute) in `Session`; `SetAnswers` and `DropSelfRole` over it answer `limit`.
- [x] Bounds before the store: ids by `id_ok`, list lengths at twice the limits as `access_ok` does.
- [x] `hub::for_everyone`: `OnboardingChanged` → `true`; `Questions`, `RoleOpens` → `false` (replies). Extend `not_for_everyone()` in the hub tests.
- [x] Tests over real connections (`world`, `ask`, `settle`): **the Warcrafter / Citizen example end to end**: two restricted categories, two marked roles, one question; a new member picks "World of Warcraft", gets `CategoryUpserted` and `ChannelUpserted` for that category only, picks the other and gets the deletions and the other upserts; a member in a voice channel of the category it deselects gets `VoiceEnded { reason: "no-access" }`; `SetAnswers` naming an answer with an unmarked role gives nothing; the eleventh change within a minute is `limit`; a member without the right gets `forbidden` for `SetQuestions`, `SetRoleSelfAssign`, `RoleOpens`; the test `the_tree_and_voice_states_leave_through_one_door` still passes.

Commit: `feat(singularity): interests over the wire`

**Done (94aaa2f).** As planned. `OnboardingChanged` was first a broadcast; since Task 7 it is built per member (`ws::onboarding_for`) because it carries the start channel, and it is `false` in `for_everyone`. A token of the answer bucket is spent before the bounds check, as for text.

## Task 4: client core and shell

- [x] `apps/singularity-client/src/manager.rs`: `reply_req` knows `Questions` and `RoleOpens`. Nothing else: role changes arrive as `MemberUpserted`, the tree as deletions and upserts.
- [x] `apps/singularity-client/src/bin/sg-smoke.rs`: `questions` (prints them and my choice), `set-answers --answer <id>…`, `mark-role --role <id> --on|--off`, `set-questions --file <json>`.
- [x] `apps/companion/src-tauri/src/singularity.rs::valid_request`: the six new commands (ids by `valid_id`, titles by `name_ok`, hints and list lengths by the protocol's limits, no id named twice); `role_shape_ok` follows the larger `perm::ALL` by itself. Tests for each shape.

Commit: `feat(sg-client): questions and answers in the client core and the shell`

**Done (25e974c).** As planned; `reply_req` already knew the two replies from Task 1, a round-trip test was added. `sg-smoke`: `questions`, `mark-role --role <name|id> --on|--off`, `set-questions --file <json> [--rev n]`, `set-answers --answer <id>[,<id>]` (`--answer ""` = none). `valid_request` checks hints by `clean_hint`; the 48 KiB limit is left to the server.

## Task 5: frontend

- [x] `src/lib/singularity.ts`: `Role.self_assign`, `Snapshot.onboarding`, the new messages in both unions (the exhaustive switches), `PERM.MANAGE_ONBOARDING`, `applyDelta` for `onboarding_changed`, `errorText("stale")` = "Jemand anderes hat inzwischen gespeichert. Die Seite wurde neu geladen."
- [x] `src/lib/moderation.ts`: `PERM_LIST` gains "Einstieg verwalten" (before "Rollen verwalten"); `ACTIONS` gains the three audit lines.
- [x] `src/lib/onboarding.ts` (new, pure, with `onboarding.test.ts`): `maySelfAssign(role)` mirroring the Rust rule (test with the same cases); `SELF_ASSIGN_NOTE`; the editor's draft (add, change, move, delete a question or an answer; what to send; `draftProblem`); `answersToSend(questions, chosen, toggled)` enforcing single choice; `otherSelfRoles(snapshot, questions, me)` (the "Weitere" list); `loseVoiceWarning(snapshot, …)` is **not** possible for a plain member (it does not know the access lists) and is left out; `opensText(reply, snapshot)` for the marking hint, with "und weitere, die du nicht siehst" when `more`.
- [x] `singularity/Onboarding.tsx` (new): `InterestsPage` (the questions with my choice, "Weitere", saves with `SetAnswers`; used as the page "Kanäle & Rollen" and, in Part 2, inside the admission page) and `OnboardingDialog` (admin page "Aufnahme": sections "Frei wählbare Rollen" with the `RoleOpens` hint and "Fragen"; "So sieht es ein neues Mitglied" feeds `InterestsPage` with the draft and saves nothing).
- [x] `ServerMenu.tsx`: "Kanäle & Rollen" for everyone when `snapshot.onboarding.has_questions`; "Aufnahme" for `PERM.MANAGE_ONBOARDING`.
- [x] `Moderation.tsx::RolesDialog`: shows the mark `FREI WÄHLBAR`; for a marked role rank and the rights outside the allowed list are locked with the note that the mark must go first. `AccessDialog.tsx`: the same mark beside a role in the checklist.
- [x] After the first join of a server with `at_join` questions the page opens once (a flag per server in `localStorage`, key in `src/lib/onboarding.ts`).
- [x] vitest for everything in `src/lib/onboarding.ts`. **Nobody will have seen the UI unless someone opens it: say so in the Done note.**

Commit: `feat(ui): interests, the page "Kanäle & Rollen" and the admin page "Aufnahme"`

**Done (3fa9fb8, fix 872e8b5).** Deviations from the spec:

- **Marking "frei wählbar" does not set rank 0**: it is done on "Aufnahme" with `MANAGE_ONBOARDING`, rank needs `MANAGE_ROLES` (the owner kept the two rights apart). A role that does not qualify is shown disabled with the reason.
- **No count of affected members before saving questions**: the protocol has no such reply; a general note stands there instead.
- Ticking an unmarked role first shows what it opens (`RoleOpens`), then asks to confirm.
- "Kanäle & Rollen" is offered only while there are questions, so after all questions are deleted a member cannot drop the remaining "Weitere" roles there.

**Nobody has seen this UI on a screen.** It compiles and its pure part is tested (`onboarding.test.ts`); the React components have no tests.

---

# Part 2: rules, the waiting mark, welcome, the proof, the clean-up

One protocol step, one migration (`00NN_rules.sql`). This part touches how rights are read.

## Task 6: protocol and the waiting mark in the store

- [x] Protocol: `Member.pending: bool`; `Snapshot::perms_of` and `Snapshot::rank_of` return 0 for a pending member; `Question.required: bool` (and in `QuestionDraft`); `OnboardingInfo` gains `rules_version: Option<u32>` and `start_channel: Option<Id>`; `RulesText { version, text, at }`, `Consent { version, at }`, `RulesVersion { version, at, by_name }`; limits `MAX_RULES_CHARS = 8000`, `MAX_WELCOME_CHARS = 1000`, `MAX_PENDING_DAYS = 365`; `clean_rules(raw)`; error code `ERR_PENDING = "pending"` (not terminal).
- [x] `ClientMsg`: `GetRules`, `AcceptRules { version }`, `PublishRules { text }`, `RetireRules`, `GetOnboarding`, `SetOnboarding { welcome, start_channel: Option<Id>, pending_days }`, `GetConsents { user_id }`, `FindConsents { fingerprint }`.
- [x] `ServerMsg`: `Rules { req, welcome, rules: Option<RulesText>, mine: Vec<Consent> }`, `Onboarding { req, welcome, start_channel, pending_days, versions: Vec<RulesVersion>, accepted: u32, waiting: u32, members: u32 }`, `Consents { req, fingerprint, consents: Vec<Consent> }`, and **`Snapshot { snapshot }`**: "your whole state is replaced" (sent when a member is admitted, and in Part 3 when it starts to wait again).
- [x] Migration: `users.pending INTEGER NOT NULL DEFAULT 0`, `users.admitted_at INTEGER` (set to `created_at` for every existing row: nobody starts to wait by the migration); `questions.required INTEGER NOT NULL DEFAULT 0`; `rule_versions(version INTEGER PRIMARY KEY, text, at, by_name)`; `rule_consents(n INTEGER PRIMARY KEY AUTOINCREMENT, sign_pub BLOB NOT NULL, fingerprint TEXT NOT NULL, version INTEGER NOT NULL, at INTEGER NOT NULL)` with an index on `fingerprint` and **no reference to `users`** (it outlives the member, decision 8); `meta` keys `rules_current` (absent = off), `welcome_text`, `start_channel`, `pending_days` (default 7).
- [x] **The mask, in every place that reads rights** (spec "Empfehlung: (b)"):
  - `store::perms_of`: 0 for a pending member (still `Left` for one that left).
  - `store::rank_of_user`: 0.
  - `store::members_with`: `AND u.pending = 0`.
  - `store::load_view`: `AND u.pending = 0`, so a pending member is not in `Visibility` at all: `sees_channel` is false, the viewers never contain it, `visible` is empty. This is the one place this plan touches the visibility; the rule `sees` is unchanged. Also who holds `MANAGE_CHANNELS` sees nothing while it waits.
  - `store::member_from` reads `pending` into `Member`.
- [x] `register_user`: the new member is `pending` if `rules_current` is set or an `at_join` question is `required`; otherwise `admitted_at = now`.
- [x] `admit_if_done(tx, user, at) -> R<bool>`: clears `pending` and sets `admitted_at` when the member's key has a consent to `rules_current` (or rules are off) **and** every `required` `at_join` question has an answer of the member. Called by `accept_rules`, `set_answers`, `retire_rules`, and by `set_questions` (a required question that was removed may admit someone).
- [x] `rules(c, user) -> R<(String, Option<RulesText>, Vec<Consent>)>`; `accept_rules(c, user, version, at) -> R<Member>`: `version` must be `rules_current` (`Stale`), writes the consent by the member's `sign_pub` and `member_fingerprint`, then `admit_if_done`.
- [x] `publish_rules(c, actor_id, text, at) -> R<u32>`: `MANAGE_ONBOARDING`, `clean_rules`, version = highest + 1, the publisher's consent is written in the same transaction, audit `rules-publish` with the version. In this part a new version asks new members only. `retire_rules(c, actor_id, at) -> R<Vec<Member>>`: `rules_current` goes, every pending member runs through `admit_if_done`, the consents stay, audit `rules-off`.
- [x] `onboarding(c, actor_id)`, `set_onboarding(c, actor_id, welcome, start_channel, pending_days, at)` (`MANAGE_ONBOARDING`; the start channel must be a text channel that exists, `NotFound` otherwise; audit `onboarding`).
- [x] `consents_of(c, actor_id, user_id)`: the actor itself, or `VIEW_AUDIT` (`Forbidden` otherwise); `find_consents(c, actor_id, fingerprint)`: `VIEW_AUDIT`. Both read by key, so a former member's rows are found.
- [x] `claim_owner` and `transfer_owner`: the new owner stops waiting (`pending = 0`, `admitted_at` set). `publish_rules` and Part 3 never make an owner wait.
- [x] `leave`, `remove_member`: `rule_consents` is **not** touched. A test says so.
- [x] `sweep_pending(c, now) -> R<Vec<Id>>`: live members with `pending = 1`, `admitted_at IS NULL`, `created_at + pending_days * 86400 <= now`, not an owner; removed like a kick (`left_at`, roles, whisper blocks, `access_users`, `user_answers`); one audit line each with actor name "Server", action `pending-removed`. `pending_days = 0`: nobody.
- [x] `snapshot(c, me, online)`: for a pending `me` only `server_id`, `server_name`, `me`, `onboarding`, `password_set` and `members` = `me` alone; no category, channel, role, voice state, text head, whisper block, GIF key.
- [x] Tests: the migration (nobody pending, `admitted_at` filled); **a pending member that holds the admin role**: `perms_of` 0, `rank_of_user` 0, in no `members_with`, `sees_channel` false for every channel, `text_readers` without it, its snapshot bare; a moderator kicks it (`above` needs no exception); `accept_rules` with an old version is `stale`; consent plus the last required answer admits, either alone does not; `publish_rules` leaves existing members alone; `retire_rules` admits who only lacked the consent; the proof survives leave, kick and ban and is found by fingerprint; a returning key gets a new user id and must consent again; `sweep_pending` takes who never consented after the days and nobody else, and nobody at 0.

Commit: `feat(singularity): rules, the waiting mark and the proof of consent in the store`

**Done (e60bfb4).** Migration `0014_rules.sql`, schema 14. Deviations:

- **The proof of consent is deleted one year after the member left** (owner decision, against "no expiry" in this plan): `store::sweep_consents(c, now)` deletes the rows of a key that has no live membership and whose last membership ended at least `CONSENT_KEEP_SECS` (365 days) ago; a member that never left keeps its proof. Test with a moved clock (364 kept, 365 gone).
- Consents count per membership (`at >= users.created_at`): a returning key consents again, the old row stays. `clean_welcome` beside `clean_rules`. `end_membership` is the one helper for leave, kick and the clean-up; it does not touch `rule_consents`.
- A waiting member's snapshot has no start channel (an id it should not learn yet). `set_onboarding` checks the start channel against what the actor sees.

## Task 7: a waiting connection (server/singularity/src/hub.rs, ws.rs, lib.rs)

- [x] `hub.rs`: `Entry.pending: bool`, `Hub::set_pending(user_id, on)`, `Hub::is_pending(user_id)`. `broadcast`, `broadcast_except`, `Inner::send_except`, `broadcast_member`, `announce`, `announce_member`, `member_left`, `upsert_member` skip pending entries; a member's own `MemberUpserted` still reaches it (`send_to`). Document on `for_everyone`: "everyone" means every **admitted** member.
- [x] `ws.rs::session`: read `pending` in the job that checks `left`, set the hub flag right after `attach` and before the snapshot is read.
- [x] `allowed_while_pending(msg: &ClientMsg) -> bool`, a `match` without a catch-all: `Ping`, `SetName`, `Leave`, `ClaimOwner`, `GetRules`, `AcceptRules`, `GetQuestions`, `SetAnswers` are `true`, every other variant is listed as `false`. `dispatch` asks `st.hub.is_pending` first and answers `pending` otherwise. Reason (spec): not every command checks a right (`SetWhisperBlock`), and a future one must not be open by default.
- [x] `admit(st, user_id)` (caller holds `st.mutate`): `hub.set_pending(false)`; `view(st).await` (the member is now in `Visibility`; `resync` skips it, it has no "before"); read its full snapshot as `session` does (voice states of visible channels, `gif_key`, `password_set`); `send_to(user, ServerMsg::Snapshot { .. })`; `broadcast_member`. Called after `AcceptRules`, `SetAnswers`, `RetireRules`, `SetQuestions`, `ClaimOwner`, `TransferOwner` whenever the store reports that the member stopped waiting.
- [x] Handlers for the eight new commands; `PublishRules`, `RetireRules`, `SetOnboarding` end with `hub.broadcast(OnboardingChanged)`; a pending member is told a new version by `send_to` (it is skipped by `broadcast`).
- [x] `hub::for_everyone`: `Snapshot`, `Rules`, `Onboarding`, `Consents` → `false`.
- [x] `lib.rs`: `tokio::spawn(ws::onboarding_loop(state.clone()))` beside `files::sweep_loop`: every 10 minutes, under `st.mutate`, `store::sweep_pending`; for each removed member `hub.member_removed(.., ERR_KICKED, ..)`, `voice.forget_blocks`, then `view`. The time is a parameter of the function the loop calls, so tests need no sleep.
- [x] Tests over real connections: a pending member's `Welcome` holds no category, channel, role, voice state, and no member but itself; while it waits another member registers, renames itself, goes offline, a role is created, a channel is written in and joined in voice: **the pending socket receives nothing**; every command outside the list answers `pending` (write, history, search, file ticket, voice join, whisper block, list invites); a role given by hand changes nothing; after `AcceptRules` it receives `Snapshot` with tree, members and roles, the roles it chose before included, and from then on events; the others see `MemberUpserted` with `pending: false`; a first owner on a fresh server never waits; the clean-up removes a member that waited too long and its socket closes with `kicked`.

Commit: `feat(singularity): a waiting member sees nothing but the admission`

**Done (5e54b1d, fix a443221).** Deviations and additions:

- **Default start channel, changeable** (owner requirement B22, 2026-12-29, received while this task was built): `Visibility::start_channel(user, configured)` is the one resolution: the configured channel if it is a text channel the member sees, else the first text channel in tree order the member sees, else none. Members get the resolved channel (snapshot and `OnboardingChanged`, built per member by `ws::onboarding_for`); `tell_start_channels` sends it again when a view change moves it. The admin reply carries the configured value (none = "Standard"); a configured channel the actor does not see is reported as none, and that actor's "none" keeps it instead of resetting it.
- The connection is attached held (`attach_held`); one DB job reads the waiting mark and the snapshot (`ws::read_snapshot`), so no event slips in between. The admission snapshot is queued under the hub lock (`Hub::admit_with`, review fix), so nothing sent in between is lost or overtakes it.
- `OnboardingChanged` is not for everyone (per member, see above). `RetireRules` when the rules are already off answers `Ok`.

## Task 8: client core and shell

- [x] `manager.rs`: `ServerMsg::Snapshot` replaces the stored snapshot of that server (the place that stores the one from `Welcome`) and emits `ClientEvent::View`; a voice session cannot exist at that moment in Part 2. `reply_req` knows `Rules`, `Onboarding`, `Consents`.
- [x] `sg-smoke`: `rules`, `accept-rules [--version n]`, `publish-rules --file <path>`, `consents --user <id> | --fp <fingerprint>`; its `snapshot` output prints `pending`.
- [x] `valid_request`: the new commands (text lengths, `pending_days <= MAX_PENDING_DAYS`, ids, the fingerprint's shape). Tests.

Commit: `feat(sg-client): rules and the replaced snapshot`

**Done (626204a).** As planned; `snapshot` also prints `start_channel` (by name). `SetOnboarding` came to `sg-smoke` in Task 12 (`onboarding`, `set-onboarding`, with `create-role`); `RetireRules` has no command there.

## Task 9: frontend

- [x] `src/lib/singularity.ts`: `Member.pending`, the new messages, `permsOf` and `rankOf` (`moderation.ts`) return 0 for a pending member, `errorText("pending")` = "Bitte stimme zuerst den Regeln zu.", `reduce` needs nothing new (`view` carries the replaced snapshot).
- [x] `src/lib/onboarding.ts`: `admissionSteps(rules, questions, me)` (what the page shows and whether "Zustimmen" / "Fertig" are enabled), `consentLine(consents, current)` ("Du hast Fassung 2 am 2026-11-03 zugestimmt."), `CONSENT_NOTE` (the fixed sentence, point 4 above), `countsLine(onboarding)` ("41 von 48 Mitgliedern haben der aktuellen Fassung zugestimmt, 3 warten."). Tests.
- [x] `Onboarding.tsx`: `AdmissionPage` (server name, welcome, "Regeln dieses Servers · Fassung n vom …", the rules through the `Markdown` of `TextView.tsx`, so links go through `open_link` and nothing is fetched; the note, the tick, "Zustimmen", "Server verlassen"; then the `at_join` questions with "Pflicht"). `ServerView.tsx` renders it instead of tree, text and member list while `me.pending`.
- [x] `OnboardingDialog`: sections "Regeln" (switch, text with preview, "Veröffentlichen", the versions, the counts), "Willkommen" (text, start channel), "Aufräumen" (days); the question editor gains "Pflicht".
- [x] `ServerMenu.tsx`: "Regeln" for everyone when `rules_version` is set (the text and my own state). `MemberList.tsx`: waiting members in a group of their own at the end with the mark `NEU`. The member dialog shows the proof to the member itself and to `VIEW_AUDIT`; the audit dialog gets a field to look up a fingerprint (`FindConsents`).
- [x] After admission the start channel is opened if the member sees it.
- [x] vitest for the pure parts.

Commit: `feat(ui): the admission page, rules and the proof of consent`

**Done (43cea56, fix 1e4f8b0).** Deviations:

- **The welcome is shown once after the first join, also without rules** (spec part 3; the first build showed it only on the admission page, where nobody without rules ever is): a one-time flag per server, then the start channel opens.
- The admission page is sequential: rules first, the questions after "Zustimmen".
- With rules and only optional join questions, "Zustimmen" admits at once (nothing required is missing), so the interests step of the admission page never shows; the questions appear afterwards on the one-time page "Kanäle & Rollen".
- The proof is a context-menu entry of a member (there is no member dialog), always on my own row, for others with `VIEW_AUDIT`; also after the rules were switched off.
- One link rule (`useLinkOpener`) for the rules text and the channel view. The fixed sentence is the owner's: "Der Server merkt sich, dass und wann du zugestimmt hast, und bewahrt das noch ein Jahr auf, nachdem du ihn verlassen hast."

**Nobody has seen this UI on a screen.**

---

# Part 3: asking existing members again

One protocol step, one small migration (`00NN_reconsent.sql`).

## Task 10: deadline in protocol and store

- [x] Protocol: `RulesAsk` (tagged with `kind`): `NewMembers` | `Everyone { days: u32 }` (0 = at once; `MAX_CONSENT_DAYS = 90`, the app offers 14); `PublishRules { text, ask: RulesAsk }`; `Snapshot.consent_due: Option<i64>` (mine: until when I must consent to the current version); event `ConsentDue { version, due_at }` to one member; `RulesVersion.due_at: Option<i64>`; voice end reason `"rules"` in the doc comment of `VoiceEnded`.
- [x] Migration: `rule_versions.due_at INTEGER`, `meta.rules_enforced` (the version whose deadline was carried out).
- [x] `publish_rules` takes the ask and stores `due_at = at + days * 86400`; returns who has to be told (live, admitted, not an owner, no consent to this version).
- [x] `enforce_rules(c, now) -> R<Vec<Id>>`: if the current version has a `due_at <= now` and `rules_enforced` is older: sets `pending = 1` for every live non-owner member without a consent to it (roles and answers untouched), records the version, audit `rules-enforced` with the count. Idempotent.
- [x] `accept_rules` before the deadline writes the consent and clears nothing else; after it `admit_if_done` admits as in Part 2. `sweep_pending` never takes a member with `admitted_at` set (decision 4 is about who never consented).
- [x] Tests: `Everyone { days: 14 }` leaves everyone's rights alone until the time; at the time exactly those without consent wait; an owner never; who consented in between is untouched; `days: 0` at once; a second run changes nothing; a version published with `NewMembers` after one with a deadline cancels the open deadline (the current version decides).

Commit: `feat(singularity): rules with a deadline for existing members`

**Done (67898e8, fix bc01781).** Migration `0015_reconsent.sql`, schema 15. Deviation: **a member admitted before is re-admitted on its consent alone**, without answers to required questions added since (spec, against this plan's wording; `admit_if_done` checks the questions only for who was never admitted). `sg-smoke publish-rules --ask-days n`.

**Changed after the final review:** `meta.rules_enforced` is gone, `enforce_rules` runs on every tick after the deadline (who waits already is skipped, owners stay exempt), so an owner that hands its role over after the deadline and never consented waits from the next tick; the line `rules-enforced` is written only when someone started to wait. A newer `NewMembers` version still cancels the deadline, rules switched off enforce nothing.

## Task 11: the clock, voice and the app

- [x] `ws.rs::onboarding_loop` also calls `enforce` every minute, and `PublishRules` with `days: 0` calls it at once. Under `st.mutate`, for each member that starts to wait, **in this order**: end its voice session (`st.voice.leave`, `VoiceEnded { reason: ENDED_RULES }`, `voice_left`) **before** `view` runs, or `resync` would end it with `no-access`; `hub.set_pending(true)`; then once `view(st)`; then to each `ServerMsg::Snapshot` (the bare one) and `broadcast_member`. `ENDED_RULES = "rules"` in `voice.rs`.
- [x] `PublishRules { ask: Everyone }`: `send_to` each affected member `ConsentDue`; `session` fills `consent_due` into the snapshot.
- [x] Client core: `ServerMsg::Snapshot` while a voice session of that server exists ends it locally like the other reasons; `VoiceEnded { reason: "rules" }` is one more reason. `sg-smoke publish-rules --ask-days n`.
- [x] `valid_request`: `days <= MAX_CONSENT_DAYS`.
- [x] Frontend: `voiceLeftText("rules")` = "Bitte stimme zuerst den Regeln zu."; `consentDueText(due)` = "Die Regeln wurden geändert. Bitte stimme bis zum 2027-01-08 zu." as a line above the tree with "Regeln lesen"; the publish dialog offers the three choices of the spec ("Gilt für neue Mitglieder", "Alle fragen, mit Frist" preset 14, "Alle fragen, sofort" with the warning that everyone leaves voice).
- [x] Tests over real connections: a member in voice at the deadline gets `VoiceEnded { reason: "rules" }` (not `no-access`), then `Snapshot` without tree and members; its peers get `VoicePeerLeft`; after `AcceptRules` it has everything back, roles and answers as before; a member that consented in time notices nothing.

Commit: `feat(singularity): existing members consent again after a deadline`

**Done (8a0aa37).** Deviations: **`ConsentDue.due_at` is an `Option`**: `None` clears the line, sent to a member that consented in time; the client also clears it when `OnboardingChanged` brings another rules version. In `enforce` the hub flag is set before `voice_left` (which calls `view`); the reason stays `rules`, never `no-access`. **The UI is unseen on a screen.**

---

## Task 12: e2e, docs and checks (after each part, the lines that apply)

- [x] `e2e/onboarding.sh` (new, modelled on `e2e/text.sh`, not part of `test-all.sh`): a server, an admin and two headless members. Part 1: mark two roles, one question, the Warcrafter / Citizen example through `sg-smoke set-answers` and `snapshot`. Part 2: publish rules, a new member's snapshot is bare and `say` answers `pending`, `accept-rules`, then it reads and writes; restart the server, the state holds; the proof is found by fingerprint after the member left. Part 3: `--ask-days 0` makes the second member wait.
- [x] The existing scripts (`e2e/singularity.sh`, `e2e/text.sh`, `e2e/whisper.sh`) run unchanged: their servers have no rules.
- [x] CHANGELOG under "Unveröffentlicht" (Breaking: the protocol and schema numbers taken; Neu).
- [x] `deploy/singularity/README.md`: update note (schema is one-way, back up first), and a paragraph for operators: **the proof of consent is kept about former members too (key, fingerprint, version, time), ~~without expiry~~ (superseded: one year after leaving, owner decision); the operator's privacy statement must name it**; how to delete it by hand.
- [x] `docs/PRIVACY-POLICY.md`: one paragraph on what a Singularity server stores when its rules are accepted.
- [x] CLAUDE.md: protocol number and test counts; a rules paragraph "Singularity admission rules": the mask and its four readers, `allowed_while_pending`, "everyone" in `for_everyone` means admitted members, the allow list of `may_self_assign` and the test over `perm::ALL`, the proof outlives the member, what `MANAGE_ONBOARDING` amounts to.
- [ ] `server/init/src/i18n.rs` (`road_text`, `ROAD_STATE`): only when a part is rolled out.
- [x] All checks from "Global constraints", plus `IMG=subraum-rust-local bash e2e/onboarding.sh` and `bash e2e/text.sh` (the visibility must still hold).
- [x] Tick the boxes; "Done" note per task.

Commit per part: `docs: admission of new members, part N` and `test(e2e): admission of new members`

**Done (2026-12-29), for all three parts at once** (no rollout between them). Two commits: `test(e2e): admission of new members` and `docs: admission of new members`.

- `e2e/onboarding.sh`, 24 checks. Beyond the plan it covers the start channel (default, set, fallback for who does not see it, reset to "Standard", kept across the restart). `sg-smoke` gained `create-role`, `onboarding` and `set-onboarding` for it. On Git Bash the script hands docker a Windows path for the vault dirs (`cygpath -m`); `text.sh` needs `TMPDIR=C:/…` there for its file checks (noted in CLAUDE.md).
- Docs: CHANGELOG (Breaking: protocol 14, schema 15; Neu), deploy README (update note, section "Aufnahme" with the proof kept **one year after leaving**, readable by the operator in the database, the operator's privacy statement, deletion by hand with `sqlcipher`), `docs/PRIVACY-POLICY.md` (one paragraph), CLAUDE.md (protocol number, counts, "Singularity admission rules"), a one-line note in the forum spec that it takes the number after 14. `i18n.rs` waits for the rollout.
- Checks, all in the `subraum-test` image on the final state:
  - `cargo test -p singularity-protocol -p singularity-client`: protocol 87, client 292, sg-load 30, passed.
  - `cargo test -p subraum-singularity --features test-hooks`: 453 + 4, passed.
  - `cargo clippy -p singularity-protocol -p subraum-singularity -p singularity-client --all-targets --features subraum-singularity/test-hooks -- -D warnings`: clean. The whole workspace fails only in `apps/companion-core/src/pc.rs` (`double_must_use`, newer rustc in the image; not this branch).
  - src-tauri: `cargo test` 135 passed; `cargo clippy --all-targets -- -D warnings` clean.
  - Frontend: `pnpm build` passes, `pnpm test` 503 passed in 23 files.
  - `bash e2e/onboarding.sh` PASS (24 checks); `TMPDIR=C:/… bash e2e/text.sh` PASS (47 checks); `TMPDIR=C:/… bash e2e/whisper.sh` PASS; `CARGO_VOL=subraum-cargo TMPDIR=C:/… bash e2e/singularity.sh` OK (join, owner, structure, restart, wrong `DATA_KEY`, voice in both modes over UDP and the fallback, whisper runs).

## Rollout

Not part of the build. After review, per part: back up the volume on LXC 115, build the image, switch (each schema step is one-way), note it here with the protocol number taken and the matching app build in `test-build/`.

## Known limits (from the spec, do not "fix" without asking)

- Who consents has not necessarily read.
- The proof is kept one year after the member left (owner decision; this plan first said no expiry); earlier only the operator can delete it, by hand in the database (`deploy/singularity/README.md`, "Aufnahme").
- A holder of `MANAGE_ONBOARDING` can mark any role of rank 0 with basic rights only and take it, and so reach every channel such a role opens. By default only owner and admin hold the right.
- A self-assignable role listed in a channel's access opens that channel to everyone. The app warns (`RoleOpens`), the server does not prevent it.
- What a member saw before it started to wait again, it has seen.
- Interests are visible to all admitted members through the roles (the member list is the same for them).
