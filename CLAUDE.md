# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

# subraum — project notes

**What is done and what is open:** `docs/ToDo-und-Done.md` (German) is the
one-page overview with checkboxes: done, in progress, open, and what waits
for the owner. Read it at the start of a session; update its line and date
when you finish, roll out or register something. Details stay in the
requirements register (`docs/superpowers/plans/2026-12-25-anforderungen.md`)
and the single plans.

Serverless P2P voice mesh for small squads (warn-cap 12, hard-cap 16). No SFU, no
media server, no accounts, no recording. Audio/chat go **directly peer-to-peer**
(WebRTC, Opus, DTLS-SRTP/SCTP); the only central service is **InitConnection**,
which does signaling only (SDP/ICE relay, roster, session PIN) and never sees media.

Full design rationale: `docs/ARCHITECTURE.md`. User-facing docs: `README.md`.

## Task board (dashboard): record everything there

The project has a dashboard that shows every task as a tile (open, planned, in
progress, built but unverified, finished) with its dependencies:
https://claude.ai/artifact/CyHB5zyTZYB5ePLZZdVLhX (private to the owner),
locally `docs/board.html` (untracked). **Owner rule (2026-12-29): everything is
recorded there and it is always kept current.** That covers new requirements,
ideas, bugs, plans, decisions that wait for the owner, checks, rollouts and
releases, however small.

- Never edit the board itself. Its source is `docs/ToDo-und-Done.md`: every
  checkbox line is a tile. The format is described at the top of that file.
- New work gets its own line at once, before it is started, with `id` and
  `nach` (dependencies) in the comment at the end of the line.
- Change the line when the state changes: started, built, verified, blocked.
- After each change to that file or to the register, in the same session: run
  `node tools/board/build.mjs` (a reference to a missing tile is an error), then
  republish `docs/board.html` as `index.html` to the artifact
  `60f024d6-9f80-406d-a7b8-222929a0e0fa` (`publish_files`). If that tool is
  missing, tell the user that the online copy is out of date.

## Commands

Frontend + Tauri app (from `apps/companion`, pnpm — **not** npm):

```sh
pnpm install --frozen-lockfile   # CI uses this; matches the lockfile
pnpm tauri dev                   # run the desktop app (needs Rust + Node)
pnpm dev                         # vite only — webview in a browser, no Tauri IPC
pnpm build                       # tsc typecheck + vite build (frontend only)
pnpm tauri icon src/subraum.png  # regenerate app icons (source: subraum-icon.svg)
```

There is **no linter** for the UI — `pnpm build` (i.e. `tsc` with
`noUnusedLocals`) is its only static check. Unit tests are **vitest** over the
pure helpers extracted from `App.tsx` into `src/lib/*.ts` (`pnpm test`); React
state/effects themselves have no tests.

**The whole suite, one command** (what CI runs; `e2e/test-all.sh` is the single
definition of "the tests"):

```sh
bash e2e/test-all.sh                # everything, inside the subraum-test Docker image
bash e2e/test-all.sh --native       # everything, on a machine that has the toolchains
ONLY=rust bash e2e/test-all.sh      # one stage: rust | tauri | frontend | streamdeck
```

Stages: `rust` = clippy `-D warnings` + tests for the workspace; `tauri` = the
same for src-tauri; `frontend` = tsc + vite build + vitest; `streamdeck` =
`node --test` + `test-harness.mjs`. **Clippy warnings fail CI** — keep
`cargo clippy --all-targets -- -D warnings` clean in both cargo roots.
`.github/workflows/test.yml` and `.gitlab-ci.yml` call these stages on push/PR.

Rust workspace (from repo root — members: `crates/protocol`,
`crates/singularity-protocol`, `server/init`, `server/singularity`,
`apps/companion-core`, `apps/singularity-client`):

```sh
cargo test                       # all workspace tests
cargo test -p companion-core     # one crate
cargo test -p companion-core crypto::   # one module's tests
cargo test -p protocol -- --nocapture   # single test: append its name
cargo build --release            # headless engine binary
```

`apps/companion/src-tauri` is **excluded from the workspace** — build/test it from
its own directory (`cd apps/companion/src-tauri && cargo check`). `spikes/*` are
standalone throwaway crates, also excluded — a new spike must either be added to
`exclude` in the root `Cargo.toml` or carry its own empty `[workspace]` table
(as `spikes/apm-build` does), or cargo refuses to build it.

Local compilates and CI-downloaded installers go in `test-build/<version>/`
(gitignored) — never loose in the repo root. `screenshots/` and `store-art/`
(`generate.mjs` renders the Store tiles/promo PNGs) are intentionally
untracked local dirs, not stray files to clean up. `docs/superpowers/` **is
tracked**: `specs/` holds the design documents (German), `plans/` the
implementation plans written from them. A spec there is not proof of code:
check the plan's checkboxes. Singularity part 3 (whisper lists, channel
commander) is implemented on `main` (merged 2026-12-25) up to the
UI (`plans/2026-12-22-singularity-3-fluestern.md`, Tasks 1–10 and 12–14);
it is deployed on the test server LXC 115, and `e2e/singularity.sh`,
`e2e/whisper.sh` and `e2e/test-all.sh` passed on 2026-12-23.
`plans/2026-12-22-security-review.md` holds the verdicts and the state of
every finding of `Securityfindings.md`.

Rust tests live in `#[cfg(test)]` modules inside the source files — there is
no separate test dir. Every module in companion-core, server/init and
src-tauri has one (src-tauri needs its own `cargo test` from its directory —
it is out of the workspace). Counts on
`main` (2026-12-25): init 145; on the admission branch (2026-12-29, Linux,
Docker): singularity-protocol 87, subraum-singularity 453 + 4 (with
`test-hooks`, as `test-all.sh` runs it; three of them exist on Linux only),
singularity-client 292 + 30 (sg-load),
src-tauri 135; companion-core 227 (after the webrtc 0.21 port) and protocol 18. Where a function's env/IO access got in
the way, the pattern is a `from_values`/`parse_x(path)` split (auth, turn,
tls, manifest) or a pure extraction (`terminal_error_text`,
`keyless_warn_due`, the IPC validators in src-tauri) — follow it rather than
mocking. Server WS tests use the `spawn_server`/`join`/`next_msg`/`send_raw`
helpers in `main.rs`. Frontend tests: `apps/companion/src/lib/*.test.ts`
(vitest, 503). Stream Deck: `streamdeck-plugin/test/*.test.mjs` over
`bin/lib.js` (node:test, 59) plus `test-harness.mjs`.

## Build hosts

### Rust verification — Docker first, LXC 103 as fallback
Local Windows `cargo` does not work at all: aws-lc-sys fails its C compile, and
the MSVC linker can't find `msvcrt.lib`, which kills even a pure-Rust crate's
build scripts (`cargo test -p protocol` → `LINK : fatal error LNK1104`). On Windows,
don't burn a cycle trying locally first. The macOS dev machine (Apple
Silicon) builds natively since 2026-12: rustup toolchain in `~/.cargo/bin`
(put it on `PATH`), pnpm 10, plus `autoconf automake libtool` from Homebrew
for the bundled Opus. There `cargo test`/`clippy` in `src-tauri`, `pnpm build`,
`pnpm test` and `pnpm tauri build` work without Docker. Since 2026-08 the
local path is **Docker Desktop**: `e2e/Dockerfile` builds the whole workspace on
Linux.

```sh
docker build -q --target build -t subraum-build -f e2e/Dockerfile .
docker run --rm subraum-build cargo test --workspace   # full test suite
bash e2e/run.sh   # REAL 3-client mesh + server in containers: reproduces the
                  # late-joining-authority room-key handover end to end
bash e2e/desktop.sh   # REAL Linux desktop app (webkit2gtk) under Xvfb; probes
                      # the control API from inside (e2e/probe-control.py) —
                      # proves boot + webview
bash e2e/text.sh          # text channels and the chat of a voice channel:
                          # server and three headless members (`sg-smoke
                          # say/history/edit/unsay`), with a server restart;
                          # and a private channel that one of them does
                          # not see (snapshot, history, search, file).
                          # Protocol 13 too: reactions and their removal
                          # by a moderator (`react`, `react-remove`,
                          # `set-roles`), the counters of unread mentions
                          # and the limit of three role or everyone
                          # mentions in ten seconds, who sees a
                          # restricted channel (`viewers`), and that the
                          # member without access hears nothing of these
                          # while connected (`sg-smoke watch`).
                          # Not part of test-all.sh.
                          # IMG=subraum-rust-local bash e2e/text.sh
bash e2e/onboarding.sh    # admission (protocol 14): self-assignable roles
                          # and one question (Warcrafter / Citizen), the
                          # start channel, rules with a waiting member that
                          # answers `pending`, a restart, the proof found by
                          # fingerprint after leaving, `--ask-days 0`.
                          # Not part of test-all.sh.
                          # On Git Bash, text.sh needs TMPDIR=C:/… (a
                          # Windows path): its /tmp vault dirs are not what
                          # docker mounts, so the files it writes there are
                          # missing in the container (onboarding.sh converts
                          # the path itself).
bash e2e/whisper.sh       # whisper lists, blocks and the command circle: a
                          # Singularity server and up to five headless
                          # members (`sg-smoke voice`), each in its own
                          # container, over UDP and over the WS fallback.
                          # Not part of test-all.sh. Without the test image:
                          # IMG=subraum-rust-local bash e2e/whisper.sh
bash e2e/singularity.sh   # Singularity server + sg-smoke client in containers:
                          # pinned-cert join, owner claim, structure, restart
                          # survives, wrong DATA_KEY refuses to start; voice
                          # (Funk) with sg-load in both modes (standard, E2E),
                          # each over UDP and over the WS fallback; whisper
                          # runs (`sg-load --whisper direct|announce|circle`)
                          # with outsiders that must hear nothing.
                          # CARGO_VOL=<volume> keeps the crates between runs
```

`docker build` re-copies the tree, so every edit means a cold build. For an
edit-test loop use the **test-runner image** — toolchains + every sysdep
(incl. webkit2gtk, node 20, pnpm 10, clippy), no source — bind-mount the repo
and keep the target dir in a named volume; incremental runs take ~20 s.
`CARGO_TARGET_DIR=/target` is baked into the image:

```sh
docker build -t subraum-test -f e2e/Dockerfile.test e2e   # once
export MSYS_NO_PATHCONV=1   # Git Bash: keep C:/... paths intact for -v
docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work \
  subraum-test cargo test --workspace
# src-tauri — its own volume (different lockfile):
docker run --rm -v "$PWD:/work" -v subraum-target-tauri:/target \
  -w /work/apps/companion/src-tauri subraum-test cargo test
```

Do not share one target volume between the two images (`subraum-test`,
`subraum-rust-local`): the rust stage of `test-all.sh` then failed in `zbus`
with "can't find crate" and passed on a volume of its own. Two agents
running cargo against the same volume serialize on the target
lock; clone the volume instead (`docker run --rm -v subraum-target:/from -v
<new>:/to subraum-test cp -a /from/. /to/`, ~12 GB). A Linux cargo run drops
`gen/schemas/linux-schema.json` in src-tauri — gitignored, leave it.

The desktop stage builds src-tauri with `--features tauri/custom-protocol` —
without it a plain cargo build serves the DEV URL (localhost:1420) instead of
the embedded dist and the window is an error page. `tauri build` sets it for
you; any hand-rolled build must too.

The e2e rig runs real signaling, real WebRTC and the real PQC key hand-out; an
ALSA `null` device stands in for audio hardware (capture must stay bounded —
that rig found the unbounded-capture OOM). Docker CLI may be missing from PATH
in Git Bash: `export PATH="$PATH:/c/Program Files/Docker/Docker/resources/bin"`.

### Linux / Android builds — Proxmox LXC 103
Verify Tauri sysdep-heavy builds (webkit2gtk etc.) and anything needing the
deploy box on LXC 103. Ubuntu 24.04.4 LTS, x86_64 (container hostname `streamer`).
Reached through the Proxmox host `ve.raumdock.org` with the `claude_deploy` key,
then `pct exec`:

```sh
ssh -i ~/.ssh/claude_deploy root@ve.raumdock.org 'pct exec 103 -- bash -lc "<cmd>"'
```

- `pct exec 103` runs as **root** in the container (can `apt install`).
- Has internet; node 18 / npm / pkg-config / git preinstalled.
- Missing on first use: `rustc`/`cargo`, `pnpm`, Tauri sysdeps
  (`webkit2gtk-4.1`, GTK3, ALSA `libasound2-dev`, `libopus-dev`+`clang` for
  `audiopus_sys` — else "Failed to autogen Opus").
- Verified Linux x86_64 build: `cargo build --release` → 27 MB
  `target/release/subraum` in ~1m10s (2026-06-17).
- Checkouts live in `/root`: `RDOC-SquadLinkLite` (git clone, stale) and
  `depupd` (a plain copy, no `.git`, carrying the dep-update tree). Point
  `CARGO_TARGET_DIR` at a shared `target/` to reuse a warm cache across them.
- **The container is disk-tight and shares the box with production** —
  `subraum-init`, `rdoc-suite-fleetplanner`, `cc-postgres` and friends run here.
  Rust `target/` dirs filled it to 100% once (2026-07-30), which would have
  broken the release's installer pull. Check `df -h /` before a big build and
  `rm -rf /root/*/target` when it gets tight; those are pure build caches.
- There is **no direct file transfer** — `pct exec` is the only channel, and it
  forwards stdin, so pipe the file in rather than reaching for scp:

```sh
base64 -w0 path/to/file.rs > /tmp/b64.txt
ssh -i ~/.ssh/claude_deploy root@ve.raumdock.org \
  "pct exec 103 -- bash -lc 'base64 -d > /root/depupd/path/to/file.rs'" < /tmp/b64.txt
```

### Per-platform GitHub Actions
Every platform has its own workflow; all of them attach bundles to the GitHub
Release on a `subraum-v*` tag.

| Workflow | Runner(s) | Output |
| --- | --- | --- |
| `build-companion.yml` | `windows-latest` | NSIS + MSI, unsigned MSIX for the Store; on a tag also cuts the prerelease and tells the server to pull the installer |
| `build-companion-linux.yml` | `ubuntu-22.04` amd64 + arm64 matrix | deb/rpm/AppImage per arch |
| `build-companion-flatpak.yml` | `ubuntu-22.04`, three jobs | `deb` compiles natively, `flatpak` unpacks it into `/app` in the GNOME 47 SDK → `.flatpak` for SteamOS / Steam Deck / immutable distros, `release` (tag-only) attaches the bundle from a plain runner — the SDK container has no `gh`, uploading from inside it fails with "command not found" |
| `build-companion-macos.yml` | `macos-14` (arm64) | dmg + app, **unsigned and un-notarized** (Gatekeeper blocks first launch). Intel was dropped in v0.3.0: `macos-13` is deprecated and starved, and the job routinely sat queued for hours |
| `build-companion-android.yml` | `ubuntu-22.04` | debug-signed sideload APK; `workflow_dispatch` **only** — `gen/android` is not committed, `tauri android init` runs fresh in CI |

Android/Flatpak/macOS builds are all unsigned — no Apple account, no Play keystore,
no Flatpak GPG key yet.

`ve.raumdock.org` is also the deploy box: CI uses a locked forced-command key
(`DEPLOY_PULL_KEY`) that can only run the installer-pull service.
`deploy/pull-installer.sh` mirrors `exe|msi|deb|rpm|AppImage|apk|flatpak|dmg|
streamDeckPlugin` into the `/get` download page; the MSIX is Store-only and stays
off it. The mirror is a **replace**, not a merge: it publishes exactly what is
attached to the Release at the moment it runs, so any job that attaches an asset
must be a dependency of `notify-pull` or its artifact silently misses the site
(this is what kept the Stream Deck plugin off `/get` in v0.3.0).

The Windows workflow gates the build on `pnpm audit --audit-level moderate` — a
**blocking** step, so any moderate transitive advisory fails CI before anything is
built (fix via `pnpm.overrides` in `apps/companion/package.json`; seven
transitive deps are pinned there today, `esbuild`, `postcss`, `nanoid` and
`vite` among them). `cargo audit` runs right after but is
`|| true` — advisory only.

### Publishing a beta
`beta.yml` (Actions, "Publish beta", by hand on `main`, needs the German text
"Was ist neu?") runs the suite, builds the beta app and the server image and
waits for an approval (environment `beta`). Until then nothing is offered: try
the installer from the run's artifact `beta-app`, and with a new Singularity
protocol update LXC 115 first. Then it fills the rolling prerelease `beta`,
`latest.json` last. Rules:

- The tag stays exactly `beta`: app 0.4.0 reports, and `pull-installer.sh`
  mirrors, the highest tag that holds x.y.z.
- The beta app is the same source with the Cargo feature `beta`,
  `src-tauri/tauri.beta.conf.json` and `vite build --mode beta`
  (`src-tauri/src/channel.rs`, `src/lib/channel.ts`). It shares a machine with
  the released app: identifier, program file name (the installer ends a running
  app by it), credential store and link schemes (none) must stay apart. An
  overlay replaces arrays whole, so a change to the main window in
  `tauri.conf.json` belongs in both files (a test compares them).
- `update.rs` never installs without a click or during voice. Installers are
  signed with the updater key (secrets `BETA_SIGNING_KEY`,
  `BETA_SIGNING_PASSWORD`; the owner holds the backup). Lost key = every tester
  installs again by hand.
- The page is `server/init/src/beta.rs`; the invite to the public test server
  comes from `BETA_INVITE_URL` in the site's `.env`.

### Cutting a release
Push a `subraum-v*` tag. Before tagging:

1. Bump the version in **both** `apps/companion/package.json` and
   `apps/companion/src-tauri/tauri.conf.json`. (`src-tauri/Cargo.toml`'s
   `package.version` is *not* part of this — nothing reads it, and it has
   trailed the app version since 0.3.0.)
2. Add the release section to `CHANGELOG.md` (German, user-facing; older releases
   are tagged `squadlink-lite-v*`). Fixes accumulate under `## Unveröffentlicht`
   between releases; cutting one means renaming that heading to
   `## vX.Y.Z — YYYY-MM-DD`, not writing a second section. The commit is
   `release: prepare X.Y.Z` and touches only those three files.

`apps/companion/msix/AppxManifest.xml` carries a hardcoded `Identity/@Version`
that is **deliberately stale** (0.1.35.0, far behind the app version) — the MSIX job
rewrites it from `tauri.conf.json` as `"$ver.0"` before packing. Don't hand-sync
it and don't "fix" the mismatch.

## Architecture

Three Rust layers plus a React UI. The split matters: **all audio and networking
live in Rust**, never in the webview (this is what fixed OBS capture, device
selection and mic gain versus a webview-based client).

- **`crates/protocol`** — shared signaling message enums (`ClientMsg`/`ServerMsg`).
  Single source of truth for the wire format; both the server and the client depend
  on it, so a change here is a protocol change on both sides at once.
  **No cross-version compatibility, by decision (0.4.0):** `ClientMsg::Join`
  carries `proto` = `PROTOCOL_VERSION` (currently 3); the server refuses anything else with
  the terminal `protocol-mismatch` error and closes the socket, and a join
  frame that does not even deserialize is classified by its `"t":"join"` tag
  and refused the same way. Any wire change bumps the constant — no
  `#[serde(default)]` escape hatches, no fallback parsers (the bare `ChatMsg`
  read on the DataChannel is gone). `Join` also carries a mandatory
  per-connection `secret` that binds the `user_id`: a reconnect may supersede
  its own id only with the same secret, and `id-in-use` is terminal too. Both
  error codes are constants in this crate (`ERR_PROTOCOL_MISMATCH`,
  `ERR_ID_IN_USE`); the client matches on them to stop reconnecting.
- **`apps/companion-core`** — the headless engine, and the interesting part of the
  codebase. Builds as both a lib (`companion_core`) and a standalone binary.
  - `lib.rs` — `Engine` + `EngineConfig`, and the `UiEvent` enum. The engine pushes
    state to a `Sink` callback rather than being polled; the Tauri layer forwards
    those events to the frontend. `ChanState` holds per-channel state.
  - `mesh.rs` — one `RTCPeerConnection` per peer, ICE, renegotiation, `rekey()`.
    Glare rule: for any peer pair, the **lexicographically smaller userId offers**;
    the larger one waits. Applies to both the initial offer and re-keying. The
    link watchdog's relink ignores the rule, so both sides can end up in
    `HaveLocalOffer`; `on_offer` resolves that collision instead of failing —
    the smaller id keeps its offer and ignores the peer's, the larger id drops
    its half-built PC and answers. Keep any new offer path glare-aware.
  - `audio.rs` — cpal capture/playback, resampling (device rate ↔ 48 kHz — mandatory,
    WASAPI shared mode forces the device mix rate), RNNoise, DSP chain, the 20 ms
    mixer clock. The encoder prepends the target header via `TxPrefix`: the
    talk target is **fixed at encode time** and travels with the frame, so the
    seal task stays target-agnostic.
  - `target.rs` — codec for the per-frame target header in front of the Opus
    bytes (byte 0: HOME bit, ALL bit, tag count 0–8; then n × 4-byte tags =
    first 4 bytes of SHA-256 of the canonical channel name). It rides **inside**
    the sealed payload (`AUDIO_SEALED ‖ gen ‖ seal(header ‖ opus)`; pre-key
    `AUDIO_RAW ‖ header ‖ opus`), so the RX gate (`mesh.rs::admit_payload`) runs
    **after** unsealing: unseal → parse header → `ChanState::admit`. Channels
    are a receive filter, not a confidentiality boundary — everyone in the room
    gets every packet and the room key. Serverless 1:1 mode has no header.
  - `crypto.rs` — hybrid post-quantum session handshake (ML-KEM-768 + X25519 → HKDF →
    ChaCha20-Poly1305), layered *on top of* DTLS over the DataChannel. Two
    symmetric layers ride on it: per-peer pairwise `Session`s seal chat and ship
    the room key; a single `RoomAudio`/`RoomKey` seals **group voice** — one
    room-wide key so a frame is sealed ONCE and fanned out (preserving
    encode-once). The authority (smallest `user_id`) mints + rotates it (on
    join/leave/manual-rekey) and distributes it sealed over the pairwise
    sessions; a rekey grace defers the send-switch so no audio drops.
    Two consequences of "authority = smallest id" that bit once already:
    ids are random, so a **later** joiner can become authority — it must learn
    the live generation via `CtrlMsg::RoomGen` before minting, or it starts at
    generation 1 and every member rejects that key as stale (silence both ways).
    And the key only ever travels the pairwise session **with the authority**, so
    an unreachable authority (STUN-only, strict NAT) leaves a peer keyless on
    otherwise-healthy links — it is neither heard nor hears (raw audio is only accepted before the first key).
    Encode-once rules out serving that peer plaintext, so the engine warns
    instead (`KEYLESS_WARN_AFTER`). Each pairwise session also exposes a
    **per-peer PQC fingerprint** (`UiEvent::Secure { fingerprint }`, shown in the
    roster for out-of-band comparison); it is cleared when the session is gone,
    never kept from a stale one.
  - `signaling.rs` — WS client to InitConnection, keepalive, reconnect with backoff.
  - `serverless.rs` — the no-server 1:1 mode: base64 copy-paste SDP exchange,
    non-trickle ICE, STUN only (no TURN, since there is no cred server).
  - `selfcheck.rs` — network diagnostic with no external test peer: a local
    two-`RTCPeerConnection` DataChannel echo proves send/receive, a public STUN
    reflexive candidate proves outbound UDP works, plus a signaling reachability
    probe.
- **`apps/companion/src-tauri`** — thin Tauri v2 shell: ~89 `#[tauri::command]`
  handlers (44 in `lib.rs`, 45 `sg_*` in `singularity.rs`) that validate input at the IPC boundary and drive the engine. Windows-only
  extras live here behind `#[cfg(windows)]` — Raw Input PTT (a `WH_KEYBOARD_LL` hook
  does *not* keep firing under a fullscreen/elevated game) and WASAPI per-session
  audio ducking. `main.rs` is a stub that calls `lib.rs::run()`; `run()` carries
  `#[cfg_attr(mobile, tauri::mobile_entry_point)]` because Tauri mobile builds the
  app as `--lib`. Desktop-only plugins must stay behind `cfg(desktop)`, or the
  Android build breaks.
  - `control.rs` — local control API for external controllers (Stream Deck,
    Bitfocus Companion, scripts): a WS server bound to `127.0.0.1` with a
    per-start token written to `control.json` in the app config dir; first
    frame must be `{"t":"auth","token":…}`, three bad tries drop the socket.
    It owns **no** feature logic — commands are forwarded to the webview, which
    reports state back via the `control_state` command, so mute/channel state
    has one owner and cannot drift. `e2e/desktop.sh` probes this API to prove
    the app booted.
- **`apps/companion/src`** — React UI. `App.tsx` is the whole mesh app (~2.4k lines);
  `Overlay.tsx` is the separate in-game overlay window.
- **`server/init`** — InitConnection: axum + tokio-tungstenite, in-memory rooms, no
  DB. Also serves the multilingual marketing site (`i18n.rs`) and the `/j/:code`
  share landing.
  - `auth.rs` — room join token = `HMAC-SHA256(ROOM_AUTH_SECRET, room)` hex. The
    binary's `mint` subcommand produces invite tokens. Fail-closed (see gotchas).
  - `turn.rs` — ephemeral coturn `use-auth-secret` REST credentials
    (`username = "<expiry>:<user_id>"`, `credential = base64(HMAC-SHA1(secret, username))`).
    coturn validates the HMAC itself, so there is still no account store. Enabled
    only when both `TURN_SECRET` and `TURN_URLS` are set.
  - `tls.rs` — self-signed cert generated on first run and **persisted**, so the
    SHA-256 fingerprint clients pin as `CERT_SHA256` stays stable across restarts.
  - `sessions.rs` — in-memory room/roster state.
  - `i18n.rs` — every string of the server-rendered site, hardcoded for **5
    languages** (EN/DE/IT/ES/FR; `?lang=` > `Accept-Language` > English).
    ~1.5k lines, second only to `main.rs` — adding one page string means
    adding five `match` arms, not one.
    The home page also carries a dated status table and the target picture
    (`road_text`, states in `ROAD_STATE`): update both when a part is
    released, rolled out to the test server, or newly planned.
  - `assets/` — brand assets compiled into the binary (`include_str!`/
    `include_bytes!`) and served at `/assets/logo.svg` + `/assets/og-image.png`,
    so a deploy needs no files copied onto the host. `og-image.png` is rendered
    from `og-image.svg` (scrapers don't render SVG) — regenerate with
    `rsvg-convert -w 1200 -h 630 og-image.svg -o og-image.png` and the
    JetBrains Mono font installed.

- **`crates/singularity-protocol`** — wire types and pure rules shared by the
  Singularity server and client (`ClientMsg`/`ServerMsg`, `Snapshot::apply`,
  `clean_name`, `member_fingerprint`, the `perm` bits) plus, in `voice.rs`, the
  voice wire format (datagram/bundle packing, nonce and AAD layout) so server,
  client and `sg-load` share one implementation. It has its **own**
  `SINGULARITY_PROTOCOL_VERSION` (14
  since the admission of new members, 2026-12-29: self-assignable roles
  and questions, rules with the waiting mark and the proof of consent,
  asking everyone again with a deadline, welcome and start channel;
  schema 15 in three steps, `plans/2026-12-26-singularity-onboarding.md`,
  built up to the UI, the UI unseen on a screen, not rolled out; the
  forum spec's "begins at 14" now means the next free number); 13 was
  reactions, mention counters with roles and everyone, and the viewers
  of a restricted channel, schema 12
  (`plans/2026-12-26-singularity-protokoll-13.md`); 12 was the
  visibility of categories and channels, schema 11; 11 was the mute by a moderator, address bans and the owner
  transfer; 10 was roles with a rank, kick, ban, moving members
  and the settable server password; what the test
  server LXC 115 runs is in the newest rollout note of
  `docs/superpowers/plans/2026-12-23-singularity-4a-text.md`. An app build
  in `test-build/` only connects to a server of exactly its protocol),
  matched exactly via
  `Hello { proto }` and independent of the mesh `PROTOCOL_VERSION` in
  `crates/protocol` — bumping one never implies the other. Same no-shims rule:
  no `#[serde(default)]` on wire types.
- **`server/singularity`** — `subraum-singularity`, the persistent self-hosted
  server (EXPERIMENTAL, behind the app's `sa.servermode` switch: members,
  roles and moderation, channel tree and visibility, admission, invites, owner code,
  voice "Funk" with whisper, text, files, link previews). axum WS, SQLCipher
  DB (`db.rs`, `store.rs`), own self-signed TLS (`tls.rs`), per-IP throttling
  (`throttle.rs`), connected members (`hub.rs`), files and their tickets
  (`files.rs`), link previews (`preview.rs`). `view.rs` is who sees which category and channel
  (`Visibility`, see "Singularity visibility rules"). `voice.rs` is the voice control plane (occupancy, modes,
  key relay, WS-fallback frames, commander per channel), `voice_targets.rs`
  the whisper targets (per sender and slot a maintained recipient set;
  `voice.rs` turns its changes into ready-to-send messages under the hub
  lock), `voice_udp.rs` the UDP router (session table, per-listener bundling
  every 10 ms, rate and size limits, counters `VoiceStats`),
  `voice_send.rs` the hand-over of finished datagrams to the OS: one by
  one, or with `VOICE_SEND_BATCH` > 1 on Linux through `sendmmsg` (off by
  default until measured; work order `Enhancements.md`, the user's file).
  `SG_TEST_SEND_BATCH=32` makes every in-process test server (server and
  client tests) use the batched path. Subcommands
  `owner-code` and `invite`. Deploy: `deploy/singularity/` (env table in its
  README).
- **`apps/singularity-client`** — client core used by src-tauri
  (`src-tauri/src/singularity.rs`, the `sg_*` commands): per-server identities,
  the passphrase vault (`vault.rs`) plus OS keystore for "remember"
  (`keystore.rs`), the connection (`conn.rs`) with pinned TLS (`tls.rs`), and the
  `Manager` that owns all servers and emits `ClientEvent`s. `bin/sg-smoke.rs` is
  the headless client `e2e/singularity.sh` drives. `kem.rs` is the per-session
  X25519 + ML-KEM-768 key exchange and `src/voice/` the voice engine without
  audio devices (`keys`, `jitter`, `core`, `driver`: UDP session, WS fallback,
  sender keys, reorder buffer); its interface is Opus frames. `bin/sg-load/`
  (`main.rs`, `args.rs`, `participant.rs`, `stats.rs`) is the headless load
  tool (N simulated members in one process, real sealing and packet sizes).
  In src-tauri, `funk.rs` joins the voice engine to the shared audio path
  (mesh OR server voice owns it, never both) and the `sg_voice_*` commands
  (`sg_voice_join`, `sg_voice_leave`, `sg_voice_set_state`,
  `sg_voice_set_trust`, `sg_voice_set_e2e_only`, `sg_voice_allow_standard`,
  `sg_voice_current`) in `singularity.rs` drive it. Every session start
  (mesh `connect`, the serverless offers, `sg_voice_join`) holds
  `AppState.audio_owner` from its busy check until the session is stored;
  stop, transmit and setter commands never take it. The audio pipeline is
  `companion_core::AudioRig`: dropping it does NOT stop its threads, its
  owner must set `stop` (the mesh engine's and `funk::Funk`'s `Drop` do).
  The UI lives in `apps/companion/src/singularity/` (pure logic in
  `src/lib/singularity.ts`; the transmit intent shared by mesh and Funk in
  `src/lib/transmit.ts`), behind the off-by-default `sa.servermode` switch —
  with it off, App renders exactly as before.

- **`streamdeck-plugin`** — the Stream Deck plugin, plain Node/JS (no Rust, no
  build step): `org.raumdock.subraum.sdPlugin` is the shipped folder —
  `bin/plugin.js` is socket wiring only, every pure piece (control-API
  frames, control.json discovery, backoff, key rendering) lives in
  `bin/lib.js` so `test/*.test.mjs` can import it. `generate-icons.mjs`
  renders its key art with `sharp`, `pack.ps1` zips it locally and
  `test-harness.mjs` drives it without a deck. CI's `streamdeck`
  job in `build-companion.yml` does `npm ci --omit=dev` inside the `.sdPlugin`
  folder and zips it to `subraum.streamDeckPlugin`. It talks to `control.rs`
  over the loopback WS — protocol changes must land on both sides.

`apps/web-participant` is a concept only (`CONCEPT.md`, no code). `deploy/` holds
the docker-compose stacks, `turnserver.conf`, and `pull-installer.sh` (the target
of the CI forced-command deploy key). Per-topic docs live in `docs/`: shipped
platforms (`LINUX.md`, `MACOS-IOS-PLAN.md`, `MSIX-PACKAGING.md`,
`STORE-SUBMISSION.md`, `STORE-LISTING.md`, `PRIVACY-POLICY.md`,
`STREAMDECK.md`, `FLEETPLANNER-DEEPLINK.md`) and **unbuilt concepts** —
`TURN-RELAY-FALLBACK-CONCEPT.md`, `NATIVE-VIDEO-CONCEPT.md`,
`VIDEO-FILESHARING-CONCEPT.md` describe designs with no code behind them, so
don't read them as documentation of what exists. `AUDIT-2026-10-18.md` is the
full code audit: what was fixed (with commits) and, under "Entschieden und
umgesetzt (2026-10-20)", the decision + commit for every design question it
raised. Only the Impressum TODO is still open — read those sections before
re-auditing the same ground or re-opening a settled decision.

Encode-once fan-out is the load-bearing performance assumption: Opus encodes
once per 20 ms frame regardless of peer count, the frame is sealed once, and
`pc.rs::AudioOut` turns it into ONE RTP packet whose payload (a shared `Bytes`)
goes to every peer. Since the port to `webrtc` 0.21 (the async layer over the
sans-IO `rtc` crates) a local track binds to exactly one peer connection, so
each peer has a `TrackLocalStaticRTP` of its own that stamps only its SSRC and
the negotiated payload type; SRTP is per peer in the library. Do not move the
encode or the seal into the per-peer path. The old shared-track design is what
`spikes/track-fanout/` (webrtc 0.11) verified. Other things `pc.rs` carries
because the library has no equivalent: the connection state (no getters, only
handler events), close-on-drop (a dropped peer connection keeps its driver and
sockets), and a 5 s bound on the non-trickle gathering wait. Handler callbacks
run on the connection's driver task: spawn anything that waits. `pc.rs` binds
no socket on IPv6 unique-local addresses (`usable_local_ip`): the library drops
a socket whose read fails with "no route to host", which macOS reports there
after the STUN request, and ICE then hung on a pair it had already validated
(one connect in five between two meshes on one machine). Do not remove the
filter without repeating that measurement.

## Conventions and gotchas

- **The Windows app is compiled only by `build-companion.yml`.** The test
  suite (`test-all.sh`, `test.yml`) builds src-tauri on Linux, so a green
  suite says nothing about Windows: after the Tauri 2.13 bump the Windows
  build was red for three days unnoticed. Check that workflow after any
  change to src-tauri's dependencies or `#[cfg(windows)]` code. Two traps:
  `webview2-com` and `windows-core` in `src-tauri/Cargo.toml` must be the
  versions Tauri itself resolves (`cargo tree -i webview2-com --target
  x86_64-pc-windows-msvc`), or the COM cast in `disable_browser_accelerators`
  no longer compiles; and every `windows-sys` item needs its feature named
  in our own `Cargo.toml`, not switched on by some other crate.
- Windows-only code is gated `#[cfg(windows)]` and **must** have a Linux fallback —
  global PTT is Windows-only, but the in-app PTT button works everywhere.
  Off Windows the webview feeds its own key events to the same key handling
  (`key_edge` / `keys_reset` in `lib.rs`), so bound keys work while the
  window has focus; no mouse or gamepad buttons there.
- Language split: code, comments, doc-comments and commit messages are **English**;
  user-facing prose (`README.md`, `CHANGELOG.md`, `docs/STORE-LISTING.md`, the UI
  strings, the site copy in `i18n.rs`) is **German** first. Match whichever side of
  the line you're editing.
- Linux runtime: `main()` sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` +
  `WEBKIT_DISABLE_COMPOSITING_MODE=1` if unset — webkitgtk 2.42+ DMABUF renderer
  gives a blank window on many GPU/driver combos.
- `tauri.conf.json` bundle target is `"all"`: each host builds its own natives —
  Windows → `nsis`+`msi`, Linux → `deb`+`rpm`+`appimage`, macOS → `dmg`+`app`.
  The Linux AppImage bundles webkit2gtk/GTK/libsoup internally (linuxdeploy-plugin-gtk)
  so it runs on rolling distros with no system webkit. `bundle.linux.deb.depends`
  declares deb runtime deps.
- Vite `build.target` must stay `esnext` — esbuild 0.28 errors when Tauri's default
  lower target forces it to downlevel. `optimizeDeps.esbuildOptions.target`
  is `esnext` for the same reason: without it the dev server fails on
  highlight.js while `pnpm build` still passes.
- The Tauri CSP is strict (no `null`, no wildcards). Adding an outbound host means
  editing the CSP in `tauri.conf.json`.
- Loopback detection parses the URL **host**, never a substring: `ws://` is allowed
  only for `localhost`/`127.0.0.1`/`::1`, otherwise `wss://` is enforced
  (`server_url_ok`, unit-tested). Don't loosen this.
- The InitConnection server is **fail-closed**: without `ROOM_AUTH_SECRET` it refuses
  to start unless `ALLOW_OPEN_AUTH=1` (dev only). Server env vars are tabulated in
  `README.md`.
- `subraum-singularity` is **fail-closed** on its data key: without `DATA_KEY`
  (at least 16 characters) it refuses to start unless `ALLOW_PLAINTEXT_DATA=1`
  (dev only), and a wrong key is detected and the DB left untouched. Behind a
  reverse proxy set `TRUSTED_PROXIES` (IPs/CIDRs) — otherwise every client
  shares the proxy's IP for the per-IP limits; `X-Forwarded-For` is honoured
  only from loopback and listed proxies, and an invalid entry is a start error.
- **Singularity text (part 4a) rules:** text is never called encrypted
  without the operator caveat; the fixed wording above every history is
  "Text und Dateien kann der Betreiber dieses Servers lesen." Message text
  is untrusted: it is rendered from the tree of `src/lib/markdown.ts`
  (no HTML node, no image node) as React elements, never as HTML; the
  webview never fetches an address because a message contains it; links go
  through the `open_link` command (`link_ok`, http/https only) to the
  system browser. A mention is a token naming an id (`<@user-id>`,
  `<#channel-id>`, `src/lib/mentions.ts`) and one more node of that tree:
  the name shown comes from the reader's own snapshot, never from the
  message, and a name typed by hand is plain text. Since protocol 13 the
  server reads the tokens (`mentions_in`): `<@user-id>`, `<@&role-id>` and
  `<@everyone>` make unread-mention rows for who may read the channel and
  nobody else; the shapes must not change. Role and everyone mentions need
  `MENTION_ROLES`, which every member holds (owner decision), so the guard
  is the limit per member in `ws.rs` (`BroadLimit`: 3 in 10 s, 6 in 60 s;
  the message is stored, the mention not honoured): do not weaken it. An
  edit never adds a mention. The OS notification for a mention is built
  only by `notifyText` (`src/lib/notify.ts`, plain text, 140 characters);
  the mention sound comes from Rust (`mention_cue`, `audio.rs::play_cue`
  opens the output device alone when no session runs), never from the
  webview.
  The same holds for coloured code: `src/lib/highlight.ts` turns the
  highlighter's tree (lowlight, a fixed set of grammars) into its own
  node type and the view draws React elements; never add
  `dangerouslySetInnerHTML`. A heading needs a space after its marks
  (`# Title`), so `#name` stays text. Emoji are Unicode characters from
  a list that ships with the app (`src/lib/emoji-data.json`, written by
  `scripts/gen-emoji.mjs` from Unicode and CLDR files that are not
  committed); nothing is fetched for them.
  Messages are named `(origin server, id)` and edits and
  deletions are stored as events (`message_events`), for the federation of
  part 7; a deletion erases every stored copy of the text. Spec and plan:
  `docs/superpowers/specs/2026-12-23-singularity-4-text-design.md`,
  `plans/2026-12-23-singularity-4a-text.md`.
- **Singularity files (part 4b) rules:** the webview never reaches a
  server and never names a path: files are picked in Rust and named by a
  handle (`sg_file_pick`), sent and fetched by the client core over HTTP
  with the control connection's certificate rule
  (`apps/singularity-client/src/files.rs`), authorised by one-time tickets
  from the WebSocket (`server/singularity/src/files.rs`). Whether a file
  is a picture is decided by its first bytes (`sniff_image`), on the
  server at upload and again in the shell before bytes reach the webview
  (`sg_file_image`); only PNG, JPEG, GIF and WebP up to 10 MB are shown,
  everything else is download-only and never opened. On the server a file
  is sealed with a key derived from `DATA_KEY` and held in memory whole
  while it is transferred (`FILE_MAX_MB` ≤ 512, four transfers at a time).
  A transfer keeps its place until its last byte is handed over
  (`files::pieces`) and loses it when the reader stalls for `SEND_STALL`
  or `transfer_time(size)` is over; do not hand a download's bytes to the
  response in one piece again, that frees the place before they are sent.
  A file dropped onto the text view or pasted into the composer is the
  one case where content passes the webview (HTML5 `drop`/`paste`; the
  window keeps `dragDropEnabled: false`, the channel tree's drags need
  it): the webview still names no path, it hands the bytes to
  `sg_file_take` as the raw request body (`tauri::ipc::Request`, name
  percent-encoded in the header `sg-file-name`), and the shell cleans the
  name and keeps the bytes in memory under the same kind of handle
  (`Picked::Taken`), at most 64 MB a file and 256 MB waiting
  (`MAX_TAKEN_BYTES`, mirrored by `TAKE_MAX_BYTES` in `sgtext.ts`);
  larger files go through the dialog. A pasted item without a real name
  is named by its sniffed bytes (`pastedName`), never by the MIME type
  the webview reports.
- **Singularity 4c rules:** link previews are fetched by the **server**
  (`server/singularity/src/preview.rs`), never by a client; do not loosen
  its fence (http/https on standard ports, every resolved address public,
  connect to the checked address, every redirect checked again, size and
  time limits) and keep `Fetcher::lenient` out of anything but tests. The
  **GIF search is the one deliberate exception** to "the client fetches no
  foreign address" (user decision 2026-12-24, because KLIPY's terms
  demand client-side requests and forbid re-hosting): the webview asks
  `api.klipy.com` with the operator's key from the snapshot
  (`Snapshot.gif_key`, `GIF_API_KEY`) and shows pictures from
  `static[12].klipy.com` only. A GIF in a message is a reference
  (`GifRef`), checked by `gif_ok` on the server, in the shell and again in
  the UI (`src/lib/gifs.ts`) before an address reaches an `<img>`. KLIPY's
  ad items are never rendered. The CSP lists exactly those four hosts.
- **Singularity moderation rules:** every role has a `rank`; a member
  acts only on members and roles strictly below its own highest rank and
  never hands out a right it does not hold (`may_shape_role`, `rank_of`).
  Deleting another member's message follows the same rule
  (`delete_message`: `MANAGE_MESSAGES` and a higher rank than the
  author's; a departed author stands at rank 0).
  The checks live in the store functions, inside the transaction that
  makes the change (`store.rs`, section "moderation": `above`, `actor`),
  not in `ws.rs` and never in the UI alone (`src/lib/moderation.ts` only
  decides what is offered). The owner role is never edited, and never given or
  taken by `SetMemberRoles`: the owner code makes owners (`ClaimOwner`),
  and an owner may hand its role over (`TransferOwner`); built-in roles
  keep their rank. A ban names the member's key (`bans.sign_pub`), never its
  name; a kick is a forced departure (`left_at`), the key may register
  again. `VoiceMove` ends the member's voice session on the server and
  tells its client where to join (`VoiceMoved`), so a client that ignores
  it is out of the old channel all the same. Each of these writes a line
  to `audit`. A mute by a moderator (`VoiceServerMute`, `MUTE_MEMBERS`,
  higher rank) is enforced on the server and nowhere else: `Inner::route`
  in `voice.rs`, the one place the UDP path and the WebSocket fallback
  share, drops every frame of a muted member, channel talk and all whisper
  slots. It is stored (`users.server_muted`), loaded at start
  (`load_server_mutes`), kept by user and not by voice session, and ends
  only by an unmute or with the membership; `Member.server_muted` and
  `VoiceStateInfo.server_muted` show it to everyone. A ban may also block
  an address (`Ban { ip }`, `bans.addr`): the one the member is connected
  from at that moment (`Hub::ip_of`, known only while connected; no
  address is stored for anyone who is not being banned), an IPv4 address
  as it is, an IPv6 address as its /64 (`address_key`). `ban_address`
  refuses loopback and everything in `TRUSTED_PROXIES`, so do not bypass
  it; a blocked address is refused with `banned` at `Register` and
  `Login`, and `Unban` lifts key and address together. `TransferOwner`
  is the one command that moves the owner role (an owner only; the old
  owner becomes an admin, one transaction); `SetMemberRoles` still never
  touches it. Not built: rights per channel (only who sees a channel
  can be set, see the visibility rules), closing the connections of other members behind a freshly
  banned address (they are refused at their next login).
  The server password (asked at registration together with the invite)
  starts as `SERVER_PASSWORD` and can be set, changed or removed from the
  app with `MANAGE_SERVER` (`SetServerPassword`); from the first such
  command on the database's value counts and the configuration's no longer
  (`meta.server_password`: absent, empty for "removed", or salt and
  SHA-256). That hash is fast: the guard against guessing is the per-IP
  throttle, not the hash.
- **Singularity visibility rules:** a category or a channel is seen by
  everyone or only by listed roles and members (`Access`: `Everyone`,
  `Inherit` for a channel, `Only { roles, users }`; allow lists only, no
  denies). The rule is `singularity_protocol::sees`: a member sees a
  channel if it holds `MANAGE_CHANNELS`, or if the access in force (the
  channel's own, else its category's) admits it; a category is seen by who
  its own access admits and by who sees a channel in it. **Who manages
  channels sees everything**, so a private channel is private towards
  members, not towards owner and admins.
  - **Two functions decide, nothing else does:**
    `Visibility::sees_channel` (does this member see it) and
    `Visibility::viewers_of_channel` / `viewers_of_category` (who gets an
    event about it), in `server/singularity/src/view.rs`.
    `store::visibility(c)` reads the whole answer; `store::seen_channel`
    is how a command gets a channel a member named.
  - **A channel a member does not see answers `not-found`,** never
    `forbidden`: exactly like one that does not exist, on every command
    (text, files, search, voice join, mode switch, moving a member). A
    member in such a voice channel is "not in voice" to who does not see
    it (`VoiceMove`, `VoiceCommander` answer `not-in-voice`).
  - **The tree leaves the server in two places only:** the snapshot
    (`Visibility::visible`) and `ws::resync`. No command sends a
    `ChannelUpserted`, `ChannelDeleted`, `CategoryUpserted` or
    `CategoryDeleted` itself: it changes the database, and `ws::view`
    (called under `mutate` by every command that can change roles,
    members, access or the tree) sends each connected member the
    difference of its own view (`view::shift`): hidden = deleted, shown =
    upserted. `resync` also ends voice sessions in channels that went out
    of sight (`VoiceEnded { reason: "no-access" }`) and hands the view to
    the voice plane (`VoiceHub::set_view`). `VoiceState` is sent by
    `ws::tell_voice_state` only: to the viewers of the channel, and `None`
    only to who saw the member before.
  - **`Hub::broadcast` refuses what is not for everyone**
    (`hub::for_everyone`, a `match` without a catch-all): a new
    `ServerMsg` must be placed there before it compiles. Text events go to
    `store::text_readers`. Add no sender past these; the test
    `the_tree_and_voice_states_leave_through_one_door` reads `ws.rs` for it.
  - Positions are counted per viewer (no holes where hidden things stand).
    The lists are told only to who manages channels (`GetAccess`); everyone
    else learns `restricted` (the lock). A channel is created with its
    access in one transaction (`create_channel_with`).
  - Whisper: a listed channel the sender does not see matches nobody; two
    commanders are in one circle only if each sees the other's channel
    (`World::sees` in `voice_targets.rs`).
  - **Known limits (decided, do not "fix" without asking):** the operator
    reads text and files anyway; the moderation log names channels to who
    may read it; what a member saw before it lost access it has seen (a
    file ticket stays valid its few minutes); a whisper to a *person*
    reaches it in a channel the sender does not see and tells the sender
    that it is in voice, with the channel's id but not its name; the
    member list is the same for everyone. No rights per channel, no deny
    lists. Spec and plan:
    `docs/superpowers/specs/2026-12-25-singularity-sichtbarkeit-design.md`,
    `plans/2026-12-25-singularity-sichtbarkeit.md`.
- **Singularity admission rules** (protocol 14): a member waits
  (`users.pending`) while rules are in force it has not consented to, or a
  required at-join question is unanswered, and again when a version that
  asks everyone passes its deadline without its consent.
  - **The mask:** a waiting member has no rights, rank 0 and no view. Four
    readers apply it, nothing else: `store::perms_of` (0),
    `store::rank_of_user` (0), `store::members_with` and `store::load_view`
    (`u.pending = 0`, so it is not in `Visibility` at all and sees nothing,
    even with `MANAGE_CHANNELS`). Its roles stay stored; `Snapshot::perms_of`
    and `rank_of` mirror the mask on the client. Its snapshot is bare
    (itself, `onboarding`, nothing else); admission and waiting again
    reach it as a whole `ServerMsg::Snapshot`, read by `ws::read_snapshot`
    and nowhere else.
  - **What a waiting member may send** is `ws::allowed_while_pending`, a
    `match` without a catch-all (Ping, SetName, Leave, ClaimOwner,
    GetRules, AcceptRules, GetQuestions, SetAnswers); everything else
    answers `pending` before it reaches a handler. A new `ClientMsg` must
    be placed there.
  - **"Everyone" in `hub::for_everyone` means every admitted member:**
    `broadcast` and the other fan-outs skip waiting connections.
    `OnboardingChanged` is not for everyone: `ws::onboarding_for` builds it
    per member (its start channel is resolved per viewer).
  - **Self-assignable roles:** `may_self_assign` (not built-in, rank 0, no
    right outside `perm::SELF_ASSIGN_ALLOWED`: see, join, speak, write,
    attach, open threads) is checked at marking and again whenever an answer
    gives the role. The test `every_right_is_sorted_into_allowed_or_forbidden`
    walks every bit of `perm::ALL`: a new right fails it until it is sorted
    into the allow list or `NEVER_SELF_ASSIGNED`. Marking does not change
    rank or rights; the role must already qualify.
  - **`MANAGE_ONBOARDING`** (bit 21; owner and admin by default) amounts
    to: marking any role that qualifies and taking it (so reaching what it
    opens), the questions, the rules (a version for everyone at once makes
    every member without consent wait and leave voice), welcome, start
    channel and the clean-up days. Owners never wait.
  - **The proof of consent** (`rule_consents`: key, fingerprint, version,
    time; no reference to `users`) is kept while the key is a member and
    one year after it left (`store::sweep_consents`, owner decision), then
    deleted; the deploy README tells operators to name it in their privacy
    statement. Readers: the member itself and `VIEW_AUDIT`, also by
    fingerprint. A member re-admitted after a deadline needs its consent
    only, no new required answers.
  - **Start channel** (owner requirement B22): `Visibility::start_channel`
    is the one resolution: the configured channel if it is a text channel
    the member sees, else the first text channel in tree order it sees,
    else none. The admin page sets it or resets it to "Standard"; a
    configured channel the actor does not see is reported as none and
    kept. Spec and plan:
    `docs/superpowers/specs/2026-12-25-singularity-onboarding-design.md`,
    `plans/2026-12-26-singularity-onboarding.md`; e2e: `bash e2e/onboarding.sh`.
- **A display name never identifies a whisper target** (user rule, 2026-12-23):
  names only help choosing. A whisper list stores user ids and pins each
  person's fingerprint (`WhisperList.pins`); a person that shows another
  fingerprint gets no whisper key. A list is either a group list (persons)
  or a room list (channels), never both. Test tools select members by
  `fp:<fingerprint>` when a name is not unique.
- **Singularity voice (Funk) rules — do not relax:**
  - UDP never passes a reverse proxy: the voice port is published straight
    from the container (`VOICE_PORT`, `VOICE_PUBLIC_PORT` when the outside
    port differs; `VOICE_CHANNEL_MAX` 2–1000, default 100, anything else is a
    start error). When UDP is blocked, audio falls back to binary WebSocket
    frames.
  - Command limit per authenticated connection: 20 commands/s, burst
    `max(100, 2 × VOICE_CHANNEL_MAX + 50)` (250 at the default) — sized for a
    mass rejoin (server restart) into a full E2E channel, where a present
    member sends up to two `VoiceKeys` per newcomer. Don't shrink it.
  - Address validation: the server never sends voice to a UDP address that has
    not echoed its cookie (reply to a new address is a cookie no larger than
    the probe; same on every address change, audio keeps going to the old
    address meanwhile). Otherwise the server is an amplifier.
  - A channel in E2E mode (`Channel.e2e`) is undecryptable by the server, and
    a client in E2E mode **never accepts a server secret**. A sender key is
    never used twice with the same counter (one key = one voice session of
    the sender + one epoch). No speaker cap anywhere ("loudest N" etc.).
  - Server voice is **push-to-talk only** — no open mic, no voice activation —
    so "who is silent sends nothing". Mesh behaviour is unchanged.
  - The client shows every user its voice core treats as in my channel (its
    key recipients in E2E mode, `peer` voice events) and flags anyone the
    server's channel list does not show ("nicht in der Kanalliste"). A
    member's keys never change within a connection.
  - What may be sent is decided in the voice core (`voice/core.rs`), never
    in the UI alone: "Nur E2E senden" (`set_e2e_only`, `allow_standard`,
    event `channel_lock`; the agreement lasts one session and one mode) and
    the whisper setup (`Manager::voice_set_trust`: lists and expected
    fingerprints in one step with a revision; the client checks them
    against its own member list, and a session that was handed nothing
    valid releases no whisper key, `HELD_NO_TRUST`). Headless tools must
    hand in a setup too (`sg-smoke` pins what it selects, `sg-load` calls
    `set_distrusted(&[])`).
  - Server-to-client voice peer lists (`VoiceJoined.peers`) are not chunked:
    about 170 KB at 100 occupants. Accepted.
  - Do not export `MSYS_NO_PATHCONV` in the Git Bash session that runs
    `bash e2e/*.sh`: `bash e2e/test-all.sh` from a session with
    `MSYS_NO_PATHCONV=1` exported failed at `docker build` with
    `path "/d/Projekte/…/e2e" not found`; without the export it passes. The
    scripts set the variable themselves where they need it. Only the bare
    `docker run` examples above need it set.
- **Pinned TLS verifies the handshake signature on both sides.** The
  Singularity client's pinned-cert verifier (`apps/singularity-client/src/tls.rs`)
  and, since 2026-12-25, the mesh's (`companion-core/src/signaling.rs`,
  `pinned_config`) check the fingerprint **and** the handshake signature
  against the pinned cert's key; before that the mesh accepted anyone who
  showed the public certificate. The mesh's pinned connection builds its
  config with the aws-lc-rs provider (ring's `default_provider` is
  deprecated in rustls); the process default stays ring. Never return
  `HandshakeSignatureValid::assertion()` unconditionally again; the test
  `the_pinned_certificate_without_its_key_is_refused` guards it.
- **TURN is not deployed.** Production `subraum-init` runs without
  `TURN_SECRET`/`TURN_URLS` and no coturn exists, so `ServerMsg::Turn` is never
  sent and the client's "TURN-Relay-Fallback" toggle does nothing (verified
  2026-07-30). Never write user-facing text that recommends enabling the relay —
  the 0.2.1 keyless warning made that mistake. `deploy/turnserver.conf` and the
  compose stack are ready but unused; `turn.rs` is live code behind a dead env
  var.
- License is PolyForm Noncommercial 1.0.0, not MIT — despite `license = "MIT"` in
  the workspace `Cargo.toml`.

## Naming

The product was renamed from **RDOC SquadLink Lite** to **subraum** (tagline:
"encrypted communication", domain `subraum.cc`). What that does and does not
cover:

| Thing | Value |
| --- | --- |
| Product / `productName` / window title | `subraum` (lowercase, deliberate) |
| Domain | `subraum.cc` — replaced `squadlink.raumdock.org` |
| Tauri identifier | `org.raumdock.subraum` |
| Flatpak app-id | `org.raumdock.Subraum` (D-Bus name rules: no hyphens) |
| Microsoft Store listing | `Subraum Communicator` — `AppxManifest.xml` `Properties/DisplayName` must match the reservation exactly |
| Crate + binary | `subraum`, lib `subraum_lib` |
| Deep-link scheme | `subraum://` — `squadlink://` still registered + parsed |
| Release tag prefix | `subraum-v*` |

**Old clients are not supported** (decided 2026-10-22, shipped in 0.4.0): the
server refuses any other `PROTOCOL_VERSION`, the DataChannel has no fallback
parsers, and no code path exists to humour an older build. Don't add one.
What *does* stay compatible is **old links**, because people have them pinned
in Discord and on paper:

- **Both deep-link schemes work.** `DEEPLINK_SCHEMES` in `src-tauri/src/lib.rs`,
  `schemes` in `tauri.conf.json`, two `uap:Protocol` entries in
  `AppxManifest.xml`, and `LINK_SCHEMES` in `src/lib/links.ts` — change them together.
- **`squadlink.raumdock.org` stays in the Tauri CSP.** `baseFromInput()` derives
  the session host from a pasted share link, so an old `/j/<code>` link fetches
  the old host; CSP checks the pre-redirect URL, so removing it breaks old links.
- **The old host must keep proxying `/ws`, not redirect it** — see the Caddy
  snippet in `deploy/README.md`. A current client that followed an old
  `/j/<code>` link derives its WS URL from that host, and tungstenite does not
  follow redirects.

Deliberately **not** renamed — don't "fix" these:

- `crypto.rs::KDF_LABEL = b"rdoc-squadlink-pqc-v1"` — a domain-separation label
  baked into the PQC handshake. Changing it is a protocol break: renamed clients
  could not talk to any released build.
- The GitHub repo is still `cccdemon/RDOC-SquadLinkLite` — `REPO` in `App.tsx`
  and `pull-installer.sh` (update check / installer pull) must keep that slug
  until the repo itself is renamed.
- **MSIX `Identity Name = raumdock.org.RDOC-SquadLinkLite`.** The Store assigns
  package identity; the listing was renamed in place, so identity, package family
  and Store ID (9N9NR49QFBF4) are unchanged and Store installs keep updating
  across the rename. Rewriting it to a "subraum" spelling forks the package
  family and orphans every Store install. Only `Properties/DisplayName` carries
  the new name.
- Infra under `raumdock.org`: the deploy box `ve.raumdock.org`, the publisher
  name "Raumdock", `commercialusage@raumdock.org`, the RDOC-Suite Caddy.
- Host-side deploy state (download dir, installer systemd unit, Caddy vhost) —
  see the migration checklist in `deploy/README.md`.

## Public routing

Requests reach InitConnection through three hops, none of which live in this
repo — useful when a hostname "just doesn't resolve":

```
:443 → Proxmox DNAT (85.215.253.135) → LXC 101 "proxy", nginx stream, SNI map
     → 10.10.10.99:9443 (LXC 103, rdoc-suite-caddy, ACME DNS-01 via Cloudflare)
     → 127.0.0.1:8090 (the init container)
```

- The SNI map is `/etc/nginx/stream.d/minecraft.raumdock.org.conf` on LXC 101
  (misleading filename — it holds every hostname). `subraum.cc` is already
  mapped to the same backend as `squadlink.raumdock.org`.
- Caddy issues certs over DNS-01, so its Cloudflare token needs `Zone:DNS:Edit`
  on each zone it serves — including `subraum.cc`.
- There is **no IPv6 path**: the Proxmox host has no global v6 address and
  `net.ipv6.conf.all.forwarding = 0`. The AAAA record on
  `squadlink.raumdock.org` points somewhere this infrastructure cannot serve.
  Don't add AAAA records for new hostnames here.

Git remote: `https://github.com/cccdemon/RDOC-SquadLinkLite.git`
