// Channel tree of a server: categories as mono headings, channels as bordered
// rows with their kind tag (FUNK / TEXT / FORUM). With MANAGE_CHANNELS the
// tree also offers creating, renaming, deleting and reordering — by drag and
// drop and, for keyboard users, by "Nach oben" / "Nach unten" in the row menu.
//
// Voice rows (FUNK) list the members standing in them, for every member of
// the server. A click on one enters it; who is speaking and whose key is
// missing is only known for my own channel. My own channel also lists
// everyone my client treats as in it (its key recipients in the encrypted
// mode), tagged "nicht in der Kanalliste" when the server does not show them.
//
// A category or channel that not every member sees carries a lock. What I do
// not see is simply not in the tree: the server never sent it. With
// MANAGE_CHANNELS the menus offer "Sichtbarkeit".
//
// The tree only ever renders the server's state: a move or rename sends a
// request and waits for the server's event; nothing is reordered locally.

import { countAria, countLabel } from "../lib/notify";
import { memberActions, moveTargets } from "../lib/moderation";
import { useEffect, useRef, useState, type DragEvent, type MouseEvent as ReactMouseEvent } from "react";
import {
  E2E_MARK_TIP,
  SERVER_MUTED_TAG,
  UNLISTED_TAG,
  blockItem,
  channelOccupants,
  commanderItems,
  dropTarget,
  encryptionItem,
  occupantTags,
  shortId,
  type Category,
  type Channel,
  type ClientMsg,
  type DragItem,
  type Funk,
  type ServerMsg,
  type Snapshot,
  type AccessTarget,
  type TreeCategory,
} from "../lib/singularity";
import { AccessDialog, Lock, NewChannelDialog } from "./AccessDialog";
import { ChannelIcon, ErrorLine, Menu, Modal, NameDialog, asCode, useAlive, type MenuItem } from "./common";
import { VolumeDialog } from "./FunkBar";

type Request = (msg: ClientMsg) => Promise<ServerMsg>;

type Dialog =
  | { k: "new-category" }
  | { k: "new-channel"; category: Category }
  | { k: "rename-category"; category: Category }
  | { k: "rename-channel"; channel: Channel }
  | { k: "delete"; item: DragItem; name: string }
  | { k: "access"; target: AccessTarget; name: string }
  | { k: "volume"; serverId: string; userId: string; name: string }
  | { k: "encryption-off"; channel: Channel };

/** Drop indicator: which row and which edge. */
interface Hover {
  kind: DragItem["kind"];
  id: string;
  after: boolean;
}

export function ChannelTree(props: {
  tree: TreeCategory[];
  /** A snapshot exists. Without one (never connected yet, stopped, a
   *  certificate change) nothing is known, so "no channels" is not said. */
  loaded: boolean;
  canManage: boolean;
  /** My permission bits, 0 while offline: the encryption-mode item in a voice
   *  channel's menu needs MANAGE_VOICE_ENCRYPTION, not MANAGE_CHANNELS. */
  perms: number;
  selected: string | null;
  onSelect(channelId: string): void;
  /** Channels with messages I have not read here. */
  unread: Set<string>;
  /** My unread mentions by channel, as they are shown (muted ones are
   *  not in it). */
  mentions: Record<string, number>;
  /** Occupants of the voice channels come from here. */
  snapshot: Snapshot | null;
  /** My voice session if it is on this server. */
  funk: Funk | null;
  /** I am sending right now (into the channel or as a whisper). */
  sending: boolean;
  /** Peers of that session the server does not list in its channel (no grace). */
  unlisted: string[];
  /** A click on a voice row. */
  onVoice(channelId: string): void;
  /** My user id (my own occupant line has no volume). */
  me: string;
  /** Per-person volume in my voice channel, percent 0..=200. */
  onPeerVolume(userId: string, percent: number): void;
  /** Take / give up / appoint / remove the commander status. Rejects with
   *  the server's code. */
  onCommander(userId: string, on: boolean): Promise<void>;
  /** Block or allow a member's direct whisper to me. */
  onBlock(userId: string, on: boolean): Promise<void>;
  /** Given while there are rules to read: the fixed row above the channels. */
  onRules?(): void;
  /** A version of the rules waits for my consent: the rules row says "neu". */
  rulesDue?: boolean;
  request: Request;
}) {
  const { tree, canManage, perms, selected, request, funk } = props;
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [menu, setMenu] = useState<{
    at: { x: number; y: number };
    items: MenuItem[];
    label: string;
    anchor: HTMLElement | null;
  } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [hover, setHover] = useState<Hover | null>(null);
  const dragged = useRef<DragItem | null>(null);
  // A member dragged out of a voice channel, to be dropped on another one.
  const draggedMember = useRef<string | null>(null);
  const [memberOver, setMemberOver] = useState<string | null>(null);
  const alive = useAlive();

  // A menu was built from the tree and rights it was opened with: once either
  // changes (the parent memoises `tree` per snapshot), its entries may be
  // stale, so close it.
  useEffect(() => setMenu(null), [tree, canManage, perms]);
  // Drag state never outlives the tree.
  useEffect(
    () => () => {
      dragged.current = null;
    },
    [],
  );
  const endDrag = () => {
    dragged.current = null;
    draggedMember.current = null;
    setHover(null);
    setMemberOver(null);
  };

  /** Fire-and-report for menu and drop actions; the tree follows the event. */
  const send = (msg: ClientMsg) => {
    setErr(null);
    request(msg).catch((e) => {
      if (alive.current) setErr(asCode(e));
    });
  };

  // ------------------------------------------------------------------ menus

  const categoryItems = (t: TreeCategory, i: number): MenuItem[] => {
    const c = t.category;
    const items: MenuItem[] = [
      { label: "Kanal anlegen", onSelect: () => setDialog({ k: "new-channel", category: c }) },
      { label: "Umbenennen", onSelect: () => setDialog({ k: "rename-category", category: c }) },
      { label: "Sichtbarkeit", onSelect: () => setDialog({ k: "access", target: { kind: "category", id: c.id }, name: c.name }) },
    ];
    if (i > 0) items.push({ label: "Nach oben", onSelect: () => send({ t: "move_category", id: c.id, position: i - 1 }) });
    if (i < tree.length - 1) items.push({ label: "Nach unten", onSelect: () => send({ t: "move_category", id: c.id, position: i + 1 }) });
    items.push({ label: "Löschen", danger: true, onSelect: () => setDialog({ k: "delete", item: { kind: "category", id: c.id }, name: c.name }) });
    return items;
  };

  const channelItems = (ci: number, ch: Channel, j: number): MenuItem[] => {
    const own = tree[ci].channels;
    const items: MenuItem[] = [
      { label: "Umbenennen", onSelect: () => setDialog({ k: "rename-channel", channel: ch }) },
      { label: "Sichtbarkeit", onSelect: () => setDialog({ k: "access", target: { kind: "channel", id: ch.id }, name: ch.name }) },
    ];
    // Up and down stay inside the category; at its edge they cross into the
    // neighbouring one, so every place is reachable without dragging.
    if (j > 0) {
      items.push({ label: "Nach oben", onSelect: () => send({ t: "move_channel", id: ch.id, category_id: ch.category_id, position: j - 1 }) });
    } else if (ci > 0) {
      const prev = tree[ci - 1];
      items.push({
        label: "Nach oben",
        onSelect: () => send({ t: "move_channel", id: ch.id, category_id: prev.category.id, position: prev.channels.length }),
      });
    }
    if (j < own.length - 1) {
      items.push({ label: "Nach unten", onSelect: () => send({ t: "move_channel", id: ch.id, category_id: ch.category_id, position: j + 1 }) });
    } else if (ci < tree.length - 1) {
      const next = tree[ci + 1];
      items.push({ label: "Nach unten", onSelect: () => send({ t: "move_channel", id: ch.id, category_id: next.category.id, position: 0 }) });
    }
    items.push({ label: "Löschen", danger: true, onSelect: () => setDialog({ k: "delete", item: { kind: "channel", id: ch.id }, name: ch.name }) });
    return items;
  };

  /** Everything a channel row offers: the encryption mode (with its own
   *  right, so also for members who cannot manage channels), then the
   *  management entries. */
  const rowItems = (ci: number, ch: Channel, j: number): MenuItem[] => {
    const items: MenuItem[] = [];
    const enc = encryptionItem(perms, ch);
    if (enc) {
      // Switching off lets the server listen in: asked first. On is not.
      items.push({
        label: enc.label,
        checked: enc.checked,
        onSelect: () =>
          enc.on ? send({ t: "set_voice_encryption", channel_id: ch.id, on: true }) : setDialog({ k: "encryption-off", channel: ch }),
      });
    }
    if (canManage) items.push(...channelItems(ci, ch, j));
    return items;
  };

  /** The ⋯ button toggles: pressing it while its own menu is open closes it. */
  const toggleMenu = (e: ReactMouseEvent<HTMLElement>, items: () => MenuItem[], label: string) => {
    const anchor = e.currentTarget;
    if (menu && menu.anchor === anchor) {
      setMenu(null);
      return;
    }
    const r = anchor.getBoundingClientRect();
    setMenu({ at: { x: r.left, y: r.bottom + 2 }, items: items(), label, anchor });
  };
  const onContext = (e: ReactMouseEvent, items: () => MenuItem[], label: string) => {
    const list = items();
    if (list.length === 0) return;
    e.preventDefault();
    setMenu({ at: { x: e.clientX, y: e.clientY }, items: list, label, anchor: null });
  };

  // ---------------------------------------------------------- drag and drop

  const dragProps = (item: DragItem) =>
    canManage
      ? {
          draggable: true,
          onDragStart: (e: DragEvent) => {
            dragged.current = item;
            e.dataTransfer.effectAllowed = "move";
            e.dataTransfer.setData("text/plain", "");
            setErr(null);
          },
          onDragEnd: endDrag,
          onDragOver: (e: DragEvent<HTMLElement>) => {
            const d = dragged.current;
            if (!d) return;
            const r = e.currentTarget.getBoundingClientRect();
            const after = e.clientY > r.top + r.height / 2;
            if (!dropTarget(tree, d, item, after)) {
              if (hover) setHover(null);
              return;
            }
            e.preventDefault();
            e.dataTransfer.dropEffect = "move";
            if (!hover || hover.id !== item.id || hover.kind !== item.kind || hover.after !== after) {
              setHover({ kind: item.kind, id: item.id, after });
            }
          },
          onDrop: (e: DragEvent<HTMLElement>) => {
            e.preventDefault();
            const d = dragged.current;
            dragged.current = null;
            setHover(null);
            // Only drags that started in this tree (the ref is set by our own
            // onDragStart, never by a foreign drag) and whose item still
            // exists in the current tree (dropTarget is null otherwise).
            if (!d) return;
            const r = e.currentTarget.getBoundingClientRect();
            const target = dropTarget(tree, d, item, e.clientY > r.top + r.height / 2);
            if (!target) return;
            if (d.kind === "category") send({ t: "move_category", id: d.id, position: target.position });
            else if (target.categoryId !== null) send({ t: "move_channel", id: d.id, category_id: target.categoryId, position: target.position });
          },
        }
      : {};

  /** Whether I may drag `userId` into another voice channel. */
  const mayMove = (userId: string) => props.snapshot !== null && memberActions(props.snapshot, props.me, userId).move;

  /** A channel row: takes a dragged member if it is a voice channel the
   *  member is not in; everything else is the structure drag above. */
  const rowDragProps = (ch: Channel) => {
    const base = dragProps({ kind: "channel", id: ch.id });
    const takes = () => {
      const u = draggedMember.current;
      if (!u || ch.kind !== "voice" || !props.snapshot) return null;
      return moveTargets(props.snapshot, u).some((t) => t.id === ch.id) ? u : null;
    };
    return {
      ...base,
      onDragOver: (e: DragEvent<HTMLElement>) => {
        if (draggedMember.current) {
          if (takes()) {
            e.preventDefault();
            e.dataTransfer.dropEffect = "move";
            if (memberOver !== ch.id) setMemberOver(ch.id);
          } else if (memberOver !== null) setMemberOver(null);
          return;
        }
        base.onDragOver?.(e);
      },
      onDrop: (e: DragEvent<HTMLElement>) => {
        if (draggedMember.current) {
          e.preventDefault();
          const u = takes();
          endDrag();
          if (u) send({ t: "voice_move", user_id: u, channel_id: ch.id });
          return;
        }
        base.onDrop?.(e);
      },
    };
  };

  const dropClass = (kind: DragItem["kind"], id: string) =>
    hover && hover.kind === kind && hover.id === id ? (hover.after ? " drop-after" : " drop-before") : "";

  // ---------------------------------------------------------------- dialogs

  let dialogEl: JSX.Element | null = null;
  const close = () => setDialog(null);
  if (dialog) {
    switch (dialog.k) {
      case "new-category":
        dialogEl = (
          <NameDialog
            title="Kategorie anlegen"
            label="Name"
            submitLabel="Anlegen"
            onSubmit={(name) => request({ t: "create_category", name })}
            onClose={close}
          />
        );
        break;
      case "new-channel":
        // Without a snapshot there is no tree, so no way to get here.
        dialogEl = props.snapshot && <NewChannelDialog snapshot={props.snapshot} category={dialog.category} request={request} onClose={close} />;
        break;
      case "access":
        dialogEl = props.snapshot && <AccessDialog snapshot={props.snapshot} target={dialog.target} name={dialog.name} request={request} onClose={close} />;
        break;
      case "rename-category": {
        const id = dialog.category.id;
        dialogEl = (
          <NameDialog
            title="Kategorie umbenennen"
            label="Name"
            initial={dialog.category.name}
            submitLabel="Umbenennen"
            onSubmit={(name) => request({ t: "rename_category", id, name })}
            onClose={close}
          />
        );
        break;
      }
      case "rename-channel": {
        const id = dialog.channel.id;
        dialogEl = (
          <NameDialog
            title="Kanal umbenennen"
            label="Name"
            initial={dialog.channel.name}
            submitLabel="Umbenennen"
            onSubmit={(name) => request({ t: "rename_channel", id, name })}
            onClose={close}
          />
        );
        break;
      }
      case "delete":
        dialogEl = <DeleteDialog item={dialog.item} name={dialog.name} request={request} onClose={close} />;
        break;
      case "volume":
        dialogEl = (
          <VolumeDialog serverId={dialog.serverId} userId={dialog.userId} name={dialog.name} onChange={props.onPeerVolume} onClose={close} />
        );
        break;
      case "encryption-off": {
        const ch = dialog.channel;
        dialogEl = (
          <Modal label="Verschlüsselten Modus ausschalten" onClose={close}>
            <h4>Verschlüsselten Modus ausschalten</h4>
            <div className="sg-s sg-s0">
              Verschlüsselten Modus für „<bdi>{ch.name}</bdi>“ ausschalten? Der Server kann den Kanal dann mithören.
            </div>
            <div className="sg-btnrow sg-gap">
              <button
                type="button"
                className="btn sm sg-danger"
                onClick={() => {
                  close();
                  send({ t: "set_voice_encryption", channel_id: ch.id, on: false });
                }}
              >
                Ausschalten
              </button>
              <button type="button" className="sg-link" autoFocus onClick={close}>
                Abbrechen
              </button>
            </div>
          </Modal>
        );
        break;
      }
    }
  }

  // ----------------------------------------------------------------- render

  return (
    <nav
      className="sg-tree"
      aria-label="Kanäle"
      onDragLeave={(e) => {
        // Left the tree as a whole (not just moved between its rows).
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) endDrag();
      }}
    >
      {props.onRules && (
        // Not a channel: no frame, a line under it, opens a dialog and is
        // never selected.
        <div className="sg-ch sg-rulesrow">
          <button type="button" className="sg-chbtn" aria-haspopup="dialog" onClick={props.onRules}>
            <span className="sg-chicon sg-rulesicon" aria-hidden="true">
              §
            </span>
            <span className="sg-chname">Regeln</span>
            {props.rulesDue && <span className="sg-rulesnew">neu</span>}
          </button>
        </div>
      )}
      {props.loaded && tree.length === 0 && <div className="sg-dim">Noch keine Kanäle.</div>}
      {tree.map((t, ci) => (
        <div key={t.category.id} className="sg-catblock">
          <div
            className={`sg-cat${dropClass("category", t.category.id)}`}
            {...dragProps({ kind: "category", id: t.category.id })}
            onContextMenu={(e) => onContext(e, () => (canManage ? categoryItems(t, ci) : []), t.category.name)}
          >
            <bdi className="sg-catname">{t.category.name}</bdi>
            {t.category.restricted && <Lock />}
            {canManage && (
              <>
                <button
                  type="button"
                  className="sg-ibtn"
                  title="Kanal anlegen"
                  aria-label="Kanal anlegen"
                  onClick={() => setDialog({ k: "new-channel", category: t.category })}
                >
                  +
                </button>
                <button
                  type="button"
                  className="sg-ibtn"
                  title="Mehr"
                  aria-label="Mehr"
                  aria-haspopup="menu"
                  onClick={(e) => toggleMenu(e, () => categoryItems(t, ci), t.category.name)}
                >
                  ⋯
                </button>
              </>
            )}
          </div>
          {t.channels.map((ch, j) => {
            const voice = ch.kind === "voice";
            const mf = voice && funk !== null && funk.channelId === ch.id ? funk : null;
            const occ = voice && props.snapshot ? channelOccupants(props.snapshot, ch.id, mf ? mf.peers : null) : [];
            const mine = mf !== null;
            const more = canManage || encryptionItem(perms, ch) !== null;
            const at = props.mentions[ch.id] ?? 0;
            return (
              <div
                key={ch.id}
                className={`sg-ch${voice ? " sg-voice" : ""}${ch.id === selected ? " sel" : ""}${mine ? " in" : ""}${dropClass("channel", ch.id)}${memberOver === ch.id ? " drop-into" : ""}`}
                {...rowDragProps(ch)}
                onContextMenu={(e) => onContext(e, () => rowItems(ci, ch, j), ch.name)}
              >
                <button
                  type="button"
                  className="sg-chbtn"
                  aria-current={voice ? mine : ch.id === selected}
                  onClick={() => (voice ? props.onVoice(ch.id) : props.onSelect(ch.id))}
                >
                  <ChannelIcon kind={ch.kind} />
                  {voice && ch.e2e && (
                    <span className="sg-kind sg-e2e" title={E2E_MARK_TIP}>
                      E2E
                    </span>
                  )}
                  <bdi className="sg-chname" title={ch.name}>{ch.name}</bdi>
                  {ch.restricted && <Lock />}
                  {!voice && props.unread.has(ch.id) && (
                    <span className="sg-kind sg-new" aria-label="Ungelesene Nachrichten">
                      NEU
                    </span>
                  )}
                  {!voice && at > 0 && (
                    <span className="sg-kind sg-atn" aria-label={countAria(at)} title={countAria(at)}>
                      @ {countLabel(at)}
                    </span>
                  )}
                  {occ.length > 0 && (
                    <span className="sg-count" aria-label={`${occ.length} im Kanal`}>
                      {occ.length}
                    </span>
                  )}
                </button>
                {voice && (
                  <button
                    type="button"
                    className={`sg-ibtn sg-chatbtn${ch.id === selected ? " on" : ""}`}
                    title="Chat dieses Funkkanals"
                    aria-label={`Chat von ${ch.name}${props.unread.has(ch.id) ? ", ungelesene Nachrichten" : ""}${at > 0 ? `, ${countAria(at)}` : ""}`}
                    aria-pressed={ch.id === selected}
                    onClick={() => props.onSelect(ch.id)}
                  >
                    Chat{props.unread.has(ch.id) ? " ●" : ""}
                    {at > 0 && <span className="sg-atn"> @ {countLabel(at)}</span>}
                  </button>
                )}
                {more && (
                  <button
                    type="button"
                    className="sg-ibtn"
                    title="Mehr"
                    aria-label="Mehr"
                    aria-haspopup="menu"
                    onClick={(e) => toggleMenu(e, () => rowItems(ci, ch, j), ch.name)}
                  >
                    ⋯
                  </button>
                )}
                {occ.length > 0 && (
                  <ul className="sg-occs" aria-label="Im Kanal">
                    {occ.map(({ userId, member, state }) => {
                      // Lit: a peer of my channel that is heard, someone whose
                      // whisper reaches me (wherever they sit), and I myself
                      // while I send.
                      const speaking =
                        (mf !== null && userId in mf.speaking) ||
                        (funk !== null && userId !== props.me && funk.whispers.some((w) => w.userId === userId && w.active)) ||
                        (mf !== null && userId === props.me && props.sending);
                      const keyMissing = mf !== null && userId in mf.keyMissing;
                      const unlisted = mf !== null && state === null && props.unlisted.includes(userId);
                      const label = member ? member.name : shortId(userId);
                      // What applies to this person: volume (my channel only),
                      // the commander entries my rights allow, and blocking
                      // its direct whisper.
                      const blocks = props.snapshot?.whisper_blocks ?? [];
                      const personItems = (): MenuItem[] => {
                        const items: MenuItem[] = [];
                        if (mf !== null && userId !== props.me) {
                          items.push({ label: "Lautstärke…", onSelect: () => setDialog({ k: "volume", serverId: mf.serverId, userId, name: label }) });
                        }
                        if (props.snapshot) {
                          for (const c of commanderItems(perms, props.me, userId, props.snapshot)) {
                            items.push({ label: c.label, onSelect: () => void props.onCommander(c.userId, c.on).catch((e) => setErr(asCode(e))) });
                          }
                        }
                        const b = blockItem(blocks, props.me, userId);
                        if (b) items.push({ label: b.label, onSelect: () => void props.onBlock(userId, b.on).catch((e) => setErr(asCode(e))) });
                        return items;
                      };
                      const vol = personItems().length > 0 ? personItems : null;
                      const blocked = blocks.includes(userId);
                      return (
                        <li
                          key={userId}
                          className={`sg-occ${speaking ? " spk" : ""}`}
                          draggable={mayMove(userId)}
                          title={mayMove(userId) ? "Ziehen, um in einen anderen Funkkanal zu verschieben" : undefined}
                          onDragStart={(e) => {
                            // Not the channel row around it.
                            e.stopPropagation();
                            if (!mayMove(userId)) return;
                            draggedMember.current = userId;
                            e.dataTransfer.effectAllowed = "move";
                            e.dataTransfer.setData("text/plain", "");
                            setErr(null);
                          }}
                          onDragEnd={endDrag}
                          onContextMenu={(e) => {
                            // A line nothing applies to falls through to the row menu.
                            if (!vol) return;
                            e.stopPropagation();
                            onContext(e, vol, label);
                          }}
                        >
                          <span className="sg-occmark" aria-hidden="true">
                            ▸
                          </span>
                          {member ? (
                            <bdi className="sg-occname">{member.name}</bdi>
                          ) : (
                            <span className="sg-occname sg-mono" title={userId}>
                              {shortId(userId)}
                            </span>
                          )}
                          {state?.commander && (
                            <span className="sg-cmd" title="Commander" aria-label="Commander">
                              ◆
                            </span>
                          )}
                          {speaking && (
                            <span className="sg-spk" title="spricht" aria-label="spricht">
                              ◉
                            </span>
                          )}
                          {blocked && <span className="sg-occtag">Flüstern blockiert</span>}
                          {occupantTags(state, keyMissing, unlisted).map((tag) => (
                            <span key={tag} className={`sg-occtag${tag === "Schlüssel fehlt" || tag === UNLISTED_TAG || tag === SERVER_MUTED_TAG ? " bad" : ""}`}>
                              {tag}
                            </span>
                          ))}
                          {vol && (
                            <button
                              type="button"
                              className="sg-ibtn sg-occmore"
                              title="Mehr"
                              aria-label="Mehr"
                              aria-haspopup="menu"
                              onClick={(e) => toggleMenu(e, vol, label)}
                            >
                              ⋯
                            </button>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                )}
              </div>
            );
          })}
        </div>
      ))}
      {canManage && (
        <button type="button" className="btn alt sm sg-addcat" onClick={() => setDialog({ k: "new-category" })}>
          + Kategorie
        </button>
      )}
      <ErrorLine code={err} />
      {menu && <Menu at={menu.at} items={menu.items} label={menu.label} anchor={menu.anchor} onClose={() => setMenu(null)} />}
      {dialogEl}
    </nav>
  );
}

/** Confirmation for deleting a category or channel. `not-empty` and every
 *  other refusal stay in the dialog. Focus starts on "Abbrechen". */
function DeleteDialog(props: { item: DragItem; name: string; request: Request; onClose(): void }) {
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  const what = props.item.kind === "category" ? "Kategorie" : "Kanal";
  const del = async () => {
    setErr(null);
    setWorking(true);
    try {
      await props.request(
        props.item.kind === "category" ? { t: "delete_category", id: props.item.id } : { t: "delete_channel", id: props.item.id },
      );
      if (alive.current) props.onClose();
    } catch (e) {
      if (!alive.current) return;
      setErr(asCode(e));
      setWorking(false);
    }
  };
  return (
    <Modal label={`${what} löschen`} onClose={props.onClose}>
      <h4>{what} löschen</h4>
      <div className="sg-s sg-s0">
        <b className="sg-name">
          <bdi>{props.name}</bdi>
        </b>{" "}
        wird für alle gelöscht.
      </div>
      <ErrorLine code={err} />
      <div className="sg-btnrow sg-gap">
        <button type="button" className="btn sm sg-danger" onClick={del} disabled={working}>
          {working ? "Bitte warten …" : "Löschen"}
        </button>
        <button type="button" className="sg-link" autoFocus onClick={props.onClose}>
          Abbrechen
        </button>
      </div>
    </Modal>
  );
}
