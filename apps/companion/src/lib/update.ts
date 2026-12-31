// The beta's update as the UI sees it: a small state machine and its texts.
// Asking and installing are the shell's (`src-tauri/src/update.rs`).

export interface Offer {
  version: string;
  notes: string;
  /** Set if the new version speaks another server protocol than this one. */
  needs_proto: number | null;
}

export interface UpdateState {
  offer: Offer | null;
  /** "Später": the bar stays away until the next start or a check by hand. */
  hidden: boolean;
  /** Whole percents while downloading, else null. */
  percent: number | null;
  checking: boolean;
  /** Answer to a check by hand, or why an install did not happen. */
  note: string | null;
}

export type UpdateAction =
  | { t: "check"; manual: boolean }
  | { t: "checked"; manual: boolean; offer: Offer | null }
  | { t: "check-failed"; manual: boolean }
  | { t: "later" }
  | { t: "install" }
  | { t: "progress"; percent: number }
  | { t: "install-failed"; code: string };

export const NO_UPDATE: UpdateState = { offer: null, hidden: false, percent: null, checking: false, note: null };

export const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;
export const IN_VOICE = "Erst den Funk verlassen";

const ERRORS: Record<string, string> = {
  "in-voice": `${IN_VOICE}, dann aktualisieren.`,
  busy: "Das Update läuft schon.",
  "no-update": "Diese Version gibt es nicht mehr. Bitte noch einmal suchen.",
  changed: "Inzwischen gibt es eine andere Beta. Schau sie dir an und klick noch einmal.",
  unavailable: "Diese App aktualisiert sich nicht selbst.",
};

export function updateError(code: string): string {
  return ERRORS[code] ?? "Das Update hat nicht geklappt. Deine Version läuft weiter, versuch es später noch einmal.";
}

export function offerTitle(o: Offer): string {
  return `Beta ${o.version} ist da.`;
}

export function protoWarning(o: Offer): string | null {
  return o.needs_proto === null
    ? null
    : `Braucht Server mit Protokoll ${o.needs_proto}. Ältere Server erreichst du danach nicht mehr, bis sie aktualisiert sind.`;
}

export function updateReducer(s: UpdateState, a: UpdateAction): UpdateState {
  switch (a.t) {
    case "check":
      return a.manual ? { ...s, checking: true, note: null } : s;
    case "checked":
      // A download that runs keeps what it was started for.
      if (s.percent !== null) return { ...s, checking: false };
      return {
        ...s,
        offer: a.offer,
        checking: a.manual ? false : s.checking,
        hidden: a.manual ? false : s.hidden,
        note: a.manual && !a.offer ? "Du hast die neueste Beta." : a.manual ? null : s.note,
      };
    case "check-failed":
      // Offline at the start is nothing to report.
      return a.manual ? { ...s, checking: false, note: "Keine Antwort. Bist du online?" } : s;
    case "later":
      return { ...s, hidden: true, note: null };
    case "install":
      return { ...s, percent: 0, note: null };
    case "progress":
      return s.percent === null ? s : { ...s, percent: a.percent };
    case "install-failed":
      // The installation that already runs reports for itself.
      if (a.code === "busy") return s;
      return { ...s, percent: null, note: updateError(a.code) };
  }
}
