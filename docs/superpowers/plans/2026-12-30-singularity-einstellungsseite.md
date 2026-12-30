# Singularity: settings page and fixed rules line, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The server settings move from small dialogs into one page over the full width of the server area; the gear menu keeps only personal items; a fixed "§ Regeln" line in the channel tree opens the rules.

**Architecture:** UI only (`apps/companion/src`), no protocol, no Rust. The existing dialog bodies are reused inside the page: `Modal` (common.tsx) learns a page mode through a React context, so each dialog renders as a page section instead of a portal when it sits inside the settings page. Pure decisions (which sections, the default section) live in `src/lib/settings.ts` with vitest.

**Tech Stack:** React 18 + TypeScript, vitest, the app's own CSS (`singularity.css`).

**Spec:** `docs/superpowers/specs/2026-12-30-singularity-einstellungsseite-design.md` (German; approved by Torsten 2026-12-30). Register B23, B24.

## Global Constraints

- UI only. No change to `crates/`, `server/`, `apps/singularity-client`, `src-tauri`.
- UI strings German, code/comments/commits English. No `dangerouslySetInnerHTML`; rules text through the existing Markdown renderer (already in `RulesDialog`).
- Section order and rights exactly: "Allgemein" (`MANAGE_SERVER`: Servername, Serverpasswort), "Aufnahme" (`MANAGE_ONBOARDING`), "Rollen" (`MANAGE_ROLES`), "Einladungen" (`MANAGE_INVITES`), "Bannliste" (`BAN_MEMBERS`), "Moderationsprotokoll" (`VIEW_AUDIT`). The first allowed one opens.
- Gear menu keeps: "Einstellungen", "Anzeigename ändern", "Regeln" (rules in force, not waiting), "Kanäle & Rollen" (questions, not waiting), "Servereinstellungen" (at least one section allowed), the two mention switches, "Besitzer-Code eingeben", "Identität exportieren", passphrase items, "Server verlassen"/"Nur lokal entfernen". The seven server items leave the menu.
- Readable width: running text at most ~72ch (`max-width: 72ch`), lists and editors at most 960px, content centered in the remaining space. Below ~900px window width the section list becomes a horizontal tab row above the content (min app width is 720px).
- Closing (✕ button, Escape) returns to the channel that was open. Switching section or closing while the current section has unsaved changes asks "Änderungen verwerfen?" (Verwerfen / Abbrechen). The page closes itself when no section is allowed any more (rights changed live).
- "§ Regeln" line: top of the channel tree, only while `snapshot.onboarding.rules_version !== null` and the member is not waiting; opens the existing `RulesDialog`. The gear item "Regeln" stays.
- Not like Discord (rule 2026-12-21): the section list looks like the channel tree (same row style), not a Discord settings sidebar.
- Checks: from `apps/companion`, in Docker: `pnpm install --frozen-lockfile && pnpm build && pnpm test` (build-notes as in the B9 workspace: `docker run --rm -v "$PWD:/work" -w /work/apps/companion subraum-test bash -lc "…"` with `MSYS_NO_PATHCONV=1`).

## Review Focus

- Escape inside the page while a nested dialog (e.g. a confirm inside Rollen) is open must close only the nested dialog, not the page.
- A dialog with `dismissable={false}` (unsaved state) inside the page must block section switch and close with the discard question, not silently lose input.
- Focus: opening the page focuses the first section entry; closing returns focus to the gear button.
- A member whose rights vanish while the page is open (role taken) must not keep seeing a section (the page re-evaluates sections from the live snapshot).
- Narrow window (720px): no horizontal scrolling of the page; long role lists scroll vertically inside the content.

---

### Task 1: section rules and page mode of `Modal`

**Files:**
- Create: `apps/companion/src/lib/settings.ts`, `apps/companion/src/lib/settings.test.ts`
- Modify: `apps/companion/src/singularity/common.tsx` (`Modal`)

**Interfaces:**
- Produces: `type SettingsSection = "general" | "onboarding" | "roles" | "invites" | "bans" | "audit"`; `SECTION_LABEL: Record<SettingsSection, string>` (German labels above); `settingsSections(perms: number): SettingsSection[]` (allowed, in order); `firstSection(perms: number): SettingsSection | null`; `nextSection(current: SettingsSection | null, perms: number): SettingsSection | null` (keeps current if still allowed, else first allowed, else null).
- Produces: `PageFrame` context in common.tsx: `export const InPage = createContext<null | { onDirty(dirty: boolean): void }>(null)`. When `Modal` sees a non-null `InPage`, it renders `<section className="sg-page-sec" aria-label={label}><h3>{label}</h3>{children}</section>` (no portal, no backdrop, no Escape handler of its own) and reports `!dismissable` through `onDirty` in an effect. Nested `Modal`s inside the section must render normally as overlays: the page section clears the context for its children (`<InPage.Provider value={null}>`).

- [x] Step 1: vitest for `settingsSections` (no rights → []; all rights → six in order; `MANAGE_ROLES` only → ["roles"]; `MANAGE_SERVER` → "general"), `firstSection`, `nextSection` (keeps allowed current; falls back; null when none).
- [x] Step 2: run `pnpm test` → fails (module missing).
- [x] Step 3: implement `settings.ts` (use `PERM` from `src/lib/singularity.ts`).
- [x] Step 4: implement the page mode of `Modal` as above.
- [x] Step 5: `pnpm build && pnpm test` green.
- [x] Step 6: commit `feat(ui): settings sections and a page mode for dialogs`.

**Done (2026-12-30, `fa9bdd0`):** `src/lib/settings.ts` already existed
(display scale, DSP, ducking); the section rules were appended to it and to
its test file instead of a new module. Besides the planned functions it
carries `pageDirty` and `leaveStep` (the discard question).

### Task 2: the settings page and the trimmed gear menu

**Files:**
- Create: `apps/companion/src/singularity/SettingsPage.tsx`
- Modify: `ServerMenu.tsx` (items, new "Servereinstellungen" item, callback), `ServerView.tsx` (render the page instead of tree/text/member column while open; remember and restore the open channel), `singularity.css` (page layout, section list, narrow-window tab row, readable widths)

**Interfaces:**
- Consumes: Task 1.
- Produces: `SettingsPage(props: { view; snapshot; me; request; call; onClose(): void })`. Inside, the section bodies are the existing components wrapped in `<InPage.Provider value={{ onDirty }}>`: general = server-name form (move the inline one from ServerMenu into a small `ServerNameForm` component used by the page) + `PasswordDialog`; onboarding = `OnboardingDialog`; roles = `RolesDialog`; invites = `InvitesDialog`; bans = `BansDialog`; audit = `AuditDialog`. Their `onClose` inside the page is a no-op (the page closes, not the section).
- ServerMenu gets `onServerSettings(): void` prop; ServerView owns `settingsOpen` state.

- [x] Step 1: implement `SettingsPage` (header line "Servereinstellungen" with ✕; section list as buttons with `aria-current`; content area; Escape closes unless a nested overlay is open — check `document.querySelector(".sg-modal")` or let nested Modals stop propagation; discard question via the existing `Modal` as overlay).
- [x] Step 2: ServerMenu: remove the seven server items, add "Servereinstellungen" when `settingsSections(perms).length > 0`.
- [x] Step 3: ServerView: page replaces tree + text + member column; restores the previously open channel on close; closes itself when `settingsSections(perms)` becomes empty; focus to first section on open, back to the gear on close.
- [x] Step 4: CSS: page grid (section list ~200px | content), content `max-width: 960px; margin: 0 auto`, paragraphs/notes `max-width: 72ch`; `.sg-page-sec` overrides the 380px `.sg-dlg` sizing (sections are not `.sg-dlg`); ensure `label.sg-check`/inputs inside sections keep the `.sg-onb` fixes (inputs not 100% where they are checkboxes/radios); `@media (max-width: 900px)` section list as a horizontal scrollable tab row.
- [x] Step 5: `pnpm build && pnpm test` green; grep that no `setDialog("roles"|"bans"|"audit"|"invites"|"password"|"server-name"|"onboarding")` remains in ServerMenu.
- [x] Step 6: commit `feat(ui): server settings as one page over the full width`.

**Done (2026-12-30, `af86ee1`):** no separate `ServerNameForm`: the existing
`NameDialog` learned the page mode (no autofocus, no cancel, stays open with
"Gespeichert.", the typed name counts as unsaved). `InvitesDialog` got a
"Link ausblenden" on the page, since nothing closes it there. The Funk bar's
"Chat" closes the page through a `closeAsk` counter, so it asks first.

### Task 3: the fixed rules line

**Files:**
- Modify: `apps/companion/src/singularity/ChannelTree.tsx` (or where the tree header is), `ServerView.tsx`, `singularity.css`

**Interfaces:**
- Consumes: `RulesDialog` from `Onboarding.tsx`.
- Produces: tree prop `onRules?(): void`; shown as the first row "§ Regeln" (same row style as a channel, not selectable as a channel) while rules are in force and not waiting.

- [x] Step 1: pure helper `showRulesLine(snapshot, me): boolean` in `src/lib/onboarding.ts` + vitest (rules off → false; waiting → false; else true).
- [x] Step 2: render the row; click opens `RulesDialog` (state in ServerView); keyboard reachable (button).
- [x] Step 3: `pnpm build && pnpm test` green.
- [x] Step 4: commit `feat(ui): the rules always one click away in the channel tree`.

**Done (2026-12-30, `315b1d4`):** as planned.

### Task 4: usability review and fixes, docs

**Files:** whatever the review touches; `CHANGELOG.md` (Unveröffentlicht → Neu/Geändert), this plan (ticks, Done notes).

- [x] Step 1: a review in the role "User-Journey-Expert" (as B7) reads the page, the menu, the rules line and CSS: readability (line length, contrast, font sizes, spacing), keyboard (tab order, Escape, focus), narrow window, long lists, loading/error states. Findings ranked.
- [x] Step 2: fix the findings that are bugs or clear readability problems; list the rest.
- [x] Step 3: CHANGELOG entry (German): Servereinstellungen als eigene Seite, Zahnrad-Menü aufgeräumt, „§ Regeln“ im Kanalbaum.
- [x] Step 4: `pnpm build && pnpm test` green; commit `docs: settings page and rules line`.

**Done (2026-12-30):** the review (`.superpowers/sdd/2026-12-30-singularity-einstellungsseite/ux-review.md`,
2 Muss, 13 Sollte, 9 Kann) was fixed in `fix(ui): usability of the settings
page`: both Muss (Escape only from the page and never under the app's
settings window; another tab, the Funk bar's "Chat" to another server and a
deep link ask through a guard the page hands the shell), all Sollte, and of
the Kann K2 (textareas only), K4, K5, K6, K7 (the grey line only), K8. The
gear item "Einstellungen" is now "App-Einstellungen" (controller ruling, in
place of the constraint above), the menu is grouped by lines, and
"Servereinstellungen" reads "… schließen" while the page is open. Open:
K1 (spacing inside a section), K2 for lines and other fields, K3 (content
left-aligned instead of centred, owner's call), K7 grouping of the rights,
K9 (focus after revoking or lifting); the app's settings window still has
no Escape of its own (outside the page). Nothing was seen on a screen.
