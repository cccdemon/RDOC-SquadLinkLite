# Singularity Part 3 — Whisper Lists and Channel Commander Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A member in a `FUNK` channel can hold a key and be heard by exactly the people of a named whisper list (channels and/or persons, at most 8 lists), and channel commanders (at most one per channel) can talk to the other commanders of the same category. Everything whispered is end-to-end encrypted regardless of the channel modes.

**Architecture:** The server keeps, per voice session, up to nine *targets* (slots 1–8 = the sender's lists, slot 9 = the command circle) as ready-made recipient sets and maintains them on every join, leave, switch, commander change, block and permission change. A frame carries its slot; the server looks the set up and copies the frame unopened into those listeners' bundles. The sender owns one key chain per target and distributes each chain's key sealed to the recipients' session KEM keys; the KEM step stays once per pair of voice sessions, a per-slot wrap key is derived from it. The client decides "one target at a time" in `lib/transmit.ts`; the slot is fixed at encode time and travels with the frame.

**Tech Stack:** as part 2 (Rust, tokio UDP, axum WS, chacha20poly1305, hkdf, x25519-dalek, ml-kem, ed25519-dalek, Tauri v2, React/TS, Docker for all cargo runs). No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-22-singularity-3-fluestern-design.md` (binding, German). Umbrella: `docs/superpowers/specs/2026-12-21-singularity-overview-design.md`. Predecessor plan: `docs/superpowers/plans/2026-12-21-singularity-2-funk.md`.

## Global Constraints

- `SINGULARITY_PROTOCOL_VERSION` becomes **3**. Mesh `PROTOCOL_VERSION` stays 3 (same number by coincidence); `crates/protocol`, `server/init` and `apps/companion-core` wire behaviour are not touched. `e2e/run.sh` and `e2e/desktop.sh` stay green unchanged.
- No `#[serde(default)]` on wire types, no compatibility shims, exact version match. The part-2 client stops working against a part-3 server; that is intended.
- Permission bits are never renumbered. New: `MANAGE_COMMANDERS = 1 << 16`; `ALL = (1 << 17) - 1`. `MEMBER_DEFAULT` is unchanged: until part 6 only the owner holds `WHISPER_CHANNEL`, `CHANNEL_COMMANDER` and `MANAGE_COMMANDERS`.
- Every rule of part 2 still holds, explicitly: push-to-talk only; no speaker cap; no voice to a UDP address that has not echoed its cookie; a sender key is never used twice with the same counter; a client in an E2E channel never accepts a server secret; a member's keys never change within a connection; the client shows everyone its voice core treats as a recipient.
- **A whisper frame is always end-to-end.** The server drops a frame with slot ≠ 0 whose E2E flag is clear; the client drops one too and never opens a whisper frame with anything but a sender key. The channel key (slot 0) is never used for a whisper and vice versa.
- **One target at a time:** while a whisper or commander key is held the voice goes only to that target, not into the own channel. Whisper and commander keys are hold-only; latching exists for slot 0 only.
- UI and docs never claim Funk as a whole is end-to-end encrypted. Exact wording for whispering: "Flüstern kann der Server nicht mithören. Er sieht, wer wem flüstert."
- Code, comments, commit messages English; user-facing strings German. Must not look like Discord (`sg-` CSS prefix, existing rules in `style.css`).
- **Since 2026-12-23 the macOS notebook has native Rust (rustup 1.100.1, `export PATH="$HOME/.cargo/bin:$PATH"`) and pnpm 10:** `src-tauri` (`cargo test`, `cargo clippy --all-targets -- -D warnings` in its directory), the frontend (`pnpm build`, `pnpm test` in `apps/companion`) and `pnpm tauri build` run there natively. The workspace crates keep their warm cache in the Docker image below. What follows describes the situation before that.
- No local `cargo` (Windows: broken toolchain; macOS dev machine: none installed). On the notebook the full `subraum-test` image is not built; a local image `subraum-rust-local` (rustc 1.100.1 + clippy on `python:3.13.15`, made with rustup inside a container) stands in for the workspace crates: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -v subraum-cargo:/usr/local/cargo/registry -w /work subraum-rust-local cargo …`. It has no webkit2gtk, node or pnpm, so the Tauri and frontend stages still need the full image. Workspace: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test cargo …`; src-tauri: same with `-v subraum-target-tauri:/target -w /work/apps/companion/src-tauri`. Frontend and Stream Deck stages run through `ONLY=frontend bash e2e/test-all.sh` on a machine without pnpm. In Git Bash, **unset** `MSYS_NO_PATHCONV` for `bash e2e/*.sh`.
- `cargo clippy --all-targets -- -D warnings` clean in both cargo roots. Full gate: `bash e2e/test-all.sh`, then `bash e2e/singularity.sh`.
- Desktop only: everything Singularity in src-tauri stays behind the existing `cfg(desktop)` install; commands answer `"unavailable"` on mobile.
- Commits end with `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>`.
- Changes to production (LXC 115) are done only by the controller after announcing them to the user (Task 16).

## Fixed values (used across tasks)

| Name | Value |
| --- | --- |
| Slots | `0` own channel, `1..=8` whisper lists, `9` command circle |
| Lists per session | at most 8 |
| Entries per list | at most 32 channels and 64 persons |
| Recipients | at most 250 per target, 500 over all targets of one sender |
| `VoiceTargetSet` rate | per connection: burst 8, then one per 5 s; excess answers `limit` |
| Whisper rekey debounce after a recipient left | 5 s (channel: 2 s, unchanged) |
| Whisper leave-retire on the receiver | 13 s (5 s debounce + 0.5 s send delay + 5 s grace + margin) |
| Missing-key request | after 3 s, repeat every 5 s, per (sender, slot) |
| "Is whispering to me" | whisper frame of that sender opened within the last 500 ms |
| Sender rate limit | 60 frames/s per voice session over all slots together (one bucket, unchanged) |
| Speaker index | server-wide unique per voice session, `u16`; a released index is not handed out again for 30 s |
| Bundle entry | `speaker[2] ‖ slot[1] ‖ len[2] ‖ inner` |
| `VoiceKeys` chunk | at most 24 entries per message, entries of several slots may mix |
| Domain labels (new) | `subraum-singularity-whisper-key-v1`, `subraum-singularity-whisper-frame-v1`, `subraum-singularity-voice-wrap-v1` |
| Local settings keys | `sa.sg.whisper.<serverId>` (lists), `sa.sg.cmdkey` (commander key code) |
| Talk-key ids (shell) | `w:1` … `w:8`, `cmd` (next to the mesh's `all` and `c:<channel>`) |

## Where the plan narrows the spec's wording

- **Message names and shapes** are fixed in Task 1. A recipient or a source is described by `VoiceTargetMember`; its heavy part (`VoiceRemote`: session KEM key and signature, about 1 KB) is present only the first time the server tells this session about that session, later messages carry `remote: None` and are matched by `sid`.
- **The signed whisper kind is not a wire field.** The sender signs the kind the server told it; the receiver verifies with the kind the server announced in `VoiceSource`. A mismatch is a failed signature and the key is dropped, which is the spec's rule; the sender re-sends once the server's `VoiceTargetPeer` update arrives.
- **KEM once per session pair, but every slot is self-sufficient:** the sender caches the KEM ciphertext next to the pair secret and puts it into the *first* key message of every slot for that recipient. The server may refuse to relay one slot's message (recipient just fell out of the target); the other slots must not depend on it. The receiver decapsulates only when the ciphertext differs from the one it already holds.
- **The per-slot wrap key applies to slot 0 as well** (`wrap = HKDF(pair, "subraum-singularity-voice-wrap-v1" ‖ slot)`); there are no old clients.
- **Limit order:** slot 9 is filled first, then slots 1..=8 in order; within a list, channels in list order, then persons. An entry that would push the target over 250 or the sender over 500 is dropped whole (a channel never partly) and reported in `dropped` (channels only; dropped persons are simply not recipients).
- **`VoiceTarget` and `VoiceSource` are not chunked.** A first `VoiceTarget` for 250 unknown sessions is about 450 KB, the worst case over all targets about 900 KB, once per voice session. Accepted like part 2's `VoiceJoined.peers`.
- **Global keys reuse the talk-key list** the shell already has for the mesh channel keys (dynamic list, 16 entries, `talk-key` events with an id). Raw Input is not extended; only the id validation learns `w:<n>` and `cmd`. The plain PTT bindings stay as they are.
- **The transmit slot rides in the frame prefix** the encoder already prepends (`TxPrefix`): one byte, the slot. `VoiceIo.opus_rx` items therefore start with that byte.
- **Commander restore after a reconnect** is one `VoiceCommander { me, on: true }` sent by the manager after the rejoin. With an appointed (not self-taken) status and no `CHANNEL_COMMANDER` right this is refused by the server; the bar then says so. That is the spec's "tries once".
- **The load run's sender needs `WHISPER_CHANNEL`,** which only an owner has: `sg-load --owner-code <code>` lets participant 0 claim ownership with a code minted by `subraum-singularity owner-code`.

## Review Focus

1. **A recipient switches channel while the sender talks:** the kind may flip (direct ↔ announcement) and the recipient gets a new voice session. No frame may open under a key signed for the other kind; the listener shows "Schlüssel fehlt" only after 3 s; audio resumes without user action. Tests in Task 6 (`switch_moves_the_recipient_between_kinds`) and Task 9 (`kind_change_needs_a_matching_key`).
2. **Churn in a large announcement target:** leaves are bundled (5 s) into one rotation; a recipient that left cannot open the next epoch; nobody stays silent forever. Tests in Task 8 (`left_recipient_cannot_open_the_next_epoch`) and Task 9 (`leaves_are_bundled_into_one_rotation`).
3. **Commander status and its races:** two self-takes at once give exactly one commander; re-hanging moves the status atomically; a frame to slot 9 after losing the status is dropped; the circle follows a channel moved to another category. Tests in Task 5.
4. **Whisper key held while leaving, switching, losing the connection or muting:** transmit is cleared, nothing is sealed for a dead target, and after the rejoin the lists are announced again before any key can send. Tests in Task 10 (`rejoin_announces_targets_again`), Task 12 (`leaving_clears_the_transmit_slot`) and Task 13 (`transmitTarget` cases).
5. **A hostile server:** it cannot open a whisper, cannot inject a key, cannot make a blocked person's direct whisper audible, and a recipient it adds shows up at the sender. Mandatory tests in Task 8, 9 and 7 (`server_cannot_open_a_tapped_whisper`).
6. **The distributor rebuild must not cost the part-2 benchmark:** 100 in one channel, all sending, both modes, same thresholds, not noticeably above the measured ~60 % of one core. Measured in Task 16; guarded locally by Task 4's unchanged load test.

---

## File Structure

| File | Responsibility |
| --- | --- |
| `crates/singularity-protocol/src/lib.rs` | modify: version 3, new messages and fields, `MANAGE_COMMANDERS`, error codes, `Snapshot.whisper_blocks`, limits as constants |
| `crates/singularity-protocol/src/voice.rs` | modify: slot in the bundle entry, slot constants, whisper AAD and signature payloads, wrap-key info |
| `server/singularity/src/migrations/0003_whisper.sql` | new: `whisper_blocks`, owner bit 16 |
| `server/singularity/src/store.rs`, `db.rs` | modify: schema 3, block list read/write, snapshot per member |
| `server/singularity/src/voice.rs` | modify: server-wide speaker indices, commander per room, category per room, permission flags per seat |
| `server/singularity/src/voice_targets.rs` | new: targets per session, recipient sets, reverse index, limits, deltas |
| `server/singularity/src/voice_udp.rs` | modify: per-listener bundling of room and whisper frames |
| `server/singularity/src/ws.rs` | modify: new commands, relay rules per slot, `VoiceTargetSet` bucket, events after every voice change |
| `apps/singularity-client/src/voice/keys.rs` | modify: pair keys per peer session, one send chain per own slot, one receive chain per (sender, slot), blocks |
| `apps/singularity-client/src/voice/core.rs` | modify: targets, sources, remotes, whisper events, per-(sender, slot) jitter |
| `apps/singularity-client/src/voice/driver.rs`, `mod.rs` | modify: slot byte of `opus_rx`, new `VoiceEvent`s |
| `apps/singularity-client/src/manager.rs` | modify: lists, commander, block commands; re-announce and commander restore after rejoin |
| `apps/singularity-client/src/bin/sg-load/*`, `bin/sg-smoke.rs` | modify: whisper runs; `commander`, `whisper-block` commands |
| `apps/companion/src-tauri/src/funk.rs` | modify: transmit slot instead of transmit flag |
| `apps/companion/src-tauri/src/singularity.rs`, `lib.rs` | modify: `sg_voice_set_targets`, `sg_voice_transmit_slot`, `sg_voice_commander`, `sg_whisper_block`; talk ids `w:<n>`, `cmd` |
| `apps/companion/src/lib/transmit.ts` (+ test) | modify: transmit intent with a target |
| `apps/companion/src/lib/singularity.ts` (+ test) | modify: types, reducers, list storage, recipient and source helpers, texts |
| `apps/companion/src/singularity/WhisperEditor.tsx` | new: list editor |
| `apps/companion/src/singularity/FunkBar.tsx`, `ChannelTree.tsx`, `MemberList.tsx`, `ServerView.tsx`, `ServerShell.tsx`, `useSingularity.ts`, `singularity.css`, `src/App.tsx`, `src/Overlay.tsx`, `src/lib/overlay.ts` | modify: buttons, `◆`, receive lines, context menus, key wiring |
| `e2e/singularity.sh` | modify: announcement, direct whisper, command circle; UDP and fallback |
| `deploy/singularity/README.md`, `README.md`, `CHANGELOG.md`, `CLAUDE.md` | modify: whispering, commander, what the server sees, limits, test counts |

---

### Task 1: Protocol — messages, types, permissions

**Files:**
- Modify: `crates/singularity-protocol/src/lib.rs`

**Interfaces:**
- Produces (exact):
  ```rust
  pub const SINGULARITY_PROTOCOL_VERSION: u32 = 3;
  pub const MAX_WHISPER_LISTS: usize = 8;
  pub const MAX_LIST_CHANNELS: usize = 32;
  pub const MAX_LIST_USERS: usize = 64;
  pub const MAX_TARGET_RECIPIENTS: usize = 250;
  pub const MAX_SENDER_RECIPIENTS: usize = 500;
  pub const ERR_COMMANDER_TAKEN: &str = "commander-taken";
  pub mod perm { pub const MANAGE_COMMANDERS: u64 = 1 << 16; pub const ALL: u64 = (1 << 17) - 1; }

  #[serde(rename_all = "lowercase")]
  pub enum WhisperKind { Direct, Announce, Command }

  /// The heavy, once-per-session-pair part of a remote voice session.
  pub struct VoiceRemote { pub index: u16, pub channel_id: Id, pub kem_pub: String, pub kem_sig: String }
  pub struct VoiceTargetMember { pub user_id: Id, pub sid: String, pub kind: WhisperKind, pub remote: Option<VoiceRemote> }

  // changed
  pub struct VoiceStateInfo { pub user_id: Id, pub channel_id: Id, pub muted: bool, pub deafened: bool, pub commander: bool }
  pub struct VoiceKeyOut { pub to: Id, pub slot: u8, pub epoch: u32, pub kem: Option<String>, pub wrapped: String, pub sig: String }
  // Snapshot gains: pub whisper_blocks: Vec<Id>   (only the receiving member's own list)
  ```
  `ClientMsg` adds `VoiceTargetSet { slot: u8, channels: Vec<Id>, users: Vec<Id> }` (both empty = delete the list), `VoiceCommander { user_id: Id, on: bool }`, `SetWhisperBlock { user_id: Id, on: bool }`; `VoiceKeyRequest` becomes `{ from: Id, slot: u8 }`.
  `ServerMsg` adds `VoiceTarget { req: Option<u32>, slot: u8, members: Vec<VoiceTargetMember>, dropped: Vec<Id> }` (`req: Some` answers a `VoiceTargetSet`; `None` is the server setting or replacing slot 9), `VoiceTargetPeer { slot: u8, member: VoiceTargetMember, on: bool }` (`on: true` is an upsert, also for a changed kind), `VoiceTargetDropped { slot: u8, dropped: Vec<Id> }`, `VoiceSource { slot: u8, from: VoiceTargetMember, on: bool }`, `WhisperBlock { req: u32, user_id: Id, on: bool }`; `VoiceKey` becomes `{ from: Id, slot: u8, epoch, kem, wrapped, sig }`, `VoiceKeyRequested` becomes `{ by: Id, slot: u8 }`.
- `Snapshot::apply` additionally handles `WhisperBlock` (insert/remove in `whisper_blocks`) and drops a blocked id on `MemberLeft`. `VoiceState` keeps its upsert, now carrying `commander`.
- `ERR_COMMANDER_TAKEN` is an ordinary request error, not terminal.

- [x] **Step 1: Write failing tests** in the existing test module: `version_and_perm_bits_part_3` (version 3, `MANAGE_COMMANDERS == 65536`, `ALL == 131071`, `MEMBER_DEFAULT == 7`), a JSON round trip for every new and changed message (exact tag names: `voice_target_set`, `voice_commander`, `set_whisper_block`, `voice_target`, `voice_target_peer`, `voice_target_dropped`, `voice_source`, `whisper_block`; kinds `"direct"`, `"announce"`, `"command"`), `a_part_2_voice_key_without_slot_does_not_parse`, `apply_tracks_whisper_blocks_and_commander`.
- [x] **Step 2:** Run `cargo test -p singularity-protocol` (Docker) — expect the new tests to fail to compile.
- [x] **Step 3:** Implement. Fix every construction site of the changed types inside this crate only.
- [x] **Step 4:** `cargo test -p singularity-protocol` green; the rest of the workspace does not compile yet — that is expected until Task 7 (server) and Task 10 (client). Commit `feat(singularity-protocol): whisper targets and commander messages (protocol 3)`.

### Task 2: Protocol — voice wire format

**Files:**
- Modify: `crates/singularity-protocol/src/voice.rs`

**Interfaces:**
- Produces (exact):
  ```rust
  pub const TARGET_CHANNEL: u8 = 0;            // unchanged
  pub const TARGET_LIST_FIRST: u8 = 1;
  pub const TARGET_LIST_LAST: u8 = 8;
  pub const TARGET_COMMAND: u8 = 9;
  pub fn is_whisper_slot(slot: u8) -> bool;     // 1..=9
  pub fn is_list_slot(slot: u8) -> bool;        // 1..=8

  /// Entries are now `speaker[2] ‖ slot[1] ‖ len[2] ‖ inner`.
  pub fn bundle_entries(bundle: &[u8]) -> impl Iterator<Item = (u16, u8, Inner<'_>)>;
  pub fn pack_bundles<'a>(frames: impl Iterator<Item = (u16, u8, &'a [u8])>, max_body: usize) -> Vec<Vec<u8>>;

  /// `b"subraum-singularity-whisper-key-v1" ‖ slot ‖ kind ‖ from_sid ‖ to_sid ‖ epoch ‖ len16(kem) ‖ kem ‖ wrapped`
  /// kind byte: Direct 1, Announce 2, Command 3.
  pub fn whisper_key_sig_payload(slot: u8, kind: WhisperKind, from_sid: &[u8; 8], to_sid: &[u8; 8], epoch: u32, kem: Option<&[u8]>, wrapped: &[u8]) -> Option<Vec<u8>>;
  /// `b"subraum-singularity-whisper-frame-v1" ‖ sender_user_id ‖ 0 ‖ sender_sid ‖ slot ‖ epoch`
  pub fn whisper_frame_aad(sender: &str, sender_sid: &[u8; 8], slot: u8, epoch: u32) -> Vec<u8>;
  /// `b"subraum-singularity-voice-wrap-v1" ‖ slot` — HKDF info for the per-slot wrap key.
  pub fn wrap_info(slot: u8) -> Vec<u8>;
  ```
- `parse_body` rejects a `Frame` whose slot is above `TARGET_COMMAND`. `kem_sig_payload`, `key_sig_payload` (slot 0) and `frame_aad` (slot 0) are unchanged.
- A bundle entry with a slot above 9 ends the iteration like any malformed entry.

- [x] **Step 1: Write failing tests:** `bundle_round_trip_keeps_the_slot`, `bundle_entry_with_a_bad_slot_stops_the_iteration`, `frame_with_slot_above_9_is_rejected`, `whisper_aad_differs_by_slot_sender_sid_and_epoch`, `whisper_and_channel_aad_never_collide` (label prefix), `whisper_key_payload_binds_slot_and_kind`, `whisper_key_payload_is_total` (bad `kem`/`wrapped` lengths give `None`), `wrap_info_differs_per_slot`.
- [x] **Step 2:** Implement; adapt the existing bundle tests to the new tuple.
- [x] **Step 3:** `cargo test -p singularity-protocol` green. Commit `feat(singularity-protocol): slot in bundle entries, whisper AAD and key payloads`.

### Task 3: Server — schema 3, block list

**Files:**
- Create: `server/singularity/src/migrations/0003_whisper.sql`
- Modify: `server/singularity/src/db.rs`, `store.rs`

**Interfaces:**
- Migration:
  ```sql
  -- Singularity part 3: who blocks whose direct whisper, and the right to
  -- appoint channel commanders for owners.
  CREATE TABLE whisper_blocks (
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    blocked_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, blocked_id)
  );
  UPDATE roles SET perms = perms | 65536 WHERE id = 'owner';
  ```
  Leaving is a soft delete (`users.left_at`), so the cascade never fires for it: `store::leave` must delete both directions of the leaver's blocks itself, next to its `DELETE FROM user_roles`.
- `db.rs`: `SCHEMA_VERSION = 3`, the migration in the list.
- `store.rs`: `pub fn set_whisper_block(c, user_id, blocked_id, on: bool) -> R<()>` (refuses self and unknown members with `Invalid`/`NotFound`; at most 500 blocks per member, then `Limit`), `pub fn whisper_blocks_of(c, user_id) -> R<Vec<Id>>`, `pub fn all_whisper_blocks(c) -> R<Vec<(Id, Id)>>` (for loading at start). The snapshot builder fills `whisper_blocks` for the member it is built for.

- [x] **Step 1: Write failing tests** in `store.rs` and `db.rs`: `migration_3_grants_owner_manage_commanders`, `member_keeps_default_perms_after_migration_3`, `block_round_trip`, `block_refuses_self_and_strangers`, `leaving_removes_blocks_both_ways`, `snapshot_shows_only_my_blocks`, `a_schema_2_database_migrates_in_place` (build one with migrations 1–2, open with the current code).
- [x] **Step 2:** Implement. **Step 3:** `cargo test -p subraum-singularity store:: db::` green (the crate compiles only once Task 7 is done if it is run after Task 1; if tasks run in order, keep the protocol call sites compiling with the minimal field additions needed: `commander: false`, `slot: 0`, `whisper_blocks`). Commit `feat(singularity): schema 3, whisper block list, MANAGE_COMMANDERS for owners`.

> Done 2026-12-22: 210 + 4 server tests green, clippy clean. The server compiles against protocol 3 with stop-gaps that Tasks 5–7 replace: `commander` is always `false`, key messages and key requests for whisper slots are accepted but not relayed, and the three new commands answer `invalid`.

### Task 4: Server — server-wide speaker indices, per-listener tick

A refactoring with no behaviour change for part-2 traffic. It lands before any whisper logic so the benchmark regression, if any, is attributable.

**Files:**
- Modify: `server/singularity/src/voice.rs`, `voice_udp.rs`

**Interfaces:**
- `Room::free_index` goes away. `Inner` allocates indices server-wide:
  ```rust
  pub const INDEX_QUARANTINE: Duration = Duration::from_secs(30);
  struct Indices { next: u16, free: VecDeque<(u16, Instant)> }
  impl Indices { fn take(&mut self, now: Instant) -> Option<u16>; fn release(&mut self, i: u16, now: Instant); }
  ```
  `take` counts `next` up first; once it is exhausted it reuses the oldest released index if it was released at least `INDEX_QUARANTINE` ago, otherwise `None` → the join fails with `ERR_LIMIT`. `Room.seats` stays `BTreeMap<u16, Id>` (join order is no longer index order; `JoinOutcome.peers` is documented as "in index order", keep that true).
- The tick becomes listener-centred:
  ```rust
  /// One whisper frame of this tick, stored once.
  pub(crate) struct TickWhisper { pub index: u16, pub slot: u8, pub body: Vec<u8> }
  pub(crate) struct Listener { pub index: u16, pub out: Arc<Outbound>, pub dest: Dest, /// indices into `Tick::whispers`
                               pub whispers: Vec<u32> }
  pub(crate) struct TickRoom { pub frames: VecDeque<(u16, Vec<u8>)>, pub listeners: Vec<Listener> }
  pub(crate) struct Tick { pub rooms: Vec<TickRoom>, pub whispers: Vec<TickWhisper> }
  pub(crate) fn take_tick(&self) -> Tick;
  ```
  A room appears in a tick when it has room frames **or** any of its listeners has whisper frames. `VoiceRouter::tick` packs, per listener, the room frames (slot 0, own index skipped) followed by that listener's whisper frames, into as few bundles as possible. In this task `whispers` is always empty.
- Room frames stay stored once per room; nothing is copied per listener.

- [x] **Step 1: Write failing tests:** `indices_are_unique_across_rooms`, `a_released_index_is_quarantined`, `index_space_exhausted_refuses_the_join` (seed `next` near `u16::MAX` through a `#[cfg(test)]` setter), `a_switch_gets_a_new_index`, and in `voice_udp.rs` `tick_packs_room_frames_then_whispers` (inject a `TickWhisper` through a `#[cfg(test)]` helper).
- [x] **Step 2:** Implement; adapt the existing tests that assume index 0, 1, 2 per room (compare against `JoinOutcome.session.index` instead of literals).
- [x] **Step 3:** `cargo test -p subraum-singularity --features test-hooks` green, and the local load test in `apps/singularity-client` (sg-load) still passes. Commit `refactor(singularity): server-wide speaker indices, listener-centred tick`.

> Server part done 2026-12-22: 216 + 4 server tests green, clippy clean with and without `test-hooks`. **Still open from Step 3:** the sg-load run against the rebuilt tick — the client crate does not compile until Task 10, so it is checked there (and measured in Task 16). Closed 2026-12-23: the sg-load runs of `e2e/singularity.sh` passed against this tick.

### Task 5: Server — commander status

**Files:**
- Modify: `server/singularity/src/voice.rs`

**Interfaces:**
- `Room` gains `category_id: Id` (from `Channel.category_id` at creation) and `commander: Option<Commander>` with `struct Commander { user_id: Id, self_taken: bool }`. `Occupant`/seat gain `can_whisper_channel: bool`, `can_commander: bool`.
- ```rust
  pub struct Perms { pub speak: bool, pub whisper_channel: bool, pub commander: bool }
  pub fn set_perms(&self, user_id: &str, p: Perms) -> PermOutcome;      // replaces set_can_speak
  pub enum CommanderError { NotInVoice, Taken, Forbidden }
  /// `by == user_id`: take (needs `can_commander`, seat free) or give up (always allowed for the holder).
  /// `by != user_id`: caller has checked MANAGE_COMMANDERS; `on` moves the status to `user_id`
  /// (replacing the room's holder), `!on` removes it.
  pub fn set_commander(&self, by: &str, user_id: &str, on: bool) -> Result<CommanderChange, CommanderError>;
  pub struct CommanderChange { pub channel_id: Id, pub gained: Option<Id>, pub lost: Option<Id> }
  pub fn channel_moved(&self, channel_id: &str, category_id: &str) -> Vec<Id /* commanders whose circle changed */>;
  pub fn commander_of(&self, channel_id: &str) -> Option<Id>;
  pub fn commanders_in(&self, category_id: &str) -> Vec<Id>;
  ```
- The status ends on leave, switch, dropped room, connection end and (for a self-taken status only) when `can_commander` goes false. `LeaveOutcome` gains `was_commander: bool`; `PermOutcome` reports `lost_commander: bool`.
- `state_of` fills `VoiceStateInfo.commander`.

- [x] **Step 1: Write failing tests:** `self_take_needs_the_right_and_a_free_seat`, `second_commander_in_a_channel_is_refused`, `two_takes_at_once_give_one_commander` (two threads), `appointing_moves_the_status`, `an_appointed_commander_needs_no_right_and_may_resign`, `status_ends_on_leave_and_on_switch`, `losing_the_right_ends_a_self_taken_status_only`, `commanders_in_lists_one_category_only`, `channel_moved_reports_both_circles`, `state_carries_the_commander_flag`.
- [x] **Step 2:** Implement. **Step 3:** tests green. Commit `feat(singularity): channel commander status in the voice hub`.

> Done 2026-12-22: 228 + 4 server tests green, clippy clean. `VoiceHub::join` takes `Perms` (built with `Perms::from_bits`) instead of a bare `can_speak`; `refresh_can_speak` in `ws.rs` is already `refresh_voice_perms` and broadcasts the `VoiceState` when a self-taken status ends with its right. Nothing calls `set_commander` or `channel_moved` from the WebSocket layer yet (Task 7).

### Task 6: Server — targets and their recipient sets

**Files:**
- Create: `server/singularity/src/voice_targets.rs`
- Modify: `server/singularity/src/voice.rs`, `lib.rs`

**Interfaces:**
- The module holds pure data and rules; `voice.rs`'s `Inner` owns one instance and calls it under the hub lock.
  ```rust
  pub struct ListSpec { pub channels: Vec<Id>, pub users: Vec<Id> }
  pub struct Delta { pub sender: Id, pub slot: u8, pub user: Id, pub kind: Option<WhisperKind> /* None = removed */ }
  pub struct Targets { /* per sender: [Option<Target>; 10]; reverse indexes by channel and by user; blocks */ }
  impl Targets {
      /// The view of the world the rules need, supplied by the hub.
      pub fn set_list(&mut self, w: &dyn World, sender: &str, slot: u8, spec: ListSpec) -> Result<Vec<Delta>, &'static str>;
      pub fn refresh_command(&mut self, w: &dyn World, category_id: &str) -> Vec<Delta>;
      pub fn user_changed(&mut self, w: &dyn World, user: &str) -> Vec<Delta>;   // joined, left, switched, perms
      pub fn sender_gone(&mut self, sender: &str) -> Vec<Delta>;
      pub fn set_block(&mut self, w: &dyn World, blocker: &str, blocked: &str, on: bool) -> Vec<Delta>;
      pub fn recipients(&self, sender: &str, slot: u8) -> Option<&HashMap<Id, WhisperKind>>;   // the per-frame lookup
      pub fn dropped(&self, sender: &str, slot: u8) -> &[Id];
      pub fn contains(&self, sender: &str, slot: u8, user: &str) -> bool;
  }
  pub trait World { fn channel_of(&self, user: &str) -> Option<&Id>; fn occupants(&self, channel: &str) -> Vec<&Id>;
                    fn can_whisper_channel(&self, user: &str) -> bool; fn commanders(&self, category: &str) -> Vec<&Id>;
                    fn category_of(&self, channel: &str) -> Option<&Id>; }
  ```
- Rules, all from the spec: recipients of a list = occupants of the listed channels (only while the sender has `whisper_channel`) plus the listed persons that are in voice and do not block the sender; never the sender; each person once. **Kind:** `Announce` if the recipient's channel is in the list (the channel wins over a person entry), else `Direct`; slot 9 is `Command`. A block removes only `Direct` recipients. Limits and drop order as in "Where the plan narrows". `set_list` refuses a slot outside 1..=8, more than 32 channels or 64 persons, and duplicates, with `ERR_INVALID`; an empty spec deletes the list. Unknown channel or member ids are kept in the spec and simply match nobody.
- Every method returns the exact deltas; a kind change is one delta with the new kind. The per-frame path is `recipients(sender, slot)` — a lookup, never a computation.
- `voice.rs` wires it: `join`, `leave`, `drop_room`, `set_perms`, `set_commander`, `channel_moved` collect deltas into their outcomes (`pub targets: Vec<Delta>` on `JoinOutcome`, `LeaveOutcome`, `PermOutcome`, `CommanderChange`); new `VoiceHub::set_list`, `set_block`, `load_blocks(Vec<(Id, Id)>)`, `target_snapshot(sender, slot) -> (Vec<(Occupant-like member data, WhisperKind)>, Vec<Id>)`.
- **Once per session pair:** each seat keeps `told: HashSet<[u8; 8]>` — the sids whose `VoiceRemote` this session has been sent. Channel peers count as told (they arrived as `VoicePeerInfo`). `VoiceHub::member_for(viewer, about, kind) -> VoiceTargetMember` fills `remote` only for an untold sid and marks it.
- `Inner::route` extends: slot 0 as today; slot 1..=9 requires the E2E flag, `can_speak`, a known non-empty target, and for slot 9 the commander status; it stores the frame once in the tick's whisper list and pushes its position into each recipient seat's pending list. One token from the same bucket whatever the slot.

- [x] **Step 1: Write failing tests** (unit tests with a small fake `World`): `list_reaches_channels_and_persons`, `without_the_right_only_persons_are_reached`, `channel_wins_over_a_person_entry`, `blocked_direct_recipient_is_left_out`, `a_block_does_not_touch_announcements_or_the_circle`, `the_sender_is_never_a_recipient`, `join_leave_and_switch_update_the_set`, `switch_moves_the_recipient_between_kinds`, `a_channel_over_the_limit_drops_whole`, `sender_total_limit_drops_later_slots_first_after_slot_9`, `a_growing_channel_falls_out_and_is_reported`, `circle_is_commanders_of_one_category`, `losing_whisper_channel_drops_the_channel_parts`, `oversized_or_bad_specs_are_refused`, `remote_is_sent_once_per_session_pair`; in `voice.rs`: `whisper_frame_reaches_exactly_the_recipients`, `whisper_frame_without_the_e2e_flag_is_dropped`, `frame_to_slot_9_without_the_status_is_dropped`, `frame_to_an_unknown_or_empty_slot_is_dropped`, `all_slots_share_one_rate_bucket`.
- [x] **Step 2:** Implement. **Step 3:** tests green. Commit `feat(singularity): whisper targets with maintained recipient sets`.

**Done.** Server 250 + 4 green, clippy clean with and without `test-hooks`. Differences to the interface above, for Task 7:
- The methods return `voice_targets::Changes { deltas, dropped, circles }` instead of `Vec<Delta>`: `dropped` lists the (sender, slot) whose dropped-channel list changed (→ `VoiceTargetDropped`), `circles` the senders whose slot 9 came into being (→ `VoiceTarget { req: None, slot: 9 }`). `set_list` leaves its own slot out of `dropped`; the reply carries the whole target.
- A switch is reported as leave then join: `JoinOutcome.left.targets` (removals, send first) and `JoinOutcome.targets` (the new session, also when the kind stays). The sender's own lists end with its voice session.
- `drop_channel` returns `(users, Changes)`, `Renewal::Reset` carries `targets`, `channel_moved` returns `Changes`. `ws.rs` ignores all of them until Task 7 sends them.
- No `told` entries for channel peers: `member_for` never fills `remote` for someone in the viewer's own channel. Extra: `VoiceHub::in_target` (relay rule), `forget_blocks` (member left the server), `Targets::forget_member`.

### Task 7: Server — commands, relay rules, events

**Files:**
- Modify: `server/singularity/src/ws.rs`, `lib.rs`

**Interfaces:**
- `dispatch` adds (all under `st.mutate`, like every voice membership change):
  - `VoiceTargetSet` → own bucket per connection (`TargetBucket`: burst 8, one per 5 s; excess `ERR_LIMIT`), needs a voice session (`ERR_NOT_IN_VOICE`), then `VoiceTarget { req: Some(req), … }` to the sender and `VoiceSource` to every affected recipient.
  - `VoiceCommander { user_id, on }` → self: `set_commander(me, me, on)`; other: needs `perm::MANAGE_COMMANDERS` (`ERR_FORBIDDEN`). Errors map to `ERR_NOT_IN_VOICE`, `ERR_COMMANDER_TAKEN`, `ERR_FORBIDDEN`. On success `Ok`, `VoiceState` broadcasts for everyone whose flag changed, and the circle deltas.
  - `SetWhisperBlock` → store, hub, `WhisperBlock { req, … }` to the blocker, deltas.
- One helper sends deltas: `fn send_targets(st, deltas: Vec<Delta>)` — `VoiceTargetPeer` to the sender, `VoiceSource` to the recipient; a slot-9 target that came into being or was replaced for a new commander is sent as `VoiceTarget { req: None, slot: 9, … }`; a changed `dropped` list as `VoiceTargetDropped`. Called from `voice_join`, `voice_left`, `voice_ended`, `end_voice_on_close`, the member-left path, `MoveChannel`, `DeleteChannel`/`DeleteCategory`, and the permission refresh.
- `refresh_can_speak` becomes `refresh_voice_perms` (`SPEAK`, `WHISPER_CHANNEL`, `CHANNEL_COMMANDER` in one read).
- **Relay rules:** a `VoiceKeys` entry with slot 0 is relayed as in part 2; with slot 1..=9 only if `to` is in that target of the sender at this moment (slot 9: and the sender is commander). `VoiceKeyRequest { from, slot ≠ 0 }` is relayed only if the requester is in `from`'s target `slot` right now. Refused entries are dropped silently. The command bucket of part 2 is unchanged.
- `valid`-style input checks: slot range, id shapes, list sizes before the hub is touched.
- At start `lib.rs` loads `all_whisper_blocks` into the hub.
- Test hooks: `VoiceHooks::record_frame` also records whisper frames with their slot (`TappedFrame` gains `slot: u8`).

- [x] **Step 1: Write failing socket tests** with the existing `spawn_server`/`join`/`next_msg`/`send_raw` helpers: `list_with_channels_and_persons_reaches_exactly_them`, `without_whisper_channel_a_list_reaches_only_persons`, `blocked_member_gets_no_direct_whisper`, `circle_reaches_only_commanders_of_the_category`, `second_commander_is_refused_and_rehanging_works`, `commander_status_ends_on_leave`, `recipient_set_follows_join_leave_and_switch`, `limits_drop_whole_channels_and_report_them`, `target_set_is_rate_limited`, `keys_for_a_slot_reach_only_its_recipients`, `key_request_from_a_non_recipient_is_dropped`, `whisper_frames_arrive_over_udp_and_over_the_fallback` (binary WS), `non_recipient_gets_no_frame`, and with `test-hooks`: `server_cannot_open_a_tapped_whisper` (both ends in standard channels; every secret the hooks recorded fails to open the tapped frame).
- [x] **Step 2:** Implement. **Step 3:** `cargo test -p subraum-singularity --features test-hooks` and `cargo clippy -p subraum-singularity --all-targets --features test-hooks -- -D warnings` green. Commit `feat(singularity): whisper and commander commands, slot-aware key relay`.

**Done.** Server 267 + 4 green (with `test-hooks`; 263 + 4 without), clippy clean both ways. What differs from the text above:
- The hub, not `ws.rs`, makes the target messages: every outcome carries `TargetNews { changes, msgs }`, built under the hub lock while the sessions it names still exist (a removal names the session that ended, also after a switch). `send_targets` only sends them. In a removal (`on: false`) `kind` and `remote` carry no meaning.
- A new command circle is sent whole (`VoiceTarget { req: None, slot: 9 }`); the sender then gets no single `VoiceTargetPeer` for the members in it.
- The order of two messages to the same client within one change follows the user ids (senders are processed sorted). Clients must not depend on `VoiceTargetPeer` before `VoiceSource` or the reverse; whichever comes first carries the `remote`.
- `VoiceTargetSet` takes its rate token before validation: refused ones count.
- `limits_drop_whole_channels_and_report_them` is **not** a socket test: it needs more than 250 occupants. The limits are covered in `voice_targets` (`a_channel_over_the_limit_drops_whole`, `sender_total_limit_drops_later_slots_first_after_slot_9`, `a_growing_channel_falls_out_and_is_reported`); the `VoiceTargetDropped` wire path has no socket-level test.
- `server_cannot_open_a_tapped_whisper` moved to **Task 10** (client crate, real keys): in the server crate a fake client makes it a tautology. Here: `a_whisper_is_tapped_with_its_slot_and_adds_no_secret` (`TappedFrame.slot`, E2E flag, no secret issued).
- Also from the security review, already in: per-connection queue bound (`hub::CONN_QUEUE_MAX`), no owner code at start (`Running::new_owner_code`).

**Before Task 8 (done 2026-12-22):** the client crate compiles against protocol 3 again with slot-0 stop-gaps: `VoiceCore` ignores `VoiceKey`/`VoiceKeyRequested` of slots 1..=9 and skips bundle entries with a slot ≠ 0; every key message and request it sends carries `slot: 0`. `conn::Incoming::Msg` is boxed (clippy, `ServerMsg` grew). `cargo test --locked -p singularity-protocol -p subraum-singularity -p singularity-client` is green: 46, 267 + 4, 225 + 24 (sg-load, which also settles Task 4's deferred load check at test scale). The wrap key is still the pair key itself; Task 8 changes that for every slot.

### Task 8: Client — key ring with one chain per target

**Files:**
- Modify: `apps/singularity-client/src/voice/keys.rs`, `apps/singularity-client/src/kem.rs`

**Interfaces:**
- Internal split (names free, responsibilities fixed): **pair keys** per peer session (send pair + cached KEM ciphertext, receive pair + the ciphertext it came from), shared by all slots; **send chain** per own slot (`send`, `pending`, generation, per-recipient entry epoch, kind, and whether the ciphertext went out in this slot); **receive chain** per (sender session, slot) with everything `PeerState` holds today for end-to-end keys.
- `kem.rs`: `pub fn wrap_key(pair: &[u8; 32], slot: u8) -> Zeroizing<[u8; 32]>` (HKDF with `voice::wrap_info(slot)`). Slot 0 uses it too.
- `Peer` gains nothing; a remote outside the own channel is added with `add_remote(Peer)` (not in `by_index` for slot-0 opening unless it is a channel peer) and dropped with `remove_remote(sid)` when no target and no source references it.
- Public additions (the slot-0 methods keep their signatures and behaviour):
  ```rust
  pub fn target_set(&mut self, identity: &Identity, slot: u8, members: &[(Id, WhisperKind)], now: Instant) -> Vec<VoiceKeyOut>;
  pub fn target_clear(&mut self, slot: u8);
  pub fn target_peer(&mut self, identity: &Identity, slot: u8, user: &str, kind: WhisperKind, now: Instant) -> Vec<VoiceKeyOut>;
  pub fn target_peer_gone(&mut self, slot: u8, user: &str);
  pub fn target_rotate(&mut self, identity: &Identity, slot: u8, now: Instant) -> Vec<VoiceKeyOut>;
  pub fn target_key_for(&mut self, identity: &Identity, slot: u8, user: &str, now: Instant) -> Vec<VoiceKeyOut>;   // answers a request
  pub fn target_recipients(&self, slot: u8) -> Vec<(Id, WhisperKind)>;
  pub fn seal_to(&mut self, slot: u8, opus: &[u8], out: &mut Vec<u8>, now: Instant) -> Option<()>;
  pub fn source_set(&mut self, user: &str, slot: u8, kind: WhisperKind);
  pub fn source_gone(&mut self, user: &str, slot: u8, now: Instant);
  pub fn open(&mut self, speaker_index: u16, slot: u8, inner: &Inner, now: Instant) -> Result<(Id, Vec<u8>), OpenError>;
  pub fn on_key(&mut self, from: &str, slot: u8, epoch: u32, kem: Option<&[u8]>, wrapped: &[u8], sig: &[u8], now: Instant) -> Result<(), ()>;
  pub fn set_blocked(&mut self, user: &str, on: bool);
  ```
- Rules: `target_set` on an occupied slot starts a fresh random key for the whole new set (old keys of the slot are gone). A recipient that joins a used chain gets one ratchet step and the new key alone; an unused chain's key is simply sent. `target_rotate` is the fresh random key after leaves. `seal_to` for slot ≠ 0 always sets the E2E flag and uses `whisper_frame_aad`. `open` for slot ≠ 0 refuses a frame without the E2E flag (`OpenError::Bad`), a sender that is no announced source of that slot, and never touches a server secret. `on_key` for slot ≠ 0 verifies `whisper_key_sig_payload` with the kind from `source_set`; no source, wrong kind, or a `Direct` key from a blocked user → `Err(())` and nothing stored. Replay window, previous-epoch grace, ratchet cap and key bound are per (sender, slot).

- [x] **Step 1: Write failing tests** (mandatory encryption cases of the spec are marked ★): `whisper_round_trip_between_two_rings`, ★`a_key_for_slot_a_does_not_open_slot_b`, ★`the_channel_key_never_opens_a_whisper_and_back`, ★`whisper_frame_without_the_e2e_flag_is_refused`, ★`a_forged_key_message_is_rejected` (re-signed by another identity; and a valid one replayed onto another slot), ★`left_recipient_cannot_open_the_next_epoch`, ★`a_newcomer_cannot_open_earlier_frames`, ★`blocked_direct_key_is_dropped_but_an_announcement_is_not`, `kind_mismatch_fails_the_signature`, `key_from_an_unannounced_source_is_dropped`, `wrap_keys_differ_per_slot_under_one_pair` (same epoch in two slots wraps under different keys), `kem_ciphertext_rides_in_each_slots_first_message`, `one_kem_step_per_session_pair` (count encapsulations through a test counter), `re_setting_a_slot_starts_a_fresh_key`, `counters_never_repeat_per_slot`, `standard_secret_is_never_used_for_a_whisper`.
- [x] **Step 2:** Implement; the existing part-2 tests must pass unchanged apart from the added `slot: 0` arguments.
- [x] **Step 3:** `cargo test -p singularity-client voice::keys` green. Commit `feat(singularity-client): one key chain per whisper target`.

**Done 2026-12-22.** Client 243 + 24 green, the three-crate locked run green, clippy clean. All tests of Step 1 exist (the newcomer one is `a_whisper_newcomer_cannot_open_earlier_frames`, the name was taken), plus `a_remote_gets_no_channel_key_and_becomes_a_peer_with_its_pair`. What differs from the interface above, for Task 9:
- The slot-0 methods kept their names and signatures. The slot-aware ones are **`open_from(speaker_index, slot, inner, now)`**, **`on_key_from(from, slot, epoch, kem, wrapped, sig, now)`** and `seal_to(slot, …)`; each hands slot 0 to the old method. `knows(user)` tells whether a session is registered.
- `add_remote(Peer)` must come before `target_set`/`target_peer`/`source_set` for a session outside the channel: members and sources without a known session are silently left out. A remote gets no channel key and its slot-0 keys and frames are refused. `add_peer` for a session already known as a remote keeps its pair key. `remove_remote(sid)` and `remove_peer` also drop the user from every target.
- **A new or returning recipient always gets one ratchet step** (also on an unused chain): the receiver closes a chain when its source goes (`source_gone`) or changes kind, and then takes nothing at or below the highest epoch it knew. Without the step a recipient that comes back with the same session would stay deaf. If the step space is used up, or the slot has no key, `target_peer` rotates the whole slot instead.
- **A kind change for the same session** (`target_peer` with another kind) is a fresh generation for the whole slot (`target_rotate`); the receiver's `source_set` with another kind closes the chain. Keys signed for the old kind never open anything again, also after flipping back.
- `target_set` always starts a new generation at once (no send delay); the per-slot generation counter survives `target_clear`. `target_rotate` uses the 0.5 s send delay like the channel.
- KEM: one encapsulation per session pair; the ciphertext is cached and goes into the first message of each slot **for the pair in use** (slot 0 included), and into every answer of `target_key_for`. Part 2's channel key answers still make a fresh pair; the slots then carry that new ciphertext once. The receiver does not decapsulate a ciphertext it already holds the pair of.
- `set_blocked(user, true)` erases the keys of that user's direct sources at once; direct key messages and frames from it are refused while blocked.
- The whisper API is `#![cfg_attr(not(test), allow(dead_code))]` in `keys.rs` until `VoiceCore` calls it: **remove that line in Task 9.**
- No receiver-side forced retirement for whispers (the plan's "13 s"): the receiver cannot know the sender's other recipients; a newer generation retires the older one after the usual 5 s grace.

### Task 9: Client — `VoiceCore` targets, sources, events

**Files:**
- Modify: `apps/singularity-client/src/voice/core.rs`, `voice/mod.rs`

**Interfaces:**
- `VoiceEvent` adds (exact, `snake_case` tags):
  ```rust
  /// Full state of one of my targets after every change. Empty `recipients` = nobody reachable.
  Target { slot: u8, recipients: Vec<TargetRecipient>, dropped: Vec<Id> },
  /// `user_id` is (not) whispering to me right now.
  Whisper { user_id: Id, kind: WhisperKind, on: bool },
  WhisperKeyMissing { user_id: Id, kind: WhisperKind, missing: bool },
  ```
  with `pub struct TargetRecipient { pub user_id: Id, pub kind: WhisperKind }`.
- `VoiceCore` adds:
  ```rust
  pub fn set_list(&mut self, slot: u8, channels: Vec<Id>, users: Vec<Id>) -> Vec<Out>;   // remembers the spec, emits VoiceTargetSet once joined
  pub fn set_blocked(&mut self, user: &str, on: bool);
  pub fn on_opus(&mut self, slot: u8, opus: &[u8], now: Instant) -> Vec<Out>;            // slot fixed at encode time
  ```
  `on_joined` returns the `VoiceTargetSet` for every remembered list after the part-2 outputs (re-announce after a rejoin comes for free: the manager builds a new core and feeds it the lists).
- `on_server` handles `VoiceTarget`, `VoiceTargetPeer`, `VoiceTargetDropped`, `VoiceSource`, the slot-carrying `VoiceKey`/`VoiceKeyRequested`, and `WhisperBlock`. A `VoiceTargetMember` with `remote: Some` is verified once (KEM key signature over the remote's own `channel_id` and `sid`, against the identity key pinned for the connection) and remembered by sid; `remote: None` must match a remembered sid or the entry is ignored and — for a recipient — reported as unusable like part 2. Channel peers are remembered by sid too.
- A `Command` source is shown and its frames are played only while the snapshot view passed in says the sender is commander: `on_server`'s existing `VoiceState` arm records `commander` per user; `Whisper { kind: Command }` is suppressed otherwise and the frames dropped.
- Keys are distributed as soon as a target has recipients (not at the first key press). Recipient leaves start `WHISPER_REKEY_AFTER_LEAVE = 5 s`, then one `target_rotate`; several slots' rotations are chunked together (24 per `VoiceKeys`).
- One jitter stream per (sender, slot); `Out::Play` stays keyed by user id. The "speaking" events of part 2 stay slot-0 only; whisper activity is the `Whisper` event (500 ms hold). A missing key for a whisper is requested with its slot and reported after 3 s as `WhisperKeyMissing`.

- [x] **Step 1: Write failing tests** (two or three cores wired back to back as in the part-2 tests): `list_is_announced_after_join_and_again_after_rejoin`, `keys_go_out_before_the_first_frame`, `whisper_plays_and_is_reported_with_its_kind`, `kind_change_needs_a_matching_key` (source flips direct → announce: old key refused, new key works), `leaves_are_bundled_into_one_rotation`, `missing_whisper_key_is_requested_with_its_slot_and_reported`, `command_whisper_from_a_non_commander_is_not_played`, ★`an_injected_recipient_shows_in_the_target_event` (server adds a recipient the list does not explain: it appears in `Target.recipients`), ★`blocked_direct_whisper_is_dropped_even_if_delivered`, `unknown_sid_without_remote_is_ignored`, `remote_with_a_bad_kem_signature_is_refused`, `whisper_does_not_touch_slot_0_speaking`, `nothing_is_sealed_for_an_empty_target`.
- [x] **Step 2:** Implement. **Step 3:** `cargo test -p singularity-client voice::` green. Commit `feat(singularity-client): whisper targets and sources in the voice core`.

**Added by the security review 2026-12-22 (`2026-12-22-security-review.md`, R7, R9, R10) — part of this task:**
- **Release rule (SG-03):** a recipient the server names gets a key for a slot only if the core can explain it from what the user chose. `Direct`: its user id is in that list's persons. `Announce`: the list names the channel the server's channel list (`Snapshot.voice`) shows that user in. `Command`: the user carries the commander flag and its channel is in the category of mine. Anyone else is **held back**: no key message is produced, the target event lists it with `held: reason`, and it is re-checked on every list, voice-state or snapshot change. A list of persons only therefore never reaches anyone the user did not pick. Before the first snapshot after a (re)connect nobody is explainable, so nobody is keyed.
- Tests: `an_injected_recipient_shows_in_the_target_event` also asserts that **no key message** exists for the injected one; `a_person_list_keys_only_the_chosen`, `held_back_recipient_is_released_when_it_becomes_explainable` (list change, recipient switches channel), `nobody_is_keyed_before_the_snapshot`.
- **Silent, never the channel (SG-01):** with a whisper slot selected and the target unknown, empty or fully held back, `on_opus` produces nothing and never falls back to slot 0. Test `invalid_or_empty_target_stays_silent`.
- **Removal timing (SG-05):** with a controlled clock: after a recipient left, was blocked or lost its place, the next frame is sealed under the old key only until the debounce ends; several leaves in a row give one rotation; the removed one cannot open the next epoch. The server stops delivering at once (Task 6).

**Done 2026-12-23.** Client 260 + 24 green, three-crate locked run green, clippy clean. All tests of Step 1 and of the security-review additions exist (`leaves_are_bundled_into_one_rotation` also covers the removal timing; `nothing_is_sealed_for_an_empty_target` is the "silent, never the channel" test), plus `a_channel_peer_that_leaves_is_no_recipient_and_no_source`. What Task 10 must know:
- **`on_opus_to(slot, opus, now)`** is the slot-aware entry; `on_opus` stayed (slot 0).
- **`set_list(identity, slot, channels, users, now)`** takes identity and time (it re-syncs the ring at once). It and **`set_view(identity, voice, channels, now)`** carry `#[allow(dead_code)]` until the driver calls them: remove both attributes in Task 10.
- **`set_view` is mandatory:** the driver hands in the snapshot's `voice` and `channels` after every join (and after every new snapshot). Without it every recipient is held with `no-view` and nothing is keyed. Later `VoiceState`, `ChannelUpserted`, `ChannelDeleted`, `MemberLeft` keep the view current through `on_server`, so the driver must pass **all** of those to the core, not only the ones of the own channel.
- `VoiceEvent::Target.recipients` are `TargetRecipient { user_id, kind, held: Option<String> }`; `held` is one of `core::HELD_*` (`unusable`, `no-view`, `no-list`, `not-listed`, `not-in-channel`, `not-commander`, `wrong-kind`). Only recipients with `held: None` get keys. The UI texts for these codes are Task 13.
- A `VoiceTarget` with no members for a list slot without a remembered list deletes the target (`ring.target_clear`).
- `set_blocked(user, on)` must be called for every entry of `Snapshot.whisper_blocks` after a (re)join; `WhisperBlock` from the server is applied by `on_server` itself.
- A command-circle source is neither played nor shown unless the view shows the sender as a commander of the own channel's category; the own category follows `ChannelUpserted` of the own channel.
- Whisper keys of several slots are chunked with `chunk_slots` (at most 24, never the same (recipient, slot) twice).

### Task 10: Client — driver and manager

**Files:**
- Modify: `apps/singularity-client/src/voice/driver.rs`, `voice/mod.rs`, `manager.rs`, `conn.rs` (only if the new messages need routing)

**Interfaces:**
- `VoiceIo.opus_rx` items are `slot[1] ‖ opus`; the driver splits the byte and drops an item with an invalid slot. Doc comment updated.
- `Manager` adds:
  ```rust
  pub struct WhisperList { pub slot: u8, pub channels: Vec<Id>, pub users: Vec<Id> }
  /// Replaces all lists of the current voice session (missing slots are deleted). Kept for the rejoin.
  pub async fn voice_set_lists(&self, server_id: &str, lists: Vec<WhisperList>) -> Result<(), SgError>;
  pub async fn voice_commander(&self, server_id: &str, user_id: &str, on: bool) -> Result<(), SgError>;
  pub async fn whisper_block(&self, server_id: &str, user_id: &str, on: bool) -> Result<(), SgError>;
  ```
- Only changed slots are sent (the server's `VoiceTargetSet` bucket is tight); a `limit` answer is retried once after 5 s for the newest spec.
- After an interruption and rejoin: lists are announced again by the new core; if this client was commander when the connection dropped, one `VoiceCommander { me, on: true }` follows. Its refusal is reported as `VoiceEvent::Left`-independent notice: new `VoiceEvent::CommanderLost { taken: bool }`.
- Leaving a server or voice forgets lists and the commander memory.

- [x] **Step 1: Write failing tests** (manager tests against the in-process test server from `test_util.rs`): `rejoin_announces_targets_again`, `only_changed_lists_are_sent`, `a_limit_answer_is_retried_once`, `commander_is_requested_once_after_a_rejoin`, `a_refused_restore_is_reported`, `block_round_trips_into_the_snapshot_and_the_core`, and in the driver `opus_items_carry_their_slot`, `an_item_with_a_bad_slot_is_dropped`.
- [x] **Step 2:** Implement. **Step 3:** `cargo test -p singularity-client` and workspace clippy green — from here the whole workspace compiles again. Commit `feat(singularity-client): whisper lists, commander and blocks in the manager`.

**First half done 2026-12-23 (committed, client 262 + 24, src-tauri 112, clippy clean in both):**
- The driver splits `slot ‖ opus` (`opus_items_carry_their_slot`, `an_item_with_a_bad_slot_is_dropped`) and has `set_list`, `set_view`, `set_blocked`. `sg-load` and the shell's Funk prefix (`funk.rs::prefix`) send slot 0; the shell's real slot is Task 12.
- The manager briefs every freshly joined session from the snapshot (`brief_voice`: channel list, categories, own block list) and keeps `VoiceTarget`, `VoiceTargetPeer`, `VoiceTargetDropped` and `VoiceSource` away from the UI and the snapshot (`voice_only`, `of_accepted_session`).

**Done 2026-12-23.** Client 269 + 24 green (three stable runs of the manager tests), three-crate locked run green, clippy clean; src-tauri 112 green. Notes for Tasks 11–13:
- `Manager::voice_set_lists(server, Vec<WhisperList>)`, `voice_commander(server, user, on)`, `whisper_block(server, user, on)`. The three messages are refused by `Manager::request`.
- Lists live in the voice session's `WhisperMemo`: only changed slots are sent, a `limit` answer is retried once after 5 s with the newest spec (a new spec re-arms the retry), they go along into a channel switch on the same server, are taken over while interrupted and announced by the session that joins again. They end with `voice_leave`.
- Commander memory follows the server's `VoiceState` for me (so an appointment by someone else is remembered too). After an **automatic** rejoin one `VoiceCommander { me, on: true }` goes out; its refusal is `VoiceEvent::CommanderLost { taken }` (new, the shell and UI must handle it: Tasks 12, 13).
- `WhisperBlock` is a reply (`reply_req`) **and** applied to the snapshot; the running core gets it through `on_server`.
- Tests: `whisper_memo_names_the_changed_slots`, `only_changed_lists_are_sent`, `a_limit_answer_is_retried_once`, `rejoin_announces_targets_again` (also the commander restore: "requested once after a rejoin"), `a_refused_restore_is_reported`, `block_round_trips_into_the_snapshot_and_the_core`, and `a_whisper_crosses_channels_and_the_server_cannot_open_it` — the test moved here from Task 7: a real whisper between two standard channels through the real server, and none of the secrets the server ever issued opens the tapped frames (`keys::secret_opens_whisper`).
- **Found by these tests and fixed:** the core dropped a remote session as soon as no target or source referred to it, but the server sends a session's keys only once per session pair; a recipient that fell out and came back (block lifted) was then held back as `unusable`. Verified sessions are now kept for the whole voice session (up to 1024 before unreferenced ones go); core test in `unknown_sid_without_remote_is_ignored`.

### Task 11: Load generator, smoke client, end-to-end script

**Files:**
- Modify: `apps/singularity-client/src/bin/sg-load/{args,main,participant,stats}.rs`, `bin/sg-smoke.rs`, `e2e/singularity.sh`

**Interfaces:**
- `sg-load` gains a whisper run, selected by `--whisper announce|direct|circle`:
  - `--channels <a,b,c>` voice channels to spread `--count` participants over evenly; `--owner-code <code>` (participant 0 claims ownership; required for `announce` and `circle`); `--outsiders <n>` extra participants in `--outsider-channel <name>` that are in no target.
  - `announce`: participant 0 whispers through one list containing every channel of `--channels`. `direct`: through lists of persons (64 per list, as many lists as needed, at most 8). `circle`: participant 0 appoints the first participant of each channel, then each commander sends in turn over slot 9.
  - Pass: delivery ≥ `--min-delivery` to **every** recipient, p99 ≤ `--max-p99-ms`, the sender's `Target` event lists exactly the expected recipients, and **no outsider and no non-recipient opened or even received a frame** (count received bundle entries with slot ≠ 0 per participant; any at a non-recipient fails the run). The existing channel run is unchanged; the two cannot be combined.
  - `args.rs` validation and usage text; the "cannot pass with a lighter load than claimed" checks of part 2 extend to the whisper run (frames actually sent by the sender, recipients actually joined).
- `sg-smoke` gains `commander --channel <name> --user <name> --on|--off` and `whisper-block --user <name> --on|--off` (both print the server's answer as JSON).
- `e2e/singularity.sh` adds, after the part-2 voice section: mint an owner code; `announce` over two channels with `--require-udp` and with `--no-udp`; `direct` both ways; `circle` with two commanders; one negative control proving the whisper checks can fail (`--min-delivery 101`).

- [x] **Step 1: Write failing tests** in `args.rs` (parsing, exclusions, required options) and `stats.rs` (`a_frame_at_a_non_recipient_fails_the_run`, `every_recipient_is_measured`).
- [x] **Step 2:** Implement. **Step 3:** `cargo test -p singularity-client`, then `bash e2e/singularity.sh` green. Commit `feat(singularity): sg-load whisper runs, e2e for announcement, direct whisper and circle`.

**Added by the security review (R10):** the gate for this task is `cargo test --locked -p singularity-protocol -p subraum-singularity -p singularity-client`, then the two-channel run in `e2e/singularity.sh` over UDP **and** over the WebSocket fallback, accepting standard Funk, E2E Funk, direct whisper, announcement and commander circle each on its own. The script already takes the owner code from the `owner-code` subcommand and fails if the server log contains one (SG-02); that part has not run yet.

**Partly done 2026-12-23, by another route than planned.** The user asked for a virtual multi-member test (no second machine), so the end-to-end check came first and uses the smoke client instead of the load tool:
- `sg-smoke voice` (new): a headless member in a voice channel through the real `Manager` and voice core, with `--send channel|direct:<names>|announce:<channels>|circle`, `--commander`, `--appoint`, `--block`, `--unblock`; prints who it heard, how it was told, and who its own core released keys to.
- **`e2e/whisper.sh` (new)**: a server and up to five members, each in its own container, over real UDP and, on a second server whose voice port is unreachable, over the WebSocket fallback. 80 checks since an end-to-end channel scenario was added, all green on 2026-12-23 (`IMG=subraum-rust-local bash e2e/whisper.sh`): direct whisper, announcement into two channels, a member without the right, blocking and unblocking, the command circle (same category only, silent without the status), the own channel next to it, and the user's four five-person cases (three whisper among themselves and two hear nothing; two whisper and three hear nothing; five in five channels all whisper to all; two talk in their channel while three spread over other channels whisper).
- **Done 2026-12-23 (later that day): `sg-load --whisper direct|announce|circle`** with `--channels`, `--owner-code`, `--outsiders`/`--outsider-channel`. Simpler than planned, on purpose: participant 1 is the only sender in every kind (the circle run does not rotate through the commanders), `direct` uses one list of persons (at most 64 recipients), and "no non-recipient received a frame" is measured as *played* frames at everybody outside the target (`stray_frames`), not as received bundle entries. The sender's own `Target` event must name exactly the expected recipients (`target_ok`). An announcement reaches the other members of the sender's own channel too when that channel is listed. Tests: `args` (2), `stats` (2), a report test and a local run of all three kinds plus the fallback against the in-process server (8 participants, 2 of them outsiders, one channel end-to-end). `e2e/singularity.sh` has the whisper section (five runs and one negative control); see below for whether it has run.
- **All of it ran green on 2026-12-23 on the notebook:** `bash e2e/test-all.sh` (all four stages in the `subraum-test` image; the rust stage on a target volume of its own, see CLAUDE.md), `e2e/singularity.sh` including the whisper section (announcement and direct whisper over UDP and over the fallback, the circle of two commanders, the negative control), and `e2e/whisper.sh` again (80 checks). `sg-load` now keeps its 20 ms grid after a late wake-up (`MissedTickBehavior::Skip`): with `Delay` the part-2 runs sent only 97.5 % on the notebook's Docker VM and failed `--min-send-rate`. Not done: `sg-smoke commander` / `whisper-block` as separate commands (covered by `voice --commander/--appoint/--block`); the e2e scripts are not in CI, like `e2e/run.sh` and `e2e/desktop.sh`; the 100-participant load figure of Task 16 on LXC 115.

### Task 12: Tauri shell — commands, transmit slot, keys

**Files:**
- Modify: `apps/companion/src-tauri/src/funk.rs`, `singularity.rs`, `lib.rs`

**Interfaces:**
- `funk.rs`: `prefix` becomes `fn prefix(slot: Option<u8>) -> Option<Bytes>` (`Some(s)` → one byte `s`). `Funk::set_transmit(on)` means slot 0 / off as before; new `Funk::set_transmit_slot(slot: Option<u8>)`. The click plays on every change of slot that starts or redirects transmit from off; `toggle_transmit` latches slot 0 only. `interrupt` and `Drop` clear it as today.
- New commands (validated at the IPC boundary like their neighbours; `"unavailable"` on mobile):
  ```rust
  #[tauri::command] pub async fn sg_voice_set_lists(app: AppHandle, lists: Vec<WhisperListIn>) -> Result<(), String>;
  #[tauri::command] pub fn      sg_voice_transmit_slot(state: State<AppState>, slot: Option<u8>) -> Result<(), String>;
  #[tauri::command] pub async fn sg_voice_commander(app: AppHandle, user_id: String, on: bool) -> Result<(), String>;
  #[tauri::command] pub async fn sg_whisper_block(app: AppHandle, server_id: String, user_id: String, on: bool) -> Result<(), String>;
  ```
  Pure validators with unit tests: `valid_whisper_lists` (slots 1..=8 unique, ≤ 8 lists, ≤ 32 channels, ≤ 64 users, id shapes, no duplicates), `valid_transmit_slot` (`None`, `0..=9`). `valid_request` keeps refusing the voice messages for `sg_request`, including the three new ones.
- `lib.rs`: `valid_talk_id` also accepts `cmd` and `w:1`..`w:8`. Nothing else changes in the Raw Input path; the webview owns the meaning of a held key.
- `sg_voice_transmit_slot` never takes `AppState.audio_owner` (same rule as the other transmit commands).

- [x] **Step 1: Write failing tests** in `funk.rs` (`prefix_carries_the_slot`, `leaving_clears_the_transmit_slot`, `an_interrupted_session_cannot_open_any_slot`, `only_slot_0_latches`) and in `singularity.rs`/`lib.rs` (validators, `talk_ids_for_whisper_and_commander_are_valid`, `sg_request_still_refuses_voice_messages`).
- [x] **Step 2:** Implement; register the commands in the invoke handler. **Step 3:** `cargo test` and clippy in `apps/companion/src-tauri` green (Docker, tauri volume). Commit `feat(app): whisper and commander commands, transmit slot`.

**Added by the security review:** `src-tauri/src/control.rs` was hardened for SUB-03/SUB-08 and checked in a scratch crate only. Run its tests in the real crate here (`cargo test control::`), and `streamdeck-plugin/test-harness.mjs` against a restarted app (old token refused, plugin reconnects).

**Before Task 12 (done 2026-12-23):** the shell compiles against protocol 3 again: `valid_request` refuses `VoiceTargetSet`, `VoiceCommander` and `SetWhisperBlock` as plain requests (they get their own commands in this task). Native macOS: `cargo test` 112 green, clippy clean; frontend build and 208 vitest green.

**Done 2026-12-23 (before Task 11, so the app can be tried).** Native macOS: `cargo test` in `src-tauri` 120 green, clippy clean. For Tasks 13 and 14:
- Commands: `sg_voice_set_lists({ lists: [{ slot, channels, users }] })` (replaces all lists; no-op without a session), `sg_voice_transmit_slot({ slot })` (`null` stops, 0 own channel, 1..=8 lists, 9 circle; takes `AppHandle`, not `State`, and no `audio_owner`), `sg_voice_commander({ userId, on })` (errors: server codes, `not-in-voice` without a session), `sg_whisper_block({ serverId, userId, on })`. All answer `"invalid"` for bad input and `"unavailable"` without the Singularity state.
- The click plays when transmit starts **and** when it is redirected to another slot; `toggle_transmit` only ever latches slot 0 and closes whatever is open.
- Talk ids `cmd` and `w:1`..`w:8` pass `valid_talk_id` and `clean_talk_keys`.
- The voice events `target`, `whisper`, `whisper_key_missing` and `commander_lost` reach the webview through the existing voice event forwarding (they serialize like the others); the frontend types are Task 13.
- Not done here: the Stream Deck harness run against a restarted app (needs the app running with a deck or the harness; do it with Task 14's manual check).

### Task 13: Frontend logic — types, reducers, transmit intent

**Files:**
- Modify: `apps/companion/src/lib/transmit.ts`, `transmit.test.ts`, `singularity.ts`, `singularity.test.ts`

**Interfaces:**
- `transmit.ts` (it stays the one place that decides whether and where to send):
  ```ts
  export interface TxState { held: boolean; latched: boolean; /** Held whisper slots, most recent last. */ whisper: number[] }
  export type TxAction = … | { t: "whisper_down"; slot: number } | { t: "whisper_up"; slot: number };
  /** null = not sending. A held whisper or commander key wins over PTT and latch; the last pressed wins. */
  export function transmitTarget(s: TxState, micMuted: boolean): number | null;
  ```
  `stop` clears `whisper` too. `isTransmitting` and `controlTransmitting` keep their meaning (a whisper counts as transmitting).
- `singularity.ts`:
  - Wire types for Task 1 (`WhisperKind`, `VoiceTargetMember`, changed `VoiceStateInfo`/`VoiceKeyOut`, new `ServerMsg`/`ClientMsg` variants, `VoiceEvent` additions, `PERM.MANAGE_COMMANDERS`, `Snapshot.whisper_blocks`), `applyDelta` for `whisper_block` and the commander flag.
  - Lists: `interface WhisperList { slot: number; name: string; channels: string[]; users: string[]; key: string | null }`, `loadWhisperLists(raw: string | null): WhisperList[]` (drops malformed, caps at 8, unique slots), `cleanWhisperList`, `listEntries(s, list)` → per entry `{ id, name, gone: boolean }` ("gibt es nicht mehr"), `freeSlot(lists)`, `whisperKeyClash(lists, cmdKey, bindings, code)` → the label of what already uses the key, or null.
  - `Funk` gains `targets: Record<number, { recipients: { userId: string; kind: WhisperKind }[]; dropped: string[] }>`, `whispers: { userId: string; kind: WhisperKind; keyMissing: boolean }[]`, `commanderLost: "taken" | "refused" | null`; `funkReducer` handles the three new voice events and clears all of it on leave/interrupt.
  - Helpers and texts: `targetCount(f, slot)`, `unexpectedRecipients(s, list, recipients)` (a recipient neither in a listed channel per the channel list nor a listed person → `UNLISTED_TAG`), `whisperLine(name, kind, keyMissing)` → `"◂ Anna · direkt"` / `"· Durchsage"` / `"· Führungskreis"` / `"· Schlüssel fehlt"`, `sendingLabel(target, lists)` → `"SENDET an Alle Staffeln"` / `"SENDET an Führungskreis"`, `droppedNotice(channelName)` → `"Kanal X zu groß, nicht erreicht"`, `commanderItems(perms, me, target, snapshot)` → the context-menu entries that apply (`"Commander werden"`, `"Commander abgeben"`, `"Zum Commander machen"`, `"Commander entziehen"`), `blockItem(blocks, userId)`, `WHISPER_FOOTER = "Flüstern kann der Server nicht mithören. Er sieht, wer wem flüstert."`, `errorText` for `commander-taken`.

- [x] **Step 1: Write failing vitest cases:** `transmitTarget` — PTT alone → 0; whisper held → that slot, not 0; two held → last pressed; releasing the last falls back to the other still held; latch + whisper → whisper, back to 0 on release; muted → null; `stop` clears everything; a whisper slot is never latched. `singularity` — list loading and cleaning, gone entries, key clash, reducer for `target`/`whisper`/`whisper_key_missing`/`commander_lost`, unexpected recipients, every label above, menu entries per permission.
- [x] **Step 2:** Implement. **Step 3:** `ONLY=frontend bash e2e/test-all.sh` green. Commit `feat(app): transmit intent with a target, whisper list logic`.

**Added by the security review (R7, R8):** the target reducer keeps `held` recipients apart from released ones; texts: "nicht freigegeben: vom Server genannt, aber nicht in deiner Liste" and, for lists with channels and for the circle, "Wer in einem Kanal ist und wer Commander ist, bestimmt der Server." The E2E hint becomes "E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten." (update the two existing tests in `singularity.test.ts`).

**Done 2026-12-23.** `pnpm build` and `pnpm test` natively: 236 tests green. For Task 14:
- `transmit.ts`: `transmitTarget(tx, micMuted)` is the one decision; `whisper_down`/`whisper_up` actions; `unlatch` no longer clears a held whisper; `stop` clears everything.
- `singularity.ts`: `Funk.targets[slot].recipients` carry `held: string | null` (`targetCount` counts released ones only), `Funk.whispers` entries have `active` and `keyMissing`, `Funk.commanderLost` with the action `dismiss_commander_lost` and `commanderLostText`. Lists: `whisperListsKey(serverId)`, `CMD_KEY_STORAGE`, `loadWhisperLists`, `cleanWhisperList`, `freeSlot`, `listsForShell`, `listEntries` (+ `GONE_TAG`), `whisperKeyClash(lists, cmdKey, bindings, code, exceptSlot)`, `funkTalkKeys`, `talkIdSlot`. Texts: `whisperLine`, `sendingLabel`, `droppedNotice`, `heldText`, `SERVER_DECIDES`, `WHISPER_FOOTER`, `NOBODY_REACHABLE`, `COMMAND_CIRCLE`. Menus: `commanderItems`, `blockItem(blocks, me, userId)`, `isCommander`.
- Wording changed for the security review (SG-04), in `modeNotice(true, …)` and `encFooterText(true)`: `E2E_SCOPE` = "E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten." The user has not seen this wording yet.

### Task 14: Frontend — bar, editor, tree, overlay

**Files:**
- Create: `apps/companion/src/singularity/WhisperEditor.tsx`
- Modify: `FunkBar.tsx`, `ChannelTree.tsx`, `MemberList.tsx`, `ServerView.tsx`, `ServerShell.tsx`, `useSingularity.ts`, `singularity.css`, `src/App.tsx`, `src/Overlay.tsx`, `src/lib/overlay.ts` (+ test)

**Behaviour (spec section "Was der Nutzer sieht" is binding):**
- `◆` after a commander's name in the channel tree, visible to everyone.
- "Im Funk" bar: hold button "◆ Führungskreis" only while I am commander; one hold button per list with name and current recipient count; "+" opens the editor; while sending the `sendingLabel`; one `whisperLine` per person whispering to me; a list without recipients shows "niemand erreichbar" and its button sends nothing.
- Editor: name, channels (tick from the channel tree), persons (from the member list), key (capture through the existing talk-key capture; a clash is refused with the name of the other binding), expandable "wer gerade Empfänger ist" with `UNLISTED_TAG` on unexpected ones and `droppedNotice` per dropped channel. Changes are announced only on "Speichern".
- Context menus: own name → take/resign commander; others (with the right) → appoint/remove; any person → block/allow whispering.
- Wiring in `App.tsx`: lists are loaded from `sa.sg.whisper.<serverId>` and pushed with `sg_voice_set_lists` after every Funk `joined` and after every save; the talk-key list sent to the shell gains `w:<slot>` and `cmd` entries while server mode is on and in Funk; `talk-key` events for those ids and the hold buttons dispatch `whisper_down`/`whisper_up`; one effect turns `transmitTarget(...)` into `sg_voice_transmit_slot`. Mute blocks whispering; "Ton aus" silences whispers too (already true: same mixer).
- Overlay: the receive lines (`whisperLine`) are part of the overlay payload.
- With `sa.servermode` off, App renders exactly as before.

- [x] **Step 1:** Extend `overlay.test.ts` and `singularity.test.ts` for the pure parts the components need (overlay payload with whisper lines; talk-key list builder `funkTalkKeys(lists, cmdKey, isCommander)`). **Step 2:** Implement the components. **Step 3:** `ONLY=frontend bash e2e/test-all.sh` green (`tsc` with `noUnusedLocals` is the static check). **Step 4:** `bash e2e/desktop.sh` still green. Commit `feat(app): whisper lists, commander and receive lines in the server view`.

**Implemented 2026-12-23, not yet seen running.** `pnpm build` and `pnpm test` (238) green, src-tauri 120 green, clippy clean. Steps 2 and 3 are done; **Step 4 (`bash e2e/desktop.sh`) and a look at the running app are open** — nobody has clicked through this UI yet. What exists:
- `WhisperEditor.tsx` (name, channels, persons, key on Windows, recipients with released and held-back apart, dropped channels, "Speichern" announces). Lists are stored under `sa.sg.whisper.<serverId>` and pushed with `sg_voice_set_lists` after every join and save (`ServerShell`).
- `FunkBar`: a "Flüstern" row with one hold button per list (name and count, or "niemand erreichbar" and disabled), "◆ Führungskreis" while the channel list shows me as commander, "+" for a new list, "…" to edit; receive lines; the commander-lost notice. The main "Sprechen" button is live only for slot 0.
- `App.tsx`: in Funk the shell's transmit is driven by one effect from `transmitTarget` (`sg_voice_transmit_slot`); the PTT call sites go through `shellTransmit`, which does nothing in Funk; whisper and commander talk keys are added to `set_talk_keys` while in Funk and their `talk-key` events dispatch `whisper_down`/`whisper_up`; a captured key for `w:<n>` goes back to the editor.
- `ChannelTree`: `◆` after a commander, per-person menu with volume, the commander entries the rights allow and "Flüstern blockieren / wieder erlauben"; `MemberList`: the block entry on right click and a "FLÜSTERN BLOCKIERT" badge.
- Overlay: a whisper line takes the place of the channel name while someone whispers to me (`overlayText`).
- Differences to the plan: `sg_voice_commander` takes `serverId` (appointing needs no voice session of one's own, and the server shown may not be the Funk server); there is no UI yet to **set the commander key** (`sa.sg.cmdkey` is read, nothing writes it), so the circle has its hold button only.

### Task 15: Documentation

**Files:**
- Modify: `deploy/singularity/README.md`, `README.md`, `CHANGELOG.md`, `CLAUDE.md`

- `deploy/singularity/README.md`: section "Flüstern und Commander" — what the server sees (who whispers to whom, when, how much; who is commander) and what it cannot (content), the limits table, no new ports or settings.
- `README.md`: whispering and commander in the Singularity feature list, with the exact sentence from the constraints.
- `CHANGELOG.md` under `## Unveröffentlicht`: `### Breaking` — "Singularity-Protokoll 3: Server und Client gemeinsam aktualisieren."; `### Neu` — Flüster-Listen, Channel Commander, Blocken.
- `CLAUDE.md`: protocol version 3, the new module `voice_targets.rs`, the part-3 rules under "Singularity voice (Funk) rules" (whisper always E2E and its refusal rules, one target at a time, per-slot wrap key, key relay only to current recipients, `VoiceTargetSet` bucket, recipient limits, unchunked `VoiceTarget`), updated test counts, and the removal of "design only" from the `docs/superpowers` note.

- [x] **Step 1:** Write the texts. **Step 2:** `bash e2e/test-all.sh` green as the final local gate. Commit `docs(singularity): whispering and channel commander`.

**Done 2026-12-23:** `CHANGELOG.md` (Breaking, Neu, Geändert, a new section Sicherheit), `README.md`, `deploy/singularity/README.md` (update note for protocol and schema 3, a section on whispering, commander and what the operator sees), `CLAUDE.md` (state, counts, `e2e/whisper.sh`). The wording "Flüstern kann der Server nicht mithören. Er sieht, wer wem flüstert." is used as fixed; nowhere is Funk as a whole called end-to-end encrypted.

### Task 16: Deployment to LXC 115, load measurement, manual check (controller, not a subagent)

- [x] **Step 1:** Announce the rollout to the user: from this point the part-2 client no longer connects (protocol 3). Wait for the go-ahead.
- [x] **Step 2:** Deploy `subraum-singularity` to LXC 115 as in part 2 (`deploy/singularity/`); the database migrates to schema 3 in place — take a copy of the data volume first.
- [x] **Step 3: Measure** and record the numbers in `deploy/singularity/README.md`:
  - Part-2 run unchanged: 100 in one channel, all sending, 300 s, standard and E2E, same thresholds; server CPU not noticeably above ~60 % of one core.
  - Whisper run: 5 channels × 50, one sender announces to all 249 others for 300 s (`--whisper announce`), delivery ≥ 99.5 %, p99 < 40 ms, no frame at a non-recipient (add `--outsiders 2`).
- [ ] **Step 4: Manual checklist** (three people, two channels, at least one on Windows):
  - [ ] Announcement into the other channel is heard there and not in the own channel; the bar shows "SENDET an …"; listeners see `◂ … · Durchsage`.
  - [ ] Direct whisper to one person; `◂ … · direkt`; a third person hears nothing.
  - [ ] Block: the blocked person's list shows the recipient as not reachable; an announcement from the same person still arrives.
  - [ ] Owner appoints a commander in each channel; `◆` shows for everyone; the circle button appears; `◂ … · Führungskreis`; the squads hear nothing of it.
  - [ ] Re-hanging the status inside a channel; resigning; status gone after leaving and after a server restart.
  - [ ] Two keys held: the last pressed wins; releasing it falls back; PTT alone goes to the channel again.
  - [ ] Global keys on Windows with the game in the foreground; the hold buttons on Linux/macOS.
  - [ ] Recipient switches channel during a whisper: audio resumes, no lasting "Schlüssel fehlt".
  - [ ] Wi-Fi off/on while whispering: after the rejoin the lists work again without opening the editor.
  - [ ] An E2E channel and a standard channel in one list: both hear the announcement.
- [ ] **Step 5:** Report the measured numbers and any failed checklist item to the user before anything is tagged.

**Rolled out 2026-12-23 (the user allowed it that day).** LXC 115 (`singularity.raumdock.org`) runs `subraum-singularity:fluestern-eb8711e` (also `latest`), built on LXC 103 from `git archive eb8711e` with the repo's Dockerfile and handed over inside the Proxmox host (`docker save | docker load`); LXC 115 itself cannot build (2 cores, 2 GB). Before the switch the server was stopped and the data volume saved to `/root/backups/singularity-data-20261223-095720.tgz`; the image it ran (`main-6a2afb9`, part 2) is still there, also tagged `before-fluestern-20261223-095720`. Schema 3 is one-way: going back means that image **and** that backup.
- Checked: same server id, no restart, `/healthz` 200 through Caddy; two headless members joined from the notebook over the internet (protocol 3, existing data intact: 1 member, 2 categories, 5 channels), whispered directly across two channels (436 of 450 frames heard, kind `direct`, keys released to exactly the listed member) and left the server again.
- **Not checked: UDP.** Both probes ran on the WebSocket fallback (`udp: false`). The host forwards UDP 8443 to LXC 115 (DNAT rule present), so this is probably the probes' path (containers behind Docker Desktop on a phone hotspot), but nobody has seen UDP work against this deployment with part 3 yet.
- **UDP 8443 does not reach the host (found 2026-12-23).** Datagrams from the notebook to the public address arrive on the Proxmox host's `eth0` for UDP 51820 and 8890, but not for 8443 (tcpdump on the host, same sender, same second). The DNAT rule and the container's port are in place, so something in front of the host drops it (the hoster's firewall). Until that port is opened there, every client of this server uses the WebSocket fallback.
- **2026-12-23, afternoon:** the data volume was emptied at the user's request (the owner identity was unusable); the old state is `/root/backups/singularity-data-20261223-133724.tgz` on LXC 115. New server id `ee4f2d30…`. The user then went through channel talk, both whisper modes and the command circle in the Mac app against headless echo members (`sg-smoke voice --echo true`).
- **2026-12-23, evening:** `singularity.raumdock.org` got an A record of its own in the Cloudflare zone (through the API, from inside LXC 103 with Caddy's token, at the user's request). Before that the name fell under the wildcard `*.raumdock.org`, whose AAAA points at an address this host cannot serve. The wildcard itself is untouched.
- **Rehearsal of Step 3 on the notebook (30 s each, Docker Desktop, not a measurement):** the whisper run in its full size works (252 participants, 249 recipients, `target_ok`, 0 stray frames, delivery 100 %, p99 19.7 ms). The 100-senders run fails there on the host, not on the server (send rate 97.9 %, p99 61.8 ms): the notebook cannot stand in for the load generator. The figures of Step 3 need a generator on server hardware, as in part 2 (a temporary LXC next to LXC 115).
- **Step 3 measured 2026-12-23 (the user said yes to the temporary LXC):** generator in a temporary LXC 116 (6 cores, built `sg-load`/`sg-smoke` there from `git archive` of `18fed7f`, destroyed afterwards), against a throwaway server on LXC 115 (same image `fluestern-eb8711e`, own volume, port 9443, removed afterwards) so the user's server got no test members. All three runs passed, 300 s each: 100 senders standard (delivery 100 %, p99 21.1 ms, CPU median 51 %), 100 senders E2E (100 %, 14.5 ms, 51 %), announcement to 249 in 5 × 50 with 2 outsiders (100 %, p99 11.1 ms, `target_ok`, 0 stray frames, CPU 13 %). Table in `deploy/singularity/README.md`; raw files in `test-build/lastmessung-20261223/` (gitignored). Seen and not investigated: the server's memory goes from 4 MiB to 68 MiB with the first full channel and stays there when idle (no further growth over the three runs).
- Not done: the manual checklist (Step 4).
- **2026-12-23, the user's decision:** development goes on; the measurements of the batching work order (`Enhancements.md`: baseline, `VOICE_SEND_BATCH` 1/32/64, the scenario table) and any optimisation after them come later. `VOICE_SEND_BATCH` stays at 1 until then. Next is part 4 (text, files, chat per voice channel): design draft `docs/superpowers/specs/2026-12-23-singularity-4-text-design.md`, waiting for the user's decisions. The server's own `VoiceTargetSet` etc. are live; clients of part 2 are refused there from now on.

