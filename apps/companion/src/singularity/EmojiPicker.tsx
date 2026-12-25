// The emoji picker: a search field, the recently used ones and the groups.
// Everything shown comes from the list that ships with the app
// (`lib/emoji.ts`); the characters are drawn by the system's emoji font.

import { useEffect, useMemo, useRef, useState } from "react";
import { EMOJI_GROUPS, emojiOf, loadRecent, searchEmoji, type Emoji } from "../lib/emoji";

const SEARCH_MAX = 120;

function Cell({ e, onPick }: { e: Emoji; onPick(char: string, keepOpen: boolean): void }) {
  return (
    <button type="button" className="sg-emojicell" title={e.name} aria-label={e.name} onClick={(ev) => onPick(e.char, ev.shiftKey)}>
      {e.char}
    </button>
  );
}

export function EmojiPicker(props: { onPick(char: string, keepOpen: boolean): void; onClose(): void }) {
  const [query, setQuery] = useState("");
  const [recent, setRecent] = useState<Emoji[]>(() => loadRecent().flatMap((c) => emojiOf(c) ?? []));
  const box = useRef<HTMLDivElement | null>(null);
  const input = useRef<HTMLInputElement | null>(null);
  useEffect(() => input.current?.focus(), []);
  // A click elsewhere closes it.
  useEffect(() => {
    const away = (e: MouseEvent) => {
      if (box.current && e.target instanceof Node && !box.current.contains(e.target)) props.onClose();
    };
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  }, [props.onClose]);

  const found = useMemo(() => (query.trim() === "" ? null : searchEmoji(query, SEARCH_MAX)), [query]);
  const pick = (char: string, keepOpen: boolean) => {
    props.onPick(char, keepOpen);
    if (keepOpen) setRecent(loadRecent().flatMap((c) => emojiOf(c) ?? []));
  };

  return (
    <div
      ref={box}
      className="sg-emojipick"
      role="dialog"
      aria-label="Emoji auswählen"
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          props.onClose();
        }
      }}
    >
      <input
        ref={input}
        className="sg-tinput sg-emojisearch"
        type="search"
        placeholder="Emoji suchen, zum Beispiel Herz"
        aria-label="Emoji suchen"
        autoComplete="off"
        spellCheck={false}
        maxLength={40}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />
      <div className="sg-emojiscroll">
        {found !== null ? (
          found.length === 0 ? (
            <div className="sg-dim">Nichts gefunden.</div>
          ) : (
            <div className="sg-emojigrid">
              {found.map((e) => (
                <Cell key={e.char} e={e} onPick={pick} />
              ))}
            </div>
          )
        ) : (
          <>
            {recent.length > 0 && (
              <>
                <div className="sg-emojihead">Zuletzt benutzt</div>
                <div className="sg-emojigrid">
                  {recent.map((e) => (
                    <Cell key={e.char} e={e} onPick={pick} />
                  ))}
                </div>
              </>
            )}
            {EMOJI_GROUPS.map((g) => (
              <div key={g.name}>
                <div className="sg-emojihead">{g.name}</div>
                <div className="sg-emojigrid">
                  {g.items.map((e) => (
                    <Cell key={e.char} e={e} onPick={pick} />
                  ))}
                </div>
              </div>
            ))}
          </>
        )}
      </div>
      <div className="sg-dim sg-emojifoot">Mit Umschalt-Klick bleibt die Auswahl offen.</div>
    </div>
  );
}
