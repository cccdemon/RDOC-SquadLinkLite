# B28 Beta channel with auto-update: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `subraum.cc/beta` offers a self-updating Windows beta app and a Linux server package, and publishing a new beta is one workflow run.

**Architecture:** The beta is the same source built with the Cargo feature `beta` and the config overlay `tauri.beta.conf.json` (own identifier, no link schemes, NSIS only, updater). A manual workflow builds app and server and puts them on the rolling GitHub release `beta`; the site only links there.

**Tech Stack:** Tauri 2.13, `tauri-plugin-updater` 2, React, GitHub Actions, ghcr.io, axum.

**Spec:** `docs/superpowers/specs/2026-12-31-beta-autoupdate-design.md`

## Global Constraints

- Release tag exactly `beta`, never with a number; marked prerelease.
- Identifier `org.raumdock.subraum.beta`, product name `subraum beta`; keystore service `org.raumdock.subraum.beta`.
- Version `<base>-beta.<run number>`; base from `tauri.conf.json`.
- A build without the feature behaves exactly as before.
- Never update without a click; never while in voice (Funk).
- `latest.json` is uploaded last and carries `singularity_proto`.
- UI strings German; site strings in EN/DE/IT/ES/FR; code and commits English.
- Production runs mesh protocol 2: the site change is ported to the line of the tag `prod-init-2026-12-31`, never built from `main`.

## Review Focus

- `latest.json` without or with a malformed `singularity_proto`: the update is still offered, without a protocol warning (Task 2).
- The person joins voice while the download runs: the install must not start (Task 2).
- "Jetzt aktualisieren" clicked twice: one download only (Task 2).
- `BETA_INVITE_URL` that is not a `subraum://s/` link or holds HTML: step 2 is hidden, never rendered raw (Task 5).
- First run of the workflow, when no release `beta` exists yet (Task 4).

## Tasks

### Task 1: The beta build variant

**Files:** Modify `apps/singularity-client/src/keystore.rs`, `src-tauri/Cargo.toml`, `src-tauri/src/lib.rs`, `src-tauri/src/singularity.rs`, `e2e/test-all.sh`; create `src-tauri/tauri.beta.conf.json`, `src-tauri/src/channel.rs`; modify `App.tsx`, `useServerMode.ts`, `ServerShell.tsx`.

**Interfaces:** Produces `channel::BETA: bool`, `channel::KEYSTORE_SERVICE: &str`, command `is_beta() -> bool`, `OsKeystore::for_service(&'static str)`, TS `src/lib/channel.ts` `BETA: boolean` (from `import.meta.env.VITE_CHANNEL === "beta"`).

- [x] Tests in `channel.rs`: the overlay (via `include_str!`) names the identifier and product, has empty `plugins.deep-link.desktop.schemes`, `bundle.targets == ["nsis"]`, an https updater endpoint and `KEYSTORE_SERVICE` equal to the identifier with the feature on, `org.raumdock.subraum` with it off.
- [x] `register_all()` and the argv/deep-link hand-over run only when `!channel::BETA`.
- [x] In the beta: server mode always active, its switch not shown, no "Mesh" tab, first tab a server, else "Entsperren", else "+"; the old GitHub update check off. vitest for the pure tab choice.
- [x] `test-all.sh` stage `tauri` also runs clippy and tests with `--features beta`.
- [x] Commit.

### Task 2: Update commands in the shell

**Files:** Create `src-tauri/src/update.rs`; modify `lib.rs`, `Cargo.toml` (optional dependency, enabled by `beta`).

**Interfaces:** Produces commands `beta_check() -> Result<Option<Offer>, String>`, `beta_install() -> Result<(), String>`; `Offer { version, notes, needs_proto: Option<u32> }`; error codes `in-voice`, `busy`, `no-update`, `failed`; event `beta-progress` (percent, 0 to 100).

- [x] Tests: `needs_proto(raw, own)` is `Some(15)` for 15 against 14, `None` for equal, missing, string or negative values; voice check refuses before the download and again before the install; a second install answers `busy`.
- [x] `on_before_exit` ends Funk (`funk::end_funk`) and disconnects the servers. (Built: it only ends Funk, so the app lives on if Windows refuses the installer.)
- [x] Without the feature the commands answer `unavailable`.
- [x] Commit.

### Task 3: The update bar

**Files:** Create `src/lib/update.ts`, `update.test.ts`, `src/singularity/UpdateBar.tsx`; modify `ServerShell.tsx`, `App.tsx` settings.

**Interfaces:** Consumes Task 2. Produces `useBetaUpdate()` and `<UpdateBar inVoice />`.

- [x] Tests for text and error mapping, exact copy: „Beta {version} ist da.“, „Braucht Server mit Protokoll {n}. Ältere Server erreichst du danach nicht mehr, bis sie aktualisiert sind.“, „Erst den Funk verlassen“.
- [x] Check at start and every six hours, silent on failure; „Nach Updates suchen“ in the settings answers in words. „Später“ hides the bar until the next start.
- [x] Commit.

### Task 4: Publishing

**Files:** Create `.github/workflows/beta.yml`, `tools/beta/latest.mjs`, `tools/beta/latest.test.mjs`, `deploy/singularity/beta/docker-compose.yml`, `deploy/singularity/beta/LIESMICH.md`.

**Interfaces:** `latest({ version, notes, url, signature, proto, date })` returns the `latest.json` object, throws on an empty signature or a version that is not `x.y.z-beta.n`.

- [x] `node --test` for `latest`; protocol read from `crates/singularity-protocol/src/lib.rs`.
- [x] Jobs: suite, then `app` (windows) and `server` (image, pushed to `ghcr.io/cccdemon/subraum-singularity`), then `publish` in the environment `beta`; keeps the last three installers; `latest.json` last.
- [x] Signing key generated, secrets `BETA_SIGNING_KEY` and `BETA_SIGNING_PASSWORD` set, public key in the overlay.
- [x] Commit.

### Task 5: The page

**Files:** Modify `server/init/src/i18n.rs`, `main.rs`, `deploy/docker-compose.proxy.yml`.

**Interfaces:** `i18n::beta(l, base, invite: Option<&str>)`; `beta_invite(raw: Option<String>) -> Option<String>`.

- [x] Tests: five languages, fixed download links, the operator sentence, step 2 only with a valid invite, link from `/get` and the footer, home page points to `/beta` instead of the build commands.
- [x] Commit on `main`, port to the production line.

### Task 6: Release and proof

- [x] Whole suite and the Windows build green; merge to `main`.
- [x] First beta published; `/beta` deployed with an invite to LXC 115.
- [x] Beta n installed beside 0.4.0 on Windows, updated to n+1 by click; vault and servers still there; a wrongly signed installer is refused; 0.4.0 reports no update, `/get` shows 0.4.0, `subraum://` still opens 0.4.0.
- [x] Server package started on an empty data volume, a client joins.
- [x] CHANGELOG, CLAUDE.md, board.
