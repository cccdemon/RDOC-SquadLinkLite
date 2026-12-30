// Persisted settings: display scale, capture DSP and the receive-side radio
// effect. Pure parsing/validation of stored values; localStorage access stays
// in App.tsx so these run under node (vitest) as well. At the end: which
// sections the Singularity server settings page offers.

import { PERM } from "./singularity";

// Display size. Scales the whole webview, not just type: the stylesheet is
// px-based, so lifting a root font size would move the text and leave every
// control, gap and icon at its old size. 100 % stays the default so nobody's
// window silently reflows on update.
export const UI_SCALES = [0.9, 1.0, 1.1, 1.25, 1.5] as const;
export type UiScale = (typeof UI_SCALES)[number];
export const UI_SCALE_DEFAULT: UiScale = 1.0;

/** The scale to use for a stored raw value. Guards the entry: an old or
 *  hand-edited value must not be able to zoom the window to something unusable,
 *  so anything outside UI_SCALES falls back to the default. */
export function uiScaleFromStored(raw: string | null | undefined): number {
  const v = Number(raw);
  return UI_SCALES.includes(v as UiScale) ? v : UI_SCALE_DEFAULT;
}

// Ducking: how much quieter other apps get while voice is active, in percent
// (0 = unchanged, 100 = silent). The default matches DUCK_PERCENT in
// src-tauri/src/lib.rs.
export const DUCK_AMOUNT_DEFAULT = 75;

/** The ducking amount to use for a stored raw value. A key that was never
 *  written (null), an empty or blank string, garbage and anything outside
 *  0..100 give the default; a stored "0" is a choice and stays 0.
 *  `Number(null)` and `Number("")` are both 0, so the raw value is checked
 *  before it is converted. The result is a whole number: the Rust command
 *  takes a u32. */
export function duckAmountFromStored(raw: string | null | undefined): number {
  if (raw == null || raw.trim() === "") return DUCK_AMOUNT_DEFAULT;
  const v = Number(raw);
  if (!Number.isFinite(v) || v < 0 || v > 100) return DUCK_AMOUNT_DEFAULT;
  return Math.round(v);
}

/** Capture-path DSP (must match companion_core::audio::DspConfig field names). */
export type DspConfig = {
  gate: boolean;
  gate_threshold: number;
  compressor: boolean;
  comp_threshold: number;
  comp_ratio: number;
  comp_makeup: number;
  limiter: boolean;
  limiter_ceiling: number;
};
export const DSP_DEFAULT: DspConfig = {
  gate: true,
  gate_threshold: 0.015,
  compressor: true,
  comp_threshold: 0.15,
  comp_ratio: 3.0,
  comp_makeup: 1.4,
  limiter: true,
  limiter_ceiling: 0.97,
};

/** Funk-Effekt: band-pass + saturation + destruction on the RECEIVE mix (all
 *  incoming voices). Listener-side only — changes nothing about what is sent. */
export type RadioCfg = {
  enabled: boolean;
  low_cut: number;   // Hz — cut lows
  high_cut: number;  // Hz — cut highs
  saturation: number;  // 0..1
  destruction: number; // 0..1
};
export const RADIO_DEFAULT: RadioCfg = {
  enabled: false,
  low_cut: 300,
  high_cut: 3400,
  saturation: 0.35,
  destruction: 0.15,
};

/** Merge a stored JSON object over the defaults. Missing keys keep their
 *  default (so a config saved by an older build gains new fields), invalid JSON
 *  or a non-object yields the defaults unchanged. */
export function mergeStoredConfig<T extends object>(defaults: T, raw: string | null | undefined): T {
  try {
    const parsed: unknown = JSON.parse(raw || "{}");
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return { ...defaults };
    return { ...defaults, ...(parsed as Partial<T>) };
  } catch {
    return { ...defaults };
  }
}

// Server settings page: its sections in the order shown, each with the right
// that opens it. This only decides what is offered; the server checks every
// command again.
export type SettingsSection = "general" | "onboarding" | "roles" | "invites" | "bans" | "audit";

export const SECTION_LABEL: Record<SettingsSection, string> = {
  general: "Allgemein",
  onboarding: "Aufnahme",
  roles: "Rollen",
  invites: "Einladungen",
  bans: "Bannliste",
  audit: "Moderationsprotokoll",
};

const SECTION_RIGHTS: readonly (readonly [SettingsSection, number])[] = [
  ["general", PERM.MANAGE_SERVER],
  ["onboarding", PERM.MANAGE_ONBOARDING],
  ["roles", PERM.MANAGE_ROLES],
  ["invites", PERM.MANAGE_INVITES],
  ["bans", PERM.BAN_MEMBERS],
  ["audit", PERM.VIEW_AUDIT],
];

/** The sections these rights allow, in order. */
export function settingsSections(perms: number): SettingsSection[] {
  return SECTION_RIGHTS.filter(([, right]) => (perms & right) !== 0).map(([section]) => section);
}

/** The section that opens first; null when none is allowed. */
export function firstSection(perms: number): SettingsSection | null {
  return settingsSections(perms)[0] ?? null;
}

/** The section to show after the rights changed: the current one while it is
 *  still allowed, else the first allowed one, else none. */
export function nextSection(current: SettingsSection | null, perms: number): SettingsSection | null {
  if (current !== null && settingsSections(perms).includes(current)) return current;
  return firstSection(perms);
}

/** What a dialog of the open section reported last: nothing unsaved
 *  (false), unsaved input (true), or something that is only on screen now
 *  and is lost when the page goes on, with the sentence that says what
 *  (the one-time invite link). */
export type DirtyMark = boolean | { note: string };

/** Whether any dialog of the open section holds unsaved input. Each dialog
 *  reports under its own key, so one that saves cannot clear another's mark. */
export function pageDirty(flags: Readonly<Record<string, DirtyMark>>): boolean {
  return Object.values(flags).some((f) => f !== false);
}

/** Where the page is asked to go: another section, closed (✕, Escape,
 *  the Funk bar's "Chat"), or away with the whole server view (another tab;
 *  `go` does that once the question is answered). */
export type PageLeave = { kind: "close" } | { kind: "section"; to: SettingsSection } | { kind: "away"; go(): void };

/** What leaving the open section does: nothing when it is the same section,
 *  the question "Änderungen verwerfen?" while it is dirty, else go. */
export function leaveStep(leave: PageLeave, current: SettingsSection | null, dirty: boolean): "stay" | "ask" | "go" {
  if (leave.kind === "section" && leave.to === current) return "stay";
  return dirty ? "ask" : "go";
}

/** The question before leaving a dirty section. Unsaved input is "verwerfen";
 *  a one-time thing on screen (already saved on the server) is not called
 *  unsaved, its note says what goes. */
export function leaveQuestion(
  flags: Readonly<Record<string, DirtyMark>>,
  section: SettingsSection | null,
): { title: string; text: string; discard: string; stay: string } {
  const unsaved = Object.values(flags).some((f) => f === true);
  const note = Object.values(flags).find((f): f is { note: string } => typeof f === "object");
  const where = section ? SECTION_LABEL[section] : "";
  if (note && !unsaved) return { title: "Weitergehen?", text: note.note, discard: "Weitergehen", stay: "Zurück" };
  const extra = note ? ` ${note.note}` : "";
  return {
    title: "Änderungen verwerfen?",
    text: `In „${where}“ ist etwas nicht gespeichert. Es geht verloren, wenn du weitergehst.${extra}`,
    discard: "Verwerfen",
    stay: "Weiter bearbeiten",
  };
}
