// The editor of one whisper list: its name, the channels and persons it
// names, its talk key, and who it reaches right now. Nothing is announced to
// the server before "Speichern".
//
// The recipients shown are the voice core's own view (`Funk.targets`): who
// the server named, and of those who is released (gets my keys) and who is
// held back because my list does not explain them.

import { useEffect, useRef, useState } from "react";
import {
  COMMAND_SLOT,
  GONE_TAG,
  LIST_CHANNELS_MAX,
  LIST_USERS_MAX,
  SERVER_DECIDES,
  UNLISTED_TAG,
  WHISPER_FOOTER,
  WHISPER_NAME_MAX,
  buildTree,
  cleanWhisperList,
  droppedNotice,
  heldText,
  listEntries,
  shortId,
  unexpectedRecipients,
  whisperKeyClash,
  type FunkTarget,
  type Snapshot,
  type WhisperKind,
  type WhisperList,
  type WhisperMode,
  WHISPER_MODE_HINT,
  WHISPER_MODE_LABEL,
  modeEntries,
  pinUsers,
  whisperMode,
} from "../lib/singularity";
import { Modal } from "./common";

/** Key assignment as App offers it. */
export interface WhisperKeys {
  available: boolean;
  /** Keys work only while the app's window has focus (everything but Windows). */
  focusOnly: boolean;
  /** The app's other bindings, for the clash check. */
  bindings: { label: string; code: string | null }[];
  /** Arms a capture for talk id `id`; `done` gets the key code. */
  capture(id: string, done: (code: string) => void): void;
  cancel(): void;
}

function kindWord(kind: WhisperKind): string {
  return kind === "direct" ? "direkt" : kind === "announce" ? "Durchsage" : "Führungskreis";
}

export function WhisperEditor(props: {
  snapshot: Snapshot;
  /** The list being edited; a new one comes with a free slot and no entries. */
  list: WhisperList;
  isNew: boolean;
  /** Every list of this server (for the key clash). */
  lists: WhisperList[];
  cmdKey: string | null;
  /** What the saved list reaches right now; undefined before it was announced. */
  target: FunkTarget | undefined;
  keys: WhisperKeys;
  /** A member's current fingerprint, null while unknown. */
  fingerprintOf(userId: string): string | null;
  onSave(list: WhisperList): void;
  onDelete(slot: number): void;
  onClose(): void;
}) {
  const { snapshot } = props;
  const [name, setName] = useState(props.list.name);
  const [deleteAsk, setDeleteAsk] = useState(false);
  const [channels, setChannels] = useState<string[]>(props.list.channels);
  const [users, setUsers] = useState<string[]>(props.list.users);
  // Unchecking a person drops its pin: choosing it again accepts the
  // fingerprint it shows then.
  const [pins, setPins] = useState<Record<string, string>>(props.list.pins);
  const [mode, setMode] = useState<WhisperMode>(whisperMode(props.list));
  const [key, setKey] = useState<string | null>(props.list.key);
  const [capturing, setCapturing] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  // An armed capture swallows the next key press: never leave one behind.
  const keysRef = useRef(props.keys);
  keysRef.current = props.keys;
  useEffect(() => () => keysRef.current.cancel(), []);

  const toggle = (ids: string[], set: (v: string[]) => void, id: string, max: number) => {
    if (ids.includes(id)) set(ids.filter((x) => x !== id));
    else if (ids.length < max) set([...ids, id]);
  };

  const tree = buildTree(snapshot);
  const members = snapshot.members.filter((m) => m.user_id !== snapshot.me).sort((a, b) => a.name.localeCompare(b.name, "de"));
  // Entries that no longer exist stay visible until the user removes them.
  const entries = listEntries(snapshot, { ...props.list, channels, users });
  const goneChannels = entries.channels.filter((e) => e.gone);
  const goneUsers = entries.users.filter((e) => e.gone);

  const startCapture = () => {
    setErr(null);
    setCapturing(true);
    props.keys.capture(`w:${props.list.slot}`, (code) => {
      setCapturing(false);
      const clash = whisperKeyClash(props.lists, props.cmdKey, props.keys.bindings, code, props.list.slot);
      if (clash) {
        setErr(`Diese Taste ist schon belegt: ${clash}.`);
        return;
      }
      setKey(code);
    });
  };

  const save = () => {
    const kept = modeEntries(mode, channels, users);
    const cleaned = cleanWhisperList({ slot: props.list.slot, name, ...kept, pins: pinUsers(kept.users, pins, props.fingerprintOf), key });
    if (!cleaned) {
      setErr("Gib der Liste einen Namen.");
      return;
    }
    if (cleaned.channels.length === 0 && cleaned.users.length === 0) {
      setErr(mode === "room" ? "Wähle mindestens einen Kanal." : "Wähle mindestens eine Person.");
      return;
    }
    props.onSave(cleaned);
  };

  const recipients = props.target?.recipients ?? [];
  const unexpected = unexpectedRecipients(snapshot, { channels: props.list.channels, users: props.list.users }, recipients);
  const released = recipients.filter((r) => r.held === null).length;
  const nameOf = (id: string) => snapshot.members.find((m) => m.user_id === id)?.name ?? shortId(id);
  const channelName = (id: string) => snapshot.channels.find((c) => c.id === id)?.name ?? shortId(id);

  return (
    <Modal label="Flüsterliste" onClose={props.onClose}>
      <h4>{props.isNew ? "Neue Flüsterliste" : "Flüsterliste bearbeiten"}</h4>
      <label htmlFor="sg-wl-name">Name</label>
      <input id="sg-wl-name" value={name} maxLength={WHISPER_NAME_MAX} autoFocus onChange={(e) => setName(e.target.value)} />

      <label>Modus</label>
      <div className="settabs" role="radiogroup" aria-label="Modus">
        {(["group", "room"] as const).map((m) => (
          <button key={m} type="button" role="radio" aria-checked={mode === m} className={mode === m ? "on" : ""} onClick={() => setMode(m)}>
            {WHISPER_MODE_LABEL[m]}
          </button>
        ))}
      </div>
      <div className="sg-s sg-s0">{WHISPER_MODE_HINT[mode]}</div>
      {modeEntries(mode, channels, users).channels.length + modeEntries(mode, channels, users).users.length < channels.length + users.length && (
        <div className="sg-s sg-s0">
          {mode === "room" ? "Die gewählten Personen" : "Die gewählten Kanäle"} gehören zum anderen Modus und werden beim Speichern entfernt.
        </div>
      )}

      {mode === "room" && (
        <>
          <label>
            Kanäle <span className="sg-mono">{channels.length}/{LIST_CHANNELS_MAX}</span>
          </label>
          <div className="sg-wl-pick">
            {tree.map((cat) =>
              cat.channels
                .filter((c) => c.kind === "voice")
                .map((c) => (
                  <label key={c.id} className="sg-ck">
                    <input type="checkbox" checked={channels.includes(c.id)} onChange={() => toggle(channels, setChannels, c.id, LIST_CHANNELS_MAX)} />
                    <bdi>{c.name}</bdi> <span className="sg-wl-dim"><bdi>{cat.category.name}</bdi></span>
                  </label>
                )),
            )}
            {goneChannels.map((e) => (
              <label key={e.id} className="sg-ck">
                <input type="checkbox" checked onChange={() => setChannels(channels.filter((x) => x !== e.id))} />
                <span className="sg-mono">{e.name}</span> <span className="sg-wl-dim">{GONE_TAG}</span>
              </label>
            ))}
          </div>
          {channels.length > 0 && <div className="sg-s">{SERVER_DECIDES} In Kanäle flüstern darf nur, wer das Recht dazu hat.</div>}

        </>
      )}
      {mode === "group" && (
        <>
          <div className="sg-s sg-s0">Der Name hilft nur beim Auswählen. Wen die Liste meint, legt der Fingerabdruck fest.</div>
      <label>
            Personen <span className="sg-mono">{users.length}/{LIST_USERS_MAX}</span>
          </label>
          <div className="sg-wl-pick">
            {members.map((m) => (
              <label key={m.user_id} className="sg-ck">
                <input
                  type="checkbox"
                  checked={users.includes(m.user_id)}
                  onChange={() => {
                    if (users.includes(m.user_id)) setPins(Object.fromEntries(Object.entries(pins).filter(([id]) => id !== m.user_id)));
                    toggle(users, setUsers, m.user_id, LIST_USERS_MAX);
                  }}
                />
                <bdi>{m.name}</bdi> <span className="sg-mono sg-wl-dim">{props.fingerprintOf(m.user_id) ?? "…"}</span>
                {users.includes(m.user_id) && pins[m.user_id] !== undefined && props.fingerprintOf(m.user_id) !== pins[m.user_id] && (
                  <span className="sg-wl-held"> Fingerabdruck anders als bei der Auswahl ({pins[m.user_id]}): kein Flüstern. Abwählen und neu wählen übernimmt den neuen.</span>
                )}
              </label>
            ))}
            {goneUsers.map((e) => (
              <label key={e.id} className="sg-ck">
                <input type="checkbox" checked onChange={() => setUsers(users.filter((x) => x !== e.id))} />
                <span className="sg-mono">{e.name}</span> <span className="sg-wl-dim">{GONE_TAG}</span>
              </label>
            ))}
            {members.length === 0 && goneUsers.length === 0 && <div className="sg-s sg-s0">Noch keine anderen Mitglieder.</div>}
          </div>
        </>
      )}

      <label>Taste</label>
      {props.keys.available ? (
        <div className="sg-btnrow">
          <span className="sg-mono">{capturing ? "Taste drücken …" : key ?? "keine"}</span>
          <button type="button" className="btn sm" onClick={startCapture} disabled={capturing}>
            Taste zuweisen
          </button>
          {key !== null && !capturing && (
            <button type="button" className="sg-link" onClick={() => setKey(null)}>
              Entfernen
            </button>
          )}
        </div>
      ) : (
        <div className="sg-s sg-s0">Globale Tasten gibt es auf diesem System nicht. Die Liste hat ihren Halte-Knopf in der Funk-Leiste.</div>
      )}
      {props.keys.focusOnly && <div className="sg-s sg-s0">Die Taste wirkt hier nur, solange das subraum-Fenster im Vordergrund ist.</div>}

      {!props.isNew && (
        <details className="sg-wl-rcpt">
          <summary>
            Wer gerade Empfänger ist <span className="sg-mono">({released})</span>
          </summary>
          {props.target === undefined && <div className="sg-s sg-s0">Erst im Funk bekannt.</div>}
          {props.target !== undefined && recipients.length === 0 && <div className="sg-s sg-s0">Niemand.</div>}
          {recipients.map((r) => (
            <div key={r.userId} className="sg-wl-r">
              <bdi>{nameOf(r.userId)}</bdi> <span className="sg-wl-dim">{kindWord(r.kind)}</span>
              {r.held !== null ? (
                <span className="sg-wl-held">{heldText(r.held)}</span>
              ) : (
                unexpected.includes(r.userId) && <span className="sg-wl-held">{UNLISTED_TAG}</span>
              )}
            </div>
          ))}
          {(props.target?.dropped ?? []).map((id) => (
            <div key={id} className="sg-wl-r sg-wl-held">
              {droppedNotice(channelName(id))}
            </div>
          ))}
        </details>
      )}

      {err && <div className="err sg-err" role="alert">{err}</div>}
      <div className="sg-s">{WHISPER_FOOTER}</div>
      <div className="sg-row">
        <span className="sg-btnrow">
          <button type="button" className="btn sm" onClick={save}>
            Speichern
          </button>
          {!props.isNew &&
            (deleteAsk ? (
              <>
                <button type="button" className="sg-link" onClick={() => props.onDelete(props.list.slot)}>
                  Wirklich löschen?
                </button>
                <button type="button" className="sg-link" onClick={() => setDeleteAsk(false)}>
                  Abbrechen
                </button>
              </>
            ) : (
              <button type="button" className="sg-link" onClick={() => setDeleteAsk(true)}>
                Liste löschen
              </button>
            ))}
        </span>
        <button type="button" className="sg-link" onClick={props.onClose}>
          Abbrechen
        </button>
      </div>
    </Modal>
  );
}

/** The talk key of the command circle (one for all servers). Offered only
 *  where global keys exist; the circle always has its hold button. */
export function CommanderKeyDialog(props: {
  cmdKey: string | null;
  lists: WhisperList[];
  keys: WhisperKeys;
  onSave(code: string | null): void;
  onClose(): void;
}) {
  const [key, setKey] = useState<string | null>(props.cmdKey);
  const [capturing, setCapturing] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const keysRef = useRef(props.keys);
  keysRef.current = props.keys;
  useEffect(() => () => keysRef.current.cancel(), []);
  const startCapture = () => {
    setErr(null);
    setCapturing(true);
    props.keys.capture("cmd", (code) => {
      setCapturing(false);
      const clash = whisperKeyClash(props.lists, props.cmdKey, props.keys.bindings, code, COMMAND_SLOT);
      if (clash) {
        setErr(`Diese Taste ist schon belegt: ${clash}.`);
        return;
      }
      setKey(code);
    });
  };
  return (
    <Modal label="Taste für den Führungskreis" onClose={props.onClose}>
      <h4>Taste für den Führungskreis</h4>
      <div className="sg-s sg-s0">Gilt, solange du Commander bist. {SERVER_DECIDES}</div>
      {props.keys.available ? (
        <div className="sg-btnrow sg-wl-keyrow">
          <span className="sg-mono">{capturing ? "Taste drücken …" : key ?? "keine"}</span>
          <button type="button" className="btn sm" onClick={startCapture} disabled={capturing}>
            Taste zuweisen
          </button>
          {key !== null && !capturing && (
            <button type="button" className="sg-link" onClick={() => setKey(null)}>
              Entfernen
            </button>
          )}
        </div>
      ) : (
        <div className="sg-s">Globale Tasten gibt es auf diesem System nicht. Der Führungskreis hat seinen Halte-Knopf in der Funk-Leiste.</div>
      )}
      {props.keys.focusOnly && <div className="sg-s sg-s0">Die Taste wirkt hier nur, solange das subraum-Fenster im Vordergrund ist.</div>}
      {err && <div className="err sg-err" role="alert">{err}</div>}
      <div className="sg-row">
        <button type="button" className="btn sm" onClick={() => props.onSave(key)}>
          Speichern
        </button>
        <button type="button" className="sg-link" onClick={props.onClose}>
          Abbrechen
        </button>
      </div>
    </Modal>
  );
}
