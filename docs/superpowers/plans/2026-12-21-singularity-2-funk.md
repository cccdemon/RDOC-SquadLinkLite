# Singularity Part 2 — Funk (Voice) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Members enter a `FUNK` channel on a Singularity server and talk; the server routes sealed voice frames over its own UDP protocol (WebSocket fallback), with a server-keyed default mode and a per-channel end-to-end mode, sized for 100 simultaneous speakers per channel.

**Architecture:** One data path for both modes: the client seals each Opus frame once, the server copies it unopened and bundles frames per listener every 10 ms. Only the origin of the sender key differs (server secret vs. per-sender keys distributed sealed to per-session KEM keys). The client voice logic is a sans-IO state machine (`VoiceCore`) driven by a small IO driver; audio devices stay in `companion-core` and are joined to it in `src-tauri`.

**Tech Stack:** Rust (tokio UDP, axum WS, chacha20poly1305, hkdf, x25519-dalek, ml-kem, ed25519-dalek), existing `companion-core` audio (cpal/Opus), Tauri v2, React/TS, Docker for all cargo runs.

**Spec:** `docs/superpowers/specs/2026-12-21-singularity-2-funk-design.md` (binding). Umbrella: `docs/superpowers/specs/2026-12-21-singularity-overview-design.md`.

## Global Constraints

- `SINGULARITY_PROTOCOL_VERSION` becomes **2**. Mesh `PROTOCOL_VERSION` stays 3; `crates/protocol` and `server/init` are not touched.
- No `#[serde(default)]` on wire types, no compatibility shims, exact version match.
- Permission bits are never renumbered. New: `MANAGE_VOICE_ENCRYPTION = 1 << 15`; `ALL = (1 << 16) - 1`; `MEMBER_DEFAULT = SEE_CHANNEL | JOIN | SPEAK`.
- **No speaker cap anywhere.** Every listener gets every frame of its channel. No "loudest N" logic.
- **Server Funk transmits only while PTT is active.** No open mic, no voice-activity detection.
- A channel in E2E mode must be undecryptable by the server; a client in E2E mode never accepts a server secret.
- The server never sends voice to a UDP address that has not echoed its cookie.
- A sender key is never used twice with the same counter: every `VoiceJoin` is a new voice session (new `sid`, new keys, counters from 0).
- UI and docs never call Funk "Ende-zu-Ende verschlüsselt" without qualification. Wording: "kann pro Kanal Ende-zu-Ende geschaltet werden".
- Code, comments, commit messages English; user-facing strings German. Must not look like Discord (`sg-` CSS prefix, existing design rules in `style.css`).
- Local Windows `cargo` does not work. Workspace: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test cargo …`; src-tauri: same with `-v subraum-target-tauri:/target -w /work/apps/companion/src-tauri`. Git Bash needs `export PATH="$PATH:/c/Program Files/Docker/Docker/resources/bin"; export MSYS_NO_PATHCONV=1` (but **unset** `MSYS_NO_PATHCONV` for `bash e2e/*.sh`). Frontend: `pnpm` from `apps/companion`.
- `cargo clippy --all-targets -- -D warnings` clean in both cargo roots. Full gate: `bash e2e/test-all.sh`.
- Desktop only: everything Singularity in src-tauri stays behind the existing `cfg(desktop)` install; commands answer `"unavailable"` on mobile.
- Commits end with `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>`.
- Changes to production outside LXC 115 (Proxmox host, LXC 101) are done only by the controller after announcing them to the user (Task 16).

## Fixed values (used across tasks)

| Name | Value |
| --- | --- |
| Frame duration | 20 ms, 50 frames/s |
| `MAX_OPUS_BYTES` | 400 |
| `MAX_DATAGRAM_BYTES` | 1200 |
| Bundle tick | 10 ms |
| Sender rate limit | 60 frames/s per voice session (bucket 60, refill 60/s) |
| UDP fallback timeout | 2 s without `Ready`; retry probe every 15 s while on fallback |
| UDP loss of path | no datagram from server for 3 s → fallback, keep probing |
| Keepalive | client `Ping` every 5 s when it sent nothing |
| Outer replay window | 1024 counters |
| Inner replay window | 256 counters per (sender sid, e2e flag, epoch) |
| Previous-epoch grace | 5 s |
| Ratchet cap | at most 64 steps forward |
| E2E rekey debounce after a leave | 2 s |
| Standard secret rotation debounce after a leave | 3 s |
| Missing-key request | after 3 s, repeat every 5 s |
| Reorder window | 60 ms (3 frames) |
| Bitrate ladder | ≤4 concurrent speakers 32000, ≤16 → 24000, else 16000 bit/s |
| "Active speaker" | frame received within the last 500 ms |
| Loss warning | >5 % missing frames over a 5 s window, cleared below 2 % |
| `VOICE_CHANNEL_MAX` | default 100, allowed 2..=1000 |
| `VoiceKeys` chunk | at most 24 keys per message |
| WS voice out-queue | 256 frames per connection, oldest dropped |
| Domain labels | `subraum-singularity-voice-kem-v1`, `…-voice-key-v1`, `…-voice-pair-v1`, `…-voice-std-v1`, `…-voice-ratchet-v1` |

## Where the plan narrows the spec's wording

- The **client** chooses the voice session id (`sid`, 8 random bytes) and sends it in `VoiceJoin`; the server refuses a collision. Reason: the client must sign its session KEM key together with the sid before the server answers.
- The audio pipeline is not a long-lived object owned by the app: as the mesh does today, it is opened when a voice session starts and closed when it ends (`AudioRig::open`). Mesh and Funk exclude each other, so there is never more than one. Settings live in the webview and are re-pushed after a join, exactly as after a mesh connect.
- Server→client peer lists are not chunked (only client→server messages are limited to 64 KiB); `VoiceKeys` is chunked at 24 entries.

## Review Focus

1. **Network changes mid-talk** (Wi-Fi → LAN, NAT rebinding, laptop wake): voice resumes on the new address after cookie re-validation without a rejoin; until then it keeps flowing to the old address. Test in Task 5 (`address_change_needs_a_new_cookie`) and Task 9 (`path_loss_falls_back_and_recovers`).
2. **Someone joins or leaves while keys rotate / mode toggles under load:** no speaker stays silent forever; a missing key is requested and shown. Tests in Task 8 (`join_during_rotation_converges`, `missing_key_is_requested_and_reported`).
3. **Server restart or WS drop while in a channel:** the client re-enters the same channel with a fresh session, old keys are gone, UI shows the interruption. Test in Task 9 (`reconnect_rejoins_with_a_fresh_session`).
4. **Audio device cannot be opened at join** (no microphone, device busy): the join fails cleanly with a readable error, the user is not shown as in the channel. Test in Task 12 (`failed_audio_open_leaves_no_voice_session`).
5. **PTT held while leaving, switching channel or losing the connection:** transmit is cleared, nothing is sent into the next channel, the earcon state is consistent. Test in Task 12 (`leaving_clears_transmit`) and Task 14 (`funkReducer` case).

---

## File Structure

| File | Responsibility |
| --- | --- |
| `crates/singularity-protocol/src/lib.rs` | modify: control messages, `Channel.e2e`, `Snapshot.voice`, perms, version, error codes |
| `crates/singularity-protocol/src/voice.rs` | new: byte layouts, outer datagram seal/open, bundle packing, signature payload builders |
| `server/singularity/src/migrations/0002_voice.sql` | new: `channels.e2e`, role perms |
| `server/singularity/src/store.rs`, `db.rs`, `config.rs` | modify: e2e flag, schema 2, voice config |
| `server/singularity/src/voice.rs` | new: `VoiceHub` — occupancy, sessions, secrets, key relay (control plane) |
| `server/singularity/src/voice_udp.rs` | new: UDP socket task, address validation, rate limit, bundler tick |
| `server/singularity/src/ws.rs`, `lib.rs` | modify: dispatch voice messages, binary frames, bounded voice queue, start/stop UDP |
| `apps/singularity-client/src/kem.rs` | new: hybrid KEM encapsulate/decapsulate, session KEM key pair |
| `apps/singularity-client/src/voice/keys.rs` | new: `KeyRing` — both modes, seal/open frames, replay, ratchet, key messages |
| `apps/singularity-client/src/voice/jitter.rs` | new: per-speaker reorder buffer |
| `apps/singularity-client/src/voice/core.rs` | new: sans-IO `VoiceCore` state machine |
| `apps/singularity-client/src/voice/driver.rs` | new: UDP socket, probing, fallback, timers around `VoiceCore` |
| `apps/singularity-client/src/voice/mod.rs` | new: public types (`VoiceIo`, `VoiceEvent`) |
| `apps/singularity-client/src/conn.rs`, `manager.rs` | modify: binary frames, voice commands, `ClientEvent::Voice` |
| `apps/singularity-client/src/bin/sg-load.rs` | new: headless load generator |
| `apps/singularity-client/src/bin/sg-smoke.rs` | modify: `set-e2e` command |
| `apps/companion-core/src/lib.rs`, `audio.rs`, `serverless.rs` | modify: public `AudioRig`, loss marker in `decode_loop` |
| `apps/companion/src-tauri/src/funk.rs` | new: glue between `AudioRig` and the client voice, exclusivity with mesh |
| `apps/companion/src-tauri/src/singularity.rs`, `lib.rs` | modify: `sg_voice_*` commands, audio commands reach the Funk rig |
| `apps/companion/src/lib/singularity.ts` (+ test) | modify: types, reducers, voice helpers |
| `apps/companion/src/singularity/FunkBar.tsx` | new: "Im Funk" bar |
| `apps/companion/src/singularity/ChannelTree.tsx`, `ServerView.tsx`, `ServerShell.tsx`, `useSingularity.ts`, `singularity.css`, `src/App.tsx` | modify: occupants, E2E badge, mode switch, wiring |
| `e2e/singularity.sh` | modify: voice in both modes, UDP and fallback |
| `deploy/singularity/*`, `README.md`, `CHANGELOG.md`, `CLAUDE.md` | modify: UDP port, modes, measured numbers |

---

### Task 1: Protocol — control messages, types, permissions

**Files:**
- Modify: `crates/singularity-protocol/src/lib.rs`

**Interfaces:**
- Produces (exact):
  ```rust
  pub const SINGULARITY_PROTOCOL_VERSION: u32 = 2;
  pub const ERR_CHANNEL_FULL: &str = "channel-full";
  pub const ERR_NOT_IN_VOICE: &str = "not-in-voice";
  pub mod perm { pub const MANAGE_VOICE_ENCRYPTION: u64 = 1 << 15; pub const ALL: u64 = (1 << 16) - 1;
                 pub const MEMBER_DEFAULT: u64 = SEE_CHANNEL | JOIN | SPEAK; }
  pub struct Channel { pub id: Id, pub category_id: Id, pub kind: ChannelKind, pub name: String, pub position: u32, pub e2e: bool }
  pub struct VoiceStateInfo { pub user_id: Id, pub channel_id: Id, pub muted: bool, pub deafened: bool }
  pub struct VoicePeerInfo { pub user_id: Id, pub index: u16, pub sid: String /*16 hex*/, pub kem_pub: String /*b64*/, pub kem_sig: String /*b64*/ }
  pub struct VoiceSession { pub sid: String, pub key_c2s: String, pub key_s2c: String /*b64 32B*/, pub udp_port: u16, pub index: u16 }
  pub struct VoiceSecretInfo { pub epoch: u32, pub secret: String /*b64 32B*/ }
  pub struct VoiceKeyOut { pub to: Id, pub epoch: u32, pub kem: Option<String>, pub wrapped: String, pub sig: String }
  // Snapshot gains: pub voice: Vec<VoiceStateInfo>
  ```
  `ClientMsg` adds: `VoiceJoin { channel_id: Id, sid: String, kem_pub: String, kem_sig: String }`, `VoiceLeave`, `VoiceSetState { muted: bool, deafened: bool }`, `SetVoiceEncryption { channel_id: Id, on: bool }`, `VoiceKeys { keys: Vec<VoiceKeyOut> }`, `VoiceKeyRequest { from: Id }`.
  `ServerMsg` adds: `VoiceJoined { req: u32, channel_id: Id, session: VoiceSession, peers: Vec<VoicePeerInfo>, secret: Option<VoiceSecretInfo> }`, `VoiceState { user_id: Id, state: Option<VoiceStateInfo> }` (to all members; `None` = left voice), `VoicePeerJoined { peer: VoicePeerInfo }`, `VoicePeerLeft { user_id: Id }`, `VoiceSecret { secret: VoiceSecretInfo }`, `VoiceKey { from: Id, epoch: u32, kem: Option<String>, wrapped: String, sig: String }`, `VoiceKeyRequested { by: Id }`, `VoiceModeChanged { channel_id: Id, e2e: bool, by: Id }`, `VoiceEnded { reason: String }` (to the user whose voice session the server ended: `"channel-deleted"`, `"superseded"`).
- `Snapshot::apply` additionally handles `VoiceState` (upsert by `user_id`, remove on `None`) and removes a user's voice state on `MemberLeft`; `ChannelDeleted` removes states of that channel.
- The client picks `sid` (8 random bytes, hex) so it can sign its session KEM key before the reply.

- [ ] **Step 1: Write failing tests** (in the existing `#[cfg(test)]` module)

```rust
#[test]
fn version_and_perm_bits_part_2() {
    assert_eq!(SINGULARITY_PROTOCOL_VERSION, 2);
    assert_eq!(perm::MANAGE_VOICE_ENCRYPTION, 32768);
    assert_eq!(perm::ALL, 65535);
    assert_eq!(perm::MEMBER_DEFAULT, 7);
}
#[test]
fn voice_join_wire_shape() {
    let f = ClientFrame { req: 3, msg: ClientMsg::VoiceJoin { channel_id: "c".into(), sid: "00112233aabbccdd".into(), kem_pub: "k".into(), kem_sig: "s".into() } };
    assert_eq!(serde_json::to_string(&f).unwrap(),
        r#"{"req":3,"t":"voice_join","channel_id":"c","sid":"00112233aabbccdd","kem_pub":"k","kem_sig":"s"}"#);
}
#[test]
fn snapshot_tracks_voice_state() {
    let mut s = snap(); // existing fixture; add `voice: vec![]`
    let st = VoiceStateInfo { user_id: "a".into(), channel_id: "ch1".into(), muted: false, deafened: false };
    assert!(s.apply(&ServerMsg::VoiceState { user_id: "a".into(), state: Some(st.clone()) }));
    assert_eq!(s.voice, vec![st]);
    assert!(s.apply(&ServerMsg::ChannelDeleted { id: "ch1".into() }));
    assert!(s.voice.is_empty());
}
```
Also extend `every_message_round_trips` with every new variant, update `perm_bits_are_frozen` (old 15 values unchanged, add the new bit) and every fixture that builds `Channel`/`Snapshot`.

- [ ] **Step 2:** Run `cargo test -p singularity-protocol` — expect compile failures on the new names.
- [ ] **Step 3:** Implement the types and `apply` cases.
- [ ] **Step 4:** Run `cargo test -p singularity-protocol` — PASS. The rest of the workspace will not compile yet (exhaustive matches); that is expected and fixed by Tasks 4, 9, 12.
- [ ] **Step 5:** To keep the tree buildable for the next reviewer, add the minimal arms now: in `server/singularity/src/ws.rs` (`mutate`/`structure` matches) answer the six new `ClientMsg` variants with `ERR_INVALID`; in `store.rs` set `e2e: false` when building `Channel`; in `apps/companion/src-tauri/src/singularity.rs::valid_request` return `false` for them; fix fixtures in `apps/singularity-client` and `src-tauri` tests. Run `cargo test --workspace` and src-tauri `cargo test` — PASS.
- [ ] **Step 6:** Commit `feat(singularity-protocol)!: voice control messages, protocol 2`.

---

### Task 2: Protocol — voice wire format

**Files:**
- Create: `crates/singularity-protocol/src/voice.rs`
- Modify: `crates/singularity-protocol/src/lib.rs` (`pub mod voice;`), `crates/singularity-protocol/Cargo.toml` (`chacha20poly1305 = "0.10"`)

**Interfaces — Produces:**

Layouts (all integers big-endian):
- **Outer datagram:** `sid[8] ‖ ctr[8] ‖ AEAD(body)`; ChaCha20-Poly1305, nonce = `00 00 00 00 ‖ ctr`, AAD = `sid ‖ ctr`. Client→server uses `key_c2s`, server→client `key_s2c`.
- **Body:** first byte is the kind. `0x01 Probe` + 24 zero bytes; `0x02 Cookie` + 16 bytes; `0x03 CookieEcho` + 16 bytes; `0x04 Ready`; `0x05 Ping`; `0x06 Pong`; `0x10 Frame` = `target[1] ‖ inner`; `0x11 Bundle` = repeated `speaker[2] ‖ len[2] ‖ inner`.
- **Inner frame:** `flags[1] (bit0 = e2e) ‖ epoch[4] ‖ counter[4] ‖ sealed` where `sealed` = Opus ciphertext + 16-byte tag, `sealed.len() ≤ MAX_OPUS_BYTES + 16`.
- **Epoch:** `gen[16 bits] << 16 | step[16 bits]`.
- **WebSocket fallback:** the binary WS message is the *body* (kind `0x10` up, `0x11` down) without the outer layer.

```rust
pub const MAX_OPUS_BYTES: usize = 400;
pub const MAX_DATAGRAM_BYTES: usize = 1200;
pub const SID_LEN: usize = 8;
pub const OUTER_OVERHEAD: usize = 8 + 8 + 16;
pub const TARGET_CHANNEL: u8 = 0;
pub fn epoch(gen: u16, step: u16) -> u32;
pub fn epoch_parts(e: u32) -> (u16, u16);
pub fn parse_sid(hex: &str) -> Option<[u8; 8]>;           // exactly 16 lowercase hex chars
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inner<'a> { pub e2e: bool, pub epoch: u32, pub counter: u32, pub sealed: &'a [u8] }
#[derive(Debug, PartialEq, Eq)]
pub enum Body<'a> { Probe, Cookie([u8; 16]), CookieEcho([u8; 16]), Ready, Ping, Pong,
                    Frame { target: u8, inner: Inner<'a> }, Bundle(&'a [u8]) }
pub fn encode_inner(i: &Inner, out: &mut Vec<u8>);
pub fn parse_inner(b: &[u8]) -> Option<Inner<'_>>;        // None if too short or sealed too long/short (<16)
pub fn encode_body(b: &Body, out: &mut Vec<u8>);
pub fn parse_body(b: &[u8]) -> Option<Body<'_>>;
pub fn bundle_entries(bundle: &[u8]) -> impl Iterator<Item = (u16, Inner<'_>)>; // stops at the first malformed entry
/// Packs `(speaker, inner bytes)` into as few bodies as possible, each ≤ `max_body` bytes.
pub fn pack_bundles<'a>(frames: impl Iterator<Item = (u16, &'a [u8])>, max_body: usize) -> Vec<Vec<u8>>;
pub fn seal_datagram(key: &[u8; 32], sid: &[u8; 8], ctr: u64, body: &[u8]) -> Vec<u8>;
pub fn open_datagram<'a>(key: &[u8; 32], dgram: &'a [u8]) -> Option<([u8; 8], u64, Vec<u8>)>;
pub fn peek_sid(dgram: &[u8]) -> Option<[u8; 8]>;         // before the key is known
pub struct ReplayWindow { /* highest + 1024-bit mask */ }
impl ReplayWindow { pub fn new() -> Self; pub fn check_and_set(&mut self, ctr: u64) -> bool; }
/// b"subraum-singularity-voice-kem-v1" ‖ channel_id ‖ 0 ‖ sid ‖ kem_pub
pub fn kem_sig_payload(channel_id: &str, sid: &[u8; 8], kem_pub: &[u8]) -> Vec<u8>;
/// b"subraum-singularity-voice-key-v1" ‖ channel_id ‖ 0 ‖ from_sid ‖ to_sid ‖ epoch ‖ len16(kem) ‖ kem ‖ wrapped
pub fn key_sig_payload(channel_id: &str, from_sid: &[u8; 8], to_sid: &[u8; 8], epoch: u32, kem: &[u8], wrapped: &[u8]) -> Vec<u8>;
/// channel_id ‖ 0 ‖ sender_user_id ‖ 0 ‖ sender_sid ‖ flags ‖ epoch
pub fn frame_aad(channel_id: &str, sender: &str, sender_sid: &[u8; 8], e2e: bool, epoch: u32) -> Vec<u8>;
```

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn datagram_round_trip_and_tamper() {
    let (k, sid) = ([7u8; 32], [1u8; 8]);
    let mut body = vec![]; encode_body(&Body::Ping, &mut body);
    let d = seal_datagram(&k, &sid, 9, &body);
    assert_eq!(d.len(), body.len() + OUTER_OVERHEAD);
    assert_eq!(peek_sid(&d), Some(sid));
    assert_eq!(open_datagram(&k, &d), Some((sid, 9, body.clone())));
    let mut bad = d.clone(); bad[9] ^= 1;                      // counter is authenticated
    assert_eq!(open_datagram(&k, &bad), None);
    assert_eq!(open_datagram(&[8u8; 32], &d), None);
}
#[test] fn directions_use_different_keys_so_equal_counters_never_share_a_nonce() {
    let a = seal_datagram(&[1; 32], &[0; 8], 0, b"\x05"); let b = seal_datagram(&[2; 32], &[0; 8], 0, b"\x06");
    assert_ne!(a[16..], b[16..]);
}
#[test] fn probe_is_not_smaller_than_the_cookie_reply() {
    let (mut p, mut c) = (vec![], vec![]);
    encode_body(&Body::Probe, &mut p); encode_body(&Body::Cookie([0; 16]), &mut c);
    assert!(p.len() >= c.len());
}
#[test] fn bundles_respect_the_size_limit_and_lose_nothing() {
    let inner = { let mut v = vec![]; encode_inner(&Inner { e2e: true, epoch: epoch(1, 0), counter: 5, sealed: &[0u8; 96] }, &mut v); v };
    let frames: Vec<(u16, &[u8])> = (0..99u16).map(|i| (i, inner.as_slice())).collect();
    let max = MAX_DATAGRAM_BYTES - OUTER_OVERHEAD;
    let bodies = pack_bundles(frames.iter().cloned(), max);
    assert!(bodies.iter().all(|b| b.len() <= max));
    assert!(bodies.len() <= 11, "99 frames of 105 bytes fit in 11 datagrams, got {}", bodies.len());
    let mut seen = vec![];
    for b in &bodies { let Some(Body::Bundle(x)) = parse_body(b) else { panic!() }; seen.extend(bundle_entries(x).map(|(s, _)| s)); }
    assert_eq!(seen, (0..99).collect::<Vec<u16>>());
}
#[test] fn inner_rejects_oversized_and_truncated() {
    assert!(parse_inner(&[0u8; 8]).is_none());
    let mut v = vec![0u8; 9]; v.extend(vec![0u8; MAX_OPUS_BYTES + 17]); assert!(parse_inner(&v).is_none());
}
#[test] fn replay_window() {
    let mut w = ReplayWindow::new();
    assert!(w.check_and_set(5)); assert!(!w.check_and_set(5)); assert!(w.check_and_set(4));
    assert!(w.check_and_set(5000)); assert!(!w.check_and_set(5000 - 1024));
}
#[test] fn epoch_packing() { assert_eq!(epoch_parts(epoch(3, 9)), (3, 9)); assert!(epoch(4, 0) > epoch(3, 65535)); }
#[test] fn sid_parsing() { assert_eq!(parse_sid("00112233aabbccdd").unwrap()[4], 0xaa); assert!(parse_sid("00112233AABBCCDD").is_none()); assert!(parse_sid("0011").is_none()); }
```
Add one test per payload builder pinning the exact byte prefix (label) and that changing any field changes the output.

- [ ] **Step 2:** `cargo test -p singularity-protocol voice::` — FAIL (module missing).
- [ ] **Step 3:** Implement `voice.rs`.
- [ ] **Step 4:** `cargo test -p singularity-protocol` — PASS; `cargo clippy -p singularity-protocol --all-targets -- -D warnings` clean.
- [ ] **Step 5:** Commit `feat(singularity-protocol): voice wire format`.

---

### Task 3: Server — schema 2, e2e flag, voice configuration

**Files:**
- Create: `server/singularity/src/migrations/0002_voice.sql`
- Modify: `server/singularity/src/db.rs` (`SCHEMA_VERSION = 2`, `MIGRATIONS`), `store.rs`, `config.rs`

**Interfaces — Produces:**
```rust
// store.rs
pub fn set_channel_e2e(c: &mut Connection, id: &str, on: bool) -> R<Channel>;   // NotFound; Invalid if kind != Voice
pub fn channel(c: &Connection, id: &str) -> R<Channel>;
// config.rs — Config gains:
pub voice_public_port: u16,     // VOICE_PUBLIC_PORT, default = voice_port
pub voice_channel_max: usize,   // VOICE_CHANNEL_MAX, default 100, 2..=1000 else start error
// voice_port default changes from 8443 to the value of PORT.
```
Migration: `ALTER TABLE channels ADD COLUMN e2e INTEGER NOT NULL DEFAULT 0;` `UPDATE roles SET perms = perms | 4 WHERE id = 'member';` `UPDATE roles SET perms = perms | 32768 WHERE id = 'owner';`

- [ ] **Step 1: Write failing tests**

```rust
// db.rs tests
#[test] fn migration_2_grants_speak_and_the_encryption_right() {
    let (db, _d) = open_v1_fixture();   // helper: apply only migration 1, as the existing migrate tests do
    migrate_to_current(&db);
    assert_eq!(role_perms(&db, "member"), 7);
    assert_eq!(role_perms(&db, "owner"), 65535);
    assert_eq!(schema_version(&db), 2);
}
// store.rs tests
#[test] fn e2e_flag_is_stored_and_only_for_voice_channels() {
    let mut c = mem();                   // existing in-memory helper
    let cat = create_category(&mut c, "A").unwrap();
    let v = create_channel(&mut c, &cat.id, ChannelKind::Voice, "Funk").unwrap();
    let t = create_channel(&mut c, &cat.id, ChannelKind::Text, "Text").unwrap();
    assert!(!v.e2e);
    assert!(set_channel_e2e(&mut c, &v.id, true).unwrap().e2e);
    assert!(channel(&c, &v.id).unwrap().e2e);
    assert!(matches!(set_channel_e2e(&mut c, &t.id, true), Err(StoreError::Invalid)));
    assert!(matches!(set_channel_e2e(&mut c, "nope", true), Err(StoreError::NotFound)));
}
// config.rs tests
#[test] fn voice_settings() {
    let c = from(&[("DATA_KEY", KEY), ("PORT", "9000")]).unwrap();   // existing helper around from_values
    assert_eq!((c.voice_port, c.voice_public_port, c.voice_channel_max), (9000, 9000, 100));
    let c = from(&[("DATA_KEY", KEY), ("VOICE_PORT", "9001"), ("VOICE_PUBLIC_PORT", "40000"), ("VOICE_CHANNEL_MAX", "250")]).unwrap();
    assert_eq!((c.voice_port, c.voice_public_port, c.voice_channel_max), (9001, 40000, 250));
    for bad in ["1", "1001", "x"] { assert!(from(&[("DATA_KEY", KEY), ("VOICE_CHANNEL_MAX", bad)]).unwrap_err().contains("VOICE_CHANNEL_MAX")); }
}
```
Update the existing `defaults` test (voice_port now follows PORT) and every place that constructs `Config` literally (`lib.rs` test_util, `apps/singularity-client/src/test_util.rs`).

- [ ] **Step 2:** `cargo test -p subraum-singularity` — FAIL.
- [ ] **Step 3:** Implement. A fresh database must end with the same role perms as a migrated one (leave `0001_init.sql` unchanged; 0002 runs on fresh DBs too).
- [ ] **Step 4:** `cargo test -p subraum-singularity` and `cargo test -p singularity-client` — PASS.
- [ ] **Step 5:** Commit `feat(singularity): schema 2 with channel e2e flag and voice settings`.

---

### Task 4: Server — voice control plane

**Files:**
- Create: `server/singularity/src/voice.rs`
- Modify: `server/singularity/src/ws.rs` (dispatch, cleanup on close/leave/supersede, channel deletion), `lib.rs` (`pub mod voice`, `AppState.voice`), `hub.rs` only if a helper is missing

**Interfaces:**
- Consumes: Task 1 messages, Task 3 store functions, `Hub::{broadcast, send_to}`.
- Produces:
```rust
pub struct VoiceHub { /* Arc<Mutex<Inner>> */ }
#[derive(Clone)] pub struct Occupant { pub user_id: Id, pub index: u16, pub sid: [u8; 8], pub can_speak: bool,
    pub key_c2s: [u8; 32], pub key_s2c: [u8; 32], pub kem_pub: String, pub kem_sig: String, pub muted: bool, pub deafened: bool }
impl VoiceHub {
    pub fn new(channel_max: usize, public_port: u16) -> Self;
    /// Leaves any previous channel first. Err: ERR_CHANNEL_FULL, ERR_INVALID (sid in use / malformed).
    pub fn join(&self, user_id: &str, channel: &Channel, can_speak: bool, sid: [u8; 8], kem_pub: String, kem_sig: String) -> Result<JoinOutcome, &'static str>;
    pub fn leave(&self, user_id: &str) -> Option<LeaveOutcome>;         // None if not in voice
    pub fn set_state(&self, user_id: &str, muted: bool, deafened: bool) -> Option<VoiceStateInfo>;
    pub fn set_can_speak(&self, user_id: &str, can: bool);
    pub fn channel_of(&self, user_id: &str) -> Option<Id>;
    pub fn occupants(&self, channel_id: &str) -> Vec<Occupant>;
    pub fn states(&self) -> Vec<VoiceStateInfo>;                        // for Snapshot.voice
    pub fn mode_changed(&self, channel_id: &str, e2e: bool) -> Option<VoiceSecretInfo>; // Some when turning off
    pub fn drop_channel(&self, channel_id: &str) -> Vec<Id>;            // users removed
    pub fn rotate_due(&self, now: Instant) -> Vec<(Id /*channel*/, VoiceSecretInfo, Vec<Id> /*occupants*/)>;
    // media-plane accessors used by Task 5:
    pub fn session(&self, sid: &[u8; 8]) -> Option<SessionRef>;         // user, channel, index, keys, can_speak
}
pub struct JoinOutcome { pub session: VoiceSession, pub peers: Vec<VoicePeerInfo>, pub secret: Option<VoiceSecretInfo>,
                         pub me: VoicePeerInfo, pub left: Option<LeaveOutcome> }
pub struct LeaveOutcome { pub channel_id: Id, pub remaining: Vec<Id> }
```
- Behaviour bound by the spec:
  - `VoiceJoin`: channel must exist and be `Voice` (`not-found` / `invalid`), caller needs `JOIN` (`forbidden`); `kem_pub` must decode to `KEM_PUB_LEN` bytes and `kem_sig` must verify against the member's stored `sign_pub` over `kem_sig_payload` (`bad-signature`, non-terminal here: reply as request error). Reply `VoiceJoined`; to the other occupants `VoicePeerJoined`; to **all** members `VoiceState`. Switching channels sends `VoicePeerLeft` to the old channel first.
  - Speaker `index`: smallest free `u16` in the channel.
  - Standard mode: `secret` present in `VoiceJoined`; the channel secret is created when the first occupant joins (epoch `gen = 1`). After any leave the secret rotates once, 3 s later (`rotate_due`, driven by a 1 s interval task started in `lib.rs`), `gen + 1`, sent as `VoiceSecret` to the occupants. In E2E mode no secret exists and none is ever sent.
  - `SetVoiceEncryption`: needs `MANAGE_VOICE_ENCRYPTION`, runs under the `mutate` lock: store, `Ok`, broadcast `ChannelUpserted` to all, `VoiceModeChanged` to the channel's occupants, and when turning off `VoiceSecret` (fresh, `gen + 1`).
  - `VoiceKeys`: only while in a channel in E2E mode (`invalid` otherwise); at most 24 entries; each entry is relayed as `VoiceKey { from: sender, … }` to `to` only if `to` is in the same channel (silently skipped otherwise). The server does not inspect `kem`/`wrapped`/`sig`.
  - `VoiceKeyRequest { from }`: relayed as `VoiceKeyRequested { by }` if both are in the same channel.
  - `VoiceLeave` when not in voice: `not-in-voice`.
  - Voice ends (with `VoicePeerLeft` + `VoiceState{None}`) on: WS close, supersede (old connection gets `VoiceEnded{"superseded"}` before the existing superseded error), server `Leave`, channel deletion (`VoiceEnded{"channel-deleted"}` to each occupant).
  - `can_speak` is evaluated at join and re-evaluated for a user whenever that user's `MemberUpserted` is broadcast (owner claim).
  - `Snapshot.voice` in `Welcome` comes from `VoiceHub::states()`.

- [ ] **Step 1: Write failing tests** (WS tests with the existing `spawn`/`member`/`TestClient` helpers; add a helper `voice_join(&mut c, channel_id) -> ServerMsg` that generates a sid and a correctly signed dummy `kem_pub` of `KEM_PUB_LEN` bytes)

```rust
#[tokio::test] async fn join_announces_to_channel_and_to_everyone()
// A joins: A gets VoiceJoined{peers: [], secret: Some}, watcher W (not in voice) gets VoiceState{a, Some(channel)}.
// B joins: B's peers == [A]; A gets VoicePeerJoined{B}; W gets VoiceState for B; B's Welcome-snapshot path: a newcomer's snapshot.voice lists A and B.
#[tokio::test] async fn switching_channels_leaves_the_old_one()
// A in ch1 with B; A joins ch2: B gets VoicePeerLeft{A} then nothing else for A; W gets VoiceState{A, Some(ch2)} (no None in between).
#[tokio::test] async fn full_channel_is_refused()
// spawn with voice_channel_max = 2; third join -> Error code "channel-full"; the third user is not in snapshot.voice.
#[tokio::test] async fn join_needs_a_valid_kem_signature()
// kem_sig signed with another key -> "bad-signature", connection stays usable (Ping -> Pong).
#[tokio::test] async fn text_channels_cannot_be_joined()            // -> "invalid"
#[tokio::test] async fn closing_the_socket_leaves_voice()
// drop A: B gets VoicePeerLeft{A}; W gets VoiceState{A, None}.
#[tokio::test] async fn deleting_the_channel_ends_voice_for_its_occupants()
// owner deletes ch: A gets VoiceEnded{reason:"channel-deleted"}; snapshot.voice empty for a newcomer.
#[tokio::test] async fn standard_secret_rotates_after_a_leave()
// A,B in ch (same epoch from VoiceJoined). B leaves. Within 5 s A gets VoiceSecret with epoch > old and a different secret. No second rotation in the following 4 s.
#[tokio::test] async fn only_the_right_holder_switches_the_mode()
// member -> "forbidden"; owner -> Ok, everyone gets ChannelUpserted{e2e:true}, occupants get VoiceModeChanged{e2e:true, by: owner}.
#[tokio::test] async fn e2e_channel_never_hands_out_a_secret()
// owner turns e2e on; A joins: VoiceJoined.secret == None; B leaves later: A receives no VoiceSecret within 5 s.
#[tokio::test] async fn turning_e2e_off_issues_a_secret()
#[tokio::test] async fn keys_are_relayed_only_inside_the_channel()
// e2e channel with A,B; C in another channel. A sends VoiceKeys{[to B, to C]}: B gets VoiceKey{from:A,…} verbatim, C gets nothing (quiet 300 ms).
// VoiceKeys in a standard-mode channel -> "invalid". 25 entries -> "invalid".
#[tokio::test] async fn key_request_is_relayed()                    // B: VoiceKeyRequest{from:A} -> A gets VoiceKeyRequested{by:B}
#[tokio::test] async fn leave_without_voice_is_reported()           // -> "not-in-voice"
```
Unit tests in `voice.rs` for `VoiceHub` alone: index reuse after leave (`smallest_free_index_is_reused`), sid collision refused, `rotate_due` fires once per burst of leaves.

- [ ] **Step 2:** `cargo test -p subraum-singularity voice` — FAIL.
- [ ] **Step 3:** Implement `voice.rs` and the dispatch arms; replace the placeholder arms from Task 1.
- [ ] **Step 4:** `cargo test -p subraum-singularity` — PASS; clippy clean.
- [ ] **Step 5:** Commit `feat(singularity): voice control plane (occupancy, modes, key relay)`.

---

### Task 5: Server — media plane (UDP router, WebSocket fallback)

**Files:**
- Create: `server/singularity/src/voice_udp.rs`
- Modify: `server/singularity/src/voice.rs` (media state per session), `ws.rs` (binary in/out), `lib.rs` (bind UDP `0.0.0.0:voice_port`, `Running.voice_addr: SocketAddr`, stop on shutdown)

**Interfaces:**
- Consumes: Task 2 wire functions, Task 4 `VoiceHub`.
- Produces: `Running.voice_addr`; `VoiceSession.udp_port` = `voice_public_port` (or the bound port when configured `0`, for tests).
- Behaviour:
  - **Inbound datagram:** `peek_sid` → session lookup → `open_datagram` with `key_c2s` → outer `ReplayWindow`. Any failure: drop silently, no reply.
  - **Address validation:** a session has `confirmed: Option<SocketAddr>` and `pending: Option<(SocketAddr, [u8; 16])>`. `Probe` from an address that is not `confirmed` → send `Cookie(random)` to that address (the only thing ever sent to an unconfirmed address; at most one cookie per 200 ms per session). `CookieEcho` with the matching cookie from the same address → `confirmed = addr`, send `Ready`. `Frame`/`Ping` from an address other than `confirmed` are **dropped**. Voice keeps flowing to the old `confirmed` address until a new one is confirmed.
  - **Frame routing:** accept only if the session is in a channel, `can_speak`, `target == TARGET_CHANNEL`, inner parses, the inner `e2e` flag equals the channel mode *or* the mode changed less than 5 s ago, and the rate bucket allows it. The inner bytes are stored unchanged for the channel's next tick together with the sender's index.
  - **Tick (10 ms):** for each channel with stored frames, for each occupant except the frame's sender: `pack_bundles` (body limit `MAX_DATAGRAM_BYTES - OUTER_OVERHEAD`) and send — to `confirmed` via UDP with `seal_datagram(key_s2c, sid, next_ctr)`, otherwise through the session's WS voice queue as binary. Deafened occupants still receive (deafen is display state; the client mutes locally).
  - **WS fallback inbound:** `recv` in `ws.rs` now yields text or binary. A binary message from an authenticated session is a body of kind `0x10`; anything else, or binary before login, closes with `invalid` as today. It takes the same routing checks as UDP.
  - **WS voice out-queue:** separate from the `ServerMsg` channel, capacity 256 bodies, oldest dropped when full; control messages are never dropped. `run()` gains a select branch for it.
  - `Ping` → `Pong` (to `confirmed` only).

- [ ] **Step 1: Write failing tests** (real UDP sockets on loopback; helper `VoiceClient` in the test module: holds a `UdpSocket`, session keys, counters; `probe_until_ready()`, `send_frame(counter, payload)`, `recv_bundle(timeout) -> Vec<(u16, Vec<u8>)>`)

```rust
#[tokio::test] async fn frames_reach_the_other_occupants_and_only_them()
// A,B in ch1, C in ch2, all UDP-ready. A sends 5 frames: B receives 5 with speaker == A.index and byte-identical inner; A receives none; C receives none.
#[tokio::test] async fn nothing_is_sent_before_the_cookie_is_echoed()
// B joined but only sent Probe (got Cookie, did not echo). A sends frames: B's UDP socket receives nothing further in 300 ms; B gets them as WS binary instead.
#[tokio::test] async fn cookie_reply_is_not_larger_than_the_probe()
#[tokio::test] async fn forged_and_replayed_datagrams_get_no_answer()
// random bytes with a valid sid, a datagram sealed with the wrong key, and an exact replay of a valid Probe: no datagram comes back for the first two; the replay yields no second Cookie.
#[tokio::test] async fn address_change_needs_a_new_cookie()      // Review Focus 1
// B ready on socket1. B sends Ping from socket2 (same keys): dropped, voice still arrives on socket1. B probes from socket2 and echoes: voice now arrives on socket2 and no longer on socket1.
#[tokio::test] async fn spoofed_source_cannot_redirect_a_stream()
// attacker has B's session keys but only sends Probe "from" socket V and never the echo (V does not cooperate): V receives exactly one datagram ≤ probe size and no voice.
#[tokio::test] async fn without_speak_nothing_is_forwarded()     // VoiceHub::set_can_speak(false) for A -> B receives nothing
#[tokio::test] async fn rate_limit_drops_the_excess()            // A sends 200 frames at once -> B receives ≤ 60 (+ refill during the test, assert ≤ 70)
#[tokio::test] async fn fallback_carries_frames_both_ways()      // A never probes: A sends WS binary 0x10, B (UDP) receives; B sends UDP, A receives WS binary 0x11.
#[tokio::test] async fn slow_ws_listener_does_not_grow_without_bound()
// B is on fallback and does not read its socket while A sends 2000 frames; server stays responsive (A: Ping -> Pong within 1 s) and B's control messages still arrive afterwards (VoicePeerLeft when A leaves).
#[tokio::test] async fn ninety_nine_speakers_are_bundled()
// 100 occupants (VoiceHub-level test with fake sessions, UDP sockets for one listener): each of 99 sends one frame in the same tick; the listener receives all 99 frames in ≤ 11 datagrams, each ≤ MAX_DATAGRAM_BYTES.
#[tokio::test] async fn frames_with_the_wrong_mode_flag_are_dropped_after_the_grace()
```

- [ ] **Step 2:** `cargo test -p subraum-singularity voice_udp` — FAIL.
- [ ] **Step 3:** Implement. One task owns the socket's receive loop; the tick task sends. Keep the lock on `VoiceHub` short: copy what a tick needs, then seal and send outside the lock.
- [ ] **Step 4:** `cargo test -p subraum-singularity` — PASS; clippy clean.
- [ ] **Step 5:** Commit `feat(singularity): UDP voice router with address validation and WebSocket fallback`.

---

### Task 6: Client — hybrid KEM

**Files:**
- Create: `apps/singularity-client/src/kem.rs`
- Modify: `apps/singularity-client/src/lib.rs` (`pub mod kem;`), `Cargo.toml` (`hkdf = "0.12"`)

**Interfaces — Produces:**
```rust
pub const KEM_CT_LEN: usize = 32 + 1088;                      // x25519 ephemeral pub ‖ ML-KEM-768 ciphertext
/// A key pair for one voice session. Zeroized on drop; never serialized.
pub struct SessionKem { /* x25519 StaticSecret, ML-KEM dk */ }
impl SessionKem {
    pub fn generate() -> SessionKem;
    pub fn public(&self) -> Vec<u8>;                          // 32 + 1184, same layout as Identity::kem_pub
    /// Shared secret for a ciphertext made by `encapsulate` to `self.public()`. None if malformed.
    pub fn decapsulate(&self, ct: &[u8]) -> Option<Zeroizing<[u8; 64]>>;   // ss_x ‖ ss_kem
}
pub fn encapsulate(peer_pub: &[u8]) -> Option<(Vec<u8> /*ct, KEM_CT_LEN*/, Zeroizing<[u8; 64]>)>;
/// HKDF-SHA256(salt = from_sid ‖ to_sid, ikm = shared, info = b"subraum-singularity-voice-pair-v1") -> 32 bytes
pub fn pair_key(shared: &[u8; 64], from_sid: &[u8; 8], to_sid: &[u8; 8]) -> Zeroizing<[u8; 32]>;
```

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn both_sides_derive_the_same_secret() {
    let b = SessionKem::generate();
    let (ct, s1) = encapsulate(&b.public()).unwrap();
    assert_eq!(ct.len(), KEM_CT_LEN);
    assert_eq!(*b.decapsulate(&ct).unwrap(), *s1);
}
#[test] fn another_key_pair_gets_a_different_secret() {
    let (b, c) = (SessionKem::generate(), SessionKem::generate());
    let (ct, s1) = encapsulate(&b.public()).unwrap();
    assert_ne!(*c.decapsulate(&ct).unwrap(), *s1);            // ML-KEM implicit rejection, x25519 differs
}
#[test] fn malformed_input_is_refused() {
    assert!(encapsulate(&[0u8; 10]).is_none());
    assert!(SessionKem::generate().decapsulate(&[0u8; 100]).is_none());
}
#[test] fn pair_key_binds_both_sessions_and_the_direction() {
    let s = [9u8; 64];
    assert_ne!(*pair_key(&s, &[1; 8], &[2; 8]), *pair_key(&s, &[2; 8], &[1; 8]));
    assert_ne!(*pair_key(&s, &[1; 8], &[2; 8]), *pair_key(&s, &[1; 8], &[3; 8]));
}
#[test] fn public_key_layout_matches_the_identity_layout() {
    assert_eq!(SessionKem::generate().public().len(), singularity_protocol::KEM_PUB_LEN);
}
```

- [ ] **Step 2:** `cargo test -p singularity-client kem::` — FAIL.
- [ ] **Step 3:** Implement with `x25519_dalek` and `ml_kem::MlKem768` (see `identity.rs` test `kem_pub_is_the_real_encapsulation_key` for the encoding). Reject an all-zero x25519 shared secret.
- [ ] **Step 4:** `cargo test -p singularity-client kem::` — PASS.
- [ ] **Step 5:** Commit `feat(singularity-client): hybrid KEM for voice sessions`.

---

### Task 7: Client — key ring (both modes)

**Files:**
- Create: `apps/singularity-client/src/voice/mod.rs` (module skeleton), `apps/singularity-client/src/voice/keys.rs`
- Modify: `apps/singularity-client/src/lib.rs` (`pub mod voice;`), `identity.rs` (add `pub fn verify(sign_pub: &[u8; 32], payload: &[u8], sig: &[u8]) -> bool` using `verify_strict`)

**Interfaces:**
- Consumes: Task 2 payload builders and layouts, Task 6 KEM.
- Produces:
```rust
pub struct Peer { pub user_id: Id, pub index: u16, pub sid: [u8; 8], pub sign_pub: [u8; 32], pub kem_pub: Vec<u8> }
pub struct KeyRing { /* my ids, channel id, mode, my send state, per-peer receive state, pair keys */ }
pub enum OpenError { NoKey, Replay, Bad }
impl KeyRing {
    pub fn new(channel_id: Id, me: Id, my_sid: [u8; 8], kem: SessionKem, e2e: bool, now: Instant) -> KeyRing;
    pub fn mode(&self) -> bool;
    // --- standard mode ---
    /// Err when the ring is in E2E mode (a server secret is never accepted there).
    pub fn set_secret(&mut self, epoch: u32, secret: [u8; 32], now: Instant) -> Result<(), ()>;
    // --- membership ---
    pub fn add_peer(&mut self, p: Peer);
    pub fn remove_peer(&mut self, user_id: &str);
    // --- E2E send side; each returns the key messages to send (empty in standard mode) ---
    /// A peer joined: ratchet one step, hand the new key to the newcomer only.
    pub fn on_peer_joined(&mut self, identity: &Identity, newcomer: &str) -> Vec<VoiceKeyOut>;
    /// Somebody left or the mode switched to E2E: fresh random key (gen + 1), for everyone.
    pub fn rotate_fresh(&mut self, identity: &Identity) -> Vec<VoiceKeyOut>;
    /// Current key for one peer again (answer to a key request).
    pub fn key_for(&mut self, identity: &Identity, peer: &str) -> Option<VoiceKeyOut>;
    pub fn set_mode(&mut self, e2e: bool, now: Instant);        // drops the server secret when turning on
    // --- frames ---
    /// None while there is no send key (E2E before the first rotate, standard before the secret).
    pub fn seal(&mut self, opus: &[u8], out: &mut Vec<u8>) -> Option<()>;   // appends an encoded Inner
    pub fn open(&mut self, speaker_index: u16, inner: &Inner, now: Instant) -> Result<(Id, Vec<u8>), OpenError>;
    /// A relayed key message. Err = rejected (bad signature, wrong session, stale epoch, undecryptable).
    pub fn on_key(&mut self, from: &str, epoch: u32, kem: Option<&[u8]>, wrapped: &[u8], sig: &[u8]) -> Result<(), ()>;
    pub fn has_key_for(&self, user_id: &str) -> bool;
}
```
- Rules (from the spec, exact):
  - Standard send key = `HKDF-SHA256(salt = secret, ikm = user_id ‖ 0 ‖ sid, info = b"subraum-singularity-voice-std-v1")`; the same derivation gives every peer's key. Epoch = the server's.
  - E2E: own key random 32 bytes; ratchet step = `HKDF-SHA256(ikm = key, info = b"subraum-singularity-voice-ratchet-v1")`, epoch `step + 1`; fresh rotation = new random key, `gen + 1`, `step = 0`. `gen` starts at 1 and never restarts within a session, also across mode toggles.
  - Key message: first message to a peer carries `kem` (encapsulation to the peer's session KEM pub) and establishes the pair key; later ones have `kem: None`. `wrapped` = ChaCha20-Poly1305(pair key, nonce = `00×8 ‖ epoch`, aad = `key_sig_payload` without the `wrapped` part, plaintext = 32-byte key). `sig` = Ed25519 over `key_sig_payload(…, wrapped)`.
  - Receiving: verify `sig` against the peer's `sign_pub` first; reject unless `epoch` is greater than every epoch already received from that peer session **by message**; a `kem` replaces the pair key for that peer.
  - Opening a frame from a peer whose known key has the same `gen` and a smaller `step`: ratchet forward (at most 64 steps), keep the result. Frame with a `gen` for which no key message arrived → `NoKey`.
  - Inner nonce = `00×8 ‖ counter`; AAD = `frame_aad`. The send counter restarts at 0 on every epoch change.
  - Per (peer, flag, epoch) a 256-wide replay window; `Replay` for duplicates and too-old counters.
  - Previous epochs stay usable for 5 s after a newer one was first used; after that they are erased (zeroized).
  - Changing the sender on the server side must fail: the AAD contains the sender's user id and sid, taken from the `Peer` registered under `speaker_index`.

- [ ] **Step 1: Write failing tests** (helper `ring(name, e2e)` builds a ring with a fresh `Identity`; helper `link(a, b)` registers each as the other's `Peer`; helper `deliver(msgs, from, to_ring)` feeds `VoiceKeyOut`s into `on_key`)

```rust
#[test] fn standard_mode_round_trip_and_sender_binding()
// a,b share a secret. a.seal -> b.open(a.index) == ("a", opus). b.open with c's index (c registered) -> Err(Bad).
#[test] fn rejoining_in_standard_mode_gives_a_different_key()
// same user id, same secret and epoch, different sid: frame sealed by the old ring does not open with a peer entry for the new sid, and the two rings' ciphertexts for the same opus and counter differ.
#[test] fn e2e_round_trip()
// a.rotate_fresh -> deliver to b; a.seal -> b.open ok. Before delivery: Err(NoKey).
#[test] fn e2e_ring_refuses_a_server_secret() { assert!(ring("a", true).set_secret(epoch(1,0), [1;32], now).is_err()); }
#[test] fn switching_to_e2e_forgets_the_secret()
// standard ring with secret; set_mode(true): seal returns None until rotate_fresh; a frame sealed by a peer with the old standard key no longer opens after the 5 s grace.
#[test] fn a_newcomer_cannot_open_earlier_frames()
// a,b in e2e. old = a.seal(). c joins: msgs = a.on_peer_joined(c) (exactly one message, addressed to c). deliver to c.
// c.open(old) -> Err; new = a.seal(); c.open(new) ok; b.open(new) ok WITHOUT any message (ratchet).
#[test] fn someone_who_left_cannot_open_the_next_epoch()
// a,b,c. c leaves: a.remove_peer(c); msgs = a.rotate_fresh() (addressed to b only). c's ring (kept by the test) cannot open a's next frame, even after ratcheting 64 steps.
#[test] fn forged_key_message_is_rejected()
// a message built by a third identity "server" claiming from == a -> b.on_key Err; b still opens a's real frames.
#[test] fn key_message_for_another_session_is_rejected()
// a's message to b, replayed to a b-ring with a different sid -> Err.
#[test] fn stale_epoch_is_rejected()
// b received epoch(2,0) from a; a's earlier message for epoch(1,0) arrives late -> Err, b still opens epoch(2,0) frames.
#[test] fn repeated_frame_is_dropped() { /* open twice -> second Err(Replay) */ }
#[test] fn counter_restarts_per_epoch_without_nonce_reuse()
// seal 3 frames, rotate_fresh, seal 3: counters 0,1,2 / 0,1,2 with different epochs; all six open at b.
#[test] fn previous_epoch_works_for_five_seconds_only()
#[test] fn ratchet_is_capped() { /* frame 65 steps ahead -> Err(NoKey) */ }
#[test] fn first_message_carries_kem_later_ones_do_not()
#[test] fn key_request_answer_matches_the_current_key()
```

- [ ] **Step 2:** `cargo test -p singularity-client voice::keys` — FAIL.
- [ ] **Step 3:** Implement. All key material in `Zeroizing`; no `Debug` on key-holding types.
- [ ] **Step 4:** `cargo test -p singularity-client` — PASS; clippy clean.
- [ ] **Step 5:** Commit `feat(singularity-client): voice key ring for standard and end-to-end mode`.

---

### Task 8: Client — jitter buffer and `VoiceCore`

**Files:**
- Create: `apps/singularity-client/src/voice/jitter.rs`, `apps/singularity-client/src/voice/core.rs`
- Modify: `apps/singularity-client/src/voice/mod.rs`

**Interfaces:**
- Consumes: Tasks 1, 2, 7.
- Produces:
```rust
// jitter.rs — one per (speaker session, flag, epoch-independent stream)
pub struct Jitter { /* next expected seq, up to 3 held frames */ }
pub enum Popped { Frame(Vec<u8>), Lost }
impl Jitter { pub fn new() -> Self;
    pub fn push(&mut self, seq: u64, opus: Vec<u8>, now: Instant);
    /// Frames ready to play in order; a gap is reported as Lost once it is 60 ms old or 3 later frames arrived.
    pub fn pop(&mut self, now: Instant) -> Vec<Popped>; }

// mod.rs
#[derive(Debug, Clone, PartialEq, Serialize)] #[serde(tag = "t", rename_all = "snake_case")]
pub enum VoiceEvent {
    Joined { channel_id: Id }, Left { reason: String },
    Transport { udp: bool }, Speaking { user_id: Id, on: bool },
    KeyMissing { user_id: Id, missing: bool }, Loss { bad: bool },
    ModeChanged { channel_id: Id, e2e: bool, by: Id }, Interrupted,
}
// core.rs — sans-IO: no sockets, no clocks, no tasks
pub enum Out { Control(ClientMsg), Frame(Vec<u8> /*body kind 0x10*/), Play { user_id: Id, opus: Option<Vec<u8>> /*None = lost*/ },
               Event(VoiceEvent), Bitrate(u32) }
pub struct VoiceCore { /* … */ }
impl VoiceCore {
    /// Builds the VoiceJoin to send. `members` supplies sign_pub per user id for verifying peers.
    pub fn start(identity: &Identity, me: Id, channel: &Channel, now: Instant) -> (VoiceCore, ClientMsg);
    pub fn sid(&self) -> [u8; 8];
    pub fn on_joined(&mut self, identity: &Identity, session: &VoiceSession, peers: &[VoicePeerInfo],
                     secret: Option<&VoiceSecretInfo>, sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>, now: Instant) -> Vec<Out>;
    /// Any voice-related ServerMsg after the join (peer joined/left, secret, key, key requested, mode changed, ended, ChannelUpserted of my channel).
    pub fn on_server(&mut self, identity: &Identity, msg: &ServerMsg, sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>, now: Instant) -> Vec<Out>;
    pub fn on_opus(&mut self, opus: &[u8]) -> Vec<Out>;                 // one captured frame (only called while PTT is active)
    pub fn on_body(&mut self, body: &[u8], now: Instant) -> Vec<Out>;   // a received body kind 0x11
    pub fn tick(&mut self, identity: &Identity, now: Instant) -> Vec<Out>; // call every 20 ms
}
```
- Behaviour:
  - A peer whose `kem_sig` does not verify against the member's `sign_pub` is ignored (no keys to or from it) and reported once as `KeyMissing { missing: true }`.
  - E2E: after `on_joined`, `rotate_fresh` once and send the keys in `VoiceKeys` chunks of ≤ 24. `VoicePeerJoined` → `on_peer_joined`. `VoicePeerLeft` → remove the peer and schedule one `rotate_fresh` 2 s later (several leaves within that time cause one rotation). `VoiceKeyRequested` → `key_for`. `VoiceModeChanged` → `set_mode`; to E2E: immediate `rotate_fresh`; `Event(ModeChanged)` either way.
  - Missing key: a frame from a peer that fails with `NoKey` marks the peer; after 3 s still missing → `Control(VoiceKeyRequest)` and `Event(KeyMissing{true})`, repeated every 5 s; cleared with `KeyMissing{false}` when a frame opens.
  - `Speaking{on:true}` on the first opened frame, `Speaking{on:false}` after 500 ms without one. My own speaking is not reported here.
  - `Bitrate` is emitted when the number of active speakers crosses the ladder (values in "Fixed values"); initial 32000.
  - Loss: per 5 s window count `Lost` vs played; emit `Loss{bad}` on crossing the thresholds.
  - `on_opus` before a send key exists drops the frame.
  - Jitter sequence: the frame counter restarts per epoch, so each speaker has one `Jitter` per (flag, epoch). When a frame of a newer epoch opens, the older epoch's buffer is flushed (held frames played in order, no `Lost` for the tail) and dropped.
  - `VoiceEnded` → `Event(Left{reason})`; the core is finished.

- [ ] **Step 1: Write failing tests**

```rust
// jitter.rs
#[test] fn in_order_frames_pass_straight_through()
#[test] fn swapped_frames_are_reordered()                 // push 0,2,1 -> pop yields 0,1,2
#[test] fn a_gap_becomes_lost_after_60_ms()               // push 0,2; pop at +10ms yields [0]; at +70ms yields [Lost, 2]
#[test] fn a_gap_becomes_lost_after_three_later_frames()
#[test] fn late_duplicates_are_ignored()
#[test] fn a_long_pause_resyncs_instead_of_reporting_thousands_lost() // seq jumps by 5000 -> at most 3 Lost, then frames

// core.rs — harness `Net` connects N cores through a fake server that relays Control messages by the Task 4 rules
// and copies Frame bodies into Bundle bodies for the other cores.
#[test] fn two_cores_talk_in_standard_mode()
#[test] fn two_cores_talk_in_e2e_mode()
#[test] fn hundred_cores_exchange_keys_in_chunks()        // every VoiceKeys has ≤ 24 entries; afterwards any frame opens at all 99 others
#[test] fn join_during_rotation_converges()               // Review Focus 2: c leaves and d joins within the same 2 s; after ticks to +3 s every core opens every other core's frames
#[test] fn missing_key_is_requested_and_reported()        // Review Focus 2: fake server swallows a's key to b: b emits KeyMissing{a,true} + VoiceKeyRequest{from:a} at 3 s; after relay, KeyMissing{a,false}
#[test] fn several_leaves_cause_one_rotation()
#[test] fn mode_switch_to_e2e_rotates_and_reports()       // server secret no longer used for sealing; Event(ModeChanged{e2e:true})
#[test] fn peer_with_a_bad_kem_signature_gets_no_keys()
#[test] fn speaking_events_follow_the_frames()
#[test] fn bitrate_follows_the_number_of_speakers()       // 3 speakers -> 32000 (no event), 5 -> Bitrate(24000), 17 -> Bitrate(16000), back to 2 -> Bitrate(32000)
#[test] fn loss_warning_has_hysteresis()
#[test] fn frames_before_a_key_exists_are_not_sent()
#[test] fn ended_by_the_server_finishes_the_core()
```

- [ ] **Step 2:** `cargo test -p singularity-client voice::` — FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test -p singularity-client` — PASS; clippy clean.
- [ ] **Step 5:** Commit `feat(singularity-client): voice core state machine and jitter buffer`.

---

### Task 9: Client — driver, connection, Manager integration

**Files:**
- Create: `apps/singularity-client/src/voice/driver.rs`
- Modify: `apps/singularity-client/src/conn.rs`, `manager.rs`, `voice/mod.rs`, `Cargo.toml` (`bytes = "1"`)

**Interfaces:**
- Consumes: Task 8 `VoiceCore`, Task 2 datagram functions.
- Produces:
```rust
// voice/mod.rs
/// The audio side, supplied by the application. The client crate never touches audio devices.
pub struct VoiceIo {
    pub opus_rx: mpsc::UnboundedReceiver<Bytes>,                 // captured frames (only while transmitting)
    pub play_tx: mpsc::UnboundedSender<(String, Bytes)>,         // (user_id, opus); empty Bytes = lost frame
    pub bitrate: Arc<AtomicU32>,                                 // the driver stores the wanted Opus bitrate here
}
// conn.rs
pub enum Incoming { Msg(ServerMsg), Voice(Vec<u8>) }
impl Socket { pub async fn recv_any(&mut self) -> Result<Incoming, ConnectError>;
              pub async fn send_voice(&mut self, body: &[u8]) -> Result<(), ConnectError>; }
// recv()/recv_timeout() keep their behaviour (skip binary).
// manager.rs
impl Manager {
    pub async fn voice_join(&self, server_id: &str, channel_id: &str, io: VoiceIo) -> Result<(), SgError>;
    pub async fn voice_leave(&self, server_id: &str) -> Result<(), SgError>;
    pub async fn voice_set_state(&self, server_id: &str, muted: bool, deafened: bool) -> Result<(), SgError>;
    pub fn voice_channel(&self) -> Option<(String /*server_id*/, String /*channel_id*/)>;
}
pub enum ClientEvent { /* existing… */ Voice { server_id: String, ev: VoiceEvent } }
// SgError gains: VoiceBusy (another server has the voice session)
```
- Behaviour:
  - Voice exists on at most one server per `Manager`: `voice_join` on server B while A has voice leaves A first (spec: no question between servers).
  - The per-server actor owns the driver. On `voice_join` it reloads the `Identity` from the entry (it is dropped after login today), keeps it only while voice is active.
  - **Driver:** binds a UDP socket (`0.0.0.0:0`), target = host of the server URL (`tls::url_host`) + `session.udp_port`. Sends `Probe` every 250 ms until `Ready` or 2 s passed; echoes cookies. `Ready` → `Event(Transport{udp:true})`, frames go over UDP. No `Ready` after 2 s → frames go via `Socket::send_voice`, `Event(Transport{udp:false})`, probe again every 15 s. On UDP: nothing received for 3 s → switch to fallback, keep probing. `Ping` every 5 s of send silence. Inbound datagrams pass `open_datagram` + outer `ReplayWindow` before `VoiceCore::on_body`.
  - `Out::Play{opus: None}` is sent to `play_tx` as an empty `Bytes`.
  - **Reconnect (Review Focus 3):** when the WS drops while voice is active: `Event(Interrupted)`, the driver and core are discarded, `io` is kept; after the next successful login the actor joins the same channel again with a new `VoiceCore` (new sid). If the channel is gone or the join is refused: `Event(Left{reason: code})` and `io` is dropped.
  - `voice_leave`, `Manager::lock()`, `leave`, `remove_local`, actor stop: voice ends, `io` dropped, `Event(Left{reason:"left"})`.
  - `voice_join` resolves when `VoiceJoined` arrived (or with the server's error code); it does not wait for UDP.
  - `Manager::request` additionally refuses the six voice `ClientMsg` variants except `SetVoiceEncryption` (they belong to the driver).

- [ ] **Step 1: Write failing tests** (with the real in-process server from `test_util.rs`; helper `io() -> (VoiceIo, TestAudio)` where `TestAudio` can push Opus-sized dummy frames and collect played ones)

```rust
#[tokio::test] async fn two_members_hear_each_other_over_udp()
// a and b join the same channel; a pushes 10 frames; b's TestAudio receives 10 non-empty frames tagged with a's user id; both saw Voice{Transport{udp:true}}.
#[tokio::test] async fn e2e_channel_works_end_to_end()
// owner switches the channel to e2e via request(SetVoiceEncryption); same assertion as above.
#[tokio::test] async fn server_cannot_open_e2e_frames()
// test hook on the server captures the inner bytes it routes (add `#[cfg(test)]` tap in VoiceHub); with every secret the server ever issued for that channel, opening fails; in standard mode the same procedure succeeds (proves the test can tell the difference).
#[tokio::test] async fn blocked_udp_falls_back_to_the_websocket()
// server started with a voice port that drops everything (bind a socket and never answer; `voice_public_port` points there): Transport{udp:false} within 3 s and frames still arrive.
#[tokio::test] async fn path_loss_falls_back_and_recovers()        // Review Focus 1
// test hook pauses the server's UDP sending for 4 s: Transport{udp:false}, frames keep arriving; after resuming and the next probe: Transport{udp:true}.
#[tokio::test] async fn reconnect_rejoins_with_a_fresh_session()   // Review Focus 3
// restart the server on the same port and data dir: a sees Voice{Interrupted} then Voice{Joined}; the sid in the second VoiceJoin differs from the first (capture via server test hook); a and b hear each other again.
#[tokio::test] async fn joining_voice_on_another_server_leaves_the_first()
#[tokio::test] async fn locking_ends_voice()
#[tokio::test] async fn join_errors_surface_as_codes()            // full channel -> SgError::Server{code:"channel-full"}; no Voice{Joined}
#[tokio::test] async fn lost_frames_are_delivered_as_empty_markers()
```

- [ ] **Step 2:** `cargo test -p singularity-client` — FAIL.
- [ ] **Step 3:** Implement. Fix `apps/companion/src-tauri` compile fallout only as far as needed (`err_string` gets an arm for `VoiceBusy` → `"voice-busy"`; the `secrets_do_not_serialize` test gets the new event variant).
- [ ] **Step 4:** `cargo test --workspace`, src-tauri `cargo test` — PASS; clippy clean in both roots.
- [ ] **Step 5:** Commit `feat(singularity-client): voice driver with UDP, fallback and reconnect`.

---

### Task 10: Load generator and end-to-end script

**Files:**
- Create: `apps/singularity-client/src/bin/sg-load.rs`
- Modify: `apps/singularity-client/src/bin/sg-smoke.rs` (command `set-e2e --channel <name> --on true|false`, and `status`/`snapshot` JSON include `voice` and each channel's `e2e`), `apps/singularity-client/Cargo.toml` (`[[bin]]`), `e2e/singularity.sh`

**Interfaces:**
- `sg-load --url <wss…> [--fp <sha256>] --invite <code> --channel <name> --count <N> --secs <S> [--senders <M, default N>] [--no-udp] [--min-delivery <percent, default 99.5>] [--max-p99-ms <default 40>]`
  - Registers N fresh identities (`load-001`…) directly with `conn::open` + `Register` (no vault, no `Manager`), each running a `VoiceCore` + driver. Needs an invite with `max_uses ≥ N`.
  - Every sender emits one frame every 20 ms: 80 bytes, the first 16 = sender number + send time in µs since process start + sequence.
  - Output: one JSON line `{"count":N,"senders":M,"secs":S,"udp":n_on_udp,"delivery_min":…,"delivery_avg":…,"latency_p50_ms":…,"latency_p99_ms":…,"sent":…,"received":…}`; exit 0 if `delivery_min ≥ min-delivery` and `latency_p99_ms ≤ max-p99-ms`, else 1; usage errors 2.
  - Delivery is counted per (receiver, sender) pair over frames sent after the first 2 s (key exchange) and before the last 1 s.
- `--no-udp` makes every participant skip probing (fallback path).

- [ ] **Step 1: Write failing tests** — argument parser unit tests in `sg-load.rs` (`parses_required_flags`, `rejects_unknown_flags`, `senders_cannot_exceed_count`), statistics unit tests (`percentile_of_known_values`, `delivery_ignores_warmup_and_tail`), and one integration test in the client crate: `load_of_eight_participants_passes_locally` (real in-process server, `--count 8 --secs 4`, asserts exit status 0 and `received > 0`).
- [ ] **Step 2:** Run them — FAIL.
- [ ] **Step 3:** Implement `sg-load` and the `sg-smoke` additions.
- [ ] **Step 4:** Extend `e2e/singularity.sh` after the existing structure checks:
  1. mint an invite with `--max-uses 8`; publish the server's UDP port inside the Docker network (the server container already listens on `VOICE_PORT`);
  2. `sg-load --count 4 --secs 6 --channel Brücke` → exit 0, JSON `udp == 4`;
  3. `sg-smoke set-e2e --channel Brücke --on true`, then `sg-load --count 4 --secs 6` with a second invite → exit 0;
  4. `sg-load --count 2 --secs 6 --no-udp` → exit 0, JSON `udp == 0`;
  5. `sg-smoke snapshot` shows `"e2e":true` for the channel.
  The script must still exit 1 on a deliberately broken expectation (keep the existing self-check pattern).
- [ ] **Step 5:** `cargo test -p singularity-client`; then (without `MSYS_NO_PATHCONV`) `bash e2e/singularity.sh` — PASS.
- [ ] **Step 6:** Commit `feat(singularity): sg-load load generator, voice in the e2e script`.

---

### Task 11: companion-core — public audio rig

**Files:**
- Modify: `apps/companion-core/src/lib.rs` (`setup_audio`, `AudioHandles`, `start`, `Engine`), `serverless.rs` (call site), `audio.rs` (`decode_loop_with_idle`)

**Interfaces — Produces:**
```rust
/// The running audio pipeline: devices, encoder, decoder, mixer. Transport-agnostic.
pub struct AudioRig {
    pub tx: audio::TxPrefix,                                   // Some(prefix) = transmitting; frames are prefix ‖ opus
    pub opus_rx: mpsc::UnboundedReceiver<Bytes>,
    pub decode_tx: mpsc::UnboundedSender<(String, Bytes)>,      // empty Bytes = lost frame (concealment)
    pub gains: Arc<audio::Gains>, pub dsp: Arc<Mutex<audio::DspConfig>>, pub radio: Arc<Mutex<audio::RadioCfg>>,
    pub monitor: Arc<AtomicBool>, pub stop: Arc<AtomicBool>, pub bitrate: Arc<AtomicU32>, pub dtx: Arc<AtomicBool>,
    pub dev_tx: std::sync::mpsc::Sender<audio::DevCmd>, pub earcon: Arc<audio::Earcon>,
}
impl AudioRig { pub fn open(in_name: Option<String>, out_name: Option<String>) -> anyhow::Result<AudioRig>; }
```
- `setup_audio` becomes `AudioRig::open`; the tuple type `AudioHandles` disappears; `start()` and `serverless.rs` destructure the struct. **`Engine`'s fields and public methods do not change.** No behaviour change for the mesh.
- `decode_loop_with_idle`: a zero-length payload for a peer that already has a decoder runs Opus packet-loss concealment for one frame (`decode(None, …)`) and pushes the result; for an unknown peer it is ignored. Verify first that the mesh never forwards a zero-length payload (`mesh.rs::admit_payload`); if it can, make `read_track` drop empties so mesh behaviour stays as it is.

- [ ] **Step 1: Write failing tests** (in `audio.rs` tests, next to the existing decode tests)

```rust
#[test] fn an_empty_payload_conceals_one_frame_for_a_known_peer() {
    // send one real encoded frame for "p", then Bytes::new(): mix["p"] holds 2 * FRAME samples.
}
#[test] fn an_empty_payload_for_an_unknown_peer_is_ignored() {
    // only Bytes::new() for "q": no entry "q" in the mix map.
}
```
and in `mesh.rs` tests: `empty_opus_after_the_header_is_not_forwarded` (admit path yields nothing for a frame whose Opus part is empty).

- [ ] **Step 2:** `cargo test -p companion-core` — the new tests FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test -p companion-core` — PASS, count is 211 + the new tests; src-tauri `cargo test` — PASS; then `bash e2e/run.sh` (real 3-client mesh) — PASS.
- [ ] **Step 5:** Commit `refactor(core): expose the audio pipeline as AudioRig, conceal lost frames`.

---

### Task 12: Tauri shell — Funk glue and commands

**Files:**
- Create: `apps/companion/src-tauri/src/funk.rs`
- Modify: `apps/companion/src-tauri/src/singularity.rs`, `apps/companion/src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: `AudioRig` (Task 11), `Manager::voice_*`, `VoiceIo` (Task 9).
- Produces:
  - `AppState` gains `funk: Mutex<Option<funk::Funk>>`.
  - `funk::Funk { server_id: String, channel_id: String, rig handles (tx, gains, dsp, radio, monitor, stop, dev_tx, earcon) }`; `Drop` sets `stop` and clears `tx`.
  - Commands (all `async`, `Result<_, String>`, validated at the boundary):
    - `sg_voice_join(app, server_id: String, channel_id: String, input_device: Option<String>, output_device: Option<String>) -> ()`
    - `sg_voice_leave(app) -> ()`
    - `sg_voice_set_state(app, muted: bool, deafened: bool) -> ()`
    - `sg_voice_current(app) -> Option<(String, String)>`
  - `valid_request` allows `SetVoiceEncryption { channel_id, .. }` (id check) and keeps refusing the other five voice variants.
  - Error codes: `"mesh-active"` (join while a mesh engine or serverless session exists), `"funk-active"` (mesh `connect`/serverless start while Funk exists), `"audio"` (devices could not be opened; the detail goes to the log, not to the webview), `"voice-busy"`.
- Behaviour:
  - `sg_voice_join` order: refuse if mesh active → `AudioRig::open` on the blocking pool (failure → `"audio"`, nothing else happened) → set `rig.dtx = true` → build `VoiceIo { opus_rx, play_tx: decode_tx, bitrate: rig.bitrate }` → `Manager::voice_join`; on error drop the rig. Joining another channel while in Funk reuses nothing: leave first, then join (one audio open per session, as the mesh does).
  - A task listens for `ClientEvent::Voice { ev: Left | … }`: when voice ended for good (`Left`), `AppState.funk` is cleared and the rig stops. `Interrupted` keeps the rig (the client crate rejoins).
  - **Transmit:** the existing `set_transmit`/`toggle_transmit` commands: if Funk is active, `on` sets `rig.tx = Some(Bytes::new())` (empty prefix) and plays the earcon click, `off` sets `None`; mesh path unchanged. Leaving, switching and `Interrupted` clear `tx`.
  - The existing audio commands (`set_master_volume`, `set_peer_volume`, `set_dsp`, `set_radio_fx`, `set_monitor`, `set_earcon`, `set_earcon_volume`, `ptt_latch_cue`, `set_input_device`, `set_output_device`) apply to the Funk rig when no engine exists. `set_low_bandwidth` and `set_talk_targets` do nothing in Funk.
  - `connect` (mesh) and the serverless start command return `"funk-active"` while Funk exists.
  - `sg_lock` and app exit end Funk first.
  - The handler list in `lib.rs` gains the four commands.

- [ ] **Step 1: Write failing tests** — extract the decisions as pure functions so they are testable without audio hardware:

```rust
// funk.rs
pub(crate) enum Busy { Free, Mesh, Funk }
pub(crate) fn may_join_funk(b: &Busy) -> Result<(), &'static str>;   // Mesh -> "mesh-active"
pub(crate) fn may_start_mesh(b: &Busy) -> Result<(), &'static str>;  // Funk -> "funk-active"
pub(crate) fn apply_transmit(tx: &audio::TxPrefix, on: bool);        // Some(empty) / None
pub(crate) async fn join_with<R, A, J>(open_audio: A, join: J) -> Result<R, String>
    where A: FnOnce() -> anyhow::Result<R>, J: /* async FnOnce(&R) -> Result<(), SgError> */;

#[test] fn mesh_and_funk_exclude_each_other()
#[test] fn transmit_uses_an_empty_prefix() { /* on -> Some(len 0), off -> None */ }
#[tokio::test] async fn failed_audio_open_leaves_no_voice_session()  // Review Focus 4: open_audio fails -> Err("audio"), the join closure is never called
#[tokio::test] async fn failed_join_drops_the_rig()                  // join fails -> rig's stop flag is set, error code passed through
#[test] fn leaving_clears_transmit()                                 // Review Focus 5: Funk with tx = Some, drop -> tx is None and stop is set
// singularity.rs
#[test] fn voice_request_validation() {
    assert!(valid_request(&ClientMsg::SetVoiceEncryption { channel_id: "c".into(), on: true }));
    assert!(!valid_request(&ClientMsg::VoiceLeave));
    assert!(!valid_request(&ClientMsg::VoiceKeys { keys: vec![] }));
}
```
Keep `no_command_takes_a_path` green.

- [ ] **Step 2:** src-tauri `cargo test` — FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** src-tauri `cargo test` and `cargo clippy --all-targets -- -D warnings` — PASS; `bash e2e/desktop.sh` — PASS (app still boots).
- [ ] **Step 5:** Commit `feat(tauri): Funk glue between the audio rig and server voice`.

---

### Task 13: Frontend logic — types, reducers, helpers

**Files:**
- Modify: `apps/companion/src/lib/singularity.ts`, `apps/companion/src/lib/singularity.test.ts`

**Interfaces — Produces:**
```ts
export interface Channel { /* … */ e2e: boolean }
export interface VoiceStateInfo { user_id: string; channel_id: string; muted: boolean; deafened: boolean }
export interface Snapshot { /* … */ voice: VoiceStateInfo[] }
// ServerMsg / ClientMsg unions gain every variant of Task 1 (same tags, snake_case).
export type VoiceEvent =
  | { t: "joined"; channel_id: string } | { t: "left"; reason: string } | { t: "transport"; udp: boolean }
  | { t: "speaking"; user_id: string; on: boolean } | { t: "key_missing"; user_id: string; missing: boolean }
  | { t: "loss"; bad: boolean } | { t: "mode_changed"; channel_id: string; e2e: boolean; by: string } | { t: "interrupted" };
export type ClientEvent = /* existing */ | { t: "voice"; server_id: string; ev: VoiceEvent };
export const PERM = { /* … */ MANAGE_VOICE_ENCRYPTION: 32768 };
export interface Funk {            // UI state of my own voice session
  serverId: string; channelId: string; state: "joining" | "in" | "interrupted";
  udp: boolean | null; speaking: Record<string, true>; keyMissing: Record<string, true>;
  lossBad: boolean; notices: string[];        // newest last, at most 5
}
export function funkReducer(f: Funk | null, ev: FunkAction, names: (userId: string) => string): Funk | null;
export type FunkAction = { t: "join"; serverId: string; channelId: string } | { t: "join_failed" }
  | { t: "voice"; serverId: string; ev: VoiceEvent } | { t: "removed"; serverId: string };
export function occupantsOf(s: Snapshot, channelId: string): { member: Member; state: VoiceStateInfo }[]; // sorted by name
export function modeNotice(e2e: boolean, byName: string): string;
export function voiceLeftText(reason: string): string | null;   // null for "left" (user's own action)
```
- Exact German strings:
  - `modeNotice(true, n)` = `` `${n} hat den verschlüsselten Modus eingeschaltet. Der Server kann diesen Kanal nicht mehr mithören.` ``
  - `modeNotice(false, n)` = `` `${n} hat den verschlüsselten Modus ausgeschaltet. Der Server kann diesen Kanal jetzt mithören.` ``
  - New `ERROR_TEXTS`: `"channel-full"`: `Der Kanal ist voll.`; `"not-in-voice"`: `Du bist in keinem Funk-Kanal.`; `"mesh-active"`: `Du bist noch in einem Mesh-Raum.`; `"funk-active"`: `Du bist noch in einem Funk-Kanal auf einem Server.`; `"audio"`: `Mikrofon oder Lautsprecher konnten nicht geöffnet werden.`; `"voice-busy"`: `Auf einem anderen Server läuft noch Funk.`
  - `voiceLeftText("channel-deleted")` = `Der Kanal wurde gelöscht.`; `("superseded")` = `Du hast dich an einem anderen Gerät angemeldet.`; any other code → `errorText(code)`.
- `applyDelta` handles `voice_state` (upsert/remove), removes voice states on `member_left` and `channel_deleted`; all other new `ServerMsg` variants are replies/voice-internal and return the same object. `reduce` ignores `{t:"voice"}` (returns the same `views`).
- `funkReducer`: `join` → `{state:"joining", udp:null, …}`; `voice.joined` → `"in"` (clears `speaking`, `keyMissing`); `voice.interrupted` → `"interrupted"`, `speaking` cleared; `voice.left` → `null`; `join_failed`/`removed` (same server) → `null`; `mode_changed` appends `modeNotice`; events for another server id are ignored.

- [ ] **Step 1: Write failing tests** (vitest, existing fixture builders; add `e2e: false` to `chan`, `voice: []` to `snap`)

```ts
it("tracks who is in which voice channel", …)            // voice_state upsert, move, remove; member_left and channel_deleted clean up
it("lists occupants sorted by name", …)
it("funk: join → joined → interrupted → joined → left", …) // Review Focus 5 part: after "left" the state is null and holds no speaking entry
it("funk: speaking and key-missing follow the events", …)
it("funk: ignores events of another server", …)
it("funk: mode change adds a notice with the member's name, at most five kept", …)
it("funk: a failed join returns to null", …)
it("mode notices use the exact wording", …)
it("covers every code", …)                               // existing test: add the six new codes
```

- [ ] **Step 2:** `pnpm test` — FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `pnpm test` and `pnpm build` — PASS (`pnpm build` will show the components that need the new fields; fix only type fallout here).
- [ ] **Step 5:** Commit `feat(app): voice types, reducers and texts for Singularity`.

---

### Task 14: Frontend — Funk in the server view

**Files:**
- Create: `apps/companion/src/singularity/FunkBar.tsx`
- Modify: `apps/companion/src/singularity/ChannelTree.tsx`, `ServerView.tsx`, `ServerShell.tsx`, `useSingularity.ts`, `MemberList.tsx`, `singularity.css`, `apps/companion/src/App.tsx`

**Interfaces:**
- Consumes: Task 12 commands, Task 13 types.
- `useSingularity` additionally returns `funk: Funk | null`, `joinFunk(serverId, channelId): Promise<void>`, `leaveFunk(): Promise<void>` (dispatching `funkReducer`; `joinFunk` passes the stored device names like the mesh `connect` does).
- `ServerShell` gains props:
  ```ts
  audio: {
    meshConnected: boolean; leaveMesh(): void;
    micMuted: boolean; deafened: boolean; toggleMic(): void; toggleDeaf(): void;
    transmitting: boolean; pttDown(e: React.PointerEvent): void; pttUp(e: React.PointerEvent): void;
    pushSettings(): void;       // re-sends DSP, radio, volumes, earcon, devices (what App does after a mesh connect)
    onFunkChange(f: { channel: string } | null): void;   // App feeds overlay + control_state
  }
  ```
- Behaviour and look (sketch in the spec, section "Was der Nutzer sieht"):
  - **Channel row:** voice rows show `FUNK`, then a second badge `E2E` (`.sg-kind.sg-e2e`, patina colour) when `ch.e2e`, the name, and the occupant count right-aligned (`.sg-count`, hidden when 0). Under the row one line per occupant (`.sg-occ`): name in `<bdi>`, `◉` while in `funk.speaking` (only for my channel), `Mikro aus` / `Ton aus` from the voice state, `Schlüssel fehlt` when in `funk.keyMissing`. Occupant lines are visible for every voice channel, to every member.
  - **Click on a voice row:** if I am already in that channel → nothing; if `audio.meshConnected` → `Modal` "Du bist in einem Mesh-Raum. Raum verlassen und Funk-Kanal betreten?" with the primary button `Verlassen und betreten` (calls `leaveMesh()`, then joins) and `Abbrechen`; otherwise join directly. Text/forum rows keep today's selection behaviour.
  - **Context menu / `⋯`:** for voice channels, users with `MANAGE_VOICE_ENCRYPTION` get `Verschlüsselten Modus einschalten` / `… ausschalten` (a `checked` item), sending `set_voice_encryption`. This item is offered even without `canManage`; non-managers with the right see only this item.
  - **`FunkBar`** (rendered in `ServerShell` below the content, on every tab including Mesh, while `funk` is non-null): `Im Funk: <Kanal> · <Servername> · UDP|Rückfall|Verbinde…|Unterbrochen`, buttons `Mikro stumm` (toggle), `Ton aus` (toggle), a hold-to-talk button `Sprechen` (pointer down/up = `pttDown`/`pttUp`, shows the active state), `Verlassen` (`.btn.sg-danger` is **not** used here; leaving is not destructive — plain `.btn`). Below it, when applicable: `Leitung reicht nicht, Stimmen setzen aus.` (`.sg-notice.warn`) and the mode notices (`.sg-notice`, each dismissable).
  - After a successful join: `audio.pushSettings()`, `sg_voice_set_state` with the current mute/deaf state; every later mute/deaf toggle sends `sg_voice_set_state` again.
  - If the app's mic mode is open mic: once per join show `Im Server-Funk wird nur mit Sprechtaste gesendet.` in the bar.
  - Starting a mesh connection (existing start screen) while in Funk: the existing connect error path shows `errorText("funk-active")`; add a `Modal` on the mesh "Beitreten" action mirroring the one above ("Du bist in einem Funk-Kanal. Funk verlassen und Raum betreten?").
  - `App.tsx`: build the `audio` prop from existing state (`connected`, `onDisconnect`, `micMuted`, `toggleMic`, deaf state, `pttDown`/`pttUp`, the function that pushes settings after connect); `onFunkChange` drives `emitTo("overlay","overlay-update",…)` with the Funk channel name and `control_state` (`connected: true`, `channel`) while in Funk. The global `"ptt"` listener already calls `set_transmit` and needs no change beyond not being gated on mesh `connected`.
  - `ServerView`'s `COMING.voice` placeholder text is removed.
- No Discord look: no avatars, no speech bubbles, no `#`; outlined rows, mono for technical bits.

- [ ] **Step 1:** Add vitest cases for any new pure helper introduced here (e.g. `funkStatusLabel(funk): string` → `"UDP" | "Rückfall" | "Verbinde…" | "Unterbrochen"`, `voiceMenuItems(perms, ch)`), put them in `src/lib/singularity.ts` + test. `pnpm test` — FAIL.
- [ ] **Step 2:** Implement components and wiring.
- [ ] **Step 3:** `pnpm test`, `pnpm build` — PASS.
- [ ] **Step 4: Browser check with mocked IPC** (as in part 1; `pnpm dev` is broken on main, use a throwaway vite config with `optimizeDeps.esbuildOptions.target = "esnext"` outside the repo tree and delete it afterwards). Screenshot and inspect at least: empty voice channel; channel with three occupants, one speaking, one muted, one "Schlüssel fehlt"; `E2E` badge; FunkBar in states joining / UDP / Rückfall / Unterbrochen; loss warning; mode notice; both confirmation modals; member without rights (no `⋯` except the encryption item when granted); a hostile occupant name (`<img src=x onerror=…>`) rendered as text; server mode OFF unchanged. Record the list of screenshots in the task report.
- [ ] **Step 5:** Commit `feat(app): Funk channels in the server view`.

---

### Task 15: Deployment files and documentation

**Files:**
- Modify: `deploy/singularity/docker-compose.yml`, `docker-compose.proxy.yml`, `.env.example`, `deploy/singularity/README.md`, `README.md`, `CHANGELOG.md`, `CLAUDE.md`, `server/singularity/Cargo.toml` (description comment), `.github/workflows/test.yml` only if a path filter needs it

**Content (German for user-facing files):**
- `docker-compose.proxy.yml`: the `singularity` service publishes `"${VOICE_PUBLIC_PORT:-8443}:8443/udp"`; comment: UDP never passes the reverse proxy.
- `.env.example` + README env table: `VOICE_PORT` (Standard: wie `PORT`), `VOICE_PUBLIC_PORT` (Standard: wie `VOICE_PORT`; setzen, wenn der Port außen anders heißt), `VOICE_CHANNEL_MAX` (Standard 100, 2–1000).
- `deploy/singularity/README.md`, new section **Funk**: UDP port must be reachable directly, firewall/NAT note, fallback over the WebSocket when UDP is blocked (works, with more delay); the two modes in plain words; the known limits from the spec (operator can switch the mode off — visible to all; ghost member; metadata visible; forged speaker by a channel member colluding with the server; operator can withhold keys); bandwidth table from the spec; a placeholder heading `### Gemessene Last` that Task 16 fills.
- `README.md`: Singularity paragraph — Funk is there; default mode is listenable by the operator; per channel an encrypted mode in which the server cannot listen.
- `CHANGELOG.md` under `## Unveröffentlicht`: replace the sentence "Funk wird Ende-zu-Ende verschlüsselt; …" of the part-1 entry and add a `### Neu` entry for Funk: entering channels, PTT only, the two modes, UDP with fallback, breaking note "Singularity-Protokoll 2: Server und Client gemeinsam aktualisieren".
- `CLAUDE.md`: `SINGULARITY_PROTOCOL_VERSION` 2; new modules (`voice.rs`, `voice_udp.rs`, client `voice/`, `kem.rs`, `funk.rs`, `sg-load`); gotchas: UDP port not through proxies, address validation rule, "never accept a server secret in E2E mode", PTT-only in Funk, `MSYS_NO_PATHCONV` must be unset for `e2e/*.sh`; updated test counts (read them from a `bash e2e/test-all.sh` run).

- [ ] **Step 1:** Make the edits.
- [ ] **Step 2:** `grep -rn "Ende-zu-Ende" README.md CHANGELOG.md deploy/singularity apps/companion/src/singularity` — every hit about Funk is qualified ("pro Kanal schaltbar" or similar); none claims it for text.
- [ ] **Step 3:** `bash e2e/test-all.sh` — `RESULT: all stages passed`; `bash e2e/singularity.sh` — PASS.
- [ ] **Step 4:** Commit `docs(singularity): Funk, voice modes, UDP port` (commit `CLAUDE.md` separately if the working tree holds unrelated user edits to it — check `git diff CLAUDE.md` first and ask the controller).

---

### Task 16: Deployment to LXC 115 and load measurement (controller, not a subagent)

Operational task. Every step that touches production outside LXC 115 is announced to the user first and waits for their word.

- [ ] **Step 1:** Push the branch, confirm the Windows and Linux CI builds are green; download the Windows artifacts to `test-build/<version>-funk/`.
- [ ] **Step 2: Announce and wait:** (a) UDP DNAT on the Proxmox host `ve.raumdock.org` → `10.10.10.115:<VOICE_PORT>` (`iptables -t nat -A PREROUTING … -p udp --dport <port> -j DNAT`, persisted in `/etc/iptables/rules.v4`, backup of the file first); (b) restart of the Singularity server on LXC 115 with the new image (owner and members stay; the DB migrates to schema 2; back up the data volume first); (c) a temporary LXC on the same host for the load run.
- [ ] **Step 3:** Build and deploy the image to LXC 115 as in part 1; set `VOICE_PUBLIC_PORT`; publish the UDP port in `/opt/singularity/docker-compose.yml`; verify `healthz`, the server id is unchanged, and a 4-participant `sg-load` run from the dev machine over the internet passes with `udp == 4` (and once with `--no-udp`).
- [ ] **Step 4:** In the temporary LXC: `sg-load --count 100 --secs 300` in standard mode and again in E2E mode against `10.10.10.115`; record `docker stats` CPU/memory of the server, packets/s and Mbit/s (`sar -n DEV 1` or `/proc/net/dev` deltas). Pass = exit 0 in both modes.
- [ ] **Step 5:** If it fails: profile, improve the server (first candidate: `sendmmsg` batching in the tick), repeat. This is a fix loop on the branch with review, not a silent change. If LXC 115 cannot carry it after that, state the measured limit and the hardware that would.
- [ ] **Step 6:** Write the numbers into `deploy/singularity/README.md` under `### Gemessene Last` (hardware, both modes, CPU, pps, Mbit/s, delivery, p99), commit, remove the temporary LXC, report to the user.
- [ ] **Step 7:** Manual click checklist for the user (two people, Windows build): join a channel, PTT both ways, mute/deaf shown on the other side, switch channel, E2E on/off with notices, "Schlüssel fehlt" never sticks, leave mesh ↔ Funk prompts, unplug network for 5 s (interruption and recovery), fallback on a network without UDP if available, overlay shows the Funk channel, Stream Deck mute works.
