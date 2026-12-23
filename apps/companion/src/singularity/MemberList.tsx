// Member list of a server: one bordered row per member with a presence lamp,
// the name, a role tag for owners and the identity fingerprint (the same one
// the member saw when joining, so two people can compare it out of band).
// Members standing in a voice channel carry its name. A right click on
// anyone but myself offers to block or allow that member's direct whisper.

import { useEffect, useRef, useState } from "react";
import { blockItem, fingerprintOf, type Member, type Snapshot } from "../lib/singularity";
import { Menu, type MenuItem } from "./common";

const NO_FP = "—";

function keyOf(m: Member): string {
  return `${m.sign_pub}|${m.kem_pub}`;
}

/** Fingerprints by key pair, computed once each. A pair that does not decode
 *  gets "—" instead of breaking the list. */
function useFingerprints(members: Member[]): Map<string, string> {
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

export function MemberList({ snapshot, me, onBlock }: { snapshot: Snapshot; me: string; onBlock(userId: string, on: boolean): void }) {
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
      {members.map((m) => (
        <div
          key={m.user_id}
          className={`peer sg-member${m.online ? "" : " off"}`}
          onContextMenu={(e) => {
            const b = blockItem(blocks, me, m.user_id);
            if (!b) return;
            e.preventDefault();
            setMenu({ at: { x: e.clientX, y: e.clientY }, label: m.name, items: [{ label: b.label, onSelect: () => onBlock(m.user_id, b.on) }] });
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
          {m.roles.includes("owner") && <span className="badge sg-role">BESITZER</span>}
          {blocks.includes(m.user_id) && <span className="badge sg-vc">FLÜSTERN BLOCKIERT</span>}
          <span className="sg-mfp">{fps.get(keyOf(m)) || "…"}</span>
        </div>
      ))}
      {menu && <Menu at={menu.at} items={menu.items} label={menu.label} onClose={() => setMenu(null)} />}
    </div>
  );
}
