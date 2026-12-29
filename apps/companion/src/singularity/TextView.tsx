// The history of a text channel or of a voice channel's chat, and the
// composer under it. Outlined rows, name and time in mono; no bubbles, no
// avatars.
//
// What is shown comes from other people on a server nobody vetted. Message
// text is rendered from the Markdown tree as React elements only (never as
// HTML), and a link is opened in the system browser, after showing its real
// address when the visible text is something else.

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ClipboardEvent, type DragEvent, type KeyboardEvent, type ReactNode } from "react";
import {
  GIF_LOAD_STORAGE,
  GIF_PRIVACY_NOTE,
  GIF_SEARCH_PLACEHOLDER,
  GIF_TYPE_DELAY_MS,
  gifKeyOk,
  gifLoadOn,
  gifOk,
  gifSearchUrl,
  parseGifSearch,
  type GifChoice,
  type GifRef,
} from "../lib/gifs";
import { highlightTree, type HNode } from "../lib/highlight";
import { coverSpoilers, parseMarkdown, type Block, type Inline } from "../lib/markdown";
import {
  BROAD_REFUSED_TEXT,
  EVERYONE_NAME,
  broadRefused,
  decodeMentions,
  encodeMentions,
  honoured,
  mentionLabel,
  mentionsMe,
  namesOf,
  plainMentions,
  type Honoured,
  type MentionKind,
  type Names,
  type MentionPick,
} from "../lib/mentions";
import { mayDeleteMessage, mayRemoveReaction } from "../lib/moderation";
import { mentionShown } from "../lib/notify";
import { rememberEmoji } from "../lib/emoji";
import { canReact, chipLabel, chips, hasRoom, mayAdd, reactionErrorText, type Chip } from "../lib/reactions";
import { drafts } from "../lib/sgdrafts";
import {
  MESSAGE_FILES_MAX,
  TAKE_NAME_HEADER,
  TEXT_E2E_FUNK_NOTICE,
  TEXT_MAX_CHARS,
  TEXT_OPERATOR_NOTICE,
  TEXT_PAGE,
  attachBlock,
  canSend,
  composerKey,
  excerptOf,
  firstNewSeq,
  dayKey,
  dayLabel,
  isFileDrag,
  olderBound,
  pasteAttaches,
  pastedName,
  queryOk,
  retryable,
  showsInline,
  sizeLabel,
  takeNameHeader,
  takeRoom,
  takeSizeBlock,
  textCount,
  textErrorText,
  timeLabel,
  type ChannelText,
  type FileInfo,
  type LinkPreview,
  type PendingText,
  type PickedFile,
  type TextAction,
  type TextMessage,
} from "../lib/sgtext";
import { PERM, shortId, type Channel, type Snapshot } from "../lib/singularity";
import { ChannelIcon, ErrorLine, Menu, asCode, type Call, type MenuItem } from "./common";
import { EmojiPicker } from "./EmojiPicker";
import { MentionInput } from "./MentionInput";

type OnLink = (href: string, shown: string) => void;

const NO_ROLES: string[] = [];
const NOT_HONOURED: Honoured = { everyone: false, roles: [] };

/** What a mention needs to be shown: the names of this moment, taken from
 *  my own snapshot (never from the message), and where a click leads. */
interface MentionView {
  snapshot: Snapshot;
  names: Names;
  me: string;
  /** The roles I hold, for "this role mention means me". */
  myRoles: string[];
  /** What the server honoured of this message's role and everyone
   *  mentions; anything else of that kind is drawn as plain text. */
  honoured: Honoured;
  /** Whether a mention of that kind is marked as meaning me (the mute
   *  switches turn the mark off). */
  marks(kind: "direct" | "broad"): boolean;
  onChannel(channelId: string): void;
}

function Mention({ kind, id, view }: { kind: MentionKind; id: string; view: MentionView }) {
  if (kind === "role" || kind === "everyone") {
    // Not honoured by the server (no right, or too many at once): the
    // words stay, the mention does not.
    const label = mentionLabel(kind, id, view.names);
    if (!honoured(view.honoured, { kind, id })) return <>{label}</>;
    const name = kind === "everyone" ? EVERYONE_NAME : (view.names.role?.(id) ?? null);
    if (name === null) return <span className="sg-mention unknown">{label}</span>;
    const mine = (kind === "everyone" || view.myRoles.includes(id)) && view.marks("broad");
    return (
      <span className={`sg-mention${mine ? " me" : ""}`} title={kind === "everyone" ? "Alle, die diesen Kanal lesen dürfen" : "Rolle"}>
        @<bdi>{name}</bdi>
      </span>
    );
  }
  if (kind === "@") {
    const name = view.names.user(id);
    if (name === null) return <span className="sg-mention unknown">{mentionLabel(kind, id, view.names)}</span>;
    return (
      <span className={`sg-mention${id === view.me && view.marks("direct") ? " me" : ""}`}>
        @<bdi>{name}</bdi>
      </span>
    );
  }
  const ch = view.snapshot.channels.find((c) => c.id === id);
  if (!ch) return <span className="sg-mention unknown">{mentionLabel(kind, id, view.names)}</span>;
  return (
    <button type="button" className="sg-mention sg-mention-ch" title={ch.kind === "voice" ? "Chat dieses Funkkanals öffnen" : "Diesen Kanal öffnen"} onClick={() => view.onChannel(id)}>
      <ChannelIcon kind={ch.kind} />
      <bdi>{ch.name}</bdi>
    </button>
  );
}

/** Covered text: shown once the reader asks for it. Until then it is
 *  neither visible nor read out, and nothing inside it can be clicked. */
function Spoiler({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false);
  if (open) return <span className="sg-spoiler open">{children}</span>;
  return (
    <span
      className="sg-spoiler"
      role="button"
      tabIndex={0}
      aria-label="Verdeckter Text. Zum Zeigen auswählen."
      title="Verdeckter Text: klicken, um ihn zu zeigen"
      onClick={() => setOpen(true)}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          setOpen(true);
        }
      }}
    >
      <span aria-hidden="true">
        {children}
      </span>
    </span>
  );
}

function hnodes(xs: HNode[]): ReactNode[] {
  return xs.map((x, i) =>
    typeof x === "string" ? (
      x
    ) : (
      <span key={i} className={x.cls}>
        {hnodes(x.children)}
      </span>
    ),
  );
}

/** A fenced block; coloured when its fence names a language we know. */
function CodeBlock({ lang, text }: { lang: string | null; text: string }) {
  const tree = useMemo(() => highlightTree(lang, text), [lang, text]);
  return <pre className="sg-tpre">{tree === null ? text : hnodes(tree)}</pre>;
}

function inlines(xs: Inline[], onLink: OnLink, mv: MentionView): ReactNode[] {
  return xs.map((x, i) => {
    switch (x.t) {
      case "text":
        return x.text;
      case "br":
        return <br key={i} />;
      case "bold":
        return <b key={i}>{inlines(x.children, onLink, mv)}</b>;
      case "italic":
        return <i key={i}>{inlines(x.children, onLink, mv)}</i>;
      case "strike":
        return <s key={i}>{inlines(x.children, onLink, mv)}</s>;
      case "spoiler":
        return <Spoiler key={i}>{inlines(x.children, onLink, mv)}</Spoiler>;
      case "code":
        return (
          <code key={i} className="sg-tcode">
            {x.text}
          </code>
        );
      case "link":
        return (
          <button key={i} type="button" className="sg-tlink" title={x.href} onClick={() => onLink(x.href, x.text)}>
            {x.text}
          </button>
        );
      case "mention":
        return <Mention key={i} kind={x.kind} id={x.id} view={mv} />;
    }
  });
}

function Markdown({ text, onLink, mv }: { text: string; onLink: OnLink; mv: MentionView }) {
  const blocks: Block[] = parseMarkdown(text);
  return (
    <div className="sg-tbody">
      {blocks.map((b, i) => {
        switch (b.t) {
          case "p":
            return <p key={i}>{inlines(b.children, onLink, mv)}</p>;
          case "quote":
            return <blockquote key={i}>{inlines(b.children, onLink, mv)}</blockquote>;
          case "code":
            return <CodeBlock key={i} lang={b.lang} text={b.text} />;
          case "heading":
            return (
              <div key={i} role="heading" aria-level={b.level + 2} className={`sg-th sg-th${b.level}`}>
                {inlines(b.children, onLink, mv)}
              </div>
            );
          case "list": {
            const items = b.items.map((it, j) => <li key={j}>{inlines(it, onLink, mv)}</li>);
            return b.ordered ? <ol key={i}>{items}</ol> : <ul key={i}>{items}</ul>;
          }
        }
      })}
    </div>
  );
}

/** Untrusted text outside a channel (the rules and the welcome of a
 *  server): the same tree as a message, no HTML, nothing fetched, links
 *  through `open_link`. It mentions nobody and names no channel. */
export function MarkdownText({ text, snapshot, call }: { text: string; snapshot: Snapshot; call: Call }) {
  const [linkAsk, setLinkAsk] = useState<{ href: string; shown: string } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const openLink = (href: string) => {
    setLinkAsk(null);
    setErr(null);
    call<void>("open_link", { url: href }).catch((e: unknown) => setErr(asCode(e)));
  };
  const onLink: OnLink = (href, shown) => {
    if (shown.trim() === href || `${shown.trim()}/` === href) openLink(href);
    else setLinkAsk({ href, shown });
  };
  const mv: MentionView = {
    snapshot: { ...snapshot, channels: [] },
    names: namesOf({ ...snapshot, members: [], channels: [], roles: [] }),
    me: snapshot.me,
    myRoles: NO_ROLES,
    honoured: NOT_HONOURED,
    marks: () => false,
    onChannel: () => {},
  };
  return (
    <>
      <Markdown text={text} onLink={onLink} mv={mv} />
      {linkAsk && <LinkAsk href={linkAsk.href} onOpen={() => openLink(linkAsk.href)} onCancel={() => setLinkAsk(null)} />}
      <ErrorLine code={err} />
    </>
  );
}

/** A link whose text is not its address: show where it goes first. */
function LinkAsk(props: { href: string; onOpen(): void; onCancel(): void }) {
  return (
    <div className="sg-notice sg-notice-row" role="alertdialog" aria-label="Link öffnen">
      <span>
        Dieser Link führt zu <bdi className="sg-mono sg-tlinkaddr">{props.href}</bdi>
      </span>
      <span className="sg-btnrow">
        <button type="button" className="btn sm" onClick={props.onOpen}>
          Im Browser öffnen
        </button>
        <button type="button" className="btn alt sm" onClick={props.onCancel}>
          Abbrechen
        </button>
      </span>
    </div>
  );
}

/** A picture or GIF of a message. The bytes come from the shell (the
 *  webview reaches no server itself) and are shown from a blob address
 *  that dies with this element. If they do not load, or are not the
 *  picture the server claimed, the file is offered like any other. */
function InlineImage(props: { serverId: string; channelId: string; file: FileInfo; call: Call; onSave(): void }) {
  const { serverId, channelId, file, call } = props;
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [big, setBig] = useState(false);
  useEffect(() => {
    let alive = true;
    let made: string | null = null;
    call<ArrayBuffer>("sg_file_image", { serverId, channelId, fileId: file.id })
      .then((buf) => {
        if (!alive) return;
        made = URL.createObjectURL(new Blob([buf], { type: file.image ?? "application/octet-stream" }));
        setUrl(made);
      })
      .catch(() => {
        if (alive) setFailed(true);
      });
    return () => {
      alive = false;
      if (made !== null) URL.revokeObjectURL(made);
    };
  }, [serverId, channelId, file.id, file.image, call]);
  if (failed) return <FileRow file={file} onSave={props.onSave} note="Bild konnte nicht geladen werden" />;
  return (
    <div className="sg-timgwrap">
      {url === null ? (
        <div className="sg-timgload sg-dim">Lade Bild …</div>
      ) : (
        <button type="button" className={`sg-timgbtn${big ? " big" : ""}`} onClick={() => setBig((b) => !b)} title={big ? "Verkleinern" : "Vergrößern"}>
          <img className="sg-timg" src={url} alt={file.name} onError={() => setFailed(true)} />
        </button>
      )}
      <div className="sg-tfilemeta">
        <bdi className="sg-mono">{file.name}</bdi>
        <span className="sg-dim">{sizeLabel(file.size)}</span>
        <button type="button" className="sg-link" onClick={props.onSave}>
          Speichern
        </button>
      </div>
    </div>
  );
}

/** The picture of a link preview: stored by the server, fetched through
 *  the shell like any picture of the channel. Shown small; absent if it
 *  does not load. */
function PreviewImage(props: { serverId: string; channelId: string; fileId: string; call: Call }) {
  const { serverId, channelId, fileId, call } = props;
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    let made: string | null = null;
    call<ArrayBuffer>("sg_file_image", { serverId, channelId, fileId })
      .then((buf) => {
        if (!alive) return;
        made = URL.createObjectURL(new Blob([buf]));
        setUrl(made);
      })
      .catch(() => {});
    return () => {
      alive = false;
      if (made !== null) URL.revokeObjectURL(made);
    };
  }, [serverId, channelId, fileId, call]);
  return url === null ? null : <img className="sg-previmg" src={url} alt="" onError={() => setUrl(null)} />;
}

/** What the server read from a linked page. Everything in it is a
 *  stranger's text and is rendered as plain text. The title opens the
 *  link the usual way: the address is shown first. */
function PreviewCard(props: { serverId: string; channelId: string; preview: LinkPreview; call: Call; onLink: OnLink }) {
  const p = props.preview;
  return (
    <div className="sg-prev">
      <div className="sg-prevtext">
        {p.site && <bdi className="sg-mono sg-dim">{p.site}</bdi>}
        {p.title && (
          <button type="button" className="sg-tlink sg-prevtitle" title={p.url} onClick={() => props.onLink(p.url, p.title ?? "")}>
            {p.title}
          </button>
        )}
        {p.description && <span className="sg-prevdesc">{p.description}</span>}
      </div>
      {p.image && <PreviewImage serverId={props.serverId} channelId={props.channelId} fileId={p.image} call={props.call} />}
    </div>
  );
}

/** A GIF from KLIPY in a message. The address was checked (`gifOk`) by the
 *  caller; the picture is loaded straight from KLIPY, and only while the
 *  device switch allows it or after a click. */
function KlipyGif(props: { gif: GifRef; load: boolean }) {
  const [once, setOnce] = useState(false);
  const { gif } = props;
  if (!props.load && !once) {
    return (
      <div className="sg-tfile">
        <span className="sg-kind">GIF</span>
        <bdi className="sg-tfilename">{gif.title || "GIF von KLIPY"}</bdi>
        <button type="button" className="sg-link" title={GIF_PRIVACY_NOTE} onClick={() => setOnce(true)}>
          Von KLIPY laden
        </button>
      </div>
    );
  }
  return (
    <div className="sg-timgwrap">
      <img className="sg-timg" src={gif.url} alt={gif.title} loading="lazy" referrerPolicy="no-referrer" />
      <span className="sg-dim sg-gifvia">via KLIPY</span>
    </div>
  );
}

/** The GIF search. It asks KLIPY directly from this client (KLIPY's terms)
 *  with the key the server's operator set; a click sends the GIF. */
function GifPicker(props: { gifKey: string; onPick(gif: GifRef): void; onClose(): void }) {
  const [query, setQuery] = useState("");
  const [asked, setAsked] = useState("");
  const [state, setState] = useState<{ choices: GifChoice[]; more: boolean } | "loading" | "failed">("loading");
  // Search while typing: ask once the input has rested, so that a word
  // costs one request and not one per letter (the key has an hourly limit).
  useEffect(() => {
    const next = query.trim();
    if (next === asked) return;
    const t = setTimeout(() => setAsked(next), GIF_TYPE_DELAY_MS);
    return () => clearTimeout(t);
  }, [query, asked]);
  useEffect(() => {
    const url = gifSearchUrl(props.gifKey, asked, 1);
    if (url === null) {
      setState("failed");
      return;
    }
    let alive = true;
    setState("loading");
    fetch(url, { referrerPolicy: "no-referrer", credentials: "omit" })
      .then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))
      .then((json: unknown) => {
        if (alive) setState(parseGifSearch(json));
      })
      .catch(() => {
        if (alive) setState("failed");
      });
    return () => {
      alive = false;
    };
  }, [props.gifKey, asked]);
  return (
    <div className="sg-gifpick" role="dialog" aria-label="GIF suchen">
      <form
        className="sg-tsearch"
        onSubmit={(e) => {
          e.preventDefault();
          setAsked(query.trim());
        }}
      >
        <input className="sg-tinput sg-tsearchin" type="search" value={query} maxLength={100} placeholder={GIF_SEARCH_PLACEHOLDER} aria-label="GIF suchen" autoFocus onChange={(e) => setQuery(e.target.value)} />
        <button type="button" className="sg-link" onClick={props.onClose}>
          Schließen
        </button>
      </form>
      <div className="sg-dim">{GIF_PRIVACY_NOTE}</div>
      {state === "loading" && <div className="sg-dim">Lade …</div>}
      {state === "failed" && <div className="sg-notice warn">KLIPY ist nicht erreichbar.</div>}
      {typeof state === "object" && state.choices.length === 0 && <div className="sg-dim">Nichts gefunden.</div>}
      {typeof state === "object" && (
        <div className="sg-gifgrid">
          {state.choices.map((c) => (
            <button key={c.ref.id} type="button" className="sg-gifcell" title={c.ref.title} onClick={() => props.onPick(c.ref)}>
              <img src={c.thumb} alt={c.ref.title} loading="lazy" referrerPolicy="no-referrer" />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function readGifLoad(): boolean {
  try {
    return gifLoadOn(localStorage.getItem(GIF_LOAD_STORAGE));
  } catch {
    return true;
  }
}

function FileRow(props: { file: FileInfo; onSave(): void; note?: string }) {
  return (
    <div className="sg-tfile">
      <span className="sg-kind">DATEI</span>
      <bdi className="sg-mono sg-tfilename">{props.file.name}</bdi>
      <span className="sg-dim">{sizeLabel(props.file.size)}</span>
      {props.note && <span className="sg-dim">{props.note}</span>}
      <button type="button" className="sg-link" onClick={props.onSave}>
        Herunterladen
      </button>
    </div>
  );
}

/** The reactions under a message: one chip per emoji with its count, mine
 *  marked. A click on a chip reacts with it or takes my reaction back; the
 *  chip follows the server's event, not the click. The emoji is text in a
 *  span, drawn by the system's emoji font; one that is not an emoji is not
 *  drawn at all (`chips`). */
function Reactions(props: {
  message: TextMessage;
  me: string;
  /** I may react here (write right, online). */
  can: boolean;
  nameOf(userId: string): string | null;
  picking: boolean;
  onToggle(emoji: string, on: boolean): void;
  onPickOpen(open: boolean): void;
  /** Right click on a chip: what a moderator is offered; null = nothing. */
  onMenu(chip: Chip, at: { x: number; y: number }): boolean;
}) {
  const { message: m, can } = props;
  const list = chips(m, props.me);
  const pickRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    if (props.picking) pickRef.current?.scrollIntoView({ block: "nearest" });
  }, [props.picking]);
  if (list.length === 0 && !props.picking) return null;
  return (
    <>
      {list.length > 0 && (
        <div className="sg-reacts" role="group" aria-label="Reaktionen">
          {list.map((c) => {
            const who = chipLabel(c, props.nameOf);
            const hint = !can ? "" : c.mine ? " Klick: meine Reaktion zurücknehmen." : " Klick: ebenfalls reagieren.";
            return (
              <button
                key={c.emoji}
                type="button"
                className={`sg-react${c.mine ? " mine" : ""}`}
                aria-pressed={c.mine}
                aria-disabled={!can}
                aria-label={`${who}${c.mine ? " (auch von mir)" : ""}`}
                title={`${who}${hint}`}
                onClick={() => {
                  if (can) props.onToggle(c.emoji, !c.mine);
                }}
                onContextMenu={(e) => {
                  if (props.onMenu(c, { x: e.clientX, y: e.clientY })) e.preventDefault();
                }}
              >
                <span className="sg-emoji">{c.emoji}</span>
                <span className="sg-mono">{c.count}</span>
                {c.mine && <span className="sg-reactme">ich</span>}
              </button>
            );
          })}
          {can && hasRoom(m) && (
            <button type="button" className={`sg-react add${props.picking ? " on" : ""}`} aria-expanded={props.picking} aria-haspopup="dialog" title="Mit einem weiteren Emoji reagieren" aria-label="Mit einem weiteren Emoji reagieren" onClick={() => props.onPickOpen(!props.picking)}>
              +
            </button>
          )}
        </div>
      )}
      {props.picking && (
        <div className="sg-reactpick" ref={pickRef}>
          <EmojiPicker
            onPick={(char, keepOpen) => {
              if (mayAdd(m, char)) {
                rememberEmoji(char);
                // Mine already: the pick must not take it back.
                if (!list.some((c) => c.emoji === char && c.mine)) props.onToggle(char, true);
              }
              if (!keepOpen) props.onPickOpen(false);
            }}
            onClose={() => props.onPickOpen(false)}
          />
        </div>
      )}
    </>
  );
}

export function TextView(props: {
  serverId: string;
  channel: Channel;
  snapshot: Snapshot;
  me: string;
  /** My permission bits on this server. */
  perms: number;
  online: boolean;
  call: Call;
  /** What is loaded of this channel; undefined before it was opened. */
  state: ChannelText | undefined;
  dispatch(a: TextAction): void;
  /** The newest message on screen: the channel is read up to here. */
  onRead(seq: number): void;
  /** Opens another channel (a search result from there). */
  onOpenChannel(channelId: string): void;
  /** The read mark this channel is opened with, if something newer waits
   *  (`unreadMark`); only its value at opening counts. */
  unreadFrom: number | null;
  /** The mute switches for mentions on this server (`lib/notify.ts`). */
  mentionMute: { muted: boolean; broadMuted: boolean };
}) {
  // The server decides; this only keeps the list from offering what would
  // stay text.
  const canMentionRoles = (props.perms & PERM.MENTION_ROLES) !== 0;
  const { serverId, channel, call, state, online } = props;
  const channelId = channel.id;
  const dispatchRef = useRef(props.dispatch);
  dispatchRef.current = props.dispatch;
  const onReadRef = useRef(props.onRead);
  onReadRef.current = props.onRead;

  const load = (before: number | null) => {
    dispatchRef.current({ t: "loading", channelId });
    call<{ messages: TextMessage[]; more: boolean }>("sg_text_history", { serverId, channelId, before, limit: TEXT_PAGE })
      .then((p) => dispatchRef.current({ t: "page", channelId, before, messages: p.messages, more: p.more }))
      .catch((e: unknown) => dispatchRef.current({ t: "failed", channelId, code: asCode(e) }));
  };
  // The newest page when the channel is opened and whenever the server is
  // back: messages may have been missed while it was away.
  useEffect(() => {
    if (online) load(null);
    // `load` only closes over the ids and stable refs.
  }, [serverId, channelId, online]);

  const messages = state?.messages ?? [];
  const firstSeq = messages.length > 0 ? messages[0].seq : null;
  const lastSeq = messages.length > 0 ? messages[messages.length - 1].seq : null;

  // What was begun here and not sent comes back from the draft store: the
  // view is rebuilt on every channel change and after a lost connection.
  const [kept] = useState(() => drafts.get(serverId, channelId));
  // Fixed at opening: reading moves the mark, the divider stays where the
  // visit began.
  const [openMark] = useState(props.unreadFrom);
  const [pending, setPending] = useState<PendingText[]>(kept.pending);
  const [draft, setDraft] = useState(kept.draft);
  // The mentions chosen for the draft: label in the field -> id.
  const [picks, setPicks] = useState<MentionPick[]>(kept.picks);
  const [editing, setEditing] = useState<{ id: string; text: string; picks: MentionPick[] } | null>(null);
  // The message the next one answers.
  const [replyTo, setReplyTo] = useState<TextMessage | null>(kept.replyTo);
  const [flash, setFlash] = useState<number | null>(null);
  // Search: null = the history is shown.
  const [query, setQuery] = useState("");
  const [everywhere, setEverywhere] = useState(false);
  const [found, setFound] = useState<{ messages: TextMessage[]; more: boolean } | "loading" | null>(null);
  const runSearch = () => {
    if (!queryOk(query)) return;
    setErr(null);
    setFound("loading");
    call<{ messages: TextMessage[]; more: boolean }>("sg_text_search", { serverId, query, channelId: everywhere ? null : channelId })
      .then(setFound)
      .catch((e: unknown) => {
        setFound(null);
        setErr(asCode(e));
      });
  };
  // GIFs from KLIPY: the picker, and the device switch for loading them.
  const gifKey = gifKeyOk(props.snapshot.gif_key) ? props.snapshot.gif_key : null;
  const [picking, setPicking] = useState(false);
  const [gifLoad, setGifLoad] = useState(readGifLoad);
  const toggleGifLoad = () => {
    const next = !gifLoad;
    setGifLoad(next);
    try {
      if (next) localStorage.removeItem(GIF_LOAD_STORAGE);
      else localStorage.setItem(GIF_LOAD_STORAGE, "0");
    } catch {
      /* ignore */
    }
  };
  const sendGif = (gif: GifRef) => {
    setPicking(false);
    setErr(null);
    const answering = replyTo;
    setReplyTo(null);
    stick.current = true;
    call<string>("sg_text_nonce")
      .then((nonce) => call<TextMessage>("sg_gif_send", { serverId, channelId, nonce, gif, replyTo: answering ? answering.id : null }))
      .then((m) => dispatchRef.current({ t: "message", message: m }))
      .catch((e: unknown) => setErr(asCode(e)));
  };
  // Files picked for the next message.
  const [picked, setPicked] = useState<PickedFile[]>(kept.picked);
  const inputRef = useRef<HTMLTextAreaElement | null>(null);
  const [deleteAsk, setDeleteAsk] = useState<string | null>(null);
  const [linkAsk, setLinkAsk] = useState<{ href: string; shown: string } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  // Reactions: the message whose emoji picker is open, a chip's menu, and
  // why the last reaction did not work. Nothing changes on screen before
  // the server's event arrives.
  const [broadNote, setBroadNote] = useState(false);
  const [reactFor, setReactFor] = useState<string | null>(null);
  const [reactMenu, setReactMenu] = useState<{ at: { x: number; y: number }; items: MenuItem[]; label: string } | null>(null);
  const [reactErr, setReactErr] = useState<string | null>(null);
  const react = (id: string, emoji: string, on: boolean) => {
    setReactErr(null);
    call<void>("sg_text_react", { serverId, channelId, id, emoji, on }).catch((e: unknown) => setReactErr(asCode(e)));
  };
  const removeReaction = (id: string, emoji: string) => {
    setReactErr(null);
    call<void>("sg_text_reaction_remove", { serverId, channelId, id, emoji }).catch((e: unknown) => setReactErr(asCode(e)));
  };

  // Scrolling: stay at the bottom while the user is there; keep the place
  // when older messages are put in front.
  const listRef = useRef<HTMLDivElement | null>(null);
  const stick = useRef(true);
  const before = useRef<{ first: number | null; height: number }>({ first: null, height: 0 });
  const onScroll = () => {
    const el = listRef.current;
    if (el) stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
  };
  useLayoutEffect(() => {
    const el = listRef.current;
    if (!el) return;
    const was = before.current;
    if (was.first !== null && firstSeq !== null && firstSeq < was.first) el.scrollTop += el.scrollHeight - was.height;
    else if (stick.current) el.scrollTop = el.scrollHeight;
    before.current = { first: firstSeq, height: el.scrollHeight };
  }, [firstSeq, lastSeq, pending.length, messages.length]);

  useEffect(() => {
    if (lastSeq !== null) onReadRef.current(lastSeq);
  }, [lastSeq]);

  // Uploads what is not uploaded yet (each file once), then sends the
  // message that names the files. A retry goes on where it stopped.
  // A send outlives the view: once that is gone, it reports to the store.
  const applyPending = (change: (ps: PendingText[]) => PendingText[]) => {
    if (mounted.current) setPending(change);
    else drafts.updatePending(serverId, channelId, change);
  };
  const attempt = async (p: PendingText) => {
    const files = p.files.map((f) => ({ ...f }));
    try {
      for (const f of files) {
        if (f.id !== null) continue;
        f.id = await call<string>("sg_file_upload", { serverId, channelId: p.channelId, handle: f.handle });
        const done = files.map((x) => ({ ...x }));
        applyPending((ps) => ps.map((x) => (x.nonce === p.nonce ? { ...x, files: done } : x)));
      }
      const ids = files.map((f) => f.id as string);
      const m = await call<TextMessage>("sg_text_send", { serverId, channelId: p.channelId, nonce: p.nonce, text: p.text, replyTo: p.replyTo, files: ids });
      applyPending((ps) => ps.filter((x) => x.nonce !== p.nonce));
      dispatchRef.current({ t: "message", message: m });
      // A role or everyone mention the server did not honour (no right, or
      // too many in a short time): the message is out, the mention is not.
      if (mounted.current && broadRefused(m.text ?? "", m.mentions)) setBroadNote(true);
    } catch (e: unknown) {
      const code = asCode(e);
      applyPending((ps) => ps.map((x) => (x.nonce === p.nonce ? { ...x, files, state: "failed", code } : x)));
    }
  };
  const pickFiles = () => {
    setErr(null);
    call<{ handle: string; name: string; size: number }[]>("sg_file_pick")
      .then((got) => setPicked((cur) => [...cur, ...got.map((g) => ({ ...g, id: null }))].slice(0, 10)))
      .catch((e: unknown) => setErr(asCode(e)));
  };
  const unpick = (handle: string) => {
    setPicked((cur) => cur.filter((f) => f.handle !== handle));
    call<void>("sg_file_forget", { handle }).catch(() => {});
  };
  const saveFile = (f: FileInfo) => {
    setErr(null);
    call<boolean>("sg_file_save", { serverId, channelId, fileId: f.id, name: f.name }).catch((e: unknown) => setErr(asCode(e)));
  };
  const send = () => {
    // What is sent names ids, not labels; its length is what counts.
    const text = encodeMentions(draft, picks);
    // Offline the field stays open for writing; nothing leaves it.
    if (!online || !canSend(text, picked.length)) return;
    const [shownDraft, shownPicks] = [draft, picks];
    const answering = replyTo;
    const files = picked;
    setDraft("");
    setPicks([]);
    setReplyTo(null);
    setPicked([]);
    setErr(null);
    setBroadNote(false);
    stick.current = true;
    call<string>("sg_text_nonce")
      .then((nonce) => {
        const p: PendingText = { nonce, channelId, text, replyTo: answering ? answering.id : null, files, state: "sending", code: null };
        setPending((ps) => [...ps, p]);
        void attempt(p);
      })
      .catch((e: unknown) => {
        // Nothing was sent: the text goes back into the field.
        setDraft(shownDraft);
        setPicks(shownPicks);
        setReplyTo(answering);
        setPicked(files);
        setErr(asCode(e));
      });
  };
  const retry = (p: PendingText) => {
    const again: PendingText = { ...p, state: "sending", code: null };
    setPending((ps) => ps.map((x) => (x.nonce === p.nonce ? again : x)));
    void attempt(again);
  };
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (composerKey({ key: e.key, shiftKey: e.shiftKey, isComposing: e.nativeEvent.isComposing }) === "send") {
      e.preventDefault();
      send();
    }
  };

  const saveEdit = () => {
    if (!editing) return;
    const id = editing.id;
    const text = encodeMentions(editing.text, editing.picks);
    if (!textCount(text).ok) return;
    setErr(null);
    call<void>("sg_text_edit", { serverId, channelId, id, text })
      .then(() => setEditing(null))
      .catch((e: unknown) => setErr(asCode(e)));
  };
  const remove = (id: string) => {
    setDeleteAsk(null);
    setErr(null);
    call<void>("sg_text_delete", { serverId, channelId, id }).catch((e: unknown) => setErr(asCode(e)));
  };

  // A link whose visible text is its own address opens at once; anything
  // else shows where it really goes first.
  const onLink: OnLink = (href, shown) => {
    const same = shown.trim() === href || `${shown.trim()}/` === href;
    if (same) openLink(href);
    else setLinkAsk({ href, shown });
  };
  const openLink = (href: string) => {
    setLinkAsk(null);
    call<void>("open_link", { url: href }).catch((e: unknown) => setErr(asCode(e)));
  };

  // Jumps to the answered message if it is loaded, and marks it briefly.
  const jumpTo = (seq: number) => {
    const el = listRef.current?.querySelector(`[data-seq="${seq}"]`);
    if (!el) return;
    el.scrollIntoView({ block: "center" });
    setFlash(seq);
    window.setTimeout(() => setFlash((f) => (f === seq ? null : f)), 1500);
  };
  const startReply = (m: TextMessage) => {
    setReplyTo(m);
    setEditing(null);
    inputRef.current?.focus();
  };

  const voice = channel.kind === "voice";
  const need = PERM.SEE_CHANNEL | PERM.WRITE | (voice ? PERM.JOIN : 0);
  const canWrite = (props.perms & need) === need;
  const canAttach = (props.perms & PERM.ATTACH) !== 0;
  const mayReact = canReact(props.perms, channel, online);
  const nameOf = (userId: string) => props.snapshot.members.find((m) => m.user_id === userId)?.name ?? null;
  const now = Date.now();
  const count = textCount(encodeMentions(draft, picks));
  const names = namesOf(props.snapshot);
  const myRoles = props.snapshot.members.find((x) => x.user_id === props.me)?.roles ?? NO_ROLES;
  // "Stumm" also takes the highlight away (decision D3).
  const marks = (kind: "direct" | "broad") => mentionShown(kind, props.mentionMute);
  const mv: MentionView = { snapshot: props.snapshot, names, me: props.me, myRoles, honoured: NOT_HONOURED, marks, onChannel: props.onOpenChannel };
  const putBack = (text: string) => {
    const d = decodeMentions(text, names);
    setDraft(d.draft);
    setPicks(d.picks);
  };
  const shown = messages.filter((m) => m.text !== null);
  const newFrom = firstNewSeq(shown, openMark);

  // Files dropped onto the view or pasted into the composer. The webview
  // has their content but no path: the bytes go to the shell, which keeps
  // them under a handle like a picked file's.
  const [dragging, setDragging] = useState(false);
  const dragDepth = useRef(0);
  // Files being read or handed over; they hold a place in the message.
  const [taking, setTaking] = useState(0);
  const takingRef = useRef(0);
  const pickedRef = useRef(picked);
  pickedRef.current = picked;
  const pendingRef = useRef(pending);
  pendingRef.current = pending;
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  // Everything unsent goes to the draft store as it changes, so it is
  // there when this view comes back. The files stay held in the shell
  // under their handles; they are released when the message is sent or
  // discarded, or with the server (`drafts.dropServer`).
  useEffect(() => {
    drafts.put(serverId, channelId, { draft, picks, replyTo, picked, pending });
  }, [serverId, channelId, draft, picks, replyTo, picked, pending]);
  const block = attachBlock(canWrite, canAttach, online);
  const takeFiles = async (files: File[], pasted: boolean) => {
    if (files.length === 0) return;
    if (block !== null) {
      setErr(block);
      return;
    }
    const room = takeRoom(pickedRef.current.length + takingRef.current, files.length);
    let problem: string | null = room.left > 0 ? "take-many" : null;
    setErr(problem);
    takingRef.current += room.take;
    setTaking(takingRef.current);
    for (const file of files.slice(0, room.take)) {
      let got: PickedFile | null = null;
      try {
        const size = takeSizeBlock(file.size);
        if (size !== null) throw size;
        // A folder has no content to read: that fails here.
        const bytes = new Uint8Array(await file.arrayBuffer());
        const name = pasted || file.name.trim() === "" ? pastedName(file.name, bytes.subarray(0, 16), new Date()) : file.name;
        const g = await call<{ handle: string; name: string; size: number }>("sg_file_take", bytes, { headers: { [TAKE_NAME_HEADER]: takeNameHeader(name) } });
        got = { ...g, id: null };
      } catch (e: unknown) {
        problem = typeof e === "string" ? e : "file-read";
      }
      takingRef.current -= 1;
      if (!mounted.current) {
        if (got) call<void>("sg_file_forget", { handle: got.handle }).catch(() => {});
        continue;
      }
      setTaking(takingRef.current);
      if (got) {
        const file = got;
        if (pickedRef.current.length >= MESSAGE_FILES_MAX) {
          call<void>("sg_file_forget", { handle: file.handle }).catch(() => {});
          problem = "take-many";
        } else {
          pickedRef.current = [...pickedRef.current, file];
          setPicked((cur) => [...cur, file]);
        }
      }
      if (problem !== null) setErr(problem);
    }
  };
  // Only drags that carry files concern the view; the channel tree's own
  // drags (text/plain) pass untouched.
  const onDragEnter = (e: DragEvent<HTMLDivElement>) => {
    if (!isFileDrag(e.dataTransfer.types)) return;
    e.preventDefault();
    dragDepth.current += 1;
    setDragging(true);
  };
  const onDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!isFileDrag(e.dataTransfer.types)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  };
  const onDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (!isFileDrag(e.dataTransfer.types)) return;
    dragDepth.current = Math.max(0, dragDepth.current - 1);
    if (dragDepth.current === 0) setDragging(false);
  };
  const onDrop = (e: DragEvent<HTMLDivElement>) => {
    if (!isFileDrag(e.dataTransfer.types)) return;
    e.preventDefault();
    dragDepth.current = 0;
    setDragging(false);
    void takeFiles(Array.from(e.dataTransfer.files), false);
  };
  const onPaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = Array.from(e.clipboardData.files);
    if (!pasteAttaches(e.clipboardData.types, files.length)) return;
    e.preventDefault();
    void takeFiles(files, true);
  };

  let lastDay = "";
  return (
    <div className="sg-text" onDragEnter={onDragEnter} onDragOver={onDragOver} onDragLeave={onDragLeave} onDrop={onDrop}>
      {dragging && (
        <div className={`sg-tdrop${block !== null ? " no" : ""}`} aria-hidden="true">
          {block !== null ? textErrorText(block) : "Dateien hier ablegen"}
        </div>
      )}
      <div className="sg-notice sg-tnotice" role="note">
        <span>{TEXT_OPERATOR_NOTICE}</span>
        {voice && channel.e2e && <span>{TEXT_E2E_FUNK_NOTICE}</span>}
      </div>
      <form
        className="sg-tsearch"
        role="search"
        onSubmit={(e) => {
          e.preventDefault();
          runSearch();
        }}
      >
        <input
          className="sg-tinput sg-tsearchin"
          type="search"
          value={query}
          maxLength={200}
          placeholder="Im Verlauf suchen"
          aria-label="Im Verlauf suchen"
          onChange={(e) => setQuery(e.target.value)}
        />
        <label className="sg-dim sg-tsearchall">
          <input type="checkbox" checked={everywhere} onChange={(e) => setEverywhere(e.target.checked)} /> alle Kanäle
        </label>
        <button type="submit" className="btn alt sm" disabled={!online || !queryOk(query) || found === "loading"}>
          Suchen
        </button>
        {found !== null && (
          <button type="button" className="sg-link" onClick={() => setFound(null)}>
            Zurück zum Verlauf
          </button>
        )}
      </form>
      {found !== null && (
        <div className="sg-tlist" aria-label="Suchergebnisse">
          {found === "loading" ? (
            <div className="sg-dim">Suche …</div>
          ) : (
            <>
              {found.messages.length === 0 && <div className="sg-dim">Nichts gefunden.</div>}
              {found.messages.map((m) => {
                const here = m.channel_id === channelId;
                const loaded = here && messages.some((x) => x.seq === m.seq);
                const where = props.snapshot.channels.find((c) => c.id === m.channel_id);
                return (
                  <button
                    key={`${m.channel_id}:${m.seq}`}
                    type="button"
                    className="sg-msg sg-found"
                    title={here ? (loaded ? "Im Verlauf zeigen" : "Älter als der geladene Verlauf") : "Diesen Kanal öffnen"}
                    onClick={() => {
                      if (!here) return props.onOpenChannel(m.channel_id);
                      setFound(null);
                      if (loaded) window.setTimeout(() => jumpTo(m.seq), 50);
                    }}
                  >
                    <span className="sg-msghead">
                      <bdi className="sg-msgname">{nameOf(m.author) ?? shortId(m.author)}</bdi>
                      <span className="sg-mono sg-dim">{timeLabel(m.at, now)}</span>
                      {!here && where && (
                        <span className="sg-dim sg-inch">
                          in <ChannelIcon kind={where.kind} /> <bdi>{where.name}</bdi>
                        </span>
                      )}
                    </span>
                    <span className="sg-replytext">{coverSpoilers(plainMentions(excerptOf(m.text ?? ""), names))}</span>
                  </button>
                );
              })}
              {found.more && <div className="sg-dim">Es gibt weitere oder ältere Treffer. Mit einem genaueren Suchwort findest du sie.</div>}
            </>
          )}
        </div>
      )}
      <div className="sg-tlist" hidden={found !== null} ref={listRef} onScroll={onScroll} aria-label="Verlauf" aria-live="polite">
        {state?.more === true && (
          <button type="button" className="sg-link sg-tmore" disabled={state.loading} onClick={() => load(olderBound(state))}>
            {state.loading ? "Lade …" : "Ältere Nachrichten laden"}
          </button>
        )}
        {state?.more === false && shown.length > 0 && <div className="sg-dim sg-tstart">Anfang des Verlaufs</div>}
        {(!state || state.more === null) && !state?.error && <div className="sg-dim">Lade …</div>}
        {state?.more === false && shown.length === 0 && pending.length === 0 && <div className="sg-dim">Noch keine Nachrichten.</div>}
        {shown.map((m) => {
          const day = dayKey(m.at);
          const sep = day !== lastDay;
          lastDay = day;
          const name = nameOf(m.author);
          const mine = m.author === props.me;
          const isEditing = editing?.id === m.id;
          const hit = mentionsMe(m, props.me, myRoles);
          return (
            <div key={m.seq} data-seq={m.seq}>
              {sep && <div className="sg-tday">{dayLabel(m.at, now)}</div>}
              {m.seq === newFrom && (
                <div className="sg-tnew" role="separator">
                  Neu seit deinem letzten Besuch
                </div>
              )}
              <div className={`sg-msg${mine ? " mine" : ""}${flash === m.seq ? " flash" : ""}${hit !== null && marks(hit) ? " mentioned" : ""}`}>
                <div className="sg-msghead">
                  <bdi className="sg-msgname">{name ?? shortId(m.author)}</bdi>
                  {name === null && <span className="sg-dim">nicht mehr Mitglied</span>}
                  <span className="sg-mono sg-dim">{timeLabel(m.at, now)}</span>
                  {m.edited_at !== null && <span className="sg-dim">bearbeitet</span>}
                  <span className="sg-msgacts">
                    {mayReact && hasRoom(m) && (
                      <button type="button" className="sg-link" aria-expanded={reactFor === m.id} onClick={() => setReactFor((cur) => (cur === m.id ? null : m.id))}>
                        Reagieren
                      </button>
                    )}
                    {canWrite && (
                      <button type="button" className="sg-link" onClick={() => startReply(m)}>
                        Antworten
                      </button>
                    )}
                    {mine && canWrite && !isEditing && (
                      <button type="button" className="sg-link" onClick={() => {
                          const d = decodeMentions(m.text ?? "", names);
                          setEditing({ id: m.id, text: d.draft, picks: d.picks });
                        }}>
                        Bearbeiten
                      </button>
                    )}
                    {mayDeleteMessage(props.snapshot, props.me, m.author) &&
                      (deleteAsk === m.id ? (
                        <>
                          <button type="button" className="sg-link" onClick={() => remove(m.id)}>
                            Wirklich löschen?
                          </button>
                          <button type="button" className="sg-link" onClick={() => setDeleteAsk(null)}>
                            Abbrechen
                          </button>
                        </>
                      ) : (
                        <button type="button" className="sg-link" onClick={() => setDeleteAsk(m.id)}>
                          Löschen
                        </button>
                      ))}
                  </span>
                </div>
                {m.reply && (
                  <button
                    type="button"
                    className="sg-reply"
                    disabled={!messages.some((x) => x.seq === m.reply?.seq && x.text !== null)}
                    title={m.reply.excerpt === null ? "Diese Nachricht wurde gelöscht" : "Zur beantworteten Nachricht springen"}
                    onClick={() => m.reply && jumpTo(m.reply.seq)}
                  >
                    <span className="sg-mono">↳ </span>
                    <bdi className="sg-msgname">{nameOf(m.reply.author) ?? shortId(m.reply.author)}</bdi>
                    <span className="sg-replytext">{m.reply.excerpt === null ? "gelöschte Nachricht" : coverSpoilers(plainMentions(m.reply.excerpt, names))}</span>
                  </button>
                )}
                {isEditing && editing ? (
                  <div className="sg-tedit">
                    <MentionInput
                      value={editing.text}
                      picks={editing.picks}
                      snapshot={props.snapshot}
                      rows={Math.min(8, Math.max(2, editing.text.split("\n").length))}
                      maxLength={TEXT_MAX_CHARS * 2}
                      label="Nachricht bearbeiten"
                      onChange={(text, ps) => setEditing({ id: m.id, text, picks: ps })}
                      onKeyDown={(e) => {
                        if (e.key === "Escape") setEditing(null);
                        else if (composerKey({ key: e.key, shiftKey: e.shiftKey, isComposing: e.nativeEvent.isComposing }) === "send") {
                          e.preventDefault();
                          saveEdit();
                        }
                      }}
                    />
                    <div className="sg-btnrow">
                      <button type="button" className="btn sm" disabled={!textCount(encodeMentions(editing.text, editing.picks)).ok} onClick={saveEdit}>
                        Speichern
                      </button>
                      <button type="button" className="btn alt sm" onClick={() => setEditing(null)}>
                        Abbrechen
                      </button>
                    </div>
                  </div>
                ) : (
                  m.text !== "" && <Markdown text={m.text ?? ""} onLink={onLink} mv={{ ...mv, honoured: m.mentions }} />
                )}
                {m.gif !== null && gifOk(m.gif) && <KlipyGif gif={m.gif} load={gifLoad} />}
                {m.previews.map((p, i) => (
                  <PreviewCard key={`${i}:${p.url}`} serverId={serverId} channelId={channelId} preview={p} call={call} onLink={onLink} />
                ))}
                {m.files.map((f) =>
                  showsInline(f) ? (
                    <InlineImage key={f.id} serverId={serverId} channelId={channelId} file={f} call={call} onSave={() => saveFile(f)} />
                  ) : (
                    <FileRow key={f.id} file={f} onSave={() => saveFile(f)} />
                  ),
                )}
                <Reactions
                  message={m}
                  me={props.me}
                  can={mayReact}
                  nameOf={nameOf}
                  picking={reactFor === m.id}
                  onToggle={(emoji, on) => react(m.id, emoji, on)}
                  onPickOpen={(open) => setReactFor(open ? m.id : null)}
                  onMenu={(chip, at) => {
                    // The server removes the reactions of members below my
                    // rank and leaves the others (and mine).
                    if (!online || !mayRemoveReaction(props.snapshot, props.me, chip.users)) return false;
                    setReactMenu({ at, label: `Reaktion ${chip.emoji}`, items: [{ label: "Reaktion entfernen (Moderation)", danger: true, onSelect: () => removeReaction(m.id, chip.emoji) }] });
                    return true;
                  }}
                />
              </div>
            </div>
          );
        })}
        {pending.map((p) => (
          <div key={p.nonce} className={`sg-msg mine pending${p.state === "failed" ? " failed" : ""}`}>
            <div className="sg-msghead">
              <span className="sg-dim">{p.state === "sending" ? "wird gesendet …" : textErrorText(p.code ?? "")}</span>
              {p.state === "failed" && (
                <span className="sg-msgacts">
                  {retryable(p.code ?? "") && (
                    <button type="button" className="sg-link" onClick={() => retry(p)}>
                      Erneut senden
                    </button>
                  )}
                  <button
                    type="button"
                    className="sg-link"
                    onClick={() => {
                      setPending((ps) => ps.filter((x) => x.nonce !== p.nonce));
                      // Not lost: back into the field if that is empty. Its
                      // files are dropped; what was uploaded, the server
                      // removes by itself.
                      if (draft === "") putBack(p.text);
                      for (const f of p.files) call<void>("sg_file_forget", { handle: f.handle }).catch(() => {});
                    }}
                  >
                    Verwerfen
                  </button>
                </span>
              )}
            </div>
            {p.text.trim() !== "" && (
              <div className="sg-tbody">
                <p>{p.text}</p>
              </div>
            )}
            {p.files.map((f) => (
              <div key={f.handle} className="sg-tfile">
                <span className="sg-kind">DATEI</span>
                <bdi className="sg-mono sg-tfilename">{f.name}</bdi>
                <span className="sg-dim">
                  {sizeLabel(f.size)} · {f.id !== null ? "hochgeladen" : p.state === "sending" ? "wird hochgeladen …" : "nicht hochgeladen"}
                </span>
              </div>
            ))}
          </div>
        ))}
      </div>
      {state?.error && (
        <div className="sg-notice warn sg-notice-row" role="alert">
          <span>Der Verlauf konnte nicht geladen werden. {textErrorText(state.error)}</span>
          <button type="button" className="btn sm" onClick={() => load(null)}>
            Erneut laden
          </button>
        </div>
      )}
      {err && (
        <div className="sg-notice warn sg-notice-row" role="alert">
          <span>{textErrorText(err)}</span>
          <button type="button" className="sg-link" onClick={() => setErr(null)}>
            Schließen
          </button>
        </div>
      )}
      {broadNote && (
        <div className="sg-notice warn sg-notice-row" role="status">
          <span>{BROAD_REFUSED_TEXT}</span>
          <button type="button" className="sg-link" onClick={() => setBroadNote(false)}>
            Schließen
          </button>
        </div>
      )}
      {reactErr && (
        <div className="sg-notice warn sg-notice-row" role="alert">
          <span>{reactionErrorText(reactErr)}</span>
          <button type="button" className="sg-link" onClick={() => setReactErr(null)}>
            Schließen
          </button>
        </div>
      )}
      {reactMenu && <Menu at={reactMenu.at} items={reactMenu.items} label={reactMenu.label} onClose={() => setReactMenu(null)} />}
      {linkAsk && <LinkAsk href={linkAsk.href} onOpen={() => openLink(linkAsk.href)} onCancel={() => setLinkAsk(null)} />}
      {picking && gifKey !== null && <GifPicker gifKey={gifKey} onPick={sendGif} onClose={() => setPicking(false)} />}
      {canWrite ? (
        <div className="sg-tcompose">
          {replyTo && (
            <div className="sg-replying" role="status">
              <span className="sg-replytext">
                Antwort an <bdi className="sg-msgname">{nameOf(replyTo.author) ?? shortId(replyTo.author)}</bdi>: {coverSpoilers(plainMentions(excerptOf(replyTo.text ?? ""), names))}
              </span>
              <button type="button" className="sg-link" onClick={() => setReplyTo(null)}>
                Abbrechen
              </button>
            </div>
          )}
          <MentionInput
            inputRef={inputRef}
            bar
            canMentionRoles={canMentionRoles}
            value={draft}
            picks={picks}
            snapshot={props.snapshot}
            rows={Math.min(6, Math.max(1, draft.split("\n").length))}
            maxLength={TEXT_MAX_CHARS * 2}
            placeholder={online ? "Nachricht schreiben. Enter sendet, Umschalt+Enter macht eine neue Zeile." : "Der Server ist nicht erreichbar. Du kannst weiterschreiben; gesendet wird, wenn er zurück ist."}
            label={`Nachricht an ${channel.name}`}
            onChange={(text, ps) => {
              setDraft(text);
              setPicks(ps);
            }}
            onKeyDown={onKey}
            onPaste={onPaste}
          />
          {(picked.length > 0 || taking > 0) && (
            <div className="sg-tpicked" aria-label="Angehängte Dateien">
              {picked.map((f) => (
                <span key={f.handle} className="sg-tfile">
                  <span className="sg-kind">DATEI</span>
                  <bdi className="sg-mono sg-tfilename">{f.name}</bdi>
                  <span className="sg-dim">{sizeLabel(f.size)}</span>
                  <button type="button" className="sg-link" aria-label={`${f.name} entfernen`} onClick={() => unpick(f.handle)}>
                    Entfernen
                  </button>
                </span>
              ))}
              {taking > 0 && (
                <span className="sg-dim" role="status">
                  {taking === 1 ? "Datei wird gelesen …" : `${taking} Dateien werden gelesen …`}
                </span>
              )}
            </div>
          )}
          <div className="sg-tcomposerow">
            <span className="sg-btnrow">
              {canAttach && (
                <button type="button" className="btn alt sm" disabled={!online || picked.length + taking >= MESSAGE_FILES_MAX} title="Dateien anhängen (höchstens zehn). Dateien lassen sich auch hierher ziehen oder einfügen." onClick={pickFiles}>
                  Datei anhängen
                </button>
              )}
              {gifKey !== null && (
                <>
                  <button type="button" className={`btn alt sm sg-tog${picking ? " on" : ""}`} aria-pressed={picking} disabled={!online} onClick={() => setPicking((p) => !p)}>
                    GIF
                  </button>
                  <button type="button" className={`btn alt sm sg-tog${gifLoad ? " on" : ""}`} aria-pressed={gifLoad} title={GIF_PRIVACY_NOTE} onClick={toggleGifLoad}>
                    GIFs von KLIPY laden <i>{gifLoad ? "AN" : "AUS"}</i>
                  </button>
                </>
              )}
              <span className={`sg-mono sg-dim${count.chars > TEXT_MAX_CHARS ? " bad" : ""}`}>
                {count.chars > TEXT_MAX_CHARS - 500 ? `${count.chars} / ${TEXT_MAX_CHARS}` : ""}
              </span>
            </span>
            <button type="button" className="btn sm" disabled={!online || taking > 0 || !canSend(encodeMentions(draft, picks), picked.length)} onClick={send}>
              Senden
            </button>
          </div>
        </div>
      ) : (
        <div className="sg-notice">Du darfst in diesem Kanal nicht schreiben.</div>
      )}
    </div>
  );
}
