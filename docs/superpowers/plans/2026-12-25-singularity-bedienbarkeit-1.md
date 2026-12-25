# Singularity: usability, the chosen items (B11) — implementation plan

Source: `docs/superpowers/specs/2026-12-25-bedienbarkeit-review.md` (German; the findings are named J1-4, J2-3 … there, read the named section before building its task). Register entry B11 in `2026-12-25-anforderungen.md`: the user chose seven groups on 2026-12-25 and added the member column.

## Global constraints

- Branch `feat/singularity-fluestern`. **UI only** in this plan: no protocol, no schema, no server change. The member column of a channel needs protocol 13 and is planned there, not here.
- Not chosen, so not built: the invite link with the server mode switched off (J1-1), the talk key in the Funk bar (J1-8), a "⋯" button on members ("Rechtsklick Kontextmenü ist da vollkommen ausreichend!").
- Fixed wordings stay as they are: "Flüstern kann der Server nicht mithören. Er sieht, wer wem flüstert." and "Text und Dateien kann der Betreiber dieses Servers lesen." Funk as a whole is never called end-to-end encrypted.
- What may be sent is still decided in the voice core; this plan changes what the UI says and shows, never what it permits.
- Pure logic in `src/lib/*.ts` with vitest; UI strings German; commit per task. After each task look at the result once in a throwaway harness (canned data, `pnpm vite`, headless Chrome), as done for the chat plan, and say in the task's note what was and was not seen.

## Task 1: nothing typed is lost (J2-3, J5-1)

- [x] Draft, mention picks, the reply target and picked files are kept **per channel** while the server view lives (a store above `TextView`, keyed by server and channel), so a channel change and a reconnect bring them back. Files held by the shell under a handle stay held; they are forgotten when the draft is sent or discarded, and when the server tab closes.
- [x] A message that failed stays in its channel's list across a channel change, with "Erneut senden" and "Verwerfen" as today.
- [x] While offline the field stays editable (sending stays off) instead of being disabled with its text greyed.
- [x] Pure part (`sgtext.ts`): the per-channel draft record and its reducer, tested.

**Done.** The store is `src/lib/sgdrafts.ts` (`DraftStore`, one per window), not a reducer in `sgtext.ts`: the view writes its unsent state into it as it changes and starts from it when it is rebuilt. A send that outlives its view reports to the store (`applyPending`). While offline with a text or voice-chat channel open, `ServerView` keeps the channel and shows the connection notice above it. Held files are released when a server leaves the list (`ServerShell`), which includes locking the vault. Not seen on screen yet.

## Task 2: the server password is asked only when needed (J1-4)

- [x] The join dialog asks the server first (`Challenge.password_required` is already there) and shows the password field only then; with a wrong password the field stays and says so.

## Task 3: unread is easier to see (J2-5)

- [x] A dot on the server tab when any channel of that server has unread messages (pure: `hasUnread` over the heads and the read marks, tested).
- [x] In the history a divider "Neu seit deinem letzten Besuch" above the first message newer than the read mark the channel was opened with; it goes when the channel is left.

## Task 4: whispering explained (J3-1, J3-2, J3-3, J3-9)

- [x] One sentence in the whisper editor: the own channel does not hear a whisper.
- [x] One vocabulary (decide it from Q2 of the review and write it at the top of `src/lib/singularity.ts` as a comment table: "Flüsterliste", "Gruppenliste", "Raumliste", "Commander", "Führungskreis") and use it everywhere.
- [x] The hold buttons name who will hear ("Flüstert an: Kira, Mo, +3"); pure helper with tests, names only for display, targets stay ids and pinned fingerprints.

## Task 5: stale and uneven texts (J4-1, Q2 and the list in `docs/projekt/Stand.md` section 8)

- [x] Remove or correct every UI sentence that describes a past state ("Text gibt es noch nicht", "bis die Rollen kommen", the owner-code hint). A grep list of the sentences goes into this task's note.

**Done (tasks 4 and 5).** Words chosen by the user by dialog on 2026-12-25: "An Personen" / "Durchsage (in Kanäle)" and "Commander"; the table stands as a comment above `WHISPER_MODE_LABEL` in `src/lib/singularity.ts`. In the code the list modes are still `group` and `room`. The names on the hold buttons are a tooltip (`holdTip`), not text on the button. Stale sentences found by grep in the UI: only the owner-code hint (two places), corrected; "Text gibt es noch nicht" and "bis die Rollen kommen" stand in documents, not in the UI, and belong to B10. The fingerprint hint in the join dialog ("aus dem Server-Log") is still true.

## Task 6: small corrections (J4-7, J4-4, J3-11, J3-7, Q1)

- [x] "Forum" in "Kanal anlegen" is greyed with "kommt mit Teil 5" until the forum exists.
- [x] The status line shows the member's highest role (`topRole`), not "Mitglied" for everyone.
- [x] A mark STANDARD on a voice channel that is not in E2E mode, beside the existing E2E mark, with a tooltip that says what the server can do there.
- [x] "Liste löschen" in the whisper editor asks before it deletes.
- [x] Tooltips where the review found bare buttons (list in Q1).

**Done.** The mark STANDARD stands in the Funk bar (where one is in the channel); in the tree the E2E mark got its tooltip and channels without it stay bare, as the review proposed. The one tooltip added from Q1 is on the member rows (what the right click offers); no "⋯" button, by the user's decision.

## Task 7: a moderator's mute is shown honestly (J5-8)

- [x] While `server_muted` is set for me, the talk control is locked and says "Von der Moderation stummgeschaltet" instead of showing SENDET; the same for the whisper buttons. Pure: the transmit state in `src/lib/transmit.ts` gets the case, tested.

**Done.** The wording is `talkLabel` in `src/lib/singularity.ts` ("Stumm (Moderation)"), not a case in `transmit.ts`: the transmit intent is unchanged, only what the bar shows and offers. The talk button and the whisper buttons are locked while muted. A bound key still makes the client send; the server drops it, as before.

## Task 8: docs, checks, build

- [x] `CHANGELOG.md`, register, `docs/projekt/Stand.md`; `pnpm build`, `pnpm test`; src-tauri tests if a command changed; app build in `test-build/`.

**Done.** vitest 392, `pnpm build`; no command of the shell changed. App: `test-build/0.5.0-ux1` (see the register for the commit). Seen once in a browser harness with canned data: the restored draft with its reply target, attached file and failed message while offline, the divider "Neu seit deinem letzten Besuch", the new-channel dialog with Forum greyed. Not seen: the Funk bar (STANDARD mark, locked talk button, tooltips), the tab dot, the join dialog, anything in the real app.
