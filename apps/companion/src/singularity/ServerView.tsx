// Body of one server tab, after the approved mockup: status line, the channel
// tree on the left (250 px), the right pane, the encryption footer.
//
// Part 1 has no voice and no text yet: selecting a channel shows what it is
// and the member list; no channel can be joined. While the server is not
// online the right pane is replaced by the connection notice; the tree keeps
// the last known structure.

import { useState } from "react";
import {
  buildTree,
  kindLabel,
  permsOf,
  PERM,
  type ChannelKind,
  type ClientMsg,
  type ServerMsg,
  type ServerView as View,
  type VaultStatus,
} from "../lib/singularity";
import { ChannelTree } from "./ChannelTree";
import { ConnNotice, UnsavedNotice } from "./ConnNotice";
import { MemberList } from "./MemberList";
import { ExportDialog, ServerMenu } from "./ServerMenu";
import { ErrorLine, type Call } from "./common";

const COMING: Record<ChannelKind, string> = {
  voice: "Funk folgt mit dem nächsten Ausbauschritt.",
  text: "Text folgt in einem späteren Ausbauschritt.",
  forum: "Forum folgt in einem späteren Ausbauschritt.",
};

/** `wss://host:port/ws` -> `host:port` for the status line. */
function hostOf(url: string): string {
  return url.replace(/^wss?:\/\//, "").replace(/\/ws$/, "");
}

export function ServerView({ view, vault, call }: { view: View; vault: VaultStatus | null; call: Call }) {
  const [selected, setSelected] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);
  const [menuErr, setMenuErr] = useState<string | null>(null);

  const snap = view.snapshot;
  const me = snap?.members.find((m) => m.user_id === view.user_id);
  const perms = snap ? permsOf(snap, view.user_id) : 0;
  const tree = snap ? buildTree(snap) : [];
  const online = view.conn.state === "online";
  const request = (msg: ClientMsg) => call<ServerMsg>("sg_request", { serverId: view.server_id, msg });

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
          <b>{channel.name}</b>
          <span className="sg-mono sg-dim">
            {kindLabel(channel.kind)} · {category?.name ?? ""}
          </span>
        </div>
        <div className="sg-notice">{COMING[channel.kind]}</div>
        <MemberList snapshot={snap} me={view.user_id} />
      </>
    );
  } else {
    right = <MemberList snapshot={snap} me={view.user_id} />;
  }

  return (
    <div className="sg-view">
      <div className="sg-status">
        <span>
          Server <b>{hostOf(view.url)}</b>
        </span>
        <span>
          Online <b>{snap && online ? snap.members.filter((m) => m.online).length : "–"}</b>
        </span>
        <span>
          Ich <b>{me?.name ?? "…"}</b> · {me?.roles.includes("owner") ? "Besitzer" : "Mitglied"}
        </span>
        <span className="sg-statusend">
          <ServerMenu view={view} vault={vault} perms={perms} call={call} request={request} onError={setMenuErr} />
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
          canManage={online && (perms & PERM.MANAGE_CHANNELS) !== 0}
          selected={channel?.id ?? null}
          onSelect={(id) => {
            setMenuErr(null);
            setSelected((s) => (s === id ? null : id));
          }}
          request={request}
        />
        <div className="sg-right">{right}</div>
      </div>
      <div className="encfoot">
        Funk <b>Ende-zu-Ende verschlüsselt</b> · Text <b>für Serverbetreiber lesbar</b>
      </div>
      {exporting && <ExportDialog view={view} call={call} onClose={() => setExporting(false)} />}
    </div>
  );
}
