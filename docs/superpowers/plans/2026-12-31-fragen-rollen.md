# B26 Fragen vergeben Rollen Implementation Plan

> **For agentic workers:** Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Pick the role of an answer at the answer, with concrete reasons and a "Passend machen" fix, and mark linked roles self-assignable on save.

**Architecture:** Pure helpers in `apps/companion/src/lib/onboarding.ts` (vitest), UI in `apps/companion/src/singularity/Onboarding.tsx`. No server or protocol change.

**Tech Stack:** React, TypeScript, vitest.

**Spec:** `docs/superpowers/specs/2026-12-31-fragen-rollen-design.md`

## Global Constraints

- No protocol change; requests used: `set_role_self_assign`, `update_role`, `set_questions` (existing shapes).
- UI strings German; code and comments English.
- `pnpm build` (tsc, `noUnusedLocals`) and `pnpm test` stay green.

## Review Focus

- A role already linked that stops qualifying (rank raised elsewhere): still shown with its reason, save refused with a message.
- `set_questions` fails with `stale` after roles were marked: draft kept, the other admin's questions loaded as before.
- Admin without `MANAGE_ROLES`: no "Passend machen", the reason says why.
- A role carrying a right the actor does not hold: "Passend machen" not offered (server would refuse).
- Empty new question: no error before the first save click.

---

### Task 1: Pure helpers

**Files:** Modify `apps/companion/src/lib/onboarding.ts`, test `apps/companion/src/lib/onboarding.test.ts`.

- [x] `selfAssignReasons(role: Role): string[]`: empty when `maySelfAssign`; else "eingebaute Rolle", `Rang N statt 0`, `Recht „<label>“ ist nicht frei wählbar` per extra bit (labels from `PERM_LIST`).
- [x] `answerRoleChoices(s: Snapshot, me: string): Role[]`: non-built-in roles with rank below mine, by rank.
- [x] `fitRole(role): { rank: 0; perms: number }` and `fitProblem(role, myRank, myPerms): string | null` (null: I may send `update_role`; needs `MANAGE_ROLES`, rank below mine, removed rights all held by me).
- [x] `badRoles` counts a role as usable when it exists and `maySelfAssign` (marked or not); `rolesToMark(d, roles): string[]` the usable linked roles not yet marked, first-seen order.
- [x] `addYesNoQuestion(d)`: question with answers "Ja", "Nein".
- [x] `markableRoles` gives the concrete reasons.
- [x] Tests for each.

### Task 2: Editor UI

**Files:** Modify `apps/companion/src/singularity/Onboarding.tsx`, `apps/companion/src/singularity/singularity.css`.

- [x] Per answer: list of its roles (name, reasons or "wird beim Speichern frei wählbar" with `Opens`, "Passend machen" with inline confirmation, "Entfernen"), then a `select` "Rolle vergeben" over the remaining choices.
- [x] Buttons "Ja/Nein-Frage" and "Leere Frage".
- [x] `tried` state: the problem shows only after a save click; the button is enabled when dirty.
- [x] Save marks `rolesToMark`, then `set_questions`.
- [x] `FreeRoles` below the questions, heading "Rollen ohne Frage wählbar", jump label updated; the "Markiere zuerst" hint removed.

### Task 3: Docs and checks

- [x] CHANGELOG entry under `## Unveröffentlicht`; register and board line; `pnpm build`, `pnpm test` in Docker; review.
