// The column to the right of an open channel: who has access to it, online
// members grouped under their highest role, offline members in a group of
// their own at the end (`lib/members.ts`).
//
// For a channel everyone sees, that is the member list and nothing is
// asked. For a restricted one the server says who sees it (`get_viewers`:
// it answers only to who sees the channel itself), and it is asked again
// when the server says the set changed, after a reconnect and when the
// channel changes. A compact row: lamp, name, and the badges that matter
// at a glance; the fingerprint is in the tooltip and the full row stays in
// the member list. The right click offers what the member list offers.

import { useEffect, useState } from "react";
import { LOCK_LABEL } from "../lib/access";
import { COLUMN_RESTRICTED_NOTE, COLUMN_TITLE, columnCount, columnGroups, columnMembers, needsViewers } from "../lib/members";
import { TRUST_BADGE, type Channel, type ClientMsg, type Confirmed, type ServerMsg, type Snapshot } from "../lib/singularity";
import { asCode } from "./common";
import { MEMBER_MENU_TIP, useMemberMenu } from "./MemberActions";

export function MemberColumn(props: {
  snapshot: Snapshot;
  me: string;
  channel: Channel;
  onBlock(userId: string, on: boolean): void;
  confirmed: Confirmed;
  onConfirm(userId: string, fingerprint: string | null): void;
  /** Sends a command to this server; absent while it is not online. */
  request?: (msg: ClientMsg) => Promise<ServerMsg>;
  online: boolean;
  /** Moves on when the server said that who sees this channel changed. */
  viewersRev: number;
  onClose(): void;
}) {
  const { snapshot, me, channel, request, online } = props;
  const actions = useMemberMenu({ snapshot, me, onBlock: props.onBlock, confirmed: props.confirmed, onConfirm: props.onConfirm, request });
  const restricted = needsViewers(channel);
  // The server's answer for this channel; null while it is not there.
  const [viewers, setViewers] = useState<{ channelId: string; users: string[] } | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const channelId = channel.id;
  const ask = request !== undefined && online && restricted;
  useEffect(() => {
    if (!ask || !request) return;
    let alive = true;
    setFailed(null);
    request({ t: "get_viewers", channel_id: channelId })
      .then((r) => {
        if (alive && r.t === "viewers" && r.channel_id === channelId) setViewers({ channelId, users: r.users });
      })
      .catch((e: unknown) => {
        if (alive) setFailed(asCode(e));
      });
    return () => {
      alive = false;
    };
    // `request` is a new function on every render; the ids say what is asked.
  }, [ask, channelId, props.viewersRev]);

  const members = columnMembers(snapshot, channel, viewers && viewers.channelId === channelId ? viewers.users : null);
  const inVoice = new Set(snapshot.voice.map((v) => v.user_id));
  const blocks = snapshot.whisper_blocks;
  return (
    <aside className="sg-col" aria-label={COLUMN_TITLE}>
      <div className="sg-colhead">
        <div className="hsec">
          {COLUMN_TITLE}
          {members && <span className="sg-dim">{columnCount(members)}</span>}
        </div>
        <button type="button" className="sg-link" onClick={props.onClose}>
          Ausblenden
        </button>
      </div>
      {actions.notice}
      {restricted && (
        <div className="sg-dim sg-colnote" title={LOCK_LABEL}>
          {COLUMN_RESTRICTED_NOTE}
        </div>
      )}
      {members === null &&
        // "not-found": the channel is gone or out of my sight; the tree
        // follows and this column closes with it.
        (failed !== null && failed !== "not-found" ? (
          <div className="sg-dim">Die Liste konnte nicht geladen werden.</div>
        ) : (
          <div className="sg-dim">{online ? "Lade …" : "Der Server ist nicht erreichbar."}</div>
        ))}
      {members !== null &&
        columnGroups(snapshot, members).map((g) => (
          <section key={g.key} className="sg-colgroup" aria-label={g.title}>
            <div className="sg-colttl">
              <bdi>{g.title}</bdi> <span className="sg-dim">{g.members.length}</span>
            </div>
            {g.members.map((m) => {
              const trust = actions.trust(m);
              const badge = TRUST_BADGE[trust];
              const fp = actions.fingerprint(m);
              return (
                <div
                  key={m.user_id}
                  className={`sg-colrow${m.online ? "" : " off"}`}
                  title={m.user_id === me ? `Fingerabdruck: ${fp}` : `Fingerabdruck: ${fp}\n${MEMBER_MENU_TIP}`}
                  onContextMenu={(e) => actions.onContext(m, e)}
                >
                  <span className={`talk${m.online ? " on" : ""}`} aria-label={m.online ? "Online" : "Offline"} />
                  <span className="sg-colname">
                    <bdi>{m.name}</bdi>
                    {m.user_id === me && <span className="me"> (ich)</span>}
                  </span>
                  {inVoice.has(m.user_id) && <span className="badge sg-vc">FUNK</span>}
                  {m.server_muted && (
                    <span className="badge sg-changed" title="Von einem Moderator stummgeschaltet: Der Server verwirft alles, was dieses Mitglied sendet.">
                      STUMM
                    </span>
                  )}
                  {blocks.includes(m.user_id) && (
                    <span className="badge sg-vc" title="Du hast das Flüstern dieses Mitglieds blockiert.">
                      BLOCKIERT
                    </span>
                  )}
                  {badge && <span className={`badge ${trust === "changed" ? "sg-changed" : "sg-role"}`}>{badge}</span>}
                </div>
              );
            })}
          </section>
        ))}
      {actions.overlays}
    </aside>
  );
}
