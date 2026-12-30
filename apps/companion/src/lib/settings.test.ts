import { describe, expect, it } from "vitest";
import {
  DSP_DEFAULT,
  DUCK_AMOUNT_DEFAULT,
  RADIO_DEFAULT,
  SECTION_LABEL,
  UI_SCALES,
  UI_SCALE_DEFAULT,
  duckAmountFromStored,
  firstSection,
  leaveQuestion,
  leaveStep,
  mergeStoredConfig,
  nextSection,
  pageDirty,
  settingsSections,
  uiScaleFromStored,
} from "./settings";
import { PERM } from "./singularity";

describe("uiScaleFromStored", () => {
  it("accepts every listed scale", () => {
    for (const s of UI_SCALES) expect(uiScaleFromStored(String(s))).toBe(s);
    expect(uiScaleFromStored("1")).toBe(1.0);
  });

  it("falls back to 100 % for anything outside the list", () => {
    expect(uiScaleFromStored(null)).toBe(UI_SCALE_DEFAULT);
    expect(uiScaleFromStored(undefined)).toBe(UI_SCALE_DEFAULT);
    expect(uiScaleFromStored("")).toBe(UI_SCALE_DEFAULT);
    expect(uiScaleFromStored("3")).toBe(UI_SCALE_DEFAULT);
    expect(uiScaleFromStored("0.01")).toBe(UI_SCALE_DEFAULT);
    expect(uiScaleFromStored("abc")).toBe(UI_SCALE_DEFAULT);
    expect(uiScaleFromStored("1.24")).toBe(UI_SCALE_DEFAULT);
  });

  it("default is 100 % and part of the list", () => {
    expect(UI_SCALE_DEFAULT).toBe(1.0);
    expect(UI_SCALES).toContain(UI_SCALE_DEFAULT);
  });
});

describe("mergeStoredConfig", () => {
  it("returns the defaults for missing, empty or invalid storage", () => {
    expect(mergeStoredConfig(DSP_DEFAULT, null)).toEqual(DSP_DEFAULT);
    expect(mergeStoredConfig(DSP_DEFAULT, "")).toEqual(DSP_DEFAULT);
    expect(mergeStoredConfig(DSP_DEFAULT, "{not json")).toEqual(DSP_DEFAULT);
    expect(mergeStoredConfig(DSP_DEFAULT, "42")).toEqual(DSP_DEFAULT);
    expect(mergeStoredConfig(DSP_DEFAULT, "[1,2]")).toEqual(DSP_DEFAULT);
    expect(mergeStoredConfig(DSP_DEFAULT, "null")).toEqual(DSP_DEFAULT);
  });

  it("overrides only the stored keys and keeps new defaults for the rest", () => {
    const out = mergeStoredConfig(DSP_DEFAULT, JSON.stringify({ gate: false, comp_ratio: 5 }));
    expect(out.gate).toBe(false);
    expect(out.comp_ratio).toBe(5);
    expect(out.limiter).toBe(DSP_DEFAULT.limiter);
    expect(out.limiter_ceiling).toBe(DSP_DEFAULT.limiter_ceiling);
  });

  it("never mutates the defaults object", () => {
    const before = { ...RADIO_DEFAULT };
    const out = mergeStoredConfig(RADIO_DEFAULT, JSON.stringify({ enabled: true }));
    expect(out.enabled).toBe(true);
    expect(RADIO_DEFAULT).toEqual(before);
    expect(out).not.toBe(RADIO_DEFAULT);
  });
});

describe("defaults", () => {
  it("DSP defaults are sane linear values", () => {
    expect(DSP_DEFAULT.gate_threshold).toBeGreaterThan(0);
    expect(DSP_DEFAULT.gate_threshold).toBeLessThan(DSP_DEFAULT.comp_threshold);
    expect(DSP_DEFAULT.comp_ratio).toBeGreaterThan(1);
    expect(DSP_DEFAULT.limiter_ceiling).toBeLessThanOrEqual(1);
  });

  it("radio effect is off by default with a speech band-pass", () => {
    expect(RADIO_DEFAULT.enabled).toBe(false);
    expect(RADIO_DEFAULT.low_cut).toBeLessThan(RADIO_DEFAULT.high_cut);
    expect(RADIO_DEFAULT.saturation).toBeGreaterThanOrEqual(0);
    expect(RADIO_DEFAULT.saturation).toBeLessThanOrEqual(1);
    expect(RADIO_DEFAULT.destruction).toBeGreaterThanOrEqual(0);
    expect(RADIO_DEFAULT.destruction).toBeLessThanOrEqual(1);
  });
});

describe("duckAmountFromStored", () => {
  it("defaults to 75 %, the value the Rust side starts with", () => {
    expect(DUCK_AMOUNT_DEFAULT).toBe(75);
  });

  it("gives the default when the key was never written", () => {
    expect(duckAmountFromStored(null)).toBe(75);
    expect(duckAmountFromStored(undefined)).toBe(75);
  });

  it("gives the default for an empty or blank string", () => {
    expect(duckAmountFromStored("")).toBe(75);
    expect(duckAmountFromStored("   ")).toBe(75);
  });

  it("gives the default for garbage", () => {
    for (const raw of ["abc", "NaN", "75%", "1e999", "-Infinity", "null", "{}"]) {
      expect(duckAmountFromStored(raw)).toBe(75);
    }
  });

  it("keeps a 0 that was set on purpose", () => {
    expect(duckAmountFromStored("0")).toBe(0);
  });

  it("keeps every value of the slider", () => {
    for (const v of [1, 30, 75, 99, 100]) {
      expect(duckAmountFromStored(String(v))).toBe(v);
    }
  });

  it("gives the default for values out of range", () => {
    for (const raw of ["-1", "-0.5", "101", "100.5", "1000"]) {
      expect(duckAmountFromStored(raw)).toBe(75);
    }
  });

  it("returns a whole number, as the Rust command takes a u32", () => {
    expect(duckAmountFromStored("12.4")).toBe(12);
    expect(duckAmountFromStored("99.6")).toBe(100);
  });
});

const ALL_RIGHTS = Object.values(PERM).reduce((a, b) => a | b, 0);

describe("server settings sections", () => {
  it("offers nothing without rights", () => {
    expect(settingsSections(0)).toEqual([]);
    expect(settingsSections(PERM.WRITE | PERM.MANAGE_CHANNELS)).toEqual([]);
  });

  it("offers all six in order with all rights", () => {
    expect(settingsSections(ALL_RIGHTS)).toEqual(["general", "onboarding", "roles", "invites", "bans", "audit"]);
    expect(settingsSections(ALL_RIGHTS).map((s) => SECTION_LABEL[s])).toEqual([
      "Allgemein",
      "Aufnahme",
      "Rollen",
      "Einladungen",
      "Bannliste",
      "Moderationsprotokoll",
    ]);
  });

  it("gates each section on its own right", () => {
    expect(settingsSections(PERM.MANAGE_SERVER)).toEqual(["general"]);
    expect(settingsSections(PERM.MANAGE_ONBOARDING)).toEqual(["onboarding"]);
    expect(settingsSections(PERM.MANAGE_ROLES)).toEqual(["roles"]);
    expect(settingsSections(PERM.MANAGE_INVITES)).toEqual(["invites"]);
    expect(settingsSections(PERM.BAN_MEMBERS)).toEqual(["bans"]);
    expect(settingsSections(PERM.VIEW_AUDIT)).toEqual(["audit"]);
  });

  it("opens the first allowed section", () => {
    expect(firstSection(0)).toBeNull();
    expect(firstSection(ALL_RIGHTS)).toBe("general");
    expect(firstSection(PERM.VIEW_AUDIT | PERM.MANAGE_INVITES)).toBe("invites");
  });

  it("keeps the current section while it is allowed", () => {
    expect(nextSection("bans", ALL_RIGHTS)).toBe("bans");
  });

  it("falls back to the first allowed section, or none", () => {
    expect(nextSection("roles", PERM.VIEW_AUDIT)).toBe("audit");
    expect(nextSection(null, PERM.MANAGE_ROLES)).toBe("roles");
    expect(nextSection("roles", 0)).toBeNull();
    expect(nextSection(null, 0)).toBeNull();
  });
});

describe("pageDirty", () => {
  it("is false without reports and when every report is clean", () => {
    expect(pageDirty({})).toBe(false);
    expect(pageDirty({ name: false, password: false })).toBe(false);
  });
  it("is true when one dialog of the section is dirty", () => {
    expect(pageDirty({ name: false, password: true })).toBe(true);
  });
});

describe("leaveStep", () => {
  it("stays on a click on the open section, dirty or not", () => {
    expect(leaveStep({ kind: "section", to: "roles" }, "roles", true)).toBe("stay");
    expect(leaveStep({ kind: "section", to: "roles" }, "roles", false)).toBe("stay");
  });
  it("asks before leaving a dirty section or closing over it", () => {
    expect(leaveStep({ kind: "section", to: "bans" }, "roles", true)).toBe("ask");
    expect(leaveStep({ kind: "close" }, "roles", true)).toBe("ask");
  });
  it("goes when nothing is unsaved", () => {
    expect(leaveStep({ kind: "section", to: "bans" }, "roles", false)).toBe("go");
    expect(leaveStep({ kind: "close" }, "roles", false)).toBe("go");
    expect(leaveStep({ kind: "close" }, null, false)).toBe("go");
  });
});

describe("pageDirty with a note", () => {
  it("counts a one-time thing on screen as something to ask about", () => {
    expect(pageDirty({ invites: { note: "Der Link wird nur jetzt angezeigt." } })).toBe(true);
  });
});

describe("leaveStep away", () => {
  it("asks before another tab while dirty and goes otherwise", () => {
    const go = () => {};
    expect(leaveStep({ kind: "away", go }, "roles", true)).toBe("ask");
    expect(leaveStep({ kind: "away", go }, "roles", false)).toBe("go");
  });
});

describe("leaveQuestion", () => {
  it("speaks of unsaved input and names the section", () => {
    const q = leaveQuestion({ roles: true }, "roles");
    expect(q.title).toBe("Änderungen verwerfen?");
    expect(q.text).toContain("„Rollen“");
    expect(q.discard).toBe("Verwerfen");
    expect(q.stay).toBe("Weiter bearbeiten");
  });
  it("does not call a saved invite unsaved: its note says what goes", () => {
    const q = leaveQuestion({ invites: { note: "Der Einladungslink wird nur jetzt angezeigt." } }, "invites");
    expect(q.title).toBe("Weitergehen?");
    expect(q.text).toBe("Der Einladungslink wird nur jetzt angezeigt.");
    expect(q.text).not.toContain("nicht gespeichert");
  });
  it("adds the note when there is unsaved input as well", () => {
    const q = leaveQuestion({ a: true, b: { note: "Link." } }, "invites");
    expect(q.title).toBe("Änderungen verwerfen?");
    expect(q.text.endsWith(" Link.")).toBe(true);
  });
  it("ignores clean reports", () => {
    expect(leaveQuestion({ a: false, b: true }, "general").title).toBe("Änderungen verwerfen?");
  });
});
