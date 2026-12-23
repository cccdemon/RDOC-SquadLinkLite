import { describe, expect, test } from "vitest";
import {
  assignBinding,
  forwardKeyDown,
  keyLabel,
  baseOf,
  dropCollidingTalkKeys,
  holdReducer,
  isWheelCode,
  loadTalkKeys,
  pointerOutside,
  removeTalkKey,
  stolenNotice,
  talkId,
  talkTarget,
  type Bindings,
  type Holds,
} from "./talkkeys";

const base: Bindings = { ptt: "F8", ptt2: "", chanPrev: "", chanNext: "", talk: {} };

describe("talkkeys", () => {
  test("baseOf strips modifiers only", () => {
    expect(baseOf("Ctrl+Shift+F8")).toBe("F8");
    expect(baseOf("Mouse:Left")).toBe("Mouse:Left");
    expect(baseOf("")).toBe("");
  });
  test("baseOf keeps a literal plus key", () => {
    expect(baseOf("Ctrl++")).toBe("+");
  });
  test("talkId is canonical", () => {
    expect(talkId("  ALPHA ")).toBe("c:alpha");
  });
  test("a talk key on the PTT base key is refused, modifiers or not", () => {
    expect(assignBinding(base, talkId("Alpha"), "Ctrl+F8")).toEqual({ ok: false, reason: "ptt" });
  });
  test("a talk key steals from ptt2, the cycle keys and other talk keys", () => {
    const b = { ...base, ptt2: "F5", chanNext: "Shift+F5", talk: { all: "F5", "c:bravo": "F6" } };
    const r = assignBinding(b, talkId("Alpha"), "F5");
    expect(r).toEqual({
      ok: true,
      next: { ptt: "F8", ptt2: "", chanPrev: "", chanNext: "", talk: { "c:bravo": "F6", "c:alpha": "F5" } },
      stolen: ["ptt2", "chanNext", "all"],
    });
  });
  test("re-binding PTT steals a talk key", () => {
    const r = assignBinding({ ...base, talk: { all: "F9" } }, "ptt", "Alt+F9");
    expect(r).toMatchObject({ ok: true, next: { ptt: "Alt+F9", talk: {} }, stolen: ["all"] });
  });
  test("ptt2 and cycle keys cannot take the PTT base key", () => {
    expect(assignBinding(base, "ptt2", "F8")).toEqual({ ok: false, reason: "ptt" });
    expect(assignBinding(base, "chanPrev", "Shift+F8")).toEqual({ ok: false, reason: "ptt" });
  });
  test("re-assigning the same id is not a collision with itself", () => {
    const r = assignBinding({ ...base, talk: { all: "F9" } }, "all", "Ctrl+F9");
    expect(r).toMatchObject({ ok: true, stolen: [] });
  });
  test("the 17th talk key is refused, re-assigning the 16th is not", () => {
    const talk = Object.fromEntries(Array.from({ length: 16 }, (_, i) => [`c:ch${i}`, `Pad:${i}`]));
    expect(assignBinding({ ...base, talk }, "c:new", "F1")).toEqual({ ok: false, reason: "limit" });
    expect(assignBinding({ ...base, talk }, "c:ch3", "F1").ok).toBe(true);
  });
  test("an empty binding never collides", () => {
    const b = { ...base, ptt2: "", chanPrev: "" };
    expect(assignBinding(b, "chanNext", "")).toMatchObject({ ok: true, stolen: [] });
    expect(assignBinding({ ...b, ptt: "" }, "ptt2", "F2")).toMatchObject({ ok: true, stolen: [] });
  });
  test("assignBinding does not mutate its input", () => {
    const b: Bindings = { ...base, ptt2: "F5", talk: { all: "F5" } };
    const copy = JSON.parse(JSON.stringify(b));
    assignBinding(b, "c:alpha", "F5");
    expect(b).toEqual(copy);
  });
  test("removeTalkKey drops one id and leaves the input alone", () => {
    const b: Bindings = { ...base, talk: { all: "F9", "c:a": "F1" } };
    expect(removeTalkKey(b, "all").talk).toEqual({ "c:a": "F1" });
    expect(b.talk).toEqual({ all: "F9", "c:a": "F1" });
  });
  test("loadTalkKeys survives junk", () => {
    expect(loadTalkKeys(null)).toEqual({});
    expect(loadTalkKeys("{nope")).toEqual({});
    expect(loadTalkKeys('{"all":"F9","c:a":7,"x":"F1","c:b":""}')).toEqual({ all: "F9" });
  });
  test("loadTalkKeys rejects non-objects, bare c: and caps the count", () => {
    expect(loadTalkKeys('["F1"]')).toEqual({});
    expect(loadTalkKeys("3")).toEqual({});
    expect(loadTalkKeys('{"c:":"F1"}')).toEqual({});
    const many = Object.fromEntries(Array.from({ length: 20 }, (_, i) => [`c:ch${i}`, `F${i}`]));
    expect(Object.keys(loadTalkKeys(JSON.stringify(many)))).toHaveLength(16);
  });
  test("holds: keys and chips are tracked apart and deduped", () => {
    let h: Holds = { keys: [], chips: [] };
    h = holdReducer(h, { t: "key", id: "all", down: true });
    h = holdReducer(h, { t: "key", id: "all", down: true });
    h = holdReducer(h, { t: "chip", id: "c:alpha", down: true });
    expect(h).toEqual({ keys: ["all"], chips: ["c:alpha"] });
    expect(holdReducer(h, { t: "key", id: "all", down: false }).keys).toEqual([]);
    expect(holdReducer(h, { t: "chip", id: "c:alpha", down: false }).chips).toEqual([]);
  });
  test("blur_releases_chip_holds_but_not_keys", () => {
    const h = holdReducer({ keys: ["all"], chips: ["c:alpha"] }, { t: "blur" });
    expect(h).toEqual({ keys: ["all"], chips: [] });
  });
  test("mute_clears_every_hold", () => {
    expect(holdReducer({ keys: ["all"], chips: ["c:a"] }, { t: "mute" })).toEqual({ keys: [], chips: [] });
  });
  test("reset_clears_every_hold", () => {
    expect(holdReducer({ keys: ["c:a"], chips: ["all"] }, { t: "reset" })).toEqual({ keys: [], chips: [] });
  });
  test("talkTarget: union, dormant channels, mute", () => {
    const h: Holds = { keys: ["c:alpha", "c:ghost"], chips: ["c:bravo", "c:alpha"] };
    expect(talkTarget(h, ["Funk 1", "Alpha", "Bravo"], false)).toEqual({ all: false, channels: ["alpha", "bravo"] });
    expect(talkTarget({ keys: ["all"], chips: [] }, ["Funk 1"], false)).toEqual({ all: true, channels: [] });
    expect(talkTarget({ keys: [], chips: ["all"] }, ["Funk 1"], false)).toEqual({ all: true, channels: [] });
    expect(talkTarget(h, ["Alpha"], true)).toEqual({ all: false, channels: [] });
  });
  test("talkTarget caps at eight channels", () => {
    const names = Array.from({ length: 10 }, (_, i) => `ch${i}`);
    expect(talkTarget({ keys: names.map(talkId), chips: [] }, names, false).channels).toHaveLength(8);
  });
  test("stolenNotice names what lost its key", () => {
    expect(stolenNotice([])).toBe("");
    expect(stolenNotice(["ptt2", "c:bravo"])).toContain("bravo");
    expect(stolenNotice(["ptt2", "c:bravo"])).toBe(
      "Taste war schon belegt — entfernt von: 2. Sprechtaste, Kanal „bravo“.",
    );
    expect(stolenNotice(["chanPrev", "chanNext", "all"])).toBe(
      "Taste war schon belegt — entfernt von: Kanal zurück, Kanal vor, 📢 Alle.",
    );
  });
});

describe("pointerOutside", () => {
  const r = { left: 100, top: 50, right: 130, bottom: 72 };
  test("inside and on the edge are not outside", () => {
    expect(pointerOutside(r, 115, 60)).toBe(false);
    expect(pointerOutside(r, 100, 50)).toBe(false);
    expect(pointerOutside(r, 130, 72)).toBe(false);
  });
  test("the slack band still counts as inside", () => {
    expect(pointerOutside(r, 88, 60)).toBe(false); // left - 12
    expect(pointerOutside(r, 142, 60)).toBe(false); // right + 12
    expect(pointerOutside(r, 115, 38)).toBe(false); // top - 12
    expect(pointerOutside(r, 115, 84)).toBe(false); // bottom + 12
  });
  test("just past the slack on each side is outside", () => {
    expect(pointerOutside(r, 87.5, 60)).toBe(true);
    expect(pointerOutside(r, 142.5, 60)).toBe(true);
    expect(pointerOutside(r, 115, 37.5)).toBe(true);
    expect(pointerOutside(r, 115, 84.5)).toBe(true);
  });
  test("slack is configurable", () => {
    expect(pointerOutside(r, 95, 60, 0)).toBe(true);
    expect(pointerOutside(r, 95, 60, 5)).toBe(false);
  });
});

describe("dropCollidingTalkKeys", () => {
  test("drops talk keys on a fixed slot's base key, modifiers or not", () => {
    const b: Bindings = {
      ptt: "F8",
      ptt2: "Mouse:X1",
      chanPrev: "Alt+F5",
      chanNext: "",
      talk: { all: "Ctrl+F8", "c:a": "Shift+Mouse:X1", "c:b": "F5", "c:c": "F9" },
    };
    expect(dropCollidingTalkKeys(b).talk).toEqual({ "c:c": "F9" });
  });
  test("an empty slot collides with nothing", () => {
    const b: Bindings = { ...base, ptt: "", talk: { all: "F9" } };
    expect(dropCollidingTalkKeys(b).talk).toEqual({ all: "F9" });
  });
  test("between talk keys the first in object order wins", () => {
    const b: Bindings = { ...base, talk: { "c:a": "F9", all: "Ctrl+F9", "c:b": "F10" } };
    expect(dropCollidingTalkKeys(b).talk).toEqual({ "c:a": "F9", "c:b": "F10" });
  });
  test("leaves the fixed slots and a clean map untouched", () => {
    const b: Bindings = { ...base, ptt2: "F7", talk: { all: "F9", "c:a": "F10" } };
    const out = dropCollidingTalkKeys(b);
    expect(out).toEqual(b);
    expect(Object.keys(out.talk)).toEqual(["all", "c:a"]);
  });
});

describe("isWheelCode", () => {
  test("every wheel direction, with or without modifiers", () => {
    for (const d of ["WheelUp", "WheelDown", "WheelLeft", "WheelRight"]) {
      expect(isWheelCode(`Mouse:${d}`)).toBe(true);
      expect(isWheelCode(`Ctrl+Shift+Mouse:${d}`)).toBe(true);
    }
  });
  test("buttons and keys are not the wheel", () => {
    for (const c of ["Mouse:Left", "Mouse:X1", "Ctrl+Mouse:Right", "F8", "Pad:12", "KeyW", ""]) {
      expect(isWheelCode(c)).toBe(false);
    }
  });
});

describe("keys seen by the window (off Windows)", () => {
  test("keyLabel keeps web codes and renames Alt", () => {
    expect(keyLabel("KeyT")).toBe("KeyT");
    expect(keyLabel("F8")).toBe("F8");
    expect(keyLabel("ShiftLeft")).toBe("ShiftLeft");
    expect(keyLabel("AltLeft")).toBe("Alt");
    expect(keyLabel("AltRight")).toBe("AltGr");
  });
  test("keyLabel refuses what the shell would refuse", () => {
    for (const c of ["", "Unidentified key", "Shift+KeyT", "Mouse:Left", "A".repeat(33)]) expect(keyLabel(c)).toBeNull();
  });
  test("a press while typing is text, unless a capture waits or it is a modifier", () => {
    expect(forwardKeyDown("KeyT", false, false)).toBe(true);
    expect(forwardKeyDown("KeyT", true, false)).toBe(false);
    expect(forwardKeyDown("KeyT", true, true)).toBe(true);
    expect(forwardKeyDown("ShiftLeft", true, false)).toBe(true);
    expect(forwardKeyDown("Alt", true, false)).toBe(true);
  });
});
