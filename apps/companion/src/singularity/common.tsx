// Small shared pieces of the Singularity UI: the invoke signature, error lines
// and fingerprint formatting. Every value shown here is a React text child.

import { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { cleanName, errorPayload, errorText, fileErrorText, kindLabel, type ChannelKind } from "../lib/singularity";

/** The symbol of a channel's kind: a hash for text, a loudspeaker for
 *  voice, a list of topics for a forum. Drawn here, so it looks the same
 *  on every system; the word (FUNK, TEXT, FORUM) stays as its name for
 *  screen readers and as the tooltip. */
export function ChannelIcon({ kind }: { kind: ChannelKind }) {
  const word = kindLabel(kind);
  return (
    <svg
      className={`sg-chicon sg-chicon-${kind}`}
      viewBox="0 0 16 16"
      width="15"
      height="15"
      role="img"
      aria-label={word}
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <title>{word}</title>
      {kind === "text" && <path d="M6.4 2.5 5 13.5M11 2.5 9.6 13.5M3 6h10.5M2.5 10H13" />}
      {kind === "voice" && (
        <>
          <path d="M2.5 6.3h2.3L8.3 3.4v9.2L4.8 9.7H2.5z" />
          <path d="M10.8 6.1a2.9 2.9 0 0 1 0 3.8M12.7 4.2a5.6 5.6 0 0 1 0 7.6" />
        </>
      )}
      {kind === "forum" && (
        <>
          <path d="M6.5 4h7M6.5 8h5M6.5 12h7" />
          <path d="M3 4h.01M3 8h.01M3 12h.01" strokeWidth="2.2" />
        </>
      )}
    </svg>
  );
}

/** The `call` of useSingularity: invoke wrapper that rejects with the shell's
 *  error string. */
/** `args` is the command's arguments, or raw bytes as the request body
 *  (with `headers` for what belongs to them): the shell then reads a
 *  `tauri::ipc::Request` and no JSON is built from the content. */
export type Call = <T>(cmd: string, args?: Record<string, unknown> | Uint8Array, options?: { headers: Record<string, string> }) => Promise<T>;

/** `busy` is not a failure: the user just tries again. */
export function isBusy(code: string | null): boolean {
  return code === "busy";
}

/** Hex fingerprint in groups of four, for reading aloud / comparing. */
export function groupHex(hex: string): string {
  return (hex.match(/.{1,4}/g) ?? []).join(" ");
}

/** One error (or the neutral `busy` hint) under a form. The payload of the
 *  prefixed forms is shown in mono below the sentence: the text of
 *  `error:<text>`, the grouped fingerprint of `cert-untrusted:` / `cert-changed:`. */
/** What removing a server only from this device does (ServerMenu's
 *  "Nur lokal entfernen" and the certificate notice's "Server entfernen"). */
export const LOCAL_REMOVE_TEXT =
  "Der Server wird nur aus deiner Liste entfernt. Deine Identität für diesen Server wird hier gelöscht; deine Mitgliedschaft auf dem Server bleibt bestehen. Ohne Export kommst du nicht mehr als dieselbe Person zurück.";

/** `file`: the code comes from an identity file being imported or exported,
 *  so the vault codes speak of the file (`fileErrorText`). */
export function ErrorLine({ code, file }: { code: string | null; file?: boolean }) {
  if (!code) return null;
  const text = file ? fileErrorText : errorText;
  if (isBusy(code)) {
    return (
      <div className="sg-hint" role="status">
        {text(code)}
      </div>
    );
  }
  const payload = errorPayload(code);
  const isFp = code.startsWith("cert-");
  return (
    <div className="err sg-err" role="alert">
      {text(code)}
      {payload && <div className="sg-errdetail">{isFp ? groupHex(payload) : payload}</div>}
    </div>
  );
}

/** Normalise an invoke rejection to the shell's error string. */
export function asCode(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}

/** Closes on Escape anywhere in the document while mounted. */
function useEscape(onClose: () => void) {
  const ref = useRef(onClose);
  ref.current = onClose;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        ref.current();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);
}

/** Set by the settings page around one of its sections: the next `Modal`
 *  below is that section's content, not an overlay. `onDirty` hears whether
 *  it holds something that must not be dropped silently, and `note` what it
 *  is when it is not unsaved input (the one-time invite link). `sub`: the
 *  section is one part of a page section with its own heading (Allgemein),
 *  so its title is a level lower. */
export type PageSlot = { onDirty(dirty: boolean, note?: string): void; sub?: boolean };
export const InPage = createContext<null | PageSlot>(null);

/** Moves on each time the connection of the server shown on the settings
 *  page comes back: lists loaded there load again. 0 outside the page. */
export const PageOnline = createContext(0);

/** Runs `again` whenever the settings page's connection came back (not on
 *  the first render). */
export function useOnReconnect(again: () => void) {
  const epoch = useContext(PageOnline);
  const ref = useRef(again);
  ref.current = again;
  const seen = useRef(epoch);
  useEffect(() => {
    if (epoch === seen.current) return;
    seen.current = epoch;
    ref.current();
  }, [epoch]);
}

/** True in a dialog component placed as a section of the settings page (read
 *  above its `Modal`, which clears the context for what it holds): it then
 *  takes no focus on opening, offers no close button of its own and stays
 *  open after saving. */
export function useInPage(): boolean {
  return useContext(InPage) !== null;
}

type ModalProps = {
  label: string;
  onClose(): void;
  dismissable?: boolean;
  /** On the settings page, while not dismissable: what goes when the page
   *  goes on, if it is not unsaved input (asked about in other words). */
  pendingNote?: string;
  children: ReactNode;
};

/** A dialog over the server view: scrim plus a `.sg-dlg` card, portalled to
 *  `document.body` so no ancestor (e.g. the mono, nowrap status line) can
 *  leak text styles into it. Escape and a click on the scrim close it, unless
 *  `dismissable` is false (a one-time code is on screen): then only the
 *  dialog's own close button does.
 *
 *  Inside `InPage` it is a section of that page instead (`PageSection`). */
export function Modal(props: ModalProps) {
  const page = useContext(InPage);
  return page ? <PageSection {...props} onDirty={page.onDirty} sub={page.sub === true} /> : <Overlay {...props} />;
}

/** A dialog's content in the flow of a page: no portal, no scrim and no
 *  Escape handler (the page owns closing). Dialogs opened from inside are
 *  overlays again. */
function PageSection(props: ModalProps & { onDirty(dirty: boolean, note?: string): void; sub: boolean }) {
  const dirty = props.dismissable === false;
  const note = props.pendingNote;
  const report = useRef(props.onDirty);
  report.current = props.onDirty;
  useEffect(() => {
    report.current(dirty, dirty ? note : undefined);
  }, [dirty, note]);
  useEffect(() => () => report.current(false), []);
  return (
    <section className={`sg-page-sec${props.sub ? " sg-page-sub" : ""}`} aria-label={props.label}>
      {props.sub ? <h4 className="sg-sech">{props.label}</h4> : <h3 className="sg-sech">{props.label}</h3>}
      <InPage.Provider value={null}>{props.children}</InPage.Provider>
    </section>
  );
}

function Overlay(props: ModalProps) {
  const dismissable = props.dismissable !== false;
  useEscape(() => {
    if (dismissable) props.onClose();
  });
  return createPortal(
    <div
      className="sg-modal"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && dismissable) props.onClose();
      }}
    >
      <div className="sg-dlg" role="dialog" aria-modal="true" aria-label={props.label}>
        {props.children}
      </div>
    </div>,
    document.body,
  );
}

export interface MenuItem {
  label: ReactNode;
  onSelect(): void;
  /** Destructive entry (rendered in the Error colour, with its own word). */
  danger?: boolean;
  /** A toggle: rendered as menuitemcheckbox with AN / AUS. */
  checked?: boolean;
  /** Starts a new group: a line above it. */
  group?: boolean;
}

/** Small own context menu at a viewport point, portalled to `document.body`
 *  like Modal. Closes on Escape, on a click outside and after an entry was
 *  chosen. A press on `anchor` (the button that opened it) is not "outside":
 *  that button toggles the menu itself. Focus starts on the first entry. */
export function Menu(props: {
  at: { x: number; y: number };
  items: MenuItem[];
  label: string;
  anchor?: HTMLElement | null;
  onClose(): void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState(props.at);
  useEscape(props.onClose);
  const closeRef = useRef(props.onClose);
  closeRef.current = props.onClose;
  const anchorRef = useRef(props.anchor);
  anchorRef.current = props.anchor;
  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      const t = e.target as Node;
      if (anchorRef.current?.contains(t)) return;
      if (ref.current && !ref.current.contains(t)) closeRef.current();
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, []);
  // Keep the menu inside the window.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    setPos({
      x: Math.max(4, Math.min(props.at.x, window.innerWidth - r.width - 4)),
      y: Math.max(4, Math.min(props.at.y, window.innerHeight - r.height - 4)),
    });
    el.querySelector<HTMLButtonElement>("button")?.focus();
  }, [props.at.x, props.at.y]);

  const onKey = (e: ReactKeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const btns = Array.from(ref.current?.querySelectorAll<HTMLButtonElement>("button") ?? []);
    const i = btns.indexOf(document.activeElement as HTMLButtonElement);
    const n = btns.length;
    if (n) btns[(i + (e.key === "ArrowDown" ? 1 : n - 1) + n) % n].focus();
  };

  return createPortal(
    <div ref={ref} className="sg-menu" role="menu" aria-label={props.label} style={{ left: pos.x, top: pos.y }} onKeyDown={onKey}>
      {props.items.map((it, i) => [
        it.group && i > 0 ? <div key={`sep${i}`} className="sg-menusep" role="separator" /> : null,
        <button
          key={i}
          type="button"
          role={it.checked === undefined ? "menuitem" : "menuitemcheckbox"}
          aria-checked={it.checked}
          className={it.danger ? "danger" : ""}
          onClick={() => {
            props.onClose();
            it.onSelect();
          }}
        >
          <span>{it.label}</span>
          {it.checked !== undefined && <i>{it.checked ? "AN" : "AUS"}</i>}
        </button>,
      ])}
    </div>,
    document.body,
  );
}

/** `soon`: offered in the list but not to be chosen yet. The forum comes
 *  with part 5; until then a forum channel would be an empty page. */
const KINDS: { kind: ChannelKind; label: string; soon?: string }[] = [
  { kind: "voice", label: "Funk" },
  { kind: "text", label: "Text" },
  { kind: "forum", label: "Forum", soon: "Das Forum folgt in einem späteren Ausbauschritt." },
];

/** One name (1..=64, `cleanName`) and, for a new channel, its kind. The name
 *  is checked here before any request; the server checks it again. `busy`
 *  keeps the dialog open with what was typed. */
export function NameDialog(props: {
  title: string;
  /** A line under the title, e.g. the category a new channel goes into. */
  note?: ReactNode;
  label: string;
  initial?: string;
  submitLabel: string;
  withKind?: boolean;
  /** More fields below the name (and the kind), e.g. who sees a new channel. */
  extra?: ReactNode;
  /** Those fields do not allow sending right now. */
  blocked?: boolean;
  onSubmit(name: string, kind: ChannelKind): Promise<unknown>;
  onClose(): void;
}) {
  const inPage = useInPage();
  const fieldId = useId();
  const [name, setName] = useState(props.initial ?? "");
  const [kind, setKind] = useState<ChannelKind>("voice");
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  // On the settings page: the name as last known saved, so typed input
  // counts as unsaved, and a rename by someone else replaces the field while
  // nothing was typed.
  const [base, setBase] = useState(props.initial ?? "");
  const [saved, setSaved] = useState(false);
  useEffect(() => {
    if (!inPage) return;
    const next = props.initial ?? "";
    if (name === base) setName(next);
    setBase(next);
  }, [props.initial]);
  const dirty = inPage && name !== base;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (working || props.blocked) return;
    const clean = cleanName(name);
    if (!clean) {
      setErr("invalid-name");
      return;
    }
    setErr(null);
    setSaved(false);
    setWorking(true);
    try {
      await props.onSubmit(clean, kind);
      if (!alive.current) return;
      if (inPage) {
        setWorking(false);
        setBase(clean);
        setName(clean);
        setSaved(true);
      } else props.onClose();
    } catch (e2) {
      if (!alive.current) return;
      setErr(asCode(e2));
      setWorking(false);
    }
  };

  return (
    <Modal label={props.title} onClose={props.onClose} dismissable={!dirty}>
      <form onSubmit={submit}>
        <h4>{props.title}</h4>
        {props.note && <div className="sg-s sg-s0">{props.note}</div>}
        <label htmlFor={fieldId}>{props.label}</label>
        <input
          id={fieldId}
          autoFocus={!inPage}
          autoComplete="off"
          spellCheck={false}
          maxLength={256}
          value={name}
          onChange={(e) => {
            setName(e.target.value);
            setSaved(false);
          }}
        />
        {props.withKind && (
          <fieldset className="sg-kinds">
            <legend>Art</legend>
            {KINDS.map((k) => (
              <label key={k.kind} className={`sg-ck${k.soon ? " sg-soon" : ""}`} title={k.soon}>
                <input type="radio" name="sg-kind" checked={kind === k.kind} disabled={k.soon !== undefined} onChange={() => setKind(k.kind)} /> <ChannelIcon kind={k.kind} />{" "}
                {k.label}
                {k.soon && <span className="sg-opt"> folgt</span>}
              </label>
            ))}
          </fieldset>
        )}
        {props.extra}
        <ErrorLine code={err} />
        {saved && (
          <div className="sg-hint" role="status">
            Gespeichert.
          </div>
        )}
        <button className={`btn primary sg-wide${dirty ? " sg-due" : ""}`} type="submit" disabled={working || props.blocked === true}>
          {working ? "Bitte warten …" : props.submitLabel}
        </button>
        {!inPage && (
          <div className="sg-row">
            <button type="button" className="sg-link" onClick={props.onClose}>
              Abbrechen
            </button>
          </div>
        )}
      </form>
    </Modal>
  );
}

/** True while the component is mounted; for answers that arrive after a
 *  dialog closed. */
export function useAlive(): { current: boolean } {
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  return alive;
}
