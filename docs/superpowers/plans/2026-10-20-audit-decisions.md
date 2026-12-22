# Audit 2026-10-18 — Open Decisions Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close every item in the "Offen" sections of `docs/AUDIT-2026-10-18.md` according to the decisions the user made on 2026-10-20 (all except the Impressum TODO).

**Architecture:** Thirteen independent, small changes across the four Rust layers and the React UI, each a self-contained commit. One protocol change (join secret, backwards compatible via `#[serde(default)]`), one new per-peer datum flowing engine → UI (PQC fingerprint), the rest are local hardening. No change to `KDF_LABEL`, no change to the audio wire format bytes.

**Tech Stack:** Rust (tokio, webrtc-rs, serde, sha2/hex), React + TypeScript (vite), Tauri v2. Tests are `#[cfg(test)]` modules inside the source files; the UI has only `tsc`.

**Spec:** `docs/AUDIT-2026-10-18.md` sections "Offen: Designentscheidungen" and "Offen: Kleinkram", plus the decisions recorded below. Executors read both.

## Decisions (the spec's missing half)

| # | Item | Decision |
| --- | --- | --- |
| 1 | user_id takeover | Random per-member secret in `ClientMsg::Join` (`#[serde(default)]`), supersede only on match, else `Error{code:"id-in-use"}` |
| 2 | Deep-link to arbitrary wss host | UI confirmation panel when the host is not `subraum.cc` / `squadlink.raumdock.org` |
| 3 | Raw-Opus fallback | RAW only until the first key: sender never sends RAW once it has staged a key; receiver rejects RAW once it holds a key |
| 4 | PQC handshake unsigned | Per-peer fingerprint shown in the UI (Safety-Number style, compared out of band) |
| 5 | RoomKey `prev` single slot | Ring: current + 2 previous generations |
| 6 | XFF hop | Last hop |
| 7 | Windows ducking race / Control-API PTT bypass | Fix both; user tests on Windows with `pnpm tauri dev` |
| 8 | Kleinkram | All six code items; the Impressum TODO stays |

## Global Constraints

- Code, comments, commit messages: **English**. UI strings, CHANGELOG, README: **German**.
- `KDF_LABEL = b"rdoc-squadlink-pqc-v1"` is untouchable. The audio frame tags `AUDIO_RAW = 0`, `AUDIO_SEALED = 1` stay as they are.
- Old clients (0.3.4 and earlier) must still join and be joined: every protocol field added is `#[serde(default)] Option<_>`.
- Both deep-link schemes (`subraum:`, `squadlink:`) keep working.
- Rust tests run in Docker, never with the local Windows cargo:
  ```sh
  export MSYS_NO_PATHCONV=1
  docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work -e CARGO_TARGET_DIR=/target subraum-build cargo test --workspace
  docker run --rm -v "$PWD:/work" -v subraum-target-tauri:/target -w /work/apps/companion/src-tauri -e CARGO_TARGET_DIR=/target subraum-desktopbuild cargo test
  ```
  (If the images are missing: `docker build -q --target build -t subraum-build -f e2e/Dockerfile .` and the desktop stage as `subraum-desktopbuild`.)
- UI check is `cd apps/companion && pnpm build` (tsc + vite). There is no UI test runner.
- `#[cfg(windows)]` code cannot be compiled here. Tasks 12 and 13 isolate their logic in platform-free code that *is* tested; the Windows glue is checked by the user.
- One commit per task, no push. Commit messages end with `Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`.
- Every user-facing fix gets a bullet under `## Unveröffentlicht` in `CHANGELOG.md` (Task 14 collects them; do not write them per task).

## Review Focus

1. **A 0.3.4 client (no `secret`) holding a user_id, a new client joins with the same id and a secret.** The old holder must be superseded as before (legacy path), or old builds could never reconnect. Test `legacy_holder_without_secret_is_still_superseded` in Task 1.
2. **Deep link whose `ws` host differs only in case or carries a port** (`WSS://Subraum.cc:443/ws`). Must count as trusted; a lowercase, port-stripped `URL.hostname` compare is required. Checked by reading in Task 7 (no UI test runner).
3. **Three key rotations inside one grace window.** The oldest key is dropped by design; frames under it are lost. Test `ring_drops_the_third_oldest_generation` in Task 4 pins the bound so a future reader knows it is intended.
4. **`X-Forwarded-For: "1.2.3.4, "`** (trailing empty element after the proxy). Last-hop parsing must skip empty entries and fall back to the socket peer rather than rate-limiting an empty string bucket. Test `xff_ignores_trailing_empty_hop` in Task 2.
5. **A RAW frame from a peer that has no key yet, received by a peer that already holds one.** Must be rejected (that is the decision), so a late joiner is silent until the key lands. Test `raw_inbound_rejected_once_keyed` in Task 5, and the keyless warning text must stop promising "Du wirst gehört".

---

### Task 1: Join secret (protocol + server + engine)

**Files:**
- Modify: `crates/protocol/src/lib.rs:95-101` (`ClientMsg::Join`)
- Modify: `server/init/src/main.rs:188-191` (`PeerHandle`), `:1080-1125` (join handler), `ws_tests` `join` helper `:1300-1316`
- Modify: `apps/companion-core/src/lib.rs:824-829` and `:981-986` (both `Join` sends), `:1135` (`ServerMsg::Error` arm)
- Test: `crates/protocol/src/lib.rs` tests module, `server/init/src/main.rs` `ws_tests`

**Interfaces:**
- Produces: `ClientMsg::Join { room, user_id, name, token: Option<String>, secret: Option<String> }` with `#[serde(default)]` on `secret`. Server error code string `"id-in-use"`. Server constant `MAX_SECRET: usize = 64`.

- [ ] **Step 1: Protocol test — old JSON still parses**

```rust
#[test]
fn join_without_secret_deserializes_for_old_clients() {
    let j = r#"{"t":"join","room":"r","user_id":"u","name":"n"}"#;
    match serde_json::from_str::<ClientMsg>(j).unwrap() {
        ClientMsg::Join { secret, token, .. } => { assert!(secret.is_none()); assert!(token.is_none()); }
        other => panic!("{other:?}"),
    }
}
```

- [ ] **Step 2: Run, expect FAIL** (`no field secret`). `cargo test -p protocol join_without_secret`

- [ ] **Step 3: Add `#[serde(default)] secret: Option<String>` to `ClientMsg::Join`** with a doc comment: random per-connection value; the server lets a later connection supersede this user_id only when it presents the same secret.

- [ ] **Step 4: Run, expect PASS.** Also `cargo test --workspace` to find every `ClientMsg::Join { .. }` construction that now misses the field (server tests, engine). Add `secret: None` in the server `ws_tests::join` helper for now.

- [ ] **Step 5: Server tests**

Extend `join(url, room, user_id)` in `ws_tests` to `join_with(url, room, user_id, secret: Option<&str>)`; keep `join` as a wrapper passing `None`.

```rust
#[tokio::test]
async fn second_join_with_wrong_secret_is_rejected_with_id_in_use() {
    let (url, state) = spawn_server(Duration::from_secs(30)).await;
    let mut a = join_with(&url, "r", "u", Some("s1")).await;
    let (mut b, _) = connect_async(&url).await.unwrap();
    b.send(WsMsg::Text(serde_json::to_string(&ClientMsg::Join {
        room: "r".into(), user_id: "u".into(), name: "u".into(), token: None, secret: Some("s2".into()),
    }).unwrap())).await.unwrap();
    match next_msg(&mut b).await {
        Some(ServerMsg::Error { code, .. }) => assert_eq!(code, "id-in-use"),
        other => panic!("expected id-in-use, got {other:?}"),
    }
    assert!(next_msg(&mut b).await.is_none(), "socket must be closed after id-in-use");
    assert!(member_present(&state, "r", "u"));
    // a never heard a thing
    assert!(tokio::time::timeout(Duration::from_millis(300), a.next()).await.is_err());
}

#[tokio::test]
async fn second_join_with_matching_secret_supersedes() {
    let (url, _) = spawn_server(Duration::from_secs(30)).await;
    let mut a = join_with(&url, "r", "u", Some("s1")).await;
    let _b = join_with(&url, "r", "u", Some("s1")).await;
    match next_msg(&mut a).await {
        Some(ServerMsg::Error { code, .. }) => assert_eq!(code, "superseded"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn legacy_holder_without_secret_is_still_superseded() {
    let (url, _) = spawn_server(Duration::from_secs(30)).await;
    let mut a = join(&url, "r", "u").await;                       // 0.3.4 client, no secret
    let _b = join_with(&url, "r", "u", Some("s1")).await;         // new client takes over
    assert!(matches!(next_msg(&mut a).await, Some(ServerMsg::Error { code, .. }) if code == "superseded"));
}

#[tokio::test]
async fn legacy_joiner_without_secret_cannot_take_a_secured_id() {
    let (url, _) = spawn_server(Duration::from_secs(30)).await;
    let _a = join_with(&url, "r", "u", Some("s1")).await;
    let (mut b, _) = connect_async(&url).await.unwrap();
    b.send(WsMsg::Text(serde_json::to_string(&ClientMsg::Join {
        room: "r".into(), user_id: "u".into(), name: "u".into(), token: None, secret: None,
    }).unwrap())).await.unwrap();
    assert!(matches!(next_msg(&mut b).await, Some(ServerMsg::Error { code, .. }) if code == "id-in-use"));
}
```

- [ ] **Step 6: Run, expect the three new tests to FAIL** (`cargo test -p init-connection ws_tests`).

- [ ] **Step 7: Implement in `server/init/src/main.rs`**

`PeerHandle` gains `secret: Option<String>`. In the join handler, before the cap check: bound `secret` by `MAX_SECRET` like `token` (same `bad_input` path). Supersede rule, replacing the unconditional `r.remove(&user_id)`:

```rust
// Supersede only a connection that is ours (same secret) or a pre-secret
// client (no secret stored); anyone else holding the id is refused.
let takeover_ok = match r.get(&user_id) {
    None => true,
    Some(old) => old.secret.is_none() || old.secret == secret,
};
if !takeover_ok {
    let _ = tx.try_send(ServerMsg::Error { code: "id-in-use".into(), message: "user_id already taken in this room".into() });
    drop(rooms);
    break;
}
```

Then the existing remove + `superseded` notice, and store `secret` in the new `PeerHandle`.

- [ ] **Step 8: Run, expect PASS.** `cargo test -p init-connection ws_tests`

- [ ] **Step 9: Engine side** in `apps/companion-core/src/lib.rs`

In `start()` after `cfg` is available: `let join_secret = hex::encode(rand_bytes_16())` where `rand_bytes_16()` fills `[u8; 16]` with `rand_core::OsRng` (already a dependency). Pass `secret: Some(join_secret.clone())` at both `Join` sites (the reconnect site clones it like `rc_token`). In the `ServerMsg::Error` arm, when `code == "id-in-use"`, log the German text:
`"Dieser Name ist in der Sitzung bereits vergeben - bitte mit anderem Namen neu beitreten."` and still fall through to the generic log line for other codes. Also `grep -rn "ClientMsg::Join" apps/companion-core/src/main.rs apps/companion/src-tauri` and fix any other construction site.

- [ ] **Step 10: Full workspace test, expect PASS.** `cargo test --workspace`

- [ ] **Step 11: Commit**

```bash
git add crates/protocol/src/lib.rs server/init/src/main.rs apps/companion-core/src/lib.rs
git commit -m "feat(protocol): bind a user_id to a per-connection join secret

A room token is shared, so until now anyone holding it could join under
another member's user_id, supersede their socket and receive their
SDP/ICE. Join now carries a random secret; a later connection may take
the id over only when it presents the same one. Old clients send none
and keep their current behaviour.

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>"
```

---

### Task 2: XFF last hop

**Files:**
- Modify: `server/init/src/main.rs:137-150` (`client_ip`)
- Test: same file, a `client_ip_tests` module (or the existing tests module if one covers `client_ip`)

- [ ] **Step 1: Tests**

```rust
fn hdr(v: &str) -> HeaderMap { let mut h = HeaderMap::new(); h.insert("x-forwarded-for", v.parse().unwrap()); h }
fn lo() -> SocketAddr { "127.0.0.1:9".parse().unwrap() }

#[test]
fn xff_uses_the_last_hop() {
    assert_eq!(client_ip(&hdr("6.6.6.6, 1.2.3.4"), lo()), "1.2.3.4");
}
#[test]
fn xff_ignores_trailing_empty_hop() {
    assert_eq!(client_ip(&hdr("1.2.3.4, "), lo()), "1.2.3.4");
    assert_eq!(client_ip(&hdr("  "), lo()), "127.0.0.1");
}
#[test]
fn xff_from_a_non_loopback_peer_is_ignored() {
    let peer: SocketAddr = "9.9.9.9:1".parse().unwrap();
    assert_eq!(client_ip(&hdr("1.2.3.4"), peer), "9.9.9.9");
}
```

- [ ] **Step 2: Run, expect `xff_uses_the_last_hop` and the trailing-empty case to FAIL.**
- [ ] **Step 3: Implement:** iterate `s.split(',').map(str::trim).filter(|s| !s.is_empty()).last()`. Update the doc comment: last hop is whatever our reverse proxy saw as its peer, whether it replaced or appended.
- [ ] **Step 4: Run, expect PASS.**
- [ ] **Step 5: Commit** `fix(init): rate-limit on the last X-Forwarded-For hop`

---

### Task 3: Scheme check is case-insensitive at the gate

**Files:**
- Modify: `apps/companion-core/src/signaling.rs:144-162` (`connect_inner`)
- Test: `signaling.rs` tests module

- [ ] **Step 1: Test**

```rust
#[tokio::test]
async fn connect_rejects_an_uppercase_scheme_instead_of_skipping_the_pin() {
    let err = connect_inner("WSS://127.0.0.1:1/ws", Some("00")).await.unwrap_err().to_string();
    assert!(err.contains("wss://"), "{err}");
}
#[test]
fn server_url_ok_rejects_uppercase_schemes() {
    assert!(!server_url_ok("WSS://subraum.cc/ws"));
    assert!(!server_url_ok("WS://127.0.0.1/ws"));
}
```

- [ ] **Step 2: Run, expect the async test to FAIL** (it currently falls into the CA branch and fails with a connection error, not a policy error).
- [ ] **Step 3: Implement:** first line of `connect_inner`: `if !server_url_ok(url) { bail!("ungültige Server-Adresse - erlaubt sind wss://host oder ws://127.0.0.1") }`. Leave the rest as is.
- [ ] **Step 4: Run, expect PASS.**
- [ ] **Step 5: Commit** `fix(signaling): gate connect() on the same URL policy as the IPC layer`

---

### Task 4: RoomKey ring of three generations

**Files:**
- Modify: `apps/companion-core/src/crypto.rs:447-585` (`RoomAudio`)
- Test: `crypto.rs` tests module

**Interfaces:**
- Produces: `pub const ROOM_KEY_PREV_SLOTS: usize = 2;` `RoomAudio::stage/promote/open_inbound` unchanged signatures.

- [ ] **Step 1: Tests**

```rust
#[test]
fn ring_keeps_two_previous_generations_decodable() {
    let a = RoomAudio::new();
    let k1 = RoomKey::generate(1, "x".into());
    let k2 = RoomKey::generate(2, "x".into());
    let k3 = RoomKey::generate(3, "x".into());
    let w1 = { let s = RoomAudio::new(); s.install(k1.clone()); s.seal_outbound("p", b"one").unwrap() };
    a.install(k1); a.stage(k2); a.stage(k3);
    assert_eq!(a.open_inbound("p", &w1), Some(b"one".to_vec()));
}
#[test]
fn ring_drops_the_third_oldest_generation() {
    let a = RoomAudio::new();
    let k1 = RoomKey::generate(1, "x".into());
    let w1 = { let s = RoomAudio::new(); s.install(k1.clone()); s.seal_outbound("p", b"one").unwrap() };
    a.install(k1);
    for g in 2..=4 { a.stage(RoomKey::generate(g, "x".into())); }
    assert!(a.open_inbound("p", &w1).is_none());
}
```
(`seal_outbound(..).unwrap()` anticipates Task 5's `Option` return; if Task 4 lands first, write it without `unwrap()` and let Task 5 adjust.)

- [ ] **Step 2: Run, expect the first to FAIL.**
- [ ] **Step 3: Implement:** `prev: Mutex<VecDeque<RoomKey>>`, cap `ROOM_KEY_PREV_SLOTS`; `stage` pushes the demoted current to the front and truncates; `promote` and `open_inbound` iterate `cur` then `prev` in order. Update the struct doc comment.
- [ ] **Step 4: Run `cargo test -p companion-core`, expect PASS** (the existing rekey tests in `lib.rs` exercise `prev` too).
- [ ] **Step 5: Commit** `fix(crypto): keep two previous room-key generations through a rekey burst`

---

### Task 5: RAW audio only until the first key

**Files:**
- Modify: `apps/companion-core/src/crypto.rs` (`seal_outbound`, `open_inbound`), `apps/companion-core/src/lib.rs:810` (call site), `:919-922` (keyless warning text), tests at `lib.rs:1457,1617,1712`
- Modify: `CLAUDE.md` crypto paragraph ("it is heard (raw fallback)")
- Test: `crypto.rs` tests module

**Interfaces:**
- Produces: `pub fn seal_outbound(&self, sender: &str, opus: &[u8]) -> Option<Vec<u8>>` — `None` means "drop this frame" (we hold a key but no send key yet, which cannot happen after the first promote, kept as a guard).

- [ ] **Step 1: Tests**

```rust
#[test]
fn raw_inbound_accepted_before_first_key() {
    let a = RoomAudio::new();
    let raw = RoomAudio::new().seal_outbound("p", b"hi").unwrap();
    assert_eq!(raw[0], AUDIO_RAW);
    assert_eq!(a.open_inbound("p", &raw), Some(b"hi".to_vec()));
}
#[test]
fn raw_inbound_rejected_once_keyed() {
    let a = RoomAudio::new();
    a.install(RoomKey::generate(1, "x".into()));
    let raw = RoomAudio::new().seal_outbound("p", b"hi").unwrap();
    assert!(a.open_inbound("p", &raw).is_none());
}
#[test]
fn no_raw_outbound_once_a_key_is_staged() {
    let a = RoomAudio::new();
    assert!(a.stage(RoomKey::generate(1, "x".into())));   // staged, not promoted
    assert!(a.seal_outbound("p", b"hi").is_none());
}
```

- [ ] **Step 2: Run, expect the last two to FAIL.**
- [ ] **Step 3: Implement.** `seal_outbound`: send key → sealed; else if `cur` is `Some` → `None`; else RAW. `open_inbound`: `AUDIO_RAW` arm returns `None` when `self.cur` is `Some`. Rewrite the doc comment above `open_inbound` (the "leniency costs nothing" rationale is now wrong). Call site `lib.rs:810`: `if let Some(payload) = room.seal_outbound(..) { ... }`. Fix the three tests that use the return value.
- [ ] **Step 4: Keyless warning text** at `lib.rs:921`: replace `"Du wirst gehoert, hoerst die anderen aber nicht."` with `"Du hoerst die anderen nicht und wirst nicht gehoert."` Keep the rest.
- [ ] **Step 5: `CLAUDE.md`:** in the `crypto.rs` bullet change "it is heard (raw fallback) but hears nothing" to "it is neither heard nor hears (raw audio is only accepted before the first key)".
- [ ] **Step 6: Run `cargo test --workspace`, expect PASS.**
- [ ] **Step 7: Commit** `fix(crypto): accept plaintext audio only before the first room key`

---

### Task 6: PQC fingerprint per peer

**Files:**
- Modify: `apps/companion-core/src/crypto.rs:100-120` (`derive`), `:180-210` (`Session`), `:273-350` (`PeerCrypto`)
- Modify: `apps/companion-core/src/mesh.rs:247-258` (`MeshEvent::Secure` sends)
- Modify: `apps/companion-core/src/lib.rs:35-50` (`Participant`), `:103` (`MeshEvent::Secure`), `:704-716` (`Member`), `:746-770` (`emit_roster`), `:1213-1216` (`Secure` arm)
- Modify: `apps/companion/src/App.tsx:118-128` (`Participant` type), `:1953-1957` (peer row), `style.css` for `.badge.pqc` / `.fp`
- Test: `crypto.rs` tests module

**Interfaces:**
- Produces: `Session::fingerprint(&self) -> String` — 20 hex chars in five groups of four, uppercase, e.g. `"3F2A 90C1 7B55 0E11 A4D2"`, derived from the first 10 bytes of `transcript(..)`. `PeerCrypto::fingerprint(&self, peer: &str) -> Option<String>`. `MeshEvent::Secure { peer: String, fingerprint: String }`. `Participant.fingerprint: Option<String>` (serde → UI).

- [ ] **Step 1: Test**

```rust
#[test]
fn both_sides_derive_the_same_fingerprint() {
    let (init, hello) = Initiator::start("a", "b");
    let (reply, s_b) = respond("a", "b", &hello).unwrap();
    let s_a = init.finish(&reply).unwrap();
    assert_eq!(s_a.fingerprint(), s_b.fingerprint());
    assert_eq!(s_a.fingerprint().len(), 24);                 // 20 hex + 4 spaces
    assert!(s_a.fingerprint().chars().all(|c| c.is_ascii_hexdigit() || c == ' '));
}
```

- [ ] **Step 2: Run, expect FAIL** (`no method fingerprint`).
- [ ] **Step 3: Implement.** `derive` already computes `salt = transcript(..)`; pass it into `Session::new` and store as `fp: [u8; 32]`. `fingerprint()` formats the first 10 bytes. `PeerCrypto::fingerprint` looks up `sessions`. In `mesh.rs` both `Secure` sends become `MeshEvent::Secure { peer: p.clone(), fingerprint: crypto.fingerprint(&p).unwrap_or_default() }`. `Member.fingerprint: Option<String>`, set in the `Secure` arm; `Participant.fingerprint` filled in `emit_roster` (own row: `None`).
- [ ] **Step 4: Run `cargo test --workspace`, expect PASS.**
- [ ] **Step 5: UI.** `Participant` type gets `fingerprint: string | null`. In the peer row after the DIREKT/RELAY badge:

```tsx
{p.fingerprint && (
  <span className="badge pqc" title={`PQC-Fingerabdruck dieser Verbindung. Stimmt er mit dem überein, den ${p.name} sieht, hört niemand Drittes mit.\n${p.fingerprint}`}>
    🔒 {p.fingerprint.slice(0, 9)}
  </span>
)}
```
(first two groups visible, full value in the tooltip). Add `.badge.pqc { font-family: var(--mono, monospace); }` in `style.css` next to the existing badge rules.
- [ ] **Step 6: `cd apps/companion && pnpm build`, expect clean.**
- [ ] **Step 7: Commit** `feat(crypto): show a per-peer PQC fingerprint for out-of-band comparison`

---

### Task 7: Deep-link host confirmation

**Files:**
- Modify: `apps/companion/src/App.tsx:1149-1200` (`parseDirectLink`, `connectDirect`), start-screen JSX near the connect form
- Test: none available (`pnpm build` only); verify by reading against Review Focus #2

**Interfaces:**
- Produces: `const TRUSTED_LINK_HOSTS = ["subraum.cc", "squadlink.raumdock.org"];` state `pendingLink: { raw: string; host: string } | null`.

- [ ] **Step 1: Implement.** In `connectDirect`, after `parseDirectLink` succeeds: `const host = new URL(cfg.ws).hostname.toLowerCase();` (`URL.hostname` has no port; `ws`/`wss` URLs parse in WebView2 and WebKit). If `TRUSTED_LINK_HOSTS.includes(host)` continue as today; else `setPendingLink({ raw, host })` and return. Render a panel on the start screen (same place as the error log) when `pendingLink` is set:

```
Dieser Link verbindet mit einem fremden Server: <b>{host}</b>
Der Server sieht deine IP-Adresse und deinen Namen und vermittelt die Verbindung.
[Verbinden] [Abbrechen]
```
"Verbinden" calls the existing connect path with the stored `raw` and a `trusted = true` flag so it does not re-prompt; "Abbrechen" clears the state and logs `"Direktlink abgebrochen."`. The deep-link listener at `:1217` and the cold-start drain at `:1220` need no change.
- [ ] **Step 2: `pnpm build`, expect clean.**
- [ ] **Step 3: Commit** `feat(app): confirm before a deep link connects to an unknown server`

---

### Task 8: Glare handling in `on_offer`

**Files:**
- Modify: `apps/companion-core/src/mesh.rs:530-548` (`on_offer`)
- Test: `mesh.rs` tests, modelled on `relink_rebuilds_a_link_whose_offer_was_never_answered` (`:1041`)

- [ ] **Step 1: Test** `simultaneous_relinks_converge_to_one_link_per_pair`: two `Mesh` instances `a` < `b`, both call `relink` on each other before either offer is delivered, then pump the signaling messages between them the way the `:1041` test does; assert both sides receive `MeshEvent::Link { up: true }` within the test's timeout and neither panics or errors on `set_remote_description`.
- [ ] **Step 2: Run, expect FAIL** (today the second offer hits a PC in `HaveLocalOffer` and `set_remote_description(offer)` errors, or the link never comes up).
- [ ] **Step 3: Implement** in `on_offer`, before the existing `remote_set` teardown:

```rust
// Glare: both sides offered. The designated offerer (smaller id) keeps its
// offer and ignores the peer's; the other side drops its own half-built PC
// and answers instead.
if let Some(p) = self.peers.get(from) {
    if p.pc.signaling_state() == RTCSignalingState::HaveLocalOffer {
        if self.my_id.as_str() < from { return Ok(()); }
        if let Some(old) = self.peers.remove(from) { self.crypto.remove(from); let _ = old.pc.close().await; }
    }
}
```
Import `webrtc::peer_connection::signaling_state::RTCSignalingState`. Update `relink`'s doc comment: it may violate the glare rule by design, and `on_offer` now resolves the collision.
- [ ] **Step 4: Run `cargo test -p companion-core mesh::`, expect PASS.**
- [ ] **Step 5: Commit** `fix(mesh): resolve offer glare instead of failing the second offer`

---

### Task 9: Send `Leave` on engine shutdown

**Files:**
- Modify: `apps/companion-core/src/lib.rs:1247` region (the `cmd_rx.recv()` arm's `None` case) and the loop exit
- Test: `server/init/src/main.rs` `ws_tests`

- [ ] **Step 1: Server test**

```rust
#[tokio::test]
async fn leave_removes_the_member_at_once() {
    let (url, state) = spawn_server(Duration::from_secs(30)).await;
    let mut a = join(&url, "r", "u").await;
    a.send(WsMsg::Text(serde_json::to_string(&ClientMsg::Leave).unwrap())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!member_present(&state, "r", "u"));
}
```
- [ ] **Step 2: Run, expect PASS already** (server handles `Leave`). Keep it: it pins the contract the engine now relies on.
- [ ] **Step 3: Engine.** The `None` arm of `cmd_rx.recv()` (`lib.rs:1320`, "Engine dropped") already calls `mesh.close_all()`. Before it, send `ClientMsg::Leave` on `cur_out` if it is `Some`, then `tokio::time::sleep(Duration::from_millis(50)).await` so the frame leaves the socket before the `break` drops the connection.
- [ ] **Step 4: `cargo test --workspace`, expect PASS.** Optional end-to-end proof: `bash e2e/run.sh` and check the server log for the departure before the idle timeout.
- [ ] **Step 5: Commit** `fix(core): tell the server we left instead of waiting for the idle timeout`

---

### Task 10: Delete the inline-reimplemented authority test

**Files:**
- Modify: `apps/companion-core/src/lib.rs:1425-1459` (`late_joining_authority_converges_on_a_higher_generation` and its doc comment)

- [ ] **Step 1: Confirm** `room_key_tests::late_authority_converges_across_three_nodes` (`:1659`) drives real `RoomKeyCoordinator`s through `on_secure` → `SendGen` → `on_room_gen` → `rotate`. If it does, the inline test proves nothing the three-node one does not.
- [ ] **Step 2: Delete** the inline test and its doc comment. If the module becomes empty of other tests besides the helper `member()`, keep the helper only if still used.
- [ ] **Step 3: `cargo test -p companion-core`, expect PASS** with one fewer test.
- [ ] **Step 4: Commit** `test(core): drop the authority test that re-implemented the fix inline`

---

### Task 11: Serverless input validation + wrapped codes

**Files:**
- Modify: `apps/companion-core/src/serverless.rs:81-84` (`decode_code`)
- Modify: `apps/companion/src-tauri/src/lib.rs:704-712` (validators), `:733-737` (name check in `connect`), `:787-806` (`serverless_*` commands)
- Test: `serverless.rs` tests module; `src-tauri/src/lib.rs` tests module

**Interfaces:**
- Produces: `fn valid_name(s: &str) -> bool` (1–64 chars, no control chars; the rule `connect` already applies inline) and `fn valid_code(s: &str) -> bool` (non-empty, ≤ `MAX_CODE_LEN = 32 * 1024` bytes, only base64 alphabet, `=` and whitespace) in `src-tauri/src/lib.rs`.

- [ ] **Step 1: Tests**

```rust
// serverless.rs
#[test]
fn decode_code_tolerates_wrapped_and_padded_input() {
    let enc = STANDARD.encode("v=0\r\nhello");
    let wrapped = format!("  {}\n{}\t", &enc[..4], &enc[4..]);
    assert_eq!(decode_code(&wrapped).unwrap(), "v=0\r\nhello");
}
// src-tauri lib.rs tests
#[test]
fn valid_name_bounds_and_control_chars() {
    assert!(valid_name("Commander"));
    assert!(!valid_name(""));
    assert!(!valid_name(&"x".repeat(65)));
    assert!(!valid_name("a\u{7}b"));
}
#[test]
fn valid_code_accepts_base64_with_whitespace_and_rejects_junk() {
    assert!(valid_code("QUJD\nREVG=="));
    assert!(!valid_code(""));
    assert!(!valid_code("<script>"));
    assert!(!valid_code(&"A".repeat(MAX_CODE_LEN + 1)));
}
```
- [ ] **Step 2: Run, expect FAIL** (`decode_code` chokes on inner whitespace; validators missing).
- [ ] **Step 3: Implement.** `decode_code`: strip every `char::is_whitespace` before decoding. `valid_name`/`valid_code` as specified; `connect` uses `valid_name` instead of its inline check; the three `serverless_*` commands return `Err("invalid name (1–64 chars, no control chars)")` / `Err("invalid code")` before touching the engine.
- [ ] **Step 4: Run** `cargo test -p companion-core serverless::` and the src-tauri `cargo test` (desktop image), expect PASS.
- [ ] **Step 5: Commit** `fix(app): validate serverless inputs, accept line-wrapped codes`

---

### Task 12: Ducking through one worker thread

**Files:**
- Modify: `apps/companion/src-tauri/src/lib.rs:558-636` (`mod ducking`, Windows)
- Test: none compilable here; user verifies

- [ ] **Step 1: Implement.** Replace `std::thread::spawn` in `set` with a single long-lived worker: `static TX: OnceLock<Mutex<std::sync::mpsc::Sender<bool>>>`, created on first use by spawning one thread that does `CoInitializeEx` once and then loops `for active in rx { let _ = run(active); }`. `set(active)` stores `ACTIVE` and sends `active`; `set_amount` unchanged. Move `CoInitializeEx` out of `run` into the worker start. Edges are now applied in order, so a release can never be overtaken by an earlier press.
- [ ] **Step 2: Static check.** The module is `#[cfg(windows)]`; the desktop Docker image skips it. Read the diff for borrow/type errors; keep `run` signature as is.
- [ ] **Step 3: Commit** `fix(app): apply audio ducking edges in order on one worker thread`
- [ ] **Step 4: User check on Windows:** `pnpm tauri dev`, talk in a session with music playing, release and press PTT quickly several times; the music must come back to full volume every time.

---

### Task 13: Control-API PTT joins the combined state

**Files:**
- Modify: `apps/companion/src-tauri/src/lib.rs:39` (`PTT_COMBINED`), `:196-220` (raw-input edge), `:1247` (`CtlOut::Ptt`)
- Test: `src-tauri/src/lib.rs` tests module

**Interfaces:**
- Produces: platform-free `struct PttSources { key: bool, ctl: bool }` with `fn update(&mut self, key: Option<bool>, ctl: Option<bool>) -> Option<bool>` returning `Some(combined)` only when `key || ctl` changed. A `static PTT_SOURCES: Mutex<PttSources>` and `fn publish_ptt(key: Option<bool>, ctl: Option<bool>)` that calls `update` and emits `"ptt"` when it returns `Some`.

- [ ] **Step 1: Tests**

```rust
#[test]
fn control_ptt_release_does_not_cut_a_held_key() {
    let mut s = PttSources::default();
    assert_eq!(s.update(Some(true), None), Some(true));
    assert_eq!(s.update(None, Some(true)), None);       // already transmitting
    assert_eq!(s.update(None, Some(false)), None);      // key still held
    assert_eq!(s.update(Some(false), None), Some(false));
}
#[test]
fn control_ptt_alone_still_works() {
    let mut s = PttSources::default();
    assert_eq!(s.update(None, Some(true)), Some(true));
    assert_eq!(s.update(None, Some(false)), Some(false));
}
```
- [ ] **Step 2: Run (desktop image `cargo test`), expect FAIL** (type missing).
- [ ] **Step 3: Implement.** The raw-input path computes `combined` as today and calls `publish_ptt(Some(combined), None)` instead of the `PTT_COMBINED.swap` block; the control forwarder calls `publish_ptt(None, Some(on))` instead of emitting directly. `PTT_COMBINED` goes away (or becomes the `emitted` field inside `PttSources`). Keep the raw-input code behind `#[cfg(windows)]`; `PttSources`/`publish_ptt` are platform-free.
- [ ] **Step 4: Run, expect PASS; `cargo check` of src-tauri clean.**
- [ ] **Step 5: Commit** `fix(app): merge Stream Deck PTT with the keyboard PTT state`
- [ ] **Step 6: User check on Windows:** hold the PTT key, tap the Stream Deck PTT on/off, transmit must stay on until the key is released.

---

### Task 14: Docs and changelog

**Files:**
- Modify: `docs/AUDIT-2026-10-18.md:83-130` (both Offen sections), `CHANGELOG.md` (`## Unveröffentlicht`), `docs/ARCHITECTURE.md:323-327` (trust paragraph), `README.md` "Verschlüsselung & Key-Rotation"

- [ ] **Step 1: Audit doc.** Each Offen item gets its decision and commit hash in one line; the Impressum TODO stays listed as the only open item. Rename the sections to "Entschieden und umgesetzt (2026-10-20)".
- [ ] **Step 2: CHANGELOG** under `## Unveröffentlicht`, German, user-facing, one bullet per task 1–13 that a user can notice: Join-Geheimnis (Name kann nicht mehr übernommen werden), Bestätigung bei fremdem Server im Direktlink, kein Klartext-Audio mehr nach dem ersten Schlüssel, PQC-Fingerabdruck pro Teilnehmer, Schlüsselwechsel in schneller Folge ohne Aussetzer, Doppeltes Angebot beim Neuaufbau, Sitzung verlassen wird sofort gemeldet, Ducking-Lautstärke bleibt nicht mehr hängen (Windows), Stream-Deck-Sprechtaste und Tastatur-Sprechtaste gemeinsam, umgebrochene Serverless-Codes.
- [ ] **Step 3: ARCHITECTURE.md:** add to the trust paragraph that the per-peer fingerprint lets members detect a MITM out of band, and that plaintext audio is accepted only before the first room key.
- [ ] **Step 4: README** "Verschlüsselung" section: one sentence on the fingerprint (German).
- [ ] **Step 5: Commit** `docs: close the 2026-10-18 audit decisions`

---

## Self-review notes

- Spec coverage: decisions 1–7 → Tasks 1, 7, 5, 6, 4, 2, 12+13. Kleinkram: glare → 8, scheme → 3, Leave → 9, inline test → 10, serverless + decode_code → 11, Impressum → deliberately open (Task 14 records it).
- Type consistency: `seal_outbound -> Option<Vec<u8>>` is introduced in Task 5 and anticipated in Task 4's tests (note added there). `MeshEvent::Secure { peer, fingerprint }` in Task 6 is the only enum shape change; `mesh.rs:938` matches `_` and needs nothing.
- Order: Tasks are independent except 4 ↔ 5 (shared `RoomAudio`; do 4 first) and 14 last.
