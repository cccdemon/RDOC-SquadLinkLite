# Singularity: channel symbols, mentions stage 1, rank rule on deleting — implementation plan

Spec: `docs/superpowers/specs/2026-12-25-singularity-symbole-erwaehnungen-design.md` (German; its section "Entschieden" holds the decisions). Register entries B2, B3 (stage 1 only) and B8 in `2026-12-25-anforderungen.md`.

## Global constraints

- Branch `feat/singularity-fluestern`. **No protocol change, no schema change**: protocol stays 12, schema 11. B2 and B3 stage 1 are UI only; B8 changes what the server refuses, not what it speaks.
- A display name never identifies anyone. A mention names an id (`<@user-id>`, `<#channel-id>`); a name typed by hand is plain text. The token format is fixed here and will be read by the server in stage 2, so it must not change afterwards.
- Message text stays untrusted: a mention is one more node of the tree of `src/lib/markdown.ts`, rendered as a React element. The name shown comes from the reader's own snapshot, never from the message, so a channel the reader does not see is never named.
- Symbols are small inline SVGs of our own (no emoji, no icon font). Forum: a topic list (three lines with a dot each; decided 2026-12-25, no speech bubbles). Text: `#`. Voice: a loudspeaker, no microphone.
- Rank rule as everywhere else in moderation: checked in the store function inside the transaction; the UI only decides what is offered.
- Code, comments, commits English; UI strings and CHANGELOG German. Commit per task.

## Task 1: channel symbols (B2)

- [x] `ChannelIcon({ kind })` in `apps/companion/src/singularity/common.tsx`: three SVGs on a 16 px grid, `currentColor`, `aria-label` and `title` from `kindLabel` (FUNK, TEXT, FORUM stay as the words for screen readers and tooltips).
- [x] Use it wherever a channel is named: channel tree (replaces the word badge `.sg-kind`; the E2E badge and the lock stay beside it), header of the text view (`ServerView.tsx`), search hits, "Kanal anlegen" (kind choice), the move dialog, the visibility dialog's title.
- [x] CSS in `singularity.css`; nothing else changes its size or position in the tree row (drag targets stay).

**Done.** The visibility dialog's title carries no symbol (its target may be a category). The three drawings were rendered once and looked at; nobody has seen them in the app.

## Task 2: mentions, pure logic (B3 stage 1)

- [x] Take `src/lib/mentions.ts`, `mentions.test.ts` and the `markdown.ts` node from the stash "unplanned: mentions"; review them and fix the one failing expectation.
- [x] `markdown.ts`: node `{ t: "mention", kind, id }`; no mention inside code spans and code blocks; `linksOf` unaffected.
- [x] Excerpts: the server cuts a reply's excerpt at a fixed length and may cut a token in half. `plainMentions` writes whole tokens out as names and turns a cut token at the end into `…`.
- [x] The length shown in the composer and checked before sending counts the **encoded** text (a token is 39 characters).
- [x] Tests: token round trip, query at the caret, suggestions (order, limit, only what the snapshot holds), two members of one name get distinct labels, encode/decode, unknown ids, cut token.

## Task 3: mentions, UI

- [x] Composer (`TextView.tsx`): after `@` or `#` at a word start a suggestion list (at most eight; arrow keys, Enter or Tab, click; Escape closes). Members show their fingerprint's short form when the name is not unique; channels show their symbol. Only channels of my snapshot.
- [x] Sending and editing: labels become tokens on send (`encodeMentions`); a message opened for editing shows labels again (`decodeMentions`). The picks live with the draft.
- [x] Reading: a member mention is a highlighted chip with the current name; a channel mention carries the symbol and opens the channel on click (a voice channel: its chat). Unknown or unseen: "@unbekannt", "#unbekannter-kanal", not clickable.
- [x] A message that mentions me is tinted.
- [x] Reply lines, the reply bar above the composer and search hits show mentions written out.

**Done (tasks 2 and 3).** The pick type is `MentionPick`; the module reads a snapshot through the narrow `Known`. A pick whose label no longer stands in the field is dropped at once (`MentionInput`), so a name retyped by hand is plain text. The field with the list is `src/singularity/MentionInput.tsx`, used by the composer and by editing. A token pasted by hand is a mention too: it names an id. Nobody has seen the list or the chips on screen.

## Task 4: rank rule on deleting another member's message (B8)

- [x] `store::delete_message`: someone else's message needs `MANAGE_MESSAGES` **and** a rank strictly above the author's. An author who is no longer a member counts as rank 0. Own messages as before. `Forbidden` otherwise.
- [x] Store tests: moderator cannot delete an owner's, an admin's or another moderator's message; can delete a member's and a departed member's; owner can delete anyone's; own message always.
- [x] One test over a real connection in `ws.rs` (answer `forbidden`, message still there for everyone).
- [x] UI: `mayDeleteMessage(snapshot, me, author)` in `src/lib/moderation.ts` (+ test); `TextView.tsx` offers "Löschen" by it instead of by the bare right.

## Task 5: docs, checks, rollout

- [x] `CHANGELOG.md` (Unveröffentlicht), `CLAUDE.md` (moderation rules: rank on delete; text rules: mention node; test counts), register (B2, B8 done; B3 stage 1 done, stage 2 open), `docs/projekt/Stand.md`.
- [x] Checks on the final state: protocol, server (with `test-hooks`), client, src-tauri tests; clippy `-D warnings` in both roots; `pnpm build`, `pnpm test`; `e2e/text.sh`.
- [x] Roll the server out to LXC 115 (volume backup first), headless login; app build in `test-build/`.

**Done.** Checks on the final state (2026-12-25): server 375 + 4 (with `test-hooks`), frontend 368 (vitest), `pnpm build`, clippy `-D warnings` over the Singularity crates, `e2e/text.sh` PASS (24 checks). Not run again, because nothing they cover changed: protocol (68), client (283 + 30), src-tauri (130), `e2e/whisper.sh`.

> **Rolled out 2026-12-25, 10:16 UTC** (standing permission for LXC 115): `subraum-singularity:sym-67c63a6` (also `latest`), protocol 12 / schema 11 unchanged; the only server change is the rank rule in `delete_message`. Volume saved before the switch to `/root/backups/singularity-data-20261225-101632.tgz`; the previous image is tagged `before-sym-20261225-101632` (= `vis-389c59c`). Checked: same server id in the start log, a headless member logged in and got its snapshot. Not checked there: `healthz` on its own (no curl in the container), deleting anything, mentions. Matching app: `test-build/0.5.0-sym-67c63a6` (the build `0.5.0-vis-389c59c` still connects, protocol 12, but has no symbols and shows mentions as raw tokens). Nobody has seen symbols, the suggestion list or the mention chips in the running app.

## Not in this plan

Mentions stage 2 (counter per member and channel, the right "Rollen und alle erwähnen", the three switches, the notification) and the member column of a channel (B11): both need protocol 13 and get their own plan.
