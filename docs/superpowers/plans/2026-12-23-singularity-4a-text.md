# Singularity Part 4a — Messages: Text Channels and the Voice-Channel Chat

> Steps use checkbox (`- [ ]`) syntax. Tick a step when it is done and committed; a note under a task says what deviated.

**Goal:** A member can write into a `TEXT` channel and into the chat of a `FUNK` channel, read the history (paged), edit and delete its own messages, and sees which channels have something unread. Everything survives a server restart.

**Not in 4a:** files, images, GIFs (4b); link preview, GIF search, search (4c); forum (part 5); roles UI and moderation beyond deleting a message (part 6).

**Spec:** `docs/superpowers/specs/2026-12-23-singularity-4-text-design.md` (binding, German). Umbrella: `docs/superpowers/specs/2026-12-21-singularity-overview-design.md`.

## Global Constraints

- `SINGULARITY_PROTOCOL_VERSION` becomes **4**, the database schema **4**. A part-3 client is refused afterwards; intended. 4b and 4c bump the protocol again when they change the wire. The mesh protocol is not touched.
- No `#[serde(default)]` on wire types, no shims. Permission bits are never renumbered. New: `MANAGE_MESSAGES = 1 << 17`, `ALL = (1 << 18) - 1`. `MEMBER_DEFAULT` gains `WRITE | ATTACH` (spec decision 2, the user has not objected); the migration adds both bits to the stored built-in member role.
- Text is never called encrypted without the operator caveat. Fixed wording above every history: "Text und Dateien kann der Betreiber dieses Servers lesen." In the chat of an E2E voice channel additionally: "Der Funk in diesem Kanal ist Ende-zu-Ende verschlüsselt, dieser Chat nicht."
- The client never fetches a foreign address because of message content. Links open in the system browser only on a click, `http`/`https` only.
- Message content comes from foreign servers and is untrusted: the Markdown renderer builds React elements from a parsed tree, never `dangerouslySetInnerHTML`, never raw HTML.
- Must not look like Discord: outlined rows, mono for name and time, no bubbles, no avatars, no `#` (`sg-` CSS prefix).
- Federation preparation (umbrella spec): a message id is `(origin server id, random id)`; edits and deletions are stored as events, not as overwrites.
- Voice rules of parts 2 and 3 are untouched. The voice send path keeps `VOICE_SEND_BATCH=1` by default; measurements are deferred (user, 2026-12-23).
- Tooling as in part 3: workspace crates in the `subraum-rust-local` Docker image (`sh <scratchpad>/c.sh <cargo args>` or the `docker run` line of the part-3 plan, `--offline`), src-tauri and the frontend natively on the notebook. `cargo clippy --all-targets -- -D warnings` clean in both cargo roots. Small commits; they end with `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>`.
- Code, comments, commits English; user-facing strings German.
- LXC 115 gets this only after the user was told that part-3 clients stop connecting (Task 9).

## Fixed values

| Name | Value |
| --- | --- |
| Text of one message | 1..=4000 characters after trimming; no control characters except `\n` and `\t` |
| History page | at most 50 messages, and at most 48 KiB serialized (the WebSocket frame holds 64 KiB) |
| Send rate | per connection: burst 5, then one per second; excess answers `limit` |
| Client nonce | 16 random bytes, hex; `(author, nonce)` is unique: a repeat returns the stored message |
| Sequence | per channel, from 1, assigned by the server inside the insert transaction |
| Client cache | the newest 200 messages per channel, at most 50 channels |

## Wire (Task 1)

```rust
pub struct Message {
    pub origin: String,          // server id of the server that created it
    pub id: Id,                  // UUID v4, unique per origin
    pub channel_id: Id,
    pub seq: u64,
    pub author: Id,
    pub at: i64,                 // server time, unix milliseconds
    pub edited_at: Option<i64>,
    pub text: Option<String>,    // None: deleted
}
pub struct TextHead { pub channel_id: Id, pub last_seq: u64 }

// ClientMsg
MsgSend { channel_id: Id, nonce: String, text: String }        // -> MsgSent
MsgEdit { channel_id: Id, id: Id, text: String }               // -> Ok, event MsgChanged
MsgDelete { channel_id: Id, id: Id }                           // -> Ok, event MsgChanged
MsgHistory { channel_id: Id, before: Option<u64>, limit: u32 } // -> MsgPage

// ServerMsg
MsgSent { req: u32, message: Message }          // to the sender
MsgPosted { message: Message }                  // to every other member that may see the channel
MsgChanged { message: Message }                 // edit or deletion, to every member that may see it
MsgPage { req: u32, channel_id: Id, messages: Vec<Message>, more: bool } // ascending by seq

// Snapshot
pub text_heads: Vec<TextHead>,                  // only channels with messages
```

`before: None` asks for the newest page. `Snapshot::apply` keeps `text_heads` current from `MsgPosted`/`MsgSent` and drops a head with `ChannelDeleted`.

## Tasks

### Task 1: Protocol — types, rules, version 4
- [x] `Message`, `TextHead`, the four client and four server messages, `Snapshot.text_heads`, `perm::MANAGE_MESSAGES`, `ALL`, `MEMBER_DEFAULT`, `SINGULARITY_PROTOCOL_VERSION = 4`.
- [x] Pure rules with tests: `clean_text(&str) -> Option<String>` (trim, 1..=`MAX_TEXT_CHARS`, control characters), `valid_nonce`, `page_limit(u32) -> usize`, `Snapshot::apply` for the new events, serde round trips of every new message.
- [x] Everything that builds a `Snapshot` by hand compiles again (server, client, tests). Commit `feat(singularity-protocol): text messages, protocol 4`.

### Task 2: Server — schema 4 and the message store
- [x] Migration 4: `messages` (`origin`, `id`, `channel_id` with `ON DELETE CASCADE`, `seq`, `author`, `at`, `edited_at`, `text` nullable, `nonce`; unique `(channel_id, seq)`, `(origin, id)`, `(author, nonce)`), `message_events` (`message_origin`, `message_id`, `kind` `edit|delete`, `at`, `by`, `text` nullable), and `UPDATE roles SET perms = perms | WRITE | ATTACH WHERE id = 'member'`.
- [x] `store.rs`: `post_message`, `edit_message` (author only), `delete_message` (author or `MANAGE_MESSAGES`; clears the text and the edit events' texts), `history`, `text_heads`. Each in one transaction. Tests: sequence without gaps under repeated inserts, nonce repeat returns the first message, edit and delete of a foreign or unknown message, history paging in both directions of the boundary, cascade on channel deletion, migration from a schema-3 database keeps everything and adds the bits.
- [x] Commit `feat(singularity): message store, schema 4`.

### Task 3: Server — commands, rights, distribution
- [x] `ws.rs`: the four commands. Rights: reading needs `SEE_CHANNEL`; sending and editing need `WRITE`; a voice channel additionally needs `JOIN` (who may enter may chat); a `FORUM` channel refuses with `invalid`. Deleting: the author, or `MANAGE_MESSAGES`.
- [x] Send rate (fixed values) per connection, in the session like the list limiter of part 3.
- [x] Distribution through the hub to every online member that may see the channel; the sender gets `MsgSent` instead of `MsgPosted`. `Welcome` carries `text_heads`.
- [x] `MsgHistory` cuts the page at 48 KiB and reports `more`.
- [x] Tests with the `spawn`/`world` helpers: post reaches the others and not the sender twice; a member without `WRITE` is refused; history after a restart; edit and delete are announced; a deleted message has no text in any later page; `limit` after a burst; a text of 4001 characters and one of only spaces are `invalid`; the plain `request` path of the client crate does not carry these messages if the manager wraps them (decide in Task 4).
- [x] Commit `feat(singularity): text commands and distribution`.

> Tasks 1–3 done 2026-12-23 in one commit (the workspace does not compile in between): protocol 50 tests, server 296 + 4 (17 new for text), client 278 + 30 and src-tauri 122 unchanged and green against protocol 4, clippy clean. Deviations: `StoreError::Forbidden` is new (another member's message); a repeated nonce answers the sender only; `MsgEdit` counts against the send rate, `MsgDelete` and `MsgHistory` do not; a page keeps the newest messages when it is cut by size; the plain `request` path of the shell refuses the four text messages (they get their own commands in Tasks 4 and 5). Not done here: nothing in the UI knows text yet, and LXC 115 still runs protocol 3.

### Task 4: Client core — text in the manager
- [x] `Manager::text_send`, `text_edit`, `text_delete`, `text_history`; the nonce is made here and kept until the answer, so a retry after a reconnect cannot double a message.
- [x] A bounded cache per server (fixed values) fed by pages and events; `ClientEvent::Text { server_id, ev }` with `Posted`, `Changed`, `Page`. The UI keeps no second truth: it renders what these events carry.
- [x] `sg-smoke`: `say --channel <name> --text <t>`, `history --channel <name> [--limit n]`, `edit`, `unsay`.
- [x] Tests against the in-process server: two members, send, receive, history after reconnect, edit, delete, refused send.
- [x] Commit `feat(singularity-client): text messages`.

### Task 5: Shell — `sg_text_*`
- [x] `sg_text_send`, `sg_text_edit`, `sg_text_delete`, `sg_text_history` with validation at the IPC boundary (ids, text length in characters, limit); errors as codes. Registered behind the desktop install like the other `sg_*` commands.
- [x] Tests for the validators. Commit `feat(companion): text commands`.

> Tasks 4 and 5 done 2026-12-23: client 279 + 30, src-tauri 123, clippy clean. Deviations: **no cache in the manager.** `MsgPosted`/`MsgChanged` already reach the UI as `Delta` events, and the sender's own `MsgSent` is applied like them; the UI holds the loaded history and asks again after a reload. The nonce is made by the caller (`Manager::new_text_nonce`, `sg_text_nonce`) and kept with the pending message, so the retry lives where the pending message is shown. `sg-smoke` has `say`, `history`, `edit`, `unsay`; they have no test of their own until `e2e/text.sh` (Task 8).

### Task 6: Frontend logic
- [x] `src/lib/sgtext.ts`: reducer for the per-channel history (insert by `seq`, replace on change, merge pages, gaps), unread (`lastRead` per channel in localStorage, head from the snapshot and from events), the composer rules (Enter sends, Shift+Enter breaks, limit counter), time labels.
- [x] `src/lib/markdown.ts`: a small parser to a tree (paragraphs, line breaks, bold, italic, inline code, code blocks, quotes, lists, links `http`/`https` only, autolinks). No HTML node type exists. Tests with hostile input: tags, `javascript:` and `data:` links, nested emphasis bombs, 4000 characters of `*`, unterminated code blocks.
- [x] Commit `feat(companion): text history and markdown logic`.

> Task 6 done 2026-12-23: vitest 299 (36 new: 16 Markdown, 20 history/unread/composer/time), `pnpm build` clean. The Markdown tree has no HTML and no image node; only absolute `http`/`https` addresses without credentials become links. Deviation: the history reducer keeps at most 400 messages per channel instead of the plan's 200, and a channel holds messages only once it was opened. Not done here: the snapshot type and `applyDelta` do not know `text_heads` and the three message deltas yet; that comes with the view in Task 7.

### Task 7: Frontend UI
- [x] `TextView.tsx`: the history (outlined rows, name and time in mono), the notice lines, load-more on scroll to the top, stick to the bottom unless the user scrolled up, the composer, edit in place, delete with a second click, "bearbeitet".
- [x] `ChannelTree.tsx`: a `TEXT` row opens its history; a `FUNK` row gets "Chat"; unread mark on both. `FunkBar.tsx`: "Chat" for the channel I am in.
- [x] Links open through the shell's existing opener after the scheme check, never inside the webview.
- [ ] `pnpm build`, `pnpm test`, app build into `test-build/`. Commit `feat(companion): text channels and voice-channel chat`.

> Task 7, code done 2026-12-23 (vitest 301, src-tauri 124, `pnpm build` and clippy clean): `TextView.tsx`, the wiring in `ServerView`/`ChannelTree`/`useSingularity`, `open_link` in the shell (only what `link_ok` accepts reaches the system opener). **Nobody has seen this UI run:** it is verified by the type check, the build and the logic tests only. Deviations: older messages load through a button at the top, not on scrolling; a deleted message disappears from the view; a link whose visible text is not its address shows the address and asks first; a pending message lives in the open view and is lost if the user switches channels while it is unconfirmed; the "Chat" entry in the Funk bar is not built (the channel row has it); the open step of the last checkbox (app build in `test-build/`) follows with a local protocol-4 test server, since LXC 115 still runs protocol 3.

### Task 8: End to end and docs
- [x] `e2e/text.sh`: server and two `sg-smoke` members in containers: write, read, edit, delete, restart, history is still there, a member without `WRITE` is refused.
- [x] `CHANGELOG.md` (Breaking: protocol 4; Neu), `README.md`, `deploy/singularity/README.md` (schema 4 is one-way, what the volume holds now), `CLAUDE.md` (versions, counts, modules, the wording rule), the umbrella spec's status line.
- [ ] `bash e2e/test-all.sh`, `e2e/singularity.sh`, `e2e/whisper.sh`, `e2e/text.sh` green. Commit `docs(singularity): text channels`.

> Task 8, state 2026-12-23: `e2e/text.sh` is written and passed (`IMG=subraum-rust-local`, 10 checks, three members, restart). It does not test a member without `WRITE` (no command changes roles yet; the server tests do). Docs done: `CHANGELOG.md`, `deploy/singularity/README.md`, `CLAUDE.md`. `README.md` and the umbrella spec's status line are not touched. **Not run after part 4a:** `e2e/test-all.sh`, `e2e/singularity.sh`, `e2e/whisper.sh`; the unit suites of all four crates and the frontend ran and are green. The local test server on the notebook (`subraum-sg-local`, wss://localhost:8443) runs the branch (protocol 4) since this evening; its data before the switch is `test-build/sg-local/data-before-protocol4-20261223.tgz`.

### Task 9: Rollout to LXC 115 (controller)
- [x] Tell the user: from the rollout on, the part-3 app no longer connects; wait for the go-ahead.
- [x] Back up the data volume, build the image, switch, check `healthz`, same server id, a headless member writes and reads.
- [ ] Manual check by the user in the Mac app: write in a text channel, chat of a voice channel while talking, edit, delete, unread marks, restart of the app.

> **Rolled out 2026-12-23, 22:12 UTC, on the user's word ("ausrollen und die app neu bauen").** LXC 115 runs `subraum-singularity:text-a212824` (also `latest`), built on LXC 103 from `git archive a212824` with the repo's Dockerfile and handed over inside the Proxmox host. Before the switch the server was stopped and the volume saved to `/root/backups/singularity-data-20261223-221236.tgz` on LXC 115; the image it ran is tagged `before-text-20261223-221236` (= `fluestern-eb8711e`). Schema 4 is one-way: going back means that image **and** that backup.
> Checked: same server id `ee4f2d30…`, `healthz` 200 through Caddy, a headless test member logged in with protocol 4 over the internet (4 members, 3 categories, 10 channels intact) and read an empty history of a voice channel's chat. **Not checked:** writing on that server (nothing was written into the user's channels), voice after the switch, and the app's UI. The server image has `VOICE_SEND_BATCH` at its default 1. The build left about 23 GB of reclaimable Docker build cache on LXC 103 (70 % disk used); not pruned, it is shared with other projects there.
> The manual check (last box) is the user's.

## Addendum 2026-12-23: replies (user requirement after the rollout)

"Reply muss gehen, so dass man auf eine spezielle Nachricht antwortet (Threading)." Built as flat replies inside the channel (spec section "Antworten"); a separate thread view is not built.

- [x] Protocol **5**: `Message.reply: Option<ReplyInfo { id, seq, author, excerpt }>`, `MsgSend.reply_to: Option<Id>`, `excerpt_of` (one line, 140 characters). Note: serde reads a missing `Option` field as `None`, so `reply_to` may be absent on the wire; nothing depends on that.
- [x] Schema **5**: `messages.reply_id`. The excerpt is never stored: every read joins the answered message, so its edit shows and its deletion leaves no quote.
- [x] Server: a reply names an existing, not deleted message of the same channel (`not-found` otherwise). Client core, `sg-smoke say --reply`, shell `sg_text_send(replyTo)`.
- [x] UI: "Antworten" on every message, the quote line above an answer with a jump to the answered message when it is loaded, "Antwort an …" above the composer; the reducer re-quotes loaded answers when the answered message changes.
- [x] Checks: protocol 51, server 298 + 4, client 279 + 30, src-tauri 124, vitest 304, clippy clean, `e2e/text.sh` 11 checks.
- [x] Rollout of protocol 5 to LXC 115, on the user's word ("ja auf 115 ausrollen"), 2026-12-23 22:35 UTC: image `subraum-singularity:text-ad7b1c7` (also `latest`), built on LXC 103 from `git archive ad7b1c7`. Volume saved before the switch to `/root/backups/singularity-data-20261223-223556.tgz`; the previous image is tagged `before-reply-20261223-223556` (= `text-a212824`). Checked: same server id, `healthz` 200, a headless member logged in with protocol 5 and read an (empty) history. Not checked: writing and replying on that server, voice after the switch. The matching app build is `test-build/0.4.0-text-ad7b1c7`; `0.4.0-text-b22b29f` (protocol 4) no longer connects.
- Not seen by anyone: the UI.

## Addendum 2026-12-24: part 4b, files (user: "4b und 4c bauen")

Built without a plan file of its own; what exists and what does not:

- [x] Protocol **6**: `FileInfo`, `Message.files`, `MsgSend.files`, `FileBegin`, `FileGet`, `FileTicket`; `clean_file_name`, `sniff_image`, `clean_text_with_files`.
- [x] Server: schema **6** (`files`), `files.rs` (sealed on disk with HKDF(`DATA_KEY`, file id) + ChaCha20-Poly1305, one-time tickets, `PUT /files/up/<token>`, `GET /files/dl/<token>`, sweeper), store (`file_begin` with the limits, `file_stored`, attach in `post_message`, rows deleted with the message, `sweep_files`), `FILE_MAX_MB` (default 25, at most 512), `FILES_MAX_GB` (default 10).
- [x] Client core: `files.rs` (hyper client over the pinned or web-PKI connection; `want` and `try-lock` were added to the lockfile), `Manager::file_upload` / `file_download`, `sg-smoke say --file`, `fetch`.
- [x] Shell: `sg_file_pick` (paths stay in Rust, the webview gets handles), `sg_file_forget`, `sg_file_upload`, `sg_file_image` (re-checks the bytes are a picture), `sg_file_save`; CSP `img-src` gains `blob:`.
- [x] UI: "Datei anhängen", picked files above the composer, upload with the message (each file once, a retry goes on where it stopped), pictures and GIFs inline (click enlarges), other files as a row with "Herunterladen".
- [x] Checks: protocol 54, server 309 + 4, client 282 + 30, src-tauri 125, vitest 308, clippy clean, `e2e/text.sh` 14 checks (300 KiB file byte for byte, sealed on disk, gone after deletion).
- Deviations from the spec: a file is held in memory whole on both sides instead of being streamed in pieces (hence the 512 MB ceiling); no limit per member; no drag and drop and no paste from the clipboard yet; no "GIFs automatisch abspielen" setting (GIFs always play); the download address is not derived from a Caddy-specific path, it needs `/files/` forwarded like `/ws` (the test server's Caddy forwards everything).
- Not seen by anyone: the UI. Not rolled out: LXC 115 runs protocol 5.

## Addendum 2026-12-24: part 4c, search, link preview, GIF search

- [x] **Search** (protocol 7): `MsgSearch` / `MsgFound`, `store::search` (substring without case over the newest 20 000 messages the member may read, 50 results, `more`), `Manager::text_search`, `sg-smoke search`, `sg_text_search`, a search field above the history. Deviation from the spec: no SQLite full-text index, a scan in Rust; fine for a test server, to be revisited with real volumes.
- [x] **Link preview** (protocol 7, schema 7): `preview.rs` (the fence, OpenGraph parsing, cleaning), queue and worker in `ws.rs`, `previews` table, picture as a `files` row with state `preview`, `LINK_PREVIEW`. Deviations from the spec: the picture is **not** decoded and scaled down on the server; it is passed on as it came if it is at most 1 MB and a PNG, JPEG, GIF or WebP by content, and shown small by the client (no image library on the server, no decoding of hostile pictures there). No 24-hour cache and no own rate limit: bounded by the message rate (three links per message).
- [x] **GIF search** (protocol 8, schema 8). **The design changed by the user's decision of 2026-12-24** after reading KLIPY's integration requirements (client-side requests only, no proxying, no re-hosting): the client searches at KLIPY directly and a GIF message carries a reference (`GifRef`) every reader loads from KLIPY. `GIF_API_KEY` on the server is handed to logged-in members (`Snapshot.gif_key`). `gif_ok` on server, shell and UI. Device switch "GIFs von KLIPY laden". KLIPY's endpoint and answer shape were learned from one live request with the user's key (the docs hide them): `https://api.klipy.com/api/v1/<key>/gifs/search|trending`, `data.data[].file.<hd|md|sm|xs>.<gif|webp|…>.{url,width,height,size}`, `has_next`.
- Open with KLIPY, for the user: the key is in testing mode (100 requests per hour until production access is requested in the partner panel); KLIPY asks not to filter results, and this client drops everything that is not a plain GIF item (ads are never rendered); no `customer_id` is sent.
- [x] Checks: protocol 57, server 326 + 4, client 282 + 30, src-tauri 125, vitest 321, clippy clean in both roots.
- Not seen by anyone: any of this UI. The GIF picker has never talked to KLIPY from the app (only the logic is tested, against the shape of one real answer). Not rolled out: LXC 115 runs protocol 5.

## Rollout 2026-12-24: protocol 8 on LXC 115

On the user's word ("bitte 115 deployen - wir sind in der entwicklung, 115 so oft deployen wie nötig!"), 10:02 UTC: LXC 115 runs `subraum-singularity:text-ff3778b` (also `latest`), built on LXC 103 from `git archive ff3778b` with `server/singularity/Dockerfile`. Volume saved before the switch to `/root/backups/singularity-data-20261224-100216.tgz` (an earlier one of the same day, `…-100042.tgz`, and the old `.env` as `/root/backups/env.20261224-100042`); the previous image is tagged `before-4bc-20261224-100042` (= `text-ad7b1c7`). `GIF_API_KEY` was added to `/opt/singularity/.env`; `LINK_PREVIEW` is at its default (on), so the server now fetches linked pages. Schema 8 is one-way.

Checked: same server id `ee4f2d30…`, `healthz` 200 through Caddy, a headless test member logged in with protocol 8 (4 members, 3 categories, 12 channels) and a search returned messages. Not checked: writing, files, link previews and the GIF key on that server, voice after the switch, and the app's UI. Nothing was written into the user's channels.

The app version is 0.5.0 since `f05d59d`; the matching build is `test-build/0.5.0-text-f05d59d`. Builds of protocol 5 and older no longer connect to LXC 115.

## Addendum 2026-12-24: roles, moderation, moving members (user requirement)

User, 2026-12-24: "Rechtesystem: Kick/Bann, Create Channels, Delete Messages, Delete Channels, Serverpassword, Invite Generieren", "user durch die Kanäle verschieben", "Moderatorrollen", "Verschieben der Kanäle via Drag and Drop". Not part of the text design; built without a spec of its own.

- [x] Protocol **9**: `Role.rank`, `rank_of`, `may_shape_role`, `clean_reason`, perms `MOVE_MEMBERS` and `VIEW_AUDIT`, commands `CreateRole`, `UpdateRole`, `DeleteRole`, `SetMemberRoles`, `Kick`, `Ban`, `Unban`, `ListBans`, `ListAudit`, `VoiceMove`; events `RoleUpserted`, `RoleDeleted`, `VoiceMoved`; terminal errors `kicked`, `banned`.
- [x] Schema **9**: `roles.rank`, built-in roles `admin` (rank 900, all rights) and `moderator` (rank 500, `MODERATOR_DEFAULT`), tables `bans` (by key) and `audit`.
- [x] Server: store functions with the rank rule inside the transaction, `moderate` in `ws.rs`, `Hub::member_removed`.
- [x] Shell: shape checks in `valid_request`. Client core: the new replies are routed; the commands go through the plain `request`.
- [x] UI: member context menu (roles, kick, ban, move), `Moderation.tsx` (roles of a member, kick and ban with a reason, move, role editor, ban list, log), server menu entries, role name next to a member, a member can be dragged from one voice channel onto another; the app follows `VoiceMoved` with an ordinary join.
- [x] `dragDropEnabled: false` on the main window: Tauri's own file-drop handling kept HTML drag events from the webview, so the channel tree's drag and drop (built in part 1) could not work in the app.
- [x] Checks: protocol 60, server 330 + 4, client 282 + 30, src-tauri 125, vitest 332, clippy clean in both roots.
- What already existed and needed nothing: creating and deleting channels (`MANAGE_CHANNELS`), deleting foreign messages (`MANAGE_MESSAGES`), invites (`MANAGE_INVITES`), the server password (`SERVER_PASSWORD`, a start setting of the operator, not changeable from the app).
- Not built: muting by a moderator, rights per channel or category, IP bans, changing the server password from the app, transferring ownership.
- Not seen by anyone: any of this UI, and whether drag and drop now works in the app window.


> **Rolled out 2026-12-24, 10:29 UTC** (standing permission of the user for LXC 115): `subraum-singularity:mod-ebf1cc9` (also `latest`), protocol 9 / schema 9. Volume saved before the switch to `/root/backups/singularity-data-20261224-102929.tgz`; the previous image is tagged `before-mod-20261224-102929` (= `text-ff3778b`). Checked: same server id, `healthz` 200, a headless member logged in with protocol 9 (4 members, 3 categories, 12 channels). Not checked on that server: any moderation command, voice after the switch. Matching app: `test-build/0.5.0-mod-ebf1cc9`; older builds no longer connect.

## Addendum 2026-12-24: server password from the app (user requirement)

"es muss aus der app heraus änderbar sein". Protocol **10** (no schema change: a `meta` row).

- [x] `SetServerPassword { password }` (`MANAGE_SERVER`), event `ServerPasswordChanged { set }`, `Snapshot.password_set`, `password_ok` (4 to 128 characters, no control character, no space at either end).
- [x] Server: `codes::Password` (the configured start value in the clear, or salt and SHA-256 of one set from the app), `AppState.password` behind a lock, `store::set_server_password` / `stored_password`, a log line. Once set or removed from the app, `SERVER_PASSWORD` no longer counts.
- [x] UI: "Serverpasswort" in the server menu (set, change, remove).
- [x] Checks: protocol 61, server 333 + 4, client 282 + 30, src-tauri 125, vitest 333, clippy clean in both roots.
- Known limit: SHA-256 is a fast hash; a slow one (argon2) would need a new dependency. Guessing is bounded by the per-IP throttle.
- Not seen by anyone: the dialog.


> **Rolled out 2026-12-24, 23:11 UTC** (standing permission for LXC 115): `subraum-singularity:pw-d4ac8b5` (also `latest`), protocol 10 / schema 9. Volume saved before the switch to `/root/backups/singularity-data-20261224-231148.tgz`; the previous image is tagged `before-pw-20261224-231148` (= `mod-ebf1cc9`). Checked: same server id, `healthz` 200, a headless member logged in with protocol 10. Not checked there: setting a password. Matching app: `test-build/0.5.0-pw-d4ac8b5`. The source went to the build box in verified pieces (`scratchpad/up.sh`), a single stream broke on the slow line.

## Addendum 2026-12-25: mute by a moderator, address bans, owner transfer (user requirement)

Protocol **11**, schema **10** (`users.server_muted`, `bans.addr`). Not rolled out.

- [x] Protocol: `VoiceServerMute { user_id, on }`, `TransferOwner { user_id }`, `Ban { ip }`, `Ban.address`, `Member.server_muted`, `VoiceStateInfo.server_muted`.
- [x] Mute: `store::set_server_mute` (`MUTE_MEMBERS`, `above`), enforced in `voice.rs::Inner::route` (shared by UDP and the WebSocket fallback, every slot), kept by user in the voice hub, loaded at start, ended by an unmute or with the membership. Log lines `voice-mute`, `voice-unmute`.
- [x] Address ban: `Hub::set_ip` / `ip_of` (the address of the live connection only), `address_key` (IPv4 as it is, IPv6 as /64), `ban_address` (never loopback, never `TRUSTED_PROXIES`), refused with `banned` at `Register` and `Login`; `Unban` lifts both. Log line `ban-address`.
- [x] Owner transfer: `store::transfer_owner`, one transaction, the old owner becomes an admin. Log line `owner-transfer`.
- [x] Shell: shape checks in `valid_request`. UI: member menu (mute or unmute, "Besitz übertragen" with a confirmation), ban dialog with the address switch, ban list shows the address, marks in the member list and the channel tree, a line in the muted member's Funk bar.
- [x] Checks: protocol 62, server 343 + 4, client 282 + 30, src-tauri 125, vitest 337, clippy clean in both roots.
- Known limits: a muted member that leaves the server and registers again with a new invite is a new member and not muted. Members already connected from a freshly banned address stay connected until their next login. A member that shares an address with a banned one (household, carrier NAT) is locked out with it. The muted member's app keeps sending; the server drops it.
- Not seen by anyone: any of this UI. Not run: `e2e/*.sh`.

> **Rolled out 2026-12-24, 23:33 UTC** (standing permission for LXC 115): `subraum-singularity:mod2-d1c30a0` (also `latest`), protocol 11 / schema 10, with moderation 2, dropped and pasted files and the Funk bar's chat button. Volume saved before the switch to `/root/backups/singularity-data-20261224-233328.tgz`; the previous image is tagged `before-mod2-20261224-233328` (= `pw-d4ac8b5`). Checked: same server id, `healthz` 200, a headless member logged in with protocol 11. Not checked there: mute, address ban, owner transfer. Matching app: `test-build/0.5.0-mod2-d1c30a0`. The two agents' branches were reviewed by reading their diffs (store, voice routing, address checks, shell commands) and by rerunning every check on the merged state: protocol 62, server 343 + 4, client 282 + 30, src-tauri 129, vitest 345, clippy clean in both roots.

> **Rolled out 2026-12-25, 12:45 UTC** (standing permission for LXC 115): `subraum-singularity:files-676c4ac` (also `latest`), protocol 12 / schema 11 unchanged. The one server change is the file transfer fix of `4d8f87e` (a transfer keeps its place until its bytes are out; finding 3 of `docs/Hardware-und-Planreview.md`). Volume saved before the switch to `/root/backups/singularity-data-20261225-124549.tgz`; the previous image is tagged `before-files-20261225-124549` (= `sym-67c63a6`). Checked: same server id in the start log, `healthz` 200 through Caddy. Not checked there: any file transfer (covered by `e2e/text.sh` on the notebook, 24 checks). App builds of protocol 12 keep connecting. The image was built on LXC 103 in `/root/sg-build-676c4ac` from an archive of the workspace crates only.

> **Rolled out 2026-12-25, 13:34 UTC** (standing permission for LXC 115): `subraum-singularity:deps-777b679` (also `latest`), protocol 12 / schema 11 unchanged; the dependency update of `777b679` (rusqlite 0.44 with a newer bundled SQLCipher, serde_json, tokio, url). Volume saved before the switch to `/root/backups/singularity-data-20261225-133412.tgz`; the previous image is tagged `before-deps-20261225-133412` (= `files-676c4ac`). Checked: the database written by the older SQLCipher opens (same server id in the start log), `healthz` 200. Not checked there: a login, text, files, voice after the switch.

> **Rolled out 2026-12-25, 15:56 UTC** (standing permission for LXC 115): `subraum-singularity:deps2-676945c` (also `latest`), protocol 12 / schema 11 unchanged; `ed25519-dalek` 3 (curve25519-dalek 5.1) from `676945c`. Volume saved before the switch to `/root/backups/singularity-data-20261225-155617.tgz`; the previous image is tagged `before-deps2-20261225-155617` (= `deps-777b679`). Checked: the server id in the start log is the same, so the new library derives the same public key from the stored seed; `healthz` 200. Not checked there: a login, text, files, voice after the switch.

> **Rolled out 2026-12-25, 21:38 UTC** (standing permission for LXC 115): `subraum-singularity:p13-f71e4ac` (also `latest`), **protocol 13 / schema 12** (reactions, mention counters, viewers; plan `2026-12-26-singularity-protokoll-13.md`). Volume saved before the switch to `/root/backups/singularity-data-20261225-213827.tgz`; the previous image is tagged `before-p13-20261225-213827` (= `deps2-676945c`, protocol 12). The migration is one way: back to protocol 12 only with that backup. Checked: the server starts on the migrated database with the same server id, `healthz` 200. Not checked there: a login, a reaction, a mention. Apps of protocol 12 (`test-build/0.5.0-vis-389c59c` and older) no longer connect.
