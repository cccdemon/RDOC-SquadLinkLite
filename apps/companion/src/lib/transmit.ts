// The webview's own record of whether the mic should be sending (the "transmit
// intent"): held by the PTT button or key, or latched ("Dauersenden"). App
// updates it at every `set_transmit` call site, so a UI that shows it can
// never say "not sending" while the shell sends. Pure; no React, no Tauri.

export interface TxState {
  held: boolean;
  latched: boolean;
}

export type TxAction =
  /** PTT button or key pressed. */
  | { t: "down" }
  /** Released; a latch keeps sending. */
  | { t: "up" }
  /** Long press or double tap: keeps sending until the next press. */
  | { t: "latch" }
  | { t: "unlatch" }
  /** Everything off: mute, Funk ended / switched / interrupted. */
  | { t: "stop" };

export const TX_IDLE: TxState = { held: false, latched: false };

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
    case "stop":
      next = TX_IDLE;
      break;
  }
  return next.held === s.held && next.latched === s.latched ? s : next;
}

export function isTransmitting(s: TxState): boolean {
  return s.held || s.latched;
}

/** `transmitting` for the control API (Stream Deck, overlay controllers):
 *  in Funk the mesh engine's status is always off, so the transmit intent
 *  counts there (a muted mic never sends); otherwise the mesh engine's own
 *  status. */
export function controlTransmitting(inFunk: boolean, intent: boolean, micMuted: boolean, meshTransmitting: boolean): boolean {
  return inFunk ? intent && !micMuted : meshTransmitting;
}
