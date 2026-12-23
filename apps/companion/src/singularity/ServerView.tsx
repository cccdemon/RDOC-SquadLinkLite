// Body of one server tab, after the approved mockup: status line, the channel
// tree on the left (250 px), the right pane, the encryption footer.
//
// A click on a voice channel enters it (the shell runs that flow); text and
// forum do not exist yet, so selecting one shows what it is and the member
// list. While the server is not online the right pane is replaced by the
// connection notice; the tree keeps the last known structure.

import { useMemo, useState } from "react";
import {
  buildTree,
  encFooterText,
  funkInE2e,
  kindLabel,
  permsOf,
  PERM,
  type ChannelKind,
  type ClientMsg,
  type Funk,
  type ServerMsg,
  type ServerView as View,
  type VaultStatus,
  type Confirmed,
} from "../lib/singularity";
import { ChannelTree } from "./ChannelTree";
import { ConnNotice, UnsavedNotice } from "./ConnNotice";
import { MemberList } from "./MemberList";
import { ExportDialog, ServerMenu } from "./ServerMenu";
import { ErrorLine, type Call, asCode } from "./common";

const COMING: Record<Exclude<ChannelKind, "voice">, string> = {
  text: "Text folgt in einem späteren Ausbauschritt.",
  forum: "Forum folgt in einem späteren Ausbauschritt.",
};

/** `wss://host:port/ws` -> `host:port` for the status line. */
function hostOf(url: string): string {
  return url.replace(/^wss?:\/\//, "").replace(/\/ws$/, "");
}

export function ServerView({
  view,
  vault,
  call,
  funk,
  sending,
  unlisted,
  onVoice,
  onPeerVolume,
  confirmed,
  onConfirm,
  onSettings,
}: {
  view: View;
  vault: VaultStatus | null;
  call: Call;
  /** Opens the app's settings. */
  onSettings(): void;
  /** My voice session if it is on this server. */
  funk: Funk | null;
  /** I am sending right now. */
  sending: boolean;
  /** Peers of that session the server does not list in its channel (no grace). */
  unlisted: string[];
  onVoice(channelId: string): void;
  onPeerVolume(userId: string, percent: number): void;
  /** The fingerprints I confirmed on this server. */
  confirmed: Confirmed;
  onConfirm(userId: string, fingerprint: string | null): void;
}) {
  const [selected, setSelected] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);
  const [menuErr, setMenuErr] = useState<string | null>(null);

  const snap = view.snapshot;
  const me = snap?.members.find((m) => m.user_id === view.user_id);
  const perms = snap ? permsOf(snap, view.user_id) : 0;
  // Stable per structure: ChannelTree closes an open menu when `tree`
  // changes, and voice-state deltas (someone joins, mutes) keep the
  // categories and channels arrays, so they must not close it.
  const categories = snap?.categories;
  const channels = snap?.channels;
  const tree = useMemo(
    () => (categories && channels ? buildTree({ categories, channels }) : []),
    [categories, channels],
  );
  const online = view.conn.state === "online";
  const request = (msg: ClientMsg) => call<ServerMsg>("sg_request", { serverId: view.server_id, msg });
  const onBlock = (userId: string, on: boolean) =>
    call<void>("sg_whisper_block", { serverId: view.server_id, userId, on }).catch((e) => setMenuErr(asCode(e)));

  // A selection whose channel was deleted falls back to the member list.
  const channel = snap?.channels.find((c) => c.id === selected) ?? null;
  const category = channel ? snap?.categories.find((c) => c.id === channel.category_id) : undefined;

  let right: JSX.Element;
  if (!online) {
    right = <ConnNotice view={view} call={call} />;
  } else if (!snap) {
    right = <div className="sg-dim">Lade …</div>;
  } else if (channel) {
    right = (
      <>
        <div className="sg-ttl">
          <b>
            <bdi>{channel.name}</bdi>
          </b>
          <span className="sg-mono sg-dim">
            {kindLabel(channel.kind)} · <bdi>{category?.name ?? ""}</bdi>
          </span>
        </div>
        {channel.kind !== "voice" && <div className="sg-notice">{COMING[channel.kind]}</div>}
        <MemberList snapshot={snap} me={view.user_id} onBlock={onBlock} confirmed={confirmed} onConfirm={onConfirm} />
      </>
    );
  } else {
    right = <MemberList snapshot={snap} me={view.user_id} onBlock={onBlock} confirmed={confirmed} onConfirm={onConfirm} />;
  }

  return (
    <div className="sg-view">
      <div className="sg-status">
        <span>
          Server <b>
            <bdi>{hostOf(view.url)}</bdi>
          </b>
        </span>
        <span>
          Online <b>{snap && online ? snap.members.filter((m) => m.online).length : "–"}</b>
        </span>
        <span>
          {/* No role is guessed until the own member row is known. */}
          Ich <b>{me ? <bdi>{me.name}</bdi> : "…"}</b>
          {me && <> · {me.roles.includes("owner") ? "Besitzer" : "Mitglied"}</>}
        </span>
        <span className="sg-statusend">
          <ServerMenu view={view} vault={vault} perms={perms} call={call} request={request} onError={setMenuErr} onSettings={onSettings} />
        </span>
      </div>
      {(!view.saved || menuErr) && (
        <div className="sg-notices">
          {!view.saved && (
            <UnsavedNotice
              exportSlot={
                <button type="button" className="btn alt sm" onClick={() => setExporting(true)}>
                  Identität exportieren
                </button>
              }
            />
          )}
          <ErrorLine code={menuErr} />
        </div>
      )}
      <div className="sg-main">
        <ChannelTree
          tree={tree}
          loaded={snap !== null}
          canManage={online && (perms & PERM.MANAGE_CHANNELS) !== 0}
          perms={online ? perms : 0}
          selected={channel?.id ?? null}
          onSelect={(id) => {
            setMenuErr(null);
            setSelected((s) => (s === id ? null : id));
          }}
          snapshot={snap}
          funk={funk}
          sending={sending}
          unlisted={unlisted}
          onVoice={(id) => {
            setMenuErr(null);
            onVoice(id);
          }}
          me={view.user_id}
          onPeerVolume={onPeerVolume}
          onCommander={(userId, on) => call<void>("sg_voice_commander", { serverId: view.server_id, userId, on })}
          onBlock={(userId, on) => call<void>("sg_whisper_block", { serverId: view.server_id, userId, on })}

          request={request}
        />
        <div className="sg-right">{right}</div>
      </div>
      <div className="encfoot">{encFooterText(funkInE2e(funk, view.server_id))}</div>
      {exporting && <ExportDialog view={view} call={call} onClose={() => setExporting(false)} />}
    </div>
  );
}
