# Singularity: chat design, step 1 (Markdown, formatting bar, emoji) — implementation plan

Spec: `docs/superpowers/specs/2026-12-25-singularity-chat-gestaltung-design.md` (German; decisions of 2026-12-25). Register entry B15 in `2026-12-25-anforderungen.md`.

## Global constraints

- Branch `feat/singularity-fluestern`. **UI only**: no protocol, no schema, no server change. Protocol stays 12.
- Message text stays untrusted. Everything new is a node of the tree of `src/lib/markdown.ts`, drawn as React elements, never as HTML. The highlighter's output is a tree too and is drawn the same way; no `dangerouslySetInnerHTML` anywhere.
- The webview still fetches nothing: the emoji list is a file of the app, emoji are drawn with the system's emoji font.
- Every scan of the parser moves forward (cost bounded by the text's length); the highlighter only runs on blocks that name a known language and are at most 20 000 characters.
- Pure logic in `src/lib/*.ts` with vitest; code, comments, commits English; UI strings and CHANGELOG German. Commit per task.
- One new dependency (`lowlight`, which brings `highlight.js`); `pnpm audit --audit-level moderate` must stay clean. Downloads: about 1 MB for it, about 1.6 MB once for the two Unicode source files of the emoji list (not committed; the generated list is).

## Task 1: Markdown extensions (`src/lib/markdown.ts`)

- [x] Inline `strike` (`~~text~~`) and `spoiler` (`||text||`), nesting like bold (depth limit as today), never inside code.
- [x] Block `heading` (level 1 or 2): `#` or `##` (more counts as 2) followed by a space at the start of a line. `#name` without a space stays text, so channel mentions and hashtags are untouched.
- [x] Code block keeps its language: `{ t: "code", lang, text }`, `lang` cleaned to `[a-z0-9+#-]{1,20}` or null.
- [x] `plainText(text)` for one-line excerpts: spoilers as `▮▮▮`; used by reply lines and search hits together with `plainMentions`.
- [x] Tests for each, including: unclosed markers stay text, `a || b` in prose is no spoiler without a closing pair on the same line, heading inside a quote or list is text.

## Task 2: rendering (`TextView.tsx`, CSS)

- [x] `<s>`, a spoiler that reveals on click (a button; until then its text is hidden from sight and from screen readers), headings as `div role="heading"` (slightly larger, bold).
- [x] `src/lib/highlight.ts`: lowlight with a fixed set of languages (rust, typescript, javascript, json, bash, python, c, cpp, csharp, java, go, lua, sql, yaml, ini/toml, xml/html, css, diff, markdown) and a pure `highlightTree(lang, text)` that returns our own small node type (`{ text } | { cls, children }`) or null; `CodeBlock` draws it. Token colours from the app's own palette in `singularity.css`.

**Done (tasks 1 and 2).** The excerpt helper is `coverSpoilers` (it covers spoilers and leaves the other marks as written, as excerpts did before). `highlight.js` is a direct dependency too (same version as lowlight's, one copy), because its grammars are imported one by one. The bundle grew by about 100 kB (34 kB gzipped). Nobody has seen any of it on screen.

## Task 3: formatting bar and shortcuts

- [x] `src/lib/format.ts`: pure `wrapSelection(value, start, end, mark)` and `prefixLines(value, start, end, prefix)` returning the new value and selection; toggles off when the selection already carries the mark. Tests.
- [x] Bar above the composer: Fett, Kursiv, Durchgestrichen, Code, Zitat, Liste, Link, Spoiler (text buttons with tooltips that name the shortcut and the Markdown). Shortcuts Ctrl/Cmd+B, +I, +E in the composer and the edit field. The mention picks survive (labels are not touched by wrapping).

**Done.** The bar and the shortcuts live in `MentionInput` (it owns the field and its selection); the bar shows in the composer, the shortcuts also work while editing. Known limit: an edit made by the bar is not on the field's undo stack. Nobody has seen the bar on screen.

## Task 4: emoji

- [x] `scripts/gen-emoji.mjs` (run by hand, not in the build): reads Unicode `emoji-test.txt` and CLDR `annotations/de.xml`, writes `src/lib/emoji-data.json` (fully-qualified base emoji without skin-tone variants: character, German name, keywords, group). The generated file is committed with the versions it was made from.
- [x] `src/lib/emoji.ts`: `searchEmoji(query, limit)` (name prefix first, then name contains, then keyword), `emojiQuery(draft, caret)` (`:` at a word start plus at least two letters), recent list (16, `localStorage`). Tests.
- [x] `MentionInput` offers emoji after `:` in the same list as members and channels (it becomes the field's one suggestion list); a choice inserts the character.
- [x] Picker: button "Emoji" in the composer row; search field, "Zuletzt benutzt", groups; click inserts at the caret and keeps the picker open with Shift.

**Done.** 1870 emoji in nine groups (Unicode Emoji 16.0 list cut at version 15.0, CLDR 46 German names; all have a name, five have no extra search words). The data file is 127 kB. The "Emoji" button sits at the end of the formatting bar, not in the row below: the field component owns the caret, so the picker lives with it. A colour emoji font is the system's business; a Linux system without one shows outlines or boxes. Nobody has seen the picker or the list on screen.

## Task 5: docs, checks, build

- [x] `CHANGELOG.md`, `CLAUDE.md` (text rules: new nodes, highlighter tree, emoji data; test count), register, `docs/projekt/Stand.md`.
- [x] `pnpm build`, `pnpm test`, `pnpm audit --audit-level moderate`; app build in `test-build/`. No server rollout (nothing changed there).

**Done.** Checks (2026-12-25): `pnpm build`, vitest 386, `pnpm audit --audit-level moderate` clean. App: `test-build/0.5.0-chat-f0bb1a7` (protocol 12, fits the server on LXC 115 as rolled out for the symbols plan; no rollout for this plan).

**Seen once, in a browser:** a temporary harness (not committed) rendered `TextView` with canned messages and the emoji picker in headless Chrome. Headings, struck text, a covered spoiler, coloured Rust and JSON, member and channel mentions with their symbols, the unknown wordings, the tint of a message that mentions the reader, the formatting bar and the picker's first group looked right. Not seen: the suggestion lists (they need a caret), anything in the real app, anything on Windows or Linux. The harness found a real fault: the dev server did not start with highlight.js (`optimizeDeps` target, fixed in `vite.config.ts`).

## Not in this plan

Reactions, mentions stage 2 and the member column of a channel (protocol 13, own plan). The usability items of B11 (own plan).
