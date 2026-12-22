# Channel Talk Keys + Talk-to-all Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Hold a key (or an on-screen button) to talk into another channel or to everyone, without leaving the home channel and without the home channel hearing it.

**Architecture:** Every audio frame carries a small target header in front of the Opus bytes, inside the sealed part. The encode thread prepends it (so the target is fixed at encode time and the seal task stays untouched); the receiver unseals first, then decides per packet from the header. The webview owns the talk logic (mute lock, which keys are held) and pushes the resulting target to the engine; the Tauri shell only reports key edges.

**Tech Stack:** Rust (tokio, webrtc-rs, sha2), Tauri v2, React + TypeScript, vitest.

**Spec:** `docs/superpowers/specs/2026-11-23-channel-talk-hotkeys-design.md` — executors read it in full; this plan does not repeat its behaviour tables.

## Global Constraints

- Code, comments, commit messages: **English**. UI strings, `CHANGELOG.md`, `README.md`: **German**.
- `PROTOCOL_VERSION` 2 → 3. No compatibility path, no `#[serde(default)]`, no fallback parser for header-less frames.
- Encode once, seal once: no second encoder, no per-target sealing.
- `KDF_LABEL`, `AUDIO_RAW = 0`, `AUDIO_SEALED = 1` stay untouched. The header sits *behind* those tags: `AUDIO_SEALED ‖ gen ‖ seal(header ‖ opus)` and `AUDIO_RAW ‖ header ‖ opus`.
- Serverless 1:1 mode keeps its wire format: no header there.
- Mic mute blocks every talk key. Channel and all keys are hold-only, never latched.
- At most 16 talk keys (`MAX_TALK_KEYS`), at most 8 target tags per packet (`MAX_TARGET_TAGS`).
- Global hotkeys are Windows-only; every platform gets the on-screen hold buttons.
- Rust never runs on the local Windows cargo. Use the test-runner image:
  ```sh
  export MSYS_NO_PATHCONV=1
  docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test cargo test --workspace
  docker run --rm -v "$PWD:/work" -v subraum-target-tauri:/target -w /work/apps/companion/src-tauri subraum-test cargo test
  ```
  (Image missing: `docker build -t subraum-test -f e2e/Dockerfile.test e2e`.)
- `cargo clippy --all-targets -- -D warnings` stays clean in both cargo roots. Frontend check: `cd apps/companion && pnpm build && pnpm test`.
- `#[cfg(windows)]` code does not compile in Docker. Keep the Windows glue in `handle_raw` to calls into platform-free functions that *are* tested; the glue itself is compiled by `build-companion.yml` and tried by Torsten on a Windows build.
- One commit per task, no push. Commits end with `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>`.
- CHANGELOG/README/CLAUDE.md text is written once, in Task 8.

## Decisions this plan adds to the spec

| Topic | Decision |
| --- | --- |
| Where the header is built | New pure module `apps/companion-core/src/target.rs`; prepended in `audio::encode_loop` via a shared prefix. |
| Key for the own home channel | Not folded into `HOME`. It sends the channel's tag; home members match the tag and hear it. Same audible result, no special case. |
| More than 8 targets held | Sorted, deduped, truncated to 8. |
| Marker precedence at the receiver | `HOME` and same channel → `Home`; else own tag present → `Channel`; else `ALL` → `All` (changed during execution, see ledger). The UI shows a marker only for a peer outside my channel. |
| When the marker goes out | `ServerMsg::Ptt { active: false }` clears it at once; without that, 1500 ms without a played packet (`HEARD_IDLE`). |
| Talk-key identifier | `"all"`, or `"c:" + canonical channel name`. The prefix keeps a channel literally named "all" apart. |
| Who checks collisions | The webview (it owns every binding in `localStorage`), in a pure helper; afterwards it re-pushes all bindings to the shell. |
| Context menu | Only where global hotkeys exist (Windows). Elsewhere its one remaining entry would duplicate the "×". |
| `e2e/run.sh` | Not extended. |

## Review Focus

1. **A talk key is held while its binding is removed or re-assigned** (collision steal, "Sprechtaste entfernen"). The key-up will never match again; without a release the target stays live — a stuck "an alle". Expected: the shell emits a release for every dropped id that was active. Test `replacing_keys_releases_dropped_active_ids`, Task 5.
2. **Mute pressed while a channel key or chip button is held, then unmute with the key still down.** Expected: silent until the key is pressed again. Test `mute_clears_every_hold`, Task 6.
3. **Pointer leaves the chip, touch is cancelled, or the window loses focus while a chip hold button is down.** Expected: release. Test `blur_releases_chip_holds_but_not_keys`, Task 6; the event wiring is read in Task 7.
4. **Disconnect (or signaling loss + re-join) while a key is held.** Expected: the new session does not start out transmitting to a target. Test `reset_clears_every_hold`, Task 6, and `set_talk_targets` on connect in Task 7.
5. **A packet whose header promises more tags than the payload holds, or a header with no Opus bytes after it.** Expected: dropped, no panic, nothing reaches the decoder. Tests `parse_rejects_truncated_tag_list` and `parse_rejects_header_without_audio`, Task 1.

---

### Task 1: Target header (pure)

**Files:**
- Create: `apps/companion-core/src/target.rs`
- Modify: `apps/companion-core/src/lib.rs` (add `pub mod target;`)

**Interfaces:**
- Produces:
  ```rust
  pub const MAX_TARGET_TAGS: usize = 8;
  pub type Tag = [u8; 4];
  /// First 4 bytes of SHA-256 over the canonical channel name.
  pub fn channel_tag(canon: &str) -> Tag;

  /// Where I am sending. `channels` holds canonical names.
  #[derive(Debug, Clone, Default, PartialEq, Eq)]
  pub struct TxTarget { pub home: bool, pub all: bool, pub channels: Vec<String> }
  impl TxTarget {
      pub fn is_empty(&self) -> bool;
      /// Wire header; `None` when the target is empty (nothing is sent).
      pub fn header(&self) -> Option<Vec<u8>>;
  }

  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct Header { pub home: bool, pub all: bool, pub tags: Vec<Tag> }
  /// Split a decrypted payload into header + Opus bytes.
  pub fn parse(payload: &[u8]) -> Option<(Header, &[u8])>;

  #[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
  #[serde(rename_all = "lowercase")]
  pub enum Heard { Home, Channel, All }
  /// Play or drop. `same_channel` = the sender stands on my channel.
  pub fn decide(h: &Header, same_channel: bool, my_tag: Tag) -> Option<Heard>;
  ```
- Byte 0: bit 0 = HOME, bit 1 = ALL, bits 2–5 = tag count n, bits 6–7 must be 0. Then n × 4 bytes.

- [ ] **Step 1: Write the failing tests** in `target.rs`'s `#[cfg(test)] mod tests`

```rust
#[test] fn tag_is_first_four_bytes_of_sha256() {
    use sha2::{Digest, Sha256};
    assert_eq!(channel_tag("alpha"), Sha256::digest(b"alpha")[..4]);
    assert_ne!(channel_tag("alpha"), channel_tag("bravo"));
}
#[test] fn home_only_header_is_one_byte() {
    let t = TxTarget { home: true, ..Default::default() };
    assert_eq!(t.header().unwrap(), vec![0b0000_0001]);
}
#[test] fn one_channel_header_is_five_bytes() {
    let t = TxTarget { channels: vec!["alpha".into()], ..Default::default() };
    let h = t.header().unwrap();
    assert_eq!(h.len(), 5);
    assert_eq!(h[0], 1 << 2);
    assert_eq!(h[1..], channel_tag("alpha"));
}
#[test] fn empty_target_has_no_header() {
    assert!(TxTarget::default().is_empty());
    assert!(TxTarget::default().header().is_none());
}
#[test] fn channels_are_sorted_deduped_and_capped_at_eight() {
    let mut names: Vec<String> = (0..12).map(|i| format!("c{i:02}")).collect();
    names.push("c00".into());
    let h = TxTarget { channels: names, ..Default::default() }.header().unwrap();
    assert_eq!(h[0] >> 2, 8);
    assert_eq!(h.len(), 1 + 8 * 4);
    assert_eq!(h[1..5], channel_tag("c00"));
}
#[test] fn parse_round_trips_and_returns_the_audio() {
    let t = TxTarget { home: true, all: true, channels: vec!["alpha".into()] };
    let mut wire = t.header().unwrap();
    wire.extend_from_slice(b"opus");
    let (h, audio) = parse(&wire).unwrap();
    assert_eq!(h, Header { home: true, all: true, tags: vec![channel_tag("alpha")] });
    assert_eq!(audio, b"opus");
}
#[test] fn parse_rejects_empty_target() { assert!(parse(&[0, 1, 2, 3]).is_none()); }
#[test] fn parse_rejects_unknown_bits() {
    assert!(parse(&[0b0100_0001, 9]).is_none());
    assert!(parse(&[0b1000_0001, 9]).is_none());
}
#[test] fn parse_rejects_more_than_eight_tags() {
    let mut w = vec![9 << 2]; w.extend_from_slice(&[0; 40]);
    assert!(parse(&w).is_none());
}
#[test] fn parse_rejects_truncated_tag_list() {
    assert!(parse(&[2 << 2, 1, 2, 3, 4, 5, 6]).is_none());
    assert!(parse(&[]).is_none());
}
#[test] fn parse_rejects_header_without_audio() {
    assert!(parse(&[0b0000_0001]).is_none());
    let mut w = vec![1 << 2]; w.extend_from_slice(&channel_tag("a"));
    assert!(parse(&w).is_none());
}
#[test] fn decide_covers_the_spec_table() {
    let mine = channel_tag("alpha");
    let h = |home, all, tags: &[&str]| Header { home, all, tags: tags.iter().map(|t| channel_tag(t)).collect() };
    assert_eq!(decide(&h(true, false, &[]), true, mine), Some(Heard::Home));
    assert_eq!(decide(&h(true, false, &[]), false, mine), None);
    assert_eq!(decide(&h(false, false, &["alpha"]), false, mine), Some(Heard::Channel));
    assert_eq!(decide(&h(false, false, &["bravo"]), true, mine), None, "home must not hear a targeted call");
    assert_eq!(decide(&h(false, false, &["bravo", "alpha"]), false, mine), Some(Heard::Channel));
    assert_eq!(decide(&h(true, false, &["bravo"]), true, mine), Some(Heard::Home));
    assert_eq!(decide(&h(false, true, &[]), false, mine), Some(Heard::All));
    assert_eq!(decide(&h(true, true, &[]), true, mine), Some(Heard::Home));
    assert_eq!(decide(&h(false, false, &["alpha"]), true, mine), Some(Heard::Channel));
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test cargo test -p companion-core target::`
Expected: compile error, `target` items not found.

- [ ] **Step 3: Implement the interface above in `target.rs`** and add `pub mod target;` to `lib.rs`. `sha2` is already a dependency.

- [ ] **Step 4: Run to verify they pass**

Run: same command. Expected: 12 passed.

- [ ] **Step 5: Commit**

```bash
git add apps/companion-core/src/target.rs apps/companion-core/src/lib.rs
git commit -m "feat(core): add the audio target header codec"
```

---

### Task 2: Encode loop takes a frame prefix instead of a transmit flag

No wire change yet: the engine uses an empty prefix.

**Files:**
- Modify: `apps/companion-core/src/audio.rs:675-773` (`encode_loop`), tests at `:1371` (`flag`) and `:1458-1545`
- Modify: `apps/companion-core/src/lib.rs:691,720-740` (`setup_audio`), `:824`, `:1321-1339`
- Modify: `apps/companion-core/src/serverless.rs:88,200-280,347,387`

**Interfaces:**
- Produces, in `audio.rs`:
  ```rust
  /// `None` = not transmitting. `Some(prefix)` = transmit; every encoded
  /// frame is sent as `prefix ‖ opus`. Read once per 20 ms frame.
  pub type TxPrefix = Arc<Mutex<Option<Bytes>>>;
  ```
  `encode_loop`'s third parameter becomes `tx: TxPrefix`. `setup_audio` returns it in place of the `Arc<AtomicBool>`.
- "Transmitting" everywhere that read the bool is now `tx.lock().unwrap().is_some()`.

- [ ] **Step 1: Write the failing test** in `audio.rs` tests, next to `encode_loop_sends_only_while_transmitting_and_not_monitoring`

```rust
/// The prefix in force when a frame is encoded travels with that frame.
#[test]
fn encode_loop_prepends_the_prefix_snapshotted_per_frame() {
    // Same rig as the neighbouring test, tone in `cap`, tx = Some(b"\x01").
    // Collect ~0.5 s, then switch tx to Some(b"\x04abcd"), feed 0.5 s more.
    // Every received frame starts with one of the two prefixes, is longer
    // than its prefix, and no \x01 frame arrives after the first \x04 frame.
}
```

Adapt the existing two tests: `flag(true)` for the transmit argument becomes `Arc::new(Mutex::new(Some(Bytes::new())))`, `flag(false)` becomes `None`.

- [ ] **Step 2: Run to verify it fails**

Run: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test cargo test -p companion-core audio::`
Expected: compile error on the `encode_loop` argument type.

- [ ] **Step 3: Change `encode_loop`.** Snapshot `tx` once per frame where `transmit.load` is read today (`audio.rs:752`); on `Some(prefix)` send `prefix ‖ encoded[..n]` as one `Bytes`.

- [ ] **Step 4: Adapt the callers.** `setup_audio` creates and returns the `TxPrefix`. In `lib.rs` the `ToggleTx`/`SetTx` arms and every `transmit.load(..)` use `Some(Bytes::new())` / `None` for now. `serverless.rs` does the same permanently (its `transmit` field becomes a `TxPrefix`; on = `Some(Bytes::new())`).

- [ ] **Step 5: Run the workspace tests**

Run: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test cargo test --workspace`
Expected: all pass, including `transmit_toggles_are_idempotent_and_reported` in serverless.

- [ ] **Step 6: Commit**

```bash
git add apps/companion-core/src
git commit -m "refactor(core): gate the encoder with a frame prefix instead of a flag"
```

---

### Task 3: Send a target, gate on it at the receiver, protocol 3

**Files:**
- Modify: `crates/protocol/src/lib.rs:20-27` (constant + history comment), `:279` (test)
- Modify: `apps/companion-core/src/lib.rs` — `ChanState` (`:451-505`), `Cmd` (`:521`), `Engine` (`:577-583`), engine loop (`:1321-1339`), stub-engine test (`:2094`)
- Modify: `apps/companion-core/src/mesh.rs:762-779` (`read_track`)
- Modify: `docs/ARCHITECTURE.md:163` (`"proto": 3`)

**Interfaces:**
- Consumes: `target::{TxTarget, Header, Heard, parse, decide, channel_tag}`, `audio::TxPrefix`.
- Produces:
  ```rust
  // lib.rs
  impl ChanState {
      /// Play this packet from `peer`? Combines `hears(peer)` with my tag.
      pub fn admit(&self, peer: &str, h: &target::Header) -> Option<target::Heard>;
  }
  impl Engine {
      /// Channel/all part of the talk target; `channels` are display or
      /// canonical names (canonicalized here). `set_transmit` keeps owning `home`.
      pub fn set_talk_targets(&self, all: bool, channels: Vec<String>);
  }
  // mesh.rs — pure, so the gate is testable without a TrackRemote
  pub(crate) fn admit_payload(chan: &ChanState, room: &RoomAudio, peer: &str, payload: &[u8])
      -> Option<(target::Heard, Bytes)>;
  ```
- `PROTOCOL_VERSION = 3`; history line: `3: 0.5.0 — every audio frame carries a target header (home / all / channel tags) in front of the Opus bytes.`

- [ ] **Step 1: Write the failing tests**

In `mesh.rs` tests (build a keyed `RoomAudio` pair the way `crypto.rs:677-688` does):

```rust
fn frame(room: &RoomAudio, sender: &str, t: &TxTarget) -> Vec<u8> {
    let mut p = t.header().unwrap(); p.extend_from_slice(b"opus");
    room.seal_outbound(sender, &p).unwrap()
}
#[test] fn targeted_frame_is_played_by_the_target_and_not_by_home() {
    // sender "p" announced "Alpha"; receiver A is on "Alpha", receiver B on "Bravo".
    let t = TxTarget { channels: vec!["bravo".into()], ..Default::default() };
    let wire = frame(&tx_room, "p", &t);
    assert!(admit_payload(&chan_alpha, &rx_room, "p", &wire).is_none());
    let (heard, opus) = admit_payload(&chan_bravo, &rx_room, "p", &wire).unwrap();
    assert_eq!(heard, Heard::Channel);
    assert_eq!(&opus[..], b"opus");
}
#[test] fn all_frame_is_played_on_every_channel() { /* Heard::All on chan_bravo, Heard::All on a third channel */ }
#[test] fn home_frame_keeps_the_old_rule() { /* Some(Home) on chan_alpha, None on chan_bravo */ }
#[test] fn headerless_payload_is_dropped() {
    let wire = tx_room.seal_outbound("p", b"").unwrap();
    assert!(admit_payload(&chan_alpha, &rx_room, "p", &wire).is_none());
}
#[test] fn raw_prekey_frame_carries_the_header_too() {
    // un-keyed RoomAudio on both sides: AUDIO_RAW ‖ header ‖ opus is admitted
    // and the header is stripped before the decoder.
}
```

In `lib.rs` tests:

```rust
#[test] fn admit_uses_my_current_channel_tag() {
    let c = ChanState::new();
    c.set_mine("  BRAVO ".into());
    let h = target::Header { home: false, all: false, tags: vec![target::channel_tag("bravo")] };
    assert_eq!(c.admit("p", &h), Some(target::Heard::Channel));
    c.set_mine("Charlie".into());
    assert_eq!(c.admit("p", &h), None);
}
```

In `crates/protocol`: change the pinned assertion to `assert_eq!(PROTOCOL_VERSION, 3);`.

- [ ] **Step 2: Run to verify they fail**

Run: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test cargo test --workspace`
Expected: compile errors for `admit`, `admit_payload`; protocol assertion fails.

- [ ] **Step 3: Implement the receive side.** `ChanState::admit` (cache my tag when `set_mine` runs, not per packet). `admit_payload` = `open_inbound` → `target::parse` → `chan.admit`; `read_track` calls it and forwards the Opus bytes. The `chan.hears` check in front of the unseal goes away — the decision needs the decrypted header.

- [ ] **Step 4: Implement the send side.** The engine loop holds one `TxTarget`. `Cmd::ToggleTx`/`SetTx` change `home`; new `Cmd::SetTalkTargets { all, channels }` replaces the rest (names through `canon_channel`, empties dropped). After any change: write `target.header().map(Bytes::from)` into the `TxPrefix`; on the empty ↔ non-empty edge do what the `SetTx` arm does today (`ClientMsg::Ptt`, own click on onset, `UiEvent::Status`, `emit_roster`). A change that keeps the target non-empty sends nothing to the server.

- [ ] **Step 5: Bump `PROTOCOL_VERSION` to 3** with the history line, and `docs/ARCHITECTURE.md:163`.

- [ ] **Step 6: Run the workspace tests and clippy**

Run: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test sh -c "cargo clippy --all-targets -- -D warnings && cargo test --workspace"`
Expected: clean, all pass.

- [ ] **Step 7: Commit**

```bash
git add crates/protocol apps/companion-core docs/ARCHITECTURE.md
git commit -m "feat(protocol)!: target header on every audio frame, protocol 3"
```

---

### Task 4: Receiver signal — marker and radio click from packets

**Files:**
- Modify: `apps/companion-core/src/mesh.rs` (`read_track` + its spawn at `:405-415`)
- Modify: `apps/companion-core/src/lib.rs` — `Participant` (`:35`), `MeshEvent` (`:96`), `Member` (`:744`), `emit_roster` (`:781`), `ServerMsg::Ptt` arm (`:1156-1163`), mesh-event match

**Interfaces:**
- Consumes: `admit_payload`, `target::Heard`.
- Produces:
  ```rust
  pub(crate) const HEARD_IDLE: Duration = Duration::from_millis(1500);
  // MeshEvent
  Heard { peer: String, kind: Option<target::Heard> },
  // Participant — serialized "home" | "channel" | "all" | null
  pub heard: Option<target::Heard>,
  // mesh.rs — the per-track state machine, pure
  pub(crate) struct HeardTracker { /* last kind */ }
  impl HeardTracker {
      /// A packet was played. Returns the event to send when the kind changed.
      pub(crate) fn played(&mut self, kind: target::Heard) -> Option<Option<target::Heard>>;
      /// `HEARD_IDLE` passed without a played packet.
      pub(crate) fn idle(&mut self) -> Option<Option<target::Heard>>;
  }
  ```

- [ ] **Step 1: Write the failing tests**

```rust
// mesh.rs
#[test] fn tracker_reports_changes_only() {
    let mut t = HeardTracker::default();
    assert_eq!(t.played(Heard::All), Some(Some(Heard::All)));
    assert_eq!(t.played(Heard::All), None);
    assert_eq!(t.played(Heard::Home), Some(Some(Heard::Home)));
    assert_eq!(t.idle(), Some(None));
    assert_eq!(t.idle(), None);
}
// lib.rs
#[test] fn participant_serializes_heard_lowercase() {
    // Participant { heard: Some(Heard::Channel), .. } → json["heard"] == "channel";
    // heard: None → json["heard"].is_null()
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test cargo test -p companion-core`
Expected: `HeardTracker` / `heard` not found.

- [ ] **Step 3: Implement.** `read_track` gets the mesh's `events` sender and a `HeardTracker`; while the tracker holds a kind it reads with `tokio::time::timeout(HEARD_IDLE, track.read_rtp())` and calls `idle()` on timeout. Dropped packets (other channel, bad header) do not count as played. Engine loop: on `MeshEvent::Heard` set `Member.heard`, click on `None → Some`, `emit_roster`. `ServerMsg::Ptt` no longer clicks; on `active: false` it also clears `Member.heard`. Own row: `heard: None`. Peer leaving clears with the member.

- [ ] **Step 4: Run tests and clippy**

Run: `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test sh -c "cargo clippy --all-targets -- -D warnings && cargo test --workspace"`
Expected: clean, all pass.

- [ ] **Step 5: Commit**

```bash
git add apps/companion-core
git commit -m "feat(core): report who is heard and how, click on audible onset"
```

---

### Task 5: Tauri shell — talk keys and the target command

**Files:**
- Modify: `apps/companion/src-tauri/src/lib.rs` — statics near `:85-105`, `handle_raw` (`:208-296`), commands near `:735-770` and `:989`, `generate_handler!` (`:1428`), tests module (`:1730+`)

**Interfaces:**
- Consumes: `Engine::set_talk_targets(all: bool, channels: Vec<String>)`; existing `Mods`, `parse_binding`, `build_combo`, `mods_ok`, `binding_code`, `valid_channel`.
- Produces — commands:
  ```rust
  #[tauri::command] fn set_talk_keys(keys: Vec<TalkKeyIn>);          // replaces the whole list
  #[tauri::command] fn start_talk_capture(id: String);
  #[tauri::command] fn cancel_talk_capture();
  #[tauri::command] fn set_talk_targets(state: State<AppState>, all: bool, channels: Vec<String>);
  #[tauri::command] fn has_global_hotkeys() -> bool;                 // cfg!(windows)
  #[derive(serde::Deserialize)] struct TalkKeyIn { id: String, code: String }
  ```
  Events: `"talk-bound"` `{ id: string, code: string | null }` (`null` = cancelled with Esc), `"talk-key"` `{ id: string, down: boolean }`.
- Produces — pure helpers (platform-free, unit-tested):
  ```rust
  const MAX_TALK_KEYS: usize = 16;
  struct TalkKey { id: String, code: String, base_down: bool, active: bool }
  /// "all" or "c:<1..=MAX_CHANNEL_LEN chars, no control chars>".
  fn valid_talk_id(id: &str) -> bool;
  /// Validate + cap the list from the webview.
  fn clean_talk_keys(keys: Vec<TalkKeyIn>) -> Vec<TalkKey>;
  /// Swap the list; returns ids that were active and are gone or re-coded.
  fn replace_talk_keys(cur: &mut Vec<TalkKey>, next: Vec<TalkKey>) -> Vec<String>;
  /// One raw edge. Returns (id, now_active) for every key whose state flipped.
  /// Active = base key down AND required modifiers held; recomputed on every
  /// edge so releasing a modifier releases the key.
  fn talk_edges(keys: &mut [TalkKey], code: &str, down: bool, held: Mods) -> Vec<(String, bool)>;
  ```
- `set_talk_targets` validates: at most `MAX_TARGET_TAGS` (8) names, each `valid_channel` after trim; invalid input drops the whole call. No-op in serverless mode.

- [ ] **Step 1: Write the failing tests** (tests module, beside `ptt_bindings_default_rebind_clear_and_capture_arming`)

```rust
fn k(id: &str, code: &str) -> TalkKeyIn { TalkKeyIn { id: id.into(), code: code.into() } }
const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };

#[test] fn talk_id_shapes() {
    assert!(valid_talk_id("all"));
    assert!(valid_talk_id("c:alpha"));
    assert!(valid_talk_id("c:all"));
    for bad in ["", "alpha", "c:", "ALL", "c:\u{7}x"] { assert!(!valid_talk_id(bad), "{bad}"); }
    assert!(!valid_talk_id(&format!("c:{}", "x".repeat(companion_core::MAX_CHANNEL_LEN + 1))));
}
#[test] fn clean_drops_invalid_entries_and_caps_at_sixteen() {
    let mut v: Vec<TalkKeyIn> = (0..20).map(|i| k(&format!("c:ch{i}"), &format!("F{i}"))).collect();
    v.push(k("bogus", "F1")); v.push(k("all", ""));
    assert_eq!(clean_talk_keys(v).len(), 16);
}
#[test] fn edges_fire_on_change_only() {
    let mut keys = clean_talk_keys(vec![k("all", "F9"), k("c:alpha", "F5")]);
    assert_eq!(talk_edges(&mut keys, "F9", true, NONE), vec![("all".to_string(), true)]);
    assert_eq!(talk_edges(&mut keys, "F9", true, NONE), vec![], "auto-repeat");
    assert_eq!(talk_edges(&mut keys, "KeyX", true, NONE), vec![]);
    assert_eq!(talk_edges(&mut keys, "F9", false, NONE), vec![("all".to_string(), false)]);
}
#[test] fn two_keys_held_together_are_both_active() { /* F9 down, F5 down → two true edges, none false */ }
#[test] fn chord_needs_its_modifier_and_drops_when_it_is_released() {
    let mut keys = clean_talk_keys(vec![k("c:alpha", "Ctrl+F5")]);
    let ctrl = Mods { ctrl: true, ..NONE };
    assert_eq!(talk_edges(&mut keys, "F5", true, NONE), vec![]);
    assert_eq!(talk_edges(&mut keys, "ControlLeft", true, ctrl), vec![("c:alpha".to_string(), true)]);
    assert_eq!(talk_edges(&mut keys, "ControlLeft", false, NONE), vec![("c:alpha".to_string(), false)]);
}
#[test] fn replacing_keys_releases_dropped_active_ids() {
    let mut keys = clean_talk_keys(vec![k("all", "F9"), k("c:alpha", "F5")]);
    talk_edges(&mut keys, "F9", true, NONE);
    talk_edges(&mut keys, "F5", true, NONE);
    // "all" removed, "c:alpha" moved to another key, both were active
    let gone = replace_talk_keys(&mut keys, clean_talk_keys(vec![k("c:alpha", "F6")]));
    assert_eq!(gone, vec!["all".to_string(), "c:alpha".to_string()]);
    // unchanged binding keeps its held state
    let mut keys = clean_talk_keys(vec![k("all", "F9")]);
    talk_edges(&mut keys, "F9", true, NONE);
    assert!(replace_talk_keys(&mut keys, clean_talk_keys(vec![k("all", "F9"), k("c:b", "F4")])).is_empty());
    assert_eq!(talk_edges(&mut keys, "F9", false, NONE), vec![("all".to_string(), false)]);
}
#[test] fn talk_targets_are_validated() {
    // helper `clean_talk_targets(Vec<String>) -> Option<Vec<String>>`:
    // 8 names ok, 9 → None, a name with a control char → None, names are trimmed.
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `docker run --rm -v "$PWD:/work" -v subraum-target-tauri:/target -w /work/apps/companion/src-tauri subraum-test cargo test`
Expected: compile errors for the new items.

- [ ] **Step 3: Implement the pure helpers and the five commands**; register them in `generate_handler!`. State: `static TALK_KEYS: Mutex<Vec<TalkKey>>`, `static TALK_ANY_BOUND: AtomicBool` (fast path, as `CHAN_ANY_BOUND`), `static TALK_CAPTURE: Mutex<Option<String>>`. `set_talk_keys` emits `talk-key {id, down:false}` for every id `replace_talk_keys` returns.

- [ ] **Step 4: Wire `handle_raw` (Windows glue).** After the channel-capture block: if a talk capture is armed, the first non-modifier press ends it — `"Escape"` emits `talk-bound {id, code: null}`, anything else emits `talk-bound {id, code: build_combo(..)}`; the shell does **not** store the binding (the webview decides about collisions and answers with `set_talk_keys`). After the channel-cycle block: if `TALK_ANY_BOUND`, call `talk_edges` and emit one `talk-key` per result. `#[cfg_attr(not(windows), allow(dead_code))]` on helpers only the glue calls.

- [ ] **Step 5: Run tests and clippy**

Run: `docker run --rm -v "$PWD:/work" -v subraum-target-tauri:/target -w /work/apps/companion/src-tauri subraum-test sh -c "cargo clippy --all-targets -- -D warnings && cargo test"`
Expected: clean, all pass.

- [ ] **Step 6: Commit**

```bash
git add apps/companion/src-tauri/src/lib.rs
git commit -m "feat(tauri): talk keys for channels and talk-to-all"
```

---

### Task 6: Frontend helpers (pure)

**Files:**
- Create: `apps/companion/src/lib/talkkeys.ts`, `apps/companion/src/lib/talkkeys.test.ts`

**Interfaces:**
- Consumes: `canonChannel` from `./channels`.
- Produces:
  ```ts
  export const MAX_TALK_KEYS = 16;
  export const MAX_TARGETS = 8;
  export const TALK_ALL = "all";
  export const talkId = (channel: string) => `c:${canonChannel(channel)}`;
  /** Binding without its modifier prefix: "Ctrl+Shift+F8" → "F8". */
  export function baseOf(code: string): string;

  export type Slot = "ptt" | "ptt2" | "chanPrev" | "chanNext";
  export interface Bindings { ptt: string; ptt2: string; chanPrev: string; chanNext: string; talk: Record<string, string> }
  export type Assign =
    | { ok: true; next: Bindings; stolen: string[] }      // stolen: Slot names or talk ids
    | { ok: false; reason: "ptt" | "limit" };
  /** Assign `code` to a fixed slot or a talk id, applying the collision rules. */
  export function assignBinding(b: Bindings, target: Slot | string, code: string): Assign;
  export function removeTalkKey(b: Bindings, id: string): Bindings;
  export function loadTalkKeys(raw: string | null): Record<string, string>;
  /** German one-liner for the UI, or "" when nothing was stolen. */
  export function stolenNotice(stolen: string[]): string;

  export interface Holds { keys: string[]; chips: string[] }   // talk ids
  export type HoldAction =
    | { t: "key"; id: string; down: boolean }
    | { t: "chip"; id: string; down: boolean }
    | { t: "blur" } | { t: "mute" } | { t: "reset" };
  export function holdReducer(h: Holds, a: HoldAction): Holds;
  /** The engine target for the current holds. Ids of channels that do not
   *  exist in this session are dormant. */
  export function talkTarget(h: Holds, channels: string[], muted: boolean): { all: boolean; channels: string[] };
  ```
- Collision rule: same `baseOf` = collision, whatever the modifiers. Colliding with `ptt` while assigning anything else → `{ ok: false, reason: "ptt" }`. Otherwise the new assignment wins and every other holder of that base is cleared and listed in `stolen`. A 17th talk key → `reason: "limit"` (re-assigning an existing id does not count).

- [ ] **Step 1: Write the failing tests** (`talkkeys.test.ts`)

```ts
const base: Bindings = { ptt: "F8", ptt2: "", chanPrev: "", chanNext: "", talk: {} };

test("baseOf strips modifiers only", () => {
  expect(baseOf("Ctrl+Shift+F8")).toBe("F8");
  expect(baseOf("Mouse:Left")).toBe("Mouse:Left");
  expect(baseOf("")).toBe("");
});
test("talkId is canonical", () => { expect(talkId("  ALPHA ")).toBe("c:alpha"); });
test("a talk key on the PTT base key is refused, modifiers or not", () => {
  expect(assignBinding(base, talkId("Alpha"), "Ctrl+F8")).toEqual({ ok: false, reason: "ptt" });
});
test("a talk key steals from ptt2, the cycle keys and other talk keys", () => {
  const b = { ...base, ptt2: "F5", chanNext: "Shift+F5", talk: { all: "F5", "c:bravo": "F6" } };
  const r = assignBinding(b, talkId("Alpha"), "F5");
  expect(r).toEqual({
    ok: true,
    next: { ptt: "F8", ptt2: "", chanPrev: "", chanNext: "", talk: { "c:bravo": "F6", "c:alpha": "F5" } },
    stolen: ["ptt2", "chanNext", "all"],
  });
});
test("re-binding PTT steals a talk key", () => {
  const r = assignBinding({ ...base, talk: { all: "F9" } }, "ptt", "Alt+F9");
  expect(r).toMatchObject({ ok: true, next: { ptt: "Alt+F9", talk: {} }, stolen: ["all"] });
});
test("ptt2 and cycle keys cannot take the PTT base key", () => {
  expect(assignBinding(base, "ptt2", "F8")).toEqual({ ok: false, reason: "ptt" });
  expect(assignBinding(base, "chanPrev", "Shift+F8")).toEqual({ ok: false, reason: "ptt" });
});
test("re-assigning the same id is not a collision with itself", () => {
  const r = assignBinding({ ...base, talk: { all: "F9" } }, "all", "Ctrl+F9");
  expect(r).toMatchObject({ ok: true, stolen: [] });
});
test("the 17th talk key is refused, re-assigning the 16th is not", () => {
  const talk = Object.fromEntries(Array.from({ length: 16 }, (_, i) => [`c:ch${i}`, `Pad:${i}`]));
  expect(assignBinding({ ...base, talk }, "c:new", "F1")).toEqual({ ok: false, reason: "limit" });
  expect(assignBinding({ ...base, talk }, "c:ch3", "F1").ok).toBe(true);
});
test("loadTalkKeys survives junk", () => {
  expect(loadTalkKeys(null)).toEqual({});
  expect(loadTalkKeys("{nope")).toEqual({});
  expect(loadTalkKeys('{"all":"F9","c:a":7,"x":"F1","c:b":""}')).toEqual({ all: "F9" });
});
test("holds: keys and chips are tracked apart and deduped", () => {
  let h: Holds = { keys: [], chips: [] };
  h = holdReducer(h, { t: "key", id: "all", down: true });
  h = holdReducer(h, { t: "key", id: "all", down: true });
  h = holdReducer(h, { t: "chip", id: "c:alpha", down: true });
  expect(h).toEqual({ keys: ["all"], chips: ["c:alpha"] });
  expect(holdReducer(h, { t: "key", id: "all", down: false }).keys).toEqual([]);
});
test("blur_releases_chip_holds_but_not_keys", () => {
  const h = holdReducer({ keys: ["all"], chips: ["c:alpha"] }, { t: "blur" });
  expect(h).toEqual({ keys: ["all"], chips: [] });
});
test("mute_clears_every_hold", () => {
  expect(holdReducer({ keys: ["all"], chips: ["c:a"] }, { t: "mute" })).toEqual({ keys: [], chips: [] });
});
test("reset_clears_every_hold", () => {
  expect(holdReducer({ keys: ["c:a"], chips: ["all"] }, { t: "reset" })).toEqual({ keys: [], chips: [] });
});
test("talkTarget: union, dormant channels, mute", () => {
  const h: Holds = { keys: ["c:alpha", "c:ghost"], chips: ["c:bravo", "c:alpha"] };
  expect(talkTarget(h, ["Funk 1", "Alpha", "Bravo"], false)).toEqual({ all: false, channels: ["alpha", "bravo"] });
  expect(talkTarget({ keys: ["all"], chips: [] }, ["Funk 1"], false)).toEqual({ all: true, channels: [] });
  expect(talkTarget(h, ["Alpha"], true)).toEqual({ all: false, channels: [] });
});
test("talkTarget caps at eight channels", () => {
  const names = Array.from({ length: 10 }, (_, i) => `ch${i}`);
  expect(talkTarget({ keys: names.map(talkId), chips: [] }, names, false).channels).toHaveLength(8);
});
test("stolenNotice names what lost its key", () => {
  expect(stolenNotice([])).toBe("");
  expect(stolenNotice(["ptt2", "c:bravo"])).toContain("bravo");
});
```

- [ ] **Step 2: Run to verify they fail**

Run: `cd apps/companion && pnpm test -- talkkeys`
Expected: FAIL, module not found.

- [ ] **Step 3: Implement `talkkeys.ts`** to the interface above. `stolen` order: fixed slots in the order `ptt2`, `chanPrev`, `chanNext`, then talk ids in object order.

- [ ] **Step 4: Run to verify they pass**

Run: `cd apps/companion && pnpm test`
Expected: all pass (74 existing + the new file).

- [ ] **Step 5: Commit**

```bash
git add apps/companion/src/lib/talkkeys.ts apps/companion/src/lib/talkkeys.test.ts
git commit -m "feat(app): pure helpers for talk-key bindings and holds"
```

---

### Task 7: Main view — chips, hold buttons, context menu, roster marker

No UI test runner exists for React state; the check is `pnpm build` plus the manual list in Step 7.

**Files:**
- Modify: `apps/companion/src/App.tsx` — participant type (`:85`), binding state (`:366-380`), mute toggle (`:455-458`), PTT/bound listeners (`:626-673`, `:801-808`), rebind helpers (`:876-892`), channel bar (`:1751-1798`), roster row (`:1820-1832`)
- Modify: `apps/companion/src/style.css` (near `.chanchip`, `:219-238`)

**Interfaces:**
- Consumes: everything from `./lib/talkkeys`; commands `set_talk_keys`, `start_talk_capture`, `cancel_talk_capture`, `set_talk_targets`, `has_global_hotkeys`; events `talk-bound`, `talk-key`; `Participant.heard: "home" | "channel" | "all" | null`.
- Storage key: `sa.talkkeys` (JSON, `Record<string, string>`).

- [ ] **Step 1: State and plumbing.** Add `heard` to the participant type. Load `talk` via `loadTalkKeys(localStorage.getItem("sa.talkkeys"))`. One `useReducer(holdReducer)`. An effect on `[holds, sessionChannels, myChannel, micMuted, connected]` calls `invoke("set_talk_targets", talkTarget(...))` — only when the result differs from the last one sent. An effect on `talk` pushes `set_talk_keys` and persists `sa.talkkeys`. Query `has_global_hotkeys` once.

- [ ] **Step 2: Hold sources.** `talk-key` → `dispatch({ t: "key", ... })`. Mute on → `dispatch({ t: "mute" })` beside the existing `set_transmit(false)`. Disconnect and every (re)connect → `dispatch({ t: "reset" })`. `window` `blur` → `dispatch({ t: "blur" })`.

- [ ] **Step 3: One assignment path.** Route every binding change through `assignBinding`: the `ptt-bound` and `chan-bound` listeners, and the new `talk-bound` listener (`code: null` just ends the capture). On `{ ok: false }` restore the previous binding in the shell (`set_ptt_binding` / `set_chan_binding` with the old value) and show the notice; on success apply `next` to state, storage and shell for every slot that changed, and show `stolenNotice(stolen)`. Notices (German), shown in the existing log/notice line:
  - `reason: "ptt"` → `Diese Taste gehört zur Sprechtaste (PTT) und kann nicht doppelt belegt werden.`
  - `reason: "limit"` → `Höchstens 16 Sprechtasten.`

- [ ] **Step 4: Channel bar.** In front of the channel chips a fixed chip `📢 Alle` (plus ` · <pttLabel>` when bound); the chip itself is the hold button. Every channel chip keeps its click-to-switch and gets a small `🎙` hold button and, when bound, ` · <pttLabel>` in its label. Hold buttons use `onPointerDown` (with `setPointerCapture`) / `onPointerUp` / `onPointerCancel` / `onLostPointerCapture` → `dispatch({ t: "chip", id, down })`, are `disabled` while `micMuted`, and suppress the native context menu. A chip whose id is in the current target gets the class `talking`. While capturing, the chip shows `Drücke Taste / Maus / Gamepad…`.

- [ ] **Step 5: Context menu** (only when `has_global_hotkeys`). Right-click on a channel chip or on `📢 Alle` opens a small menu at the pointer: `Sprechtaste zuweisen…` → `start_talk_capture`; `Sprechtaste entfernen` (only when bound) → `removeTalkKey`; `Kanal entfernen` (only for an empty, non-default channel chip) → existing `deleteChannel`. Click elsewhere or Esc closes it; closing during a capture calls `cancel_talk_capture`.

- [ ] **Step 6: Roster marker.** For a row that is not mine and not on my channel: when `p.heard === "channel"` show `➜ an euren Kanal`, when `"all"` show `📢 an alle`, and drop the `offchannel` class for as long as `heard` is set. Same-channel rows are unchanged.

- [ ] **Step 7: CSS + build + manual check**

Add `.chanchip.talking`, `.chantalk` (hold button), `.chanmenu`, `.badge.heard` in the existing chip/badge style.

Run: `cd apps/companion && pnpm build && pnpm test`
Expected: tsc clean (`noUnusedLocals`), vite build ok, tests pass.

Manual, two clients in one room via `pnpm tauri dev` on Linux/macOS or a CI Windows build (record what was and was not tried in the commit body):
  - hold `🎙` on another channel's chip → that channel hears me, my channel does not, my row shows "sendet" for everyone
  - hold `📢 Alle` → everyone hears me, off-channel rows show `📢 an alle`
  - mute while holding → silence; unmute with the button still down → still silent
  - drag the pointer off the button / Alt-Tab → released

- [ ] **Step 8: Commit**

```bash
git add apps/companion/src/App.tsx apps/companion/src/style.css
git commit -m "feat(app): talk into a channel or to everyone from the channel bar"
```

---

### Task 8: Docs and the full suite

**Files:**
- Modify: `CHANGELOG.md` (under `## Unveröffentlicht`), `README.md`, `CLAUDE.md`, `docs/ARCHITECTURE.md`

- [ ] **Step 1: `CHANGELOG.md`** — a `### Neu` block under `## Unveröffentlicht` (German): channel talk keys, talk-to-all, hold buttons on every platform, roster marker; and a note that this release is **Protokoll 3** — older clients are refused and must update, the server is deployed together with it.

- [ ] **Step 2: `README.md`** — a short German section in the channel part: how to assign a talk key (right-click, Windows), the hold buttons, who hears what (the table from the spec), and that channels are a receive filter, not a confidentiality boundary.

- [ ] **Step 3: `CLAUDE.md`** — `PROTOCOL_VERSION` "currently 3"; in the `companion-core` bullet list: `target.rs` (header codec), the header rides inside the sealed payload, the RX gate now runs *after* unsealing, and "target is fixed at encode time via `TxPrefix`". Update the test counts from the suite output.

- [ ] **Step 4: `docs/ARCHITECTURE.md`** — the audio frame layout with the target header, next to the existing sealed-frame description.

- [ ] **Step 5: Run the whole suite**

Run: `bash e2e/test-all.sh`
Expected: all four stages green. Then `bash e2e/run.sh` — the 3-client mesh must still pass audio (it exercises the new header end to end on the home path).

- [ ] **Step 6: Commit**

```bash
git add CHANGELOG.md README.md CLAUDE.md docs/ARCHITECTURE.md
git commit -m "docs: channel talk keys, talk-to-all and protocol 3"
```

## Release note for whoever tags it

Protocol 3 means client release and `subraum-init` deploy go out together; a server still on protocol 2 refuses every new client. Not part of this plan: the Stream Deck / control-API commands for targeted talk (spec: follow-up step).
