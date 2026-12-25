// The text field of a message: it offers members after "@" and channels
// after "#", and writes Markdown marks from a small bar and from
// shortcuts (`lib/format.ts`).
//
// A name typed by hand stays plain text: only a choice from the list
// becomes a mention, and the field remembers which id the chosen label
// stands for (`picks`). What is offered comes from my own snapshot, so
// nothing I cannot see is ever named here.

import { useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent, type KeyboardEvent, type MutableRefObject } from "react";
import { applyFormat, formatKey, type FormatKind } from "../lib/format";
import { insertMention, mentionQuery, suggest, type MentionPick, type Suggestion } from "../lib/mentions";
import { fingerprintOf, type Snapshot } from "../lib/singularity";
import { ChannelIcon } from "./common";

const MOD = /Mac|iPhone|iPad/.test(navigator.platform) ? "Cmd" : "Strg";

/** The bar's buttons: what they show, what they say, what they write. */
const FORMATS: { kind: FormatKind; face: string; cls: string; tip: string }[] = [
  { kind: "bold", face: "F", cls: "b", tip: `Fett (${MOD}+B): **Text**` },
  { kind: "italic", face: "K", cls: "i", tip: `Kursiv (${MOD}+I): *Text*` },
  { kind: "strike", face: "S", cls: "s", tip: "Durchgestrichen: ~~Text~~" },
  { kind: "code", face: "</>", cls: "c", tip: `Code (${MOD}+E): \`Text\`. Mehrere Zeilen: \`\`\` davor und danach, mit Sprache für Farben (\`\`\`rust)` },
  { kind: "quote", face: "Zitat", cls: "", tip: "Zitat: > am Zeilenanfang" },
  { kind: "list", face: "Liste", cls: "", tip: "Liste: - am Zeilenanfang (nummeriert: 1.)" },
  { kind: "link", face: "Link", cls: "", tip: "Link: [Text](https://adresse)" },
  { kind: "spoiler", face: "Spoiler", cls: "", tip: "Verdeckter Text, erst nach einem Klick lesbar: ||Text||" },
];

/** The first two groups of a member's fingerprint, once computed. */
function ShortFingerprint({ keys }: { keys: { sign_pub: string; kem_pub: string } }) {
  const [fp, setFp] = useState("");
  useEffect(() => {
    let alive = true;
    fingerprintOf(keys.sign_pub, keys.kem_pub)
      .then((f) => alive && setFp(f.split(" ").slice(0, 2).join(" ")))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [keys.sign_pub, keys.kem_pub]);
  return <span className="sg-mono sg-dim">{fp}</span>;
}

export function MentionInput(props: {
  value: string;
  picks: MentionPick[];
  onChange(value: string, picks: MentionPick[]): void;
  snapshot: Snapshot;
  /** Keys the list did not take. */
  onKeyDown?(e: KeyboardEvent<HTMLTextAreaElement>): void;
  onPaste?(e: ClipboardEvent<HTMLTextAreaElement>): void;
  inputRef?: MutableRefObject<HTMLTextAreaElement | null>;
  rows: number;
  maxLength: number;
  placeholder?: string;
  label: string;
  disabled?: boolean;
  /** Shows the formatting bar above the field; the shortcuts work without. */
  bar?: boolean;
}) {
  const own = useRef<HTMLTextAreaElement | null>(null);
  const [caret, setCaret] = useState(0);
  const [index, setIndex] = useState(0);
  // The query the user closed the list for; it stays closed until it changes.
  const [closed, setClosed] = useState<string | null>(null);
  // The selection to restore after this component changed the text.
  const wantSel = useRef<[number, number] | null>(null);

  const q = props.disabled ? null : mentionQuery(props.value, caret);
  const key = q ? `${q.kind}${q.from}:${q.query}` : null;
  const items: Suggestion[] = q && key !== closed ? suggest(q.kind, q.query, props.snapshot) : [];
  const at = Math.min(index, Math.max(0, items.length - 1));

  useEffect(() => setIndex(0), [key]);
  useLayoutEffect(() => {
    if (wantSel.current === null || !own.current) return;
    own.current.setSelectionRange(wantSel.current[0], wantSel.current[1]);
    wantSel.current = null;
  });

  const choose = (s: Suggestion) => {
    if (!q) return;
    const r = insertMention(props.value, q, caret, s, props.picks);
    wantSel.current = [r.caret, r.caret];
    setCaret(r.caret);
    props.onChange(r.draft, r.picks);
    own.current?.focus();
  };

  const format = (kind: FormatKind) => {
    const el = own.current;
    if (!el || props.disabled) return;
    const e = applyFormat(kind, props.value, el.selectionStart, el.selectionEnd);
    wantSel.current = [e.start, e.end];
    setCaret(e.end);
    props.onChange(
      e.value,
      props.picks.filter((p) => e.value.includes(p.label)),
    );
    el.focus();
  };

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (items.length > 0 && !e.nativeEvent.isComposing) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        setIndex((at + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length);
        return;
      }
      if ((e.key === "Enter" && !e.shiftKey) || e.key === "Tab") {
        e.preventDefault();
        choose(items[at]);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setClosed(key);
        return;
      }
    }
    const f = formatKey(e);
    if (f !== null) {
      e.preventDefault();
      format(f);
      return;
    }
    props.onKeyDown?.(e);
  };

  return (
    <div className="sg-mwrap">
      {props.bar && (
        <div className="sg-fmtbar" role="toolbar" aria-label="Formatierung">
          {FORMATS.map((f) => (
            <button
              key={f.kind}
              type="button"
              className={`sg-fmt${f.cls ? ` sg-fmt-${f.cls}` : ""}`}
              title={f.tip}
              aria-label={f.tip}
              disabled={props.disabled}
              // Not on click: the field must keep its selection.
              onMouseDown={(e) => {
                e.preventDefault();
                format(f.kind);
              }}
            >
              {f.face}
            </button>
          ))}
        </div>
      )}
      {items.length > 0 && (
        <ul className="sg-msugg" role="listbox" aria-label={q?.kind === "@" ? "Mitglieder" : "Kanäle"}>
          {items.map((s, i) => (
            <li key={s.id} role="option" aria-selected={i === at}>
              <button
                type="button"
                className={`sg-msuggbtn${i === at ? " on" : ""}`}
                tabIndex={-1}
                // Not on click: the field must keep the focus and the caret.
                onMouseDown={(e) => {
                  e.preventDefault();
                  choose(s);
                }}
              >
                {s.kind === "#" && s.channelKind ? <ChannelIcon kind={s.channelKind} /> : <span className="sg-mono sg-dim">@</span>}
                <bdi className="sg-msuggname">{s.name}</bdi>
                {s.keys && <ShortFingerprint keys={s.keys} />}
              </button>
            </li>
          ))}
        </ul>
      )}
      <textarea
        ref={(el) => {
          own.current = el;
          if (props.inputRef) props.inputRef.current = el;
        }}
        className="sg-tinput"
        value={props.value}
        rows={props.rows}
        maxLength={props.maxLength}
        placeholder={props.placeholder}
        aria-label={props.label}
        aria-autocomplete="list"
        disabled={props.disabled}
        onChange={(e) => {
          setCaret(e.target.selectionStart);
          // A label that was edited or removed stands for nobody any more:
          // typing the same name again by hand is plain text.
          const value = e.target.value;
          props.onChange(
            value,
            props.picks.filter((p) => value.includes(p.label)),
          );
        }}
        onSelect={(e) => setCaret(e.currentTarget.selectionStart)}
        onBlur={() => setClosed(key)}
        onKeyDown={onKeyDown}
        onPaste={props.onPaste}
      />
    </div>
  );
}
