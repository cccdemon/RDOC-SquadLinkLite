// Member list of a server: one bordered row per member with a presence lamp,
// the name, a role tag for owners and the identity fingerprint (the same one
// the member saw when joining, so two people can compare it out of band).
// Members standing in a voice channel carry its name. A right click on
// anyone but myself offers to block or allow that member's direct whisper
// and, for those who stand above the member, the moderation actions.

import { useEffect, useRef, useState } from "react";
import { TRUST_BADGE, blockItem, fingerprintOf, trustItem, trustOf, type ClientMsg, type Confirmed, type Member, type ServerMsg, type Snapshot } from "../lib/singularity";
import { memberActions, topRole } from "../lib/moderation";
import { ErrorLine, Menu, asCode, useAlive, type MenuItem } from "./common";
import { MemberRolesDialog, MoveDialog, RemoveDialog, TransferOwnerDialog } from "./Moderation";

type ModAction = { kind: "roles" | "kick" | "ban" | "move" | "owner"; userId: string };

const NO_FP = "—";

export function keyOf(m: Member): string {
  return `${m.sign_pub}|${m.kem_pub}`;
}

/** Fingerprints by key pair, computed once each. A pair that does not decode
 *  gets "—" instead of breaking the list. */
export function useFingerprints(members: Member[]): Map<string, string> {
  const cache = useRef(new Map<string, string>());
  const [, bump] = useState(0);
  // Mount-wide, not per run: a result that lands after the member list
  // changed still has to show.
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => {
    for (const m of members) {
      const k = keyOf(m);
      if (cache.current.has(k)) continue;
      cache.current.set(k, ""); // in flight
      // fingerprintOf may also throw synchronously-in-async (atob): both land
      // in the rejection.
      fingerprintOf(m.sign_pub, m.kem_pub)
        .catch(() => NO_FP)
        .then((fp) => {
          cache.current.set(k, fp);
          if (mounted.current) bump((n) => n + 1);
        });
    }
  }, [members]);
  return cache.current;
}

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
  const [mod, setMod] = useState<ModAction | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const alive = useAlive();
  const fps = useFingerprints(snapshot.members);
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; items: MenuItem[]; label: string } | null>(null);
  const blocks = snapshot.whisper_blocks;
  const members = [...snapshot.members].sort(
    (a, b) => Number(b.online) - Number(a.online) || a.name.localeCompare(b.name) || (a.user_id < b.user_id ? -1 : 1),
  );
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
      <ErrorLine code={err} />
      {members.map((m) => (
        <div
          key={m.user_id}
          className={`peer sg-member${m.online ? "" : " off"}`}
          title={m.user_id === me ? undefined : "Rechtsklick: Fingerabdruck bestätigen, Flüstern blockieren und, mit den Rechten dazu, moderieren"}
          onContextMenu={(e) => {
            if (m.user_id === me) return;
            const fp = fps.get(keyOf(m)) || null;
            const usable = fp !== null && fp !== NO_FP ? fp : null;
            const items: MenuItem[] = trustItem(trustOf(confirmed, m.user_id, usable))
              .filter((i) => !i.confirm || usable !== null)
              .map((i) => ({ label: i.label, onSelect: () => onConfirm(m.user_id, i.confirm ? usable : null) }));
            const b = blockItem(blocks, me, m.user_id);
            if (b) items.push({ label: b.label, onSelect: () => onBlock(m.user_id, b.on) });
            if (request) {
              const can = memberActions(snapshot, me, m.user_id);
              const ask = (kind: ModAction["kind"]) => () => setMod({ kind, userId: m.user_id });
              if (can.mute) {
                items.push({
                  label: can.muted ? "Stummschaltung aufheben" : "Stummschalten (für alle, bis es aufgehoben wird)",
                  onSelect: () => {
                    setErr(null);
                    request({ t: "voice_server_mute", user_id: m.user_id, on: !can.muted }).catch((e) => {
                      if (alive.current) setErr(asCode(e));
                    });
                  },
                });
              }
              if (can.move) items.push({ label: "In anderen Funkkanal verschieben", onSelect: ask("move") });
              if (can.roles) items.push({ label: "Rollen ändern", onSelect: ask("roles") });
              if (can.kick) items.push({ label: "Entfernen (Kick)", danger: true, onSelect: ask("kick") });
              if (can.ban) items.push({ label: "Bannen", danger: true, onSelect: ask("ban") });
              if (can.transferOwner) items.push({ label: "Besitz übertragen", danger: true, onSelect: ask("owner") });
            }
            if (items.length === 0) return;
            e.preventDefault();
            setMenu({ at: { x: e.clientX, y: e.clientY }, label: m.name, items });
          }}
        >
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
          {(() => {
            const r = topRole(snapshot, m);
            return r ? (
              <span className="badge sg-role">
                <bdi>{r.name.toUpperCase()}</bdi>
              </span>
            ) : null;
          })()}
          {m.server_muted && (
            <span className="badge sg-changed" title="Von einem Moderator stummgeschaltet: Der Server verwirft alles, was dieses Mitglied sendet.">
              STUMM (MODERATOR)
            </span>
          )}
          {blocks.includes(m.user_id) && <span className="badge sg-vc">FLÜSTERN BLOCKIERT</span>}
          {(() => {
            const fp = fps.get(keyOf(m)) || null;
            const t = trustOf(confirmed, m.user_id, fp !== null && fp !== NO_FP ? fp : null);
            const badge = TRUST_BADGE[t];
            return badge ? <span className={`badge ${t === "changed" ? "sg-changed" : "sg-role"}`}>{badge}</span> : null;
          })()}
          <span className="sg-mfp">{fps.get(keyOf(m)) || "…"}</span>
        </div>
      ))}
      {menu && <Menu at={menu.at} items={menu.items} label={menu.label} onClose={() => setMenu(null)} />}
      {(() => {
        // The member may have left while the dialog was open: then it closes.
        const target = mod ? snapshot.members.find((x) => x.user_id === mod.userId) : undefined;
        if (!mod || !target || !request) return null;
        const close = () => setMod(null);
        const fp = fps.get(keyOf(target)) || null;
        switch (mod.kind) {
          case "roles":
            return <MemberRolesDialog snapshot={snapshot} me={me} target={target} request={request} onClose={close} />;
          case "move":
            return <MoveDialog snapshot={snapshot} target={target} request={request} onClose={close} />;
          case "owner":
            return <TransferOwnerDialog target={target} fingerprint={fp !== NO_FP ? fp : null} request={request} onClose={close} />;
          case "kick":
          case "ban":
            return <RemoveDialog target={target} fingerprint={fp !== NO_FP ? fp : null} ban={mod.kind === "ban"} request={request} onClose={close} />;
        }
      })()}
    </div>
  );
}
