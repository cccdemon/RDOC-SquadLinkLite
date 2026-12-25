// A text field that offers members after "@" and channels after "#".
//
// A name typed by hand stays plain text: only a choice from the list
// becomes a mention, and the field remembers which id the chosen label
// stands for (`picks`). What is offered comes from my own snapshot, so
// nothing I cannot see is ever named here.

import { useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent, type KeyboardEvent, type MutableRefObject } from "react";
import { insertMention, mentionQuery, suggest, type MentionPick, type Suggestion } from "../lib/mentions";
import { fingerprintOf, type Snapshot } from "../lib/singularity";
import { ChannelIcon } from "./common";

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
}) {
  const own = useRef<HTMLTextAreaElement | null>(null);
  const [caret, setCaret] = useState(0);
  const [index, setIndex] = useState(0);
  // The query the user closed the list for; it stays closed until it changes.
  const [closed, setClosed] = useState<string | null>(null);
  // Where the caret belongs after a choice was inserted.
  const wantCaret = useRef<number | null>(null);

  const q = props.disabled ? null : mentionQuery(props.value, caret);
  const key = q ? `${q.kind}${q.from}:${q.query}` : null;
  const items: Suggestion[] = q && key !== closed ? suggest(q.kind, q.query, props.snapshot) : [];
  const at = Math.min(index, Math.max(0, items.length - 1));

  useEffect(() => setIndex(0), [key]);
  useLayoutEffect(() => {
    if (wantCaret.current === null || !own.current) return;
    own.current.setSelectionRange(wantCaret.current, wantCaret.current);
    wantCaret.current = null;
  });

  const choose = (s: Suggestion) => {
    if (!q) return;
    const r = insertMention(props.value, q, caret, s, props.picks);
    wantCaret.current = r.caret;
    setCaret(r.caret);
    props.onChange(r.draft, r.picks);
    own.current?.focus();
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
    props.onKeyDown?.(e);
  };

  return (
    <div className="sg-mwrap">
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
