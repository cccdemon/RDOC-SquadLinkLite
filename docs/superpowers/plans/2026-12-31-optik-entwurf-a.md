# B25 Neue Optik nach Entwurf A: Implementation Plan

> **For agentic workers:** Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** App-wide contrast tokens, left-aligned settings page, rights grouped in four groups.

**Architecture:** CSS tokens in `style.css`; settings layout in `singularity.css`; rights groups as data in `lib/moderation.ts`, rendered in `Moderation.tsx`.

**Tech Stack:** React, TypeScript, CSS, vitest.

**Spec:** `docs/superpowers/specs/2026-12-31-optik-entwurf-a-design.md`

## Global Constraints

- Tokens: `--line: #3a4247`, `--edge: #5c666e`, `--field: #1a1d20`, `--dim: #8f9aa4`. Brand tokens unchanged.
- Group names and order: Grundlagen, Moderation, Funk, Verwaltung.
- No change to rights logic, saving, or font sizes.

## Review Focus

- A new right added to `PERM_LIST` but to no group must fail a test, not vanish from the editor.
- Disabled rights (not held / self-assign lock) keep their grey state and title inside groups.
- Narrow window (720 px): groups fall to one column, nothing overflows.
- Focus outline on fields still visible against `--edge`.

---

### Task 1: Tokens app-wide

**Files:** `apps/companion/src/style.css`, `apps/companion/src/singularity/singularity.css`

- [x] Set the four token values in `:root`.
- [x] Every border of a control (input, select, textarea, `.btn`, `.tab`, `textarea.code`, `.settings select`, `.sg-tinput`, `.sg-onb` fields) uses `var(--edge)`; field backgrounds use `var(--field)`.
- [x] `pnpm build` green.

### Task 2: Rights groups

**Files:** `apps/companion/src/lib/moderation.ts`, `lib/moderation.test.ts`, `singularity/Moderation.tsx`, `singularity/singularity.css`

- [x] Test `every right sits in exactly one group`: the union of `PERM_GROUPS[*].bits` equals `PERM_LIST` bits, no duplicates; group names in the order above.
- [x] `export const PERM_GROUPS: { name: string; bits: number[] }[]` and `groupedPerms(): { name: string; perms: PermInfo[] }[]`.
- [x] Editor renders one `fieldset.sg-permgrp` per group, `legend` with name and `gesetzt/alle`, two columns via container query, one column below 600 px.
- [x] `pnpm test` green.

### Task 3: Settings page layout

**Files:** `apps/companion/src/singularity/singularity.css`

- [x] `.sg-setinner`: `max-width: 1040px; margin: 0; padding: 20px 32px 32px; gap: 16px`.
- [x] Nav rows `padding: 9px 12px`, selected row semi-bold.
- [x] Build, test, commit; CHANGELOG line under `## Unveröffentlicht`.
