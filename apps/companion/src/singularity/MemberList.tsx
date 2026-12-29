// Member list of a server: one bordered row per member with a presence lamp,
// the name, a role tag for owners and the identity fingerprint (the same one
// the member saw when joining, so two people can compare it out of band).
// Members standing in a voice channel carry its name. Who waits for its
// admission stands in a group of its own at the end, marked "NEU". A right
// click on somebody else offers to block or allow that member's direct
// whisper and, for those who stand above the member, the moderation actions;
// the proof of consent is offered on my own row too (`MemberActions.tsx`,
// shared with the member column).

import { Fragment } from "react";
import { TRUST_BADGE, type ClientMsg, type Confirmed, type ServerMsg, type Snapshot } from "../lib/singularity";
import { topRole } from "../lib/moderation";
import { useMemberMenu } from "./MemberActions";

export { keyOf, useFingerprints } from "./MemberActions";

export function MemberList({
  snapshot,
  me,
  onBlock,
  confirmed,
  onConfirm,
  request,
}: {
  snapshot: Snapshot;
  me: string;
  onBlock(userId: string, on: boolean): void;
  /** The fingerprints I confirmed on this server (kept on this device). */
  confirmed: Confirmed;
  /** Confirms `fingerprint` for the member, or forgets it (`null`). */
  onConfirm(userId: string, fingerprint: string | null): void;
  /** Sends a command to this server; absent while it is not online. */
  request?: (msg: ClientMsg) => Promise<ServerMsg>;
}) {
  const actions = useMemberMenu({ snapshot, me, onBlock, confirmed, onConfirm, request });
  const blocks = snapshot.whisper_blocks;
  const members = [...snapshot.members].sort(
    (a, b) => Number(a.pending) - Number(b.pending) || Number(b.online) - Number(a.online) || a.name.localeCompare(b.name) || (a.user_id < b.user_id ? -1 : 1),
  );
  const firstWaiting = members.find((m) => m.pending)?.user_id;
  const online = members.filter((m) => m.online).length;
  // user_id -> name of the voice channel they stand in.
  const inVoice = new Map<string, string>();
  for (const v of snapshot.voice) {
    const ch = snapshot.channels.find((c) => c.id === v.channel_id);
    if (ch) inVoice.set(v.user_id, ch.name);
  }
  return (
    <div className="sg-members">
      <div className="hsec">
        Mitglieder <span className="sg-dim">{online} online · {members.length} gesamt</span>
      </div>
      {actions.notice}
      {members.map((m) => {
        // A waiting member's roles do not count yet: none is shown.
        const role = m.pending ? null : topRole(snapshot, m);
        const trust = actions.trust(m);
        const badge = TRUST_BADGE[trust];
        return (
          <Fragment key={m.user_id}>
            {m.user_id === firstWaiting && <div className="hsec">NEU</div>}
            <div className={`peer sg-member${m.online ? "" : " off"}`} title={actions.tip(m)} onContextMenu={(e) => actions.onContext(m, e)}>
              <span className={`talk${m.online ? " on" : ""}`} title={m.online ? "Online" : "Offline"} aria-label={m.online ? "Online" : "Offline"} />
              <span className="pname sg-mname">
                <bdi>{m.name}</bdi>
                {m.user_id === me && <span className="me"> (ich)</span>}
              </span>
              {inVoice.has(m.user_id) && (
                <span className="badge sg-vc">
                  FUNK <bdi>{inVoice.get(m.user_id)}</bdi>
                </span>
              )}
              {m.pending && (
                <span className="badge sg-changed" title="Wartet auf die Aufnahme">
                  NEU
                </span>
              )}
              {role && (
                <span className="badge sg-role">
                  <bdi>{role.name.toUpperCase()}</bdi>
                </span>
              )}
              {m.server_muted && (
                <span className="badge sg-changed" title="Von einem Moderator stummgeschaltet: Der Server verwirft alles, was dieses Mitglied sendet.">
                  STUMM (MODERATOR)
                </span>
              )}
              {blocks.includes(m.user_id) && <span className="badge sg-vc">FLÜSTERN BLOCKIERT</span>}
              {badge && <span className={`badge ${trust === "changed" ? "sg-changed" : "sg-role"}`}>{badge}</span>}
              <span className="sg-mfp">{actions.fingerprint(m)}</span>
            </div>
          </Fragment>
        );
      })}
      {actions.overlays}
    </div>
  );
}
