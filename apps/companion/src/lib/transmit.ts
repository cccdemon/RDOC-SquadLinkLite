// The webview's own record of whether the mic should be sending and where
// (the "transmit intent"): held by the PTT button or key, latched
// ("Dauersenden"), or held on a whisper or commander key. App updates it at
// every transmit call site, so a UI that shows it can never say "not
// sending" while the shell sends. This is the one place that decides
// whether and where to send. Pure; no React, no Tauri.

/** Slot of the own channel; 1..=8 are whisper lists, 9 the command circle. */
export const SLOT_CHANNEL = 0;
export const SLOT_COMMAND = 9;

export interface TxState {
  held: boolean;
  latched: boolean;
  /** Held whisper / commander slots (1..=9), most recent last. Hold only:
   *  a whisper is never latched. */
  whisper: number[];
}

export type TxAction =
  /** PTT button or key pressed. */
  | { t: "down" }
  /** Released; a latch keeps sending. */
  | { t: "up" }
  /** Long press or double tap: keeps sending until the next press. */
  | { t: "latch" }
  | { t: "unlatch" }
  /** A whisper or commander key (or its hold button) went down / up. */
  | { t: "whisper_down"; slot: number }
  | { t: "whisper_up"; slot: number }
  /** Everything off: mute, Funk ended / switched / interrupted. */
  | { t: "stop" };

export const TX_IDLE: TxState = { held: false, latched: false, whisper: [] };

function validWhisperSlot(slot: number): boolean {
  return Number.isInteger(slot) && slot >= 1 && slot <= SLOT_COMMAND;
}

export function transmitIntent(s: TxState, a: TxAction): TxState {
  let next: TxState;
  switch (a.t) {
    case "down":
      next = { ...s, held: true };
      break;
    case "up":
      next = { ...s, held: false };
      break;
    case "latch":
      next = { ...s, latched: true };
      break;
    case "unlatch":
      // Ends the channel latch (and a hold with it, as before); a whisper
      // key that is still held keeps its target.
      next = { ...s, held: false, latched: false };
      break;
    case "whisper_down":
      if (!validWhisperSlot(a.slot)) return s;
      // Pressed again while held (key repeat): it becomes the most recent.
      next = { ...s, whisper: [...s.whisper.filter((x) => x !== a.slot), a.slot] };
      break;
    case "whisper_up":
      if (!s.whisper.includes(a.slot)) return s;
      next = { ...s, whisper: s.whisper.filter((x) => x !== a.slot) };
      break;
    case "stop":
      next = TX_IDLE;
      break;
  }
  const same =
    next.held === s.held && next.latched === s.latched && next.whisper.length === s.whisper.length && next.whisper.every((x, i) => x === s.whisper[i]);
  return same ? s : next;
}

/** A whisper counts as transmitting. */
export function isTransmitting(s: TxState): boolean {
  return s.held || s.latched || s.whisper.length > 0;
}

/** Where the voice goes: `null` = nowhere, 0 = the own channel, 1..=8 a
 *  whisper list, 9 the command circle. One target at a time: a held whisper
 *  or commander key wins over PTT and latch, and of several the last
 *  pressed; releasing it falls back to the one still held, then to the
 *  channel if PTT is held or latched. A muted mic sends nowhere.
 *
 *  `channelBlocked`: the own channel must not be sent into right now ("Nur
 *  E2E senden" while the channel runs in the standard mode and the user has
 *  not agreed). PTT and latch then send nowhere; a whisper is end-to-end
 *  whatever the channel's mode and is not affected. */
export function transmitTarget(s: TxState, micMuted: boolean, channelBlocked = false): number | null {
  if (micMuted) return null;
  if (s.whisper.length > 0) return s.whisper[s.whisper.length - 1];
  if (channelBlocked) return null;
  return s.held || s.latched ? SLOT_CHANNEL : null;
}

/** `transmitting` for the control API (Stream Deck, overlay controllers):
 *  in Funk the mesh engine's status is always off, so the transmit intent
 *  counts there (a muted mic never sends); otherwise the mesh engine's own
 *  status. */
export function controlTransmitting(inFunk: boolean, intent: boolean, micMuted: boolean, meshTransmitting: boolean): boolean {
  return inFunk ? intent && !micMuted : meshTransmitting;
}
