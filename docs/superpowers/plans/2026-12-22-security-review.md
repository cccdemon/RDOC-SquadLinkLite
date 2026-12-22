# Security review 2026-12-22 — verification and remediation plan

Source: `Securityfindings.md` (repo root). Every finding was checked against the code on `feat/singularity-fluestern` at `bcac8c4`. This plan records the verdict, the decision and the work per finding. Results are noted here and in `Securityfindings.md` when a finding closes.

**Rules:** those of `CLAUDE.md` and of `2026-12-22-singularity-3-fluestern.md` ("the whisper plan"). One commit per finding. A regression test per finding. Nothing on production hosts without announcing it to the user first.

**What can be verified on the notebook:** the workspace crates that compile (`singularity-protocol`, `subraum-singularity`, `init-connection`, `protocol`) through the `subraum-rust-local` image; shell scripts offline. `apps/singularity-client` and `src-tauri` do not compile until the whisper plan's Tasks 8–12; `e2e/*.sh` and the GitHub workflows cannot be run here.

## Verdicts

| ID | Verdict | Decision |
| --- | --- | --- |
| SG-01 | Confirmed. It is the unfinished part of the whisper plan (Tasks 7–12), not a separate defect. | Finish the plan; add the acceptance checks below to its tasks. |
| SG-02 | Confirmed: `main.rs` logs `OWNER CODE: …` at info; `e2e/singularity.sh` and the deploy README rely on it. | Never log the code. The start log says that the server has no owner and names the `owner-code` command. |
| SG-03 | Confirmed as a design gap: the client hands a whisper key to whoever the server names. | Release rule: the client keys only recipients it can explain locally. |
| SG-04 | Confirmed: member keys are pinned per connection only; wording in two places is absolute. | Wording now; per-member confirmation as its own task. |
| SG-05 | Confirmed: a mode change to standard is announced, not consented to; removal and rekey timing have no separate acceptance tests. | Optional "Nur E2E"; separate acceptance tests. |
| SUB-01 | Confirmed: the README tells the operator to write the TURN secret into tracked `deploy/turnserver.conf`; `deploy/certs` and `*.pem` are not in `.dockerignore`. | Secret only through the environment at run time; build context excludes certs and keys. |
| SUB-02 | Confirmed: a failed checksum download disables the check; the hash is matched anywhere in the list. | Fail closed; match file name and hash together. Provenance (attestations) is a follow-up that needs a release run. |
| SUB-03 | Confirmed: `control.json` is written with default permissions. | Atomic write, `0600` on Unix; Windows relies on the per-user profile ACL (checked in a test where possible). |
| SUB-04 | Confirmed: unbounded per-connection queue for replies and events. | Bounded queue; overflow disconnects the slow connection. |
| SUB-05 | Confirmed as described; it is a product decision, not a defect. | **Open, the user decides.** Recommendation below. |
| SUB-06 | Confirmed, and likely live: with `127.0.0.1:8090:8080` published from a bridge network the container sees the bridge gateway as peer, so `X-Forwarded-For` is ignored and all clients share one budget. | `TRUSTED_PROXIES` for `init-connection`, same rules as Singularity. The production value needs one measurement on the host. |
| SUB-07 | Confirmed: three jobs hold `contents: write` on every trigger; actions are referenced by moving tags. | Planned, not executed blind: it changes the release pipeline and needs a test tag. |
| SUB-08 | Confirmed: no auth deadline, no connection cap, size checked after receipt. | Deadline, cap, decoder limits, bounded outbound queue. |

## Tasks

### R1: SG-02 — owner code never in the log
- [x] `server/singularity/src/main.rs`: replace the `OWNER CODE` line by a hint without the code ("no owner yet: run `subraum-singularity owner-code`"). The code stays out of every log level.
- [x] Test: the start path yields no string containing the code (pure function for the start lines); existing tests for redeem, replace and single use stay green.
- [x] `deploy/singularity/README.md`, `e2e/singularity.sh`: obtain the code with the `owner-code` subcommand. The e2e script cannot be run here; it is run with the whisper plan's Task 11.

### R2: SUB-04 — bounded control queue
- [x] `server/singularity/src/ws.rs`, `hub.rs`: `mpsc::channel(CONN_QUEUE_MAX)`, `try_send` everywhere (never wait under the hub lock). On overflow the connection is marked and closed by its own task; presence and voice end through the normal close path; the client reconnects and gets a fresh snapshot.
- [x] Budget sized for the known bursts (mass rejoin into a full E2E channel: `VoiceKeys` relays, see the command limit rule in `CLAUDE.md`).
- [x] Test with a reader that does not read: backlog stays bounded, the slow connection is dropped, another member keeps receiving events, the slow member is shown offline.

### R3: SUB-06 — per-client limits behind the proxy (init)
- [x] `server/init`: `TRUSTED_PROXIES` (IPs/CIDRs, invalid entry is a start error); `X-Forwarded-For` honoured from loopback and listed peers only; the forwarded value must parse as an IP, else the socket peer is used.
- [x] Tests: two clients behind a trusted proxy get separate keys; a direct client cannot change its key with the header; a non-IP value is ignored.
- [x] `deploy/docker-compose.proxy.yml`, `deploy/.env.example`, `README.md` env table.
- [ ] **Production:** measure the peer the container sees, set the value, redeploy — only after announcing it to the user.

### R4: SUB-01 — no operating secrets in the build
- [x] `deploy/turnserver.conf` carries no secret; compose passes `--static-auth-secret=${TURN_SECRET:?…}` so a missing value refuses to start and setup changes no tracked file.
- [x] `.dockerignore`: `deploy/certs`, `**/certs`, `**/*.pem`, `**/*.key`, `deploy/turnserver.conf.local`.
- [x] Check script `deploy/check-build-context.sh`: plants marker files (`.env`, a `.pem`, a cert dir) and asserts none of them is in the context Docker would send (`docker build` with a context-listing Dockerfile). Runs offline.

### R5: SUB-02 — installer checksums fail closed
- [ ] `deploy/pull-installer.sh`: a release without checksum files, a failed checksum download, a missing entry, or an entry whose hash belongs to another file aborts before `DEST` is touched. A file name is matched exactly or in GitHub's renamed form (one explicit normalisation function).
- [ ] Offline test `deploy/test-pull-installer.sh` with a stub `curl`: missing, incomplete, swapped and correct lists.
- [ ] Follow-up (needs a release run and `gh` on the deploy host, user decides): build attestations in the workflows and `gh attestation verify` with fixed repository and workflow in the pull script.

### R6: SUB-03 and SUB-08 — local control API
- [ ] `control.rs::write_discovery`: temp file created `0600` (`OpenOptionsExt::mode`), then rename; an existing too-open file is replaced, not rewritten in place.
- [ ] `serve_conn`: one deadline for handshake plus auth, a cap on concurrent connections, `WebSocketConfig` message and frame limits, bounded outbound queue (a client that does not read is dropped).
- [ ] Tests: new file and replaced open file have `0600`; old token refused after restart; silent connection and late auth are closed; oversized message is refused by the decoder; connection cap.
- [ ] `src-tauri` does not compile on this branch before Task 12. The module is checked in a scratch crate that includes `control.rs` by path; the real `cargo test` in `src-tauri` follows with Task 12.

### R7: SG-03 — the client releases keys only to explainable recipients (amends whisper plan Tasks 8, 9, 13)
- Rule in `VoiceCore`: a recipient named by the server gets a key for a slot only if the client can explain it from what the user chose:
  - `Direct`: its user id is in that list's persons.
  - `Announce`: the list names the channel the server's own channel list shows that user in.
  - `Command`: the user carries the commander flag and its channel is in my channel's category.
  - Anything else is **held back**: no key, shown as "nicht freigegeben" with the reason, re-checked on every state change. A pure person list therefore never reaches anyone the user did not pick.
- The UI states the dependency for channels and the circle: "Wer in einem Kanal ist und wer Commander ist, bestimmt der Server."
- [ ] Tests: `an_injected_recipient_shows_in_the_target_event` also asserts that no key message is produced for it; list change, channel switch of a recipient, and reconnect with the snapshot still outstanding (nobody is explainable → nobody is keyed).

### R8: SG-04 — wording and member confirmation
- [ ] Texts and their tests (`singularity.test.ts`): "E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten." No absolute claim in the umbrella design text and the whisper plan's constraint line.
- [ ] New, after whisper plan Task 14: per server and member a locally stored confirmed fingerprint; states unknown / confirmed / changed; a changed fingerprint of a confirmed contact is shown before any key is released to it (ties into R7: "changed" is held back).

### R9: SG-05 — mode change and removal timing
- [ ] Optional setting "Nur E2E" per server: on a change to standard mode the core stops transmitting and refuses the server secret until the user agrees; held keys, reconnect and the WebSocket fallback covered by tests.
- [ ] Acceptance tests with a controlled clock: after leave, block and loss of a right the server delivers nothing more **at once** (Task 6 covers the server side: `whisper_frame_reaches_exactly_the_recipients`, `frame_to_an_unknown_or_empty_slot_is_dropped`); the rekey completes within the debounce; several leaves in a row give one rotation. Optional strict mode: pause the target until the rekey is out.

### R10: SG-01 — acceptance checks added to the whisper plan
- [ ] Task 9/12: with a whisper key held and an invalid, unknown or empty target the client sends nothing and never falls back to slot 0 (server side done in Task 6).
- [ ] Task 11: `cargo test --locked -p singularity-protocol -p subraum-singularity -p singularity-client`; the two-channel test over UDP and over WebSocket; standard, E2E, direct, announcement and commander accepted separately.

### Open decision: SUB-05 — room access after the invite expired
The room token is `HMAC(secret, room)` and stays valid; only the PIN lookup expires. Recommendation: keep it (the token is the room's capability; integration rooms rely on it) and say so in the UI ("Die PIN läuft ab, der Raum-Link bleibt gültig"). Time-limited room access would need server-side state per room and breaks pinned links.

### Planned, needs a release run: SUB-07 — workflow permissions
Build jobs with `contents: read` that upload artifacts; one `release` job (tags only, `contents: write`) that creates the Release and attaches everything; `notify-pull` depends on it. Actions pinned to commit ids. Verified by a main run, a manual run and a test tag.

## Order
R1, R2, R3, R4, R5, R6 now (testable here). Then the whisper plan continues at Task 7 with R7, R9 and R10 folded into its tasks; R8 after Task 14.
