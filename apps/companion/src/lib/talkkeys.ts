// Talk-key bindings (collision rules), held-key bookkeeping and the talk target
// handed to the engine. Pure: no React, no Tauri.

import { canonChannel } from "./channels";

export const MAX_TALK_KEYS = 16;
export const MAX_TARGETS = 8;
export const TALK_ALL = "all";
export const talkId = (channel: string) => `c:${canonChannel(channel)}`;

const MODIFIERS = new Set(["Ctrl", "Alt", "Shift", "Meta"]);

/** Binding without its modifier prefix: "Ctrl+Shift+F8" → "F8". */
export function baseOf(code: string): string {
  const parts = code.split("+");
  let i = 0;
  while (i < parts.length - 1 && MODIFIERS.has(parts[i])) i++;
  return parts.slice(i).join("+");
}

export type Slot = "ptt" | "ptt2" | "chanPrev" | "chanNext";
export interface Bindings {
  ptt: string;
  ptt2: string;
  chanPrev: string;
  chanNext: string;
  talk: Record<string, string>;
}
export type Assign =
  | { ok: true; next: Bindings; stolen: string[] } // stolen: Slot names or talk ids
  | { ok: false; reason: "ptt" | "limit" };

const SLOTS: Slot[] = ["ptt", "ptt2", "chanPrev", "chanNext"];
const STEALABLE: Slot[] = ["ptt2", "chanPrev", "chanNext"];

/** Assign `code` to a fixed slot or a talk id, applying the collision rules. */
export function assignBinding(b: Bindings, target: Slot | string, code: string): Assign {
  const isSlot = (SLOTS as string[]).includes(target);
  const base = baseOf(code);
  if (target !== "ptt" && base !== "" && base === baseOf(b.ptt)) {
    return { ok: false, reason: "ptt" };
  }
  if (!isSlot && !(target in b.talk) && Object.keys(b.talk).length >= MAX_TALK_KEYS) {
    return { ok: false, reason: "limit" };
  }
  const next: Bindings = { ...b, talk: { ...b.talk } };
  const stolen: string[] = [];
  if (base !== "") {
    for (const s of STEALABLE) {
      if (s !== target && baseOf(b[s]) === base) {
        next[s] = "";
        stolen.push(s);
      }
    }
    for (const [id, c] of Object.entries(b.talk)) {
      if (id !== target && baseOf(c) === base) {
        delete next.talk[id];
        stolen.push(id);
      }
    }
  }
  if (isSlot) next[target as Slot] = code;
  else {
    // Re-adding moves the id to the end, like a fresh assignment.
    delete next.talk[target];
    next.talk[target] = code;
  }
  return { ok: true, next, stolen };
}

export function removeTalkKey(b: Bindings, id: string): Bindings {
  const talk = { ...b.talk };
  delete talk[id];
  return { ...b, talk };
}

/** Parse the persisted talk-key map; anything malformed yields what is valid. */
export function loadTalkKeys(raw: string | null): Record<string, string> {
  if (!raw) return {};
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return {};
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return {};
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(parsed)) {
    if (Object.keys(out).length >= MAX_TALK_KEYS) break;
    const idOk = k === TALK_ALL || (k.startsWith("c:") && k.length > 2);
    if (idOk && typeof v === "string" && v !== "") out[k] = v;
  }
  return out;
}

/** Re-apply the collision rules to stored bindings (localStorage may have been
 *  edited): drop every talk key whose base equals a fixed slot's base or that
 *  of an earlier talk key (object order; first wins). Fixed slots stay. */
export function dropCollidingTalkKeys(b: Bindings): Bindings {
  const taken = new Set(SLOTS.map((s) => baseOf(b[s])).filter((x) => x !== ""));
  const talk: Record<string, string> = {};
  for (const [id, code] of Object.entries(b.talk)) {
    const base = baseOf(code);
    if (base === "" || taken.has(base)) continue;
    taken.add(base);
    talk[id] = code;
  }
  return { ...b, talk };
}

const WHEEL = new Set(["Mouse:WheelUp", "Mouse:WheelDown", "Mouse:WheelLeft", "Mouse:WheelRight"]);

/** A mouse-wheel code (any direction, modifiers or not): a tick is a momentary
 *  pulse that cannot be held, so it can never be a talk key. */
export function isWheelCode(code: string): boolean {
  return WHEEL.has(baseOf(code));
}

const SLOT_LABEL: Record<string, string> = {
  ptt: "Sprechtaste",
  ptt2: "2. Sprechtaste",
  chanPrev: "Kanal zurück",
  chanNext: "Kanal vor",
  [TALK_ALL]: "📢 Alle",
};

/** German one-liner for the UI, or "" when nothing was stolen. */
export function stolenNotice(stolen: string[]): string {
  if (stolen.length === 0) return "";
  const labels = stolen.map((id) => SLOT_LABEL[id] ?? (id.startsWith("c:") ? `Kanal „${id.slice(2)}“` : id));
  return `Taste war schon belegt — entfernt von: ${labels.join(", ")}.`;
}

export interface Holds {
  keys: string[];
  chips: string[]; // talk ids
}
export type HoldAction =
  | { t: "key"; id: string; down: boolean }
  | { t: "chip"; id: string; down: boolean }
  | { t: "blur" }
  | { t: "mute" }
  | { t: "reset" };

function toggle(list: string[], id: string, down: boolean): string[] {
  const has = list.includes(id);
  if (down) return has ? list : [...list, id];
  return has ? list.filter((x) => x !== id) : list;
}

export function holdReducer(h: Holds, a: HoldAction): Holds {
  switch (a.t) {
    case "key": {
      const keys = toggle(h.keys, a.id, a.down);
      return keys === h.keys ? h : { ...h, keys };
    }
    case "chip": {
      const chips = toggle(h.chips, a.id, a.down);
      return chips === h.chips ? h : { ...h, chips };
    }
    case "blur":
      return h.chips.length === 0 ? h : { ...h, chips: [] };
    case "mute":
    case "reset":
      return h.keys.length === 0 && h.chips.length === 0 ? h : { keys: [], chips: [] };
  }
}

/** The engine target for the current holds. Ids of channels that do not
 *  exist in this session are dormant. */
export function talkTarget(h: Holds, channels: string[], muted: boolean): { all: boolean; channels: string[] } {
  if (muted) return { all: false, channels: [] };
  const held = [...h.keys, ...h.chips];
  const known = new Set(channels.map(canonChannel));
  const out: string[] = [];
  for (const id of held) {
    if (!id.startsWith("c:")) continue;
    const name = id.slice(2);
    if (known.has(canonChannel(name)) && !out.includes(canonChannel(name))) out.push(canonChannel(name));
  }
  return { all: held.includes(TALK_ALL), channels: out.slice(0, MAX_TARGETS) };
}

/** Whether a pointer at (x, y) has left `rect` grown by `slack` px on every
 *  side. A hold button releases once this turns true; the slack lets a finger
 *  wobble on a small button. The edge of the slack band counts as inside. */
export function pointerOutside(
  rect: { left: number; top: number; right: number; bottom: number },
  x: number,
  y: number,
  slack = 12,
): boolean {
  return x < rect.left - slack || x > rect.right + slack || y < rect.top - slack || y > rect.bottom + slack;
}

/** The shell's label for a `KeyboardEvent.code`, or null for a code it would
 *  refuse. Only Alt is spelled differently there ("Alt" / "AltGr"). Used off
 *  Windows, where the window's own key events are the only key source. */
export function keyLabel(code: string): string | null {
  if (code === "AltLeft") return "Alt";
  if (code === "AltRight") return "AltGr";
  return /^[A-Za-z0-9]{1,32}$/.test(code) ? code : null;
}

const MOD_LABELS = new Set(["ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "Alt", "AltGr", "MetaLeft", "MetaRight"]);

/** Whether a key press seen by the window is passed on to the shell. A
 *  press while typing in a field is text, not a talk key, unless a capture
 *  is waiting for it; modifiers always pass (chords track them). Releases
 *  are not asked here: they always pass. */
export function forwardKeyDown(label: string, typing: boolean, capturing: boolean): boolean {
  return capturing || !typing || MOD_LABELS.has(label);
}
