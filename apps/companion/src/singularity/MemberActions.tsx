// What the member list and the member column share: the fingerprints, the
// right-click menu of a member (confirm the fingerprint, block its
// whisper, and for who stands above it the moderation actions) and the
// dialogs behind it. Both views offer exactly the same actions; each draws
// its own row. The server decides every one of them by right and rank;
// `memberActions` only keeps the menu from offering what would be refused.

import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { PERM, blockItem, fingerprintOf, permsOf, trustItem, trustOf, type ClientMsg, type Confirmed, type Member, type ServerMsg, type Snapshot, type Trust } from "../lib/singularity";
import { memberActions } from "../lib/moderation";
import { ErrorLine, Menu, asCode, useAlive, type MenuItem } from "./common";
import { ConsentDialog } from "./Onboarding";
import { MemberRolesDialog, MoveDialog, RemoveDialog, TransferOwnerDialog } from "./Moderation";

type ModAction = { kind: "roles" | "kick" | "ban" | "move" | "owner" | "consent"; userId: string };

const CONSENT_ITEM = "Zustimmung zu den Regeln";

export const NO_FP = "—";

const MEMBER_MENU_TIP = "Rechtsklick: Fingerabdruck bestätigen, Flüstern blockieren und, mit den Rechten dazu, moderieren";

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

export interface MemberMenu {
  /** The member's fingerprint as shown ("…" while it is computed, "—" if
   *  its keys do not decode). */
  fingerprint(m: Member): string;
  /** Whether I confirmed this member's fingerprint, and whether it still
   *  is the one I confirmed. */
  trust(m: Member): Trust;
  /** The tooltip of a member's row. */
  tip(m: Member): string | undefined;
  /** `onContextMenu` of a member's row. Nothing when there is nothing to
   *  offer (the browser's menu stays away in the app). */
  onContext(m: Member, e: ReactMouseEvent): void;
  /** Why the last action did not work; render it where it is seen. */
  notice: ReactNode;
  /** The open menu and the open dialog: render it once. */
  overlays: ReactNode;
}

export function useMemberMenu(props: {
  snapshot: Snapshot;
  me: string;
  onBlock(userId: string, on: boolean): void;
  /** The fingerprints I confirmed on this server (kept on this device). */
  confirmed: Confirmed;
  /** Confirms `fingerprint` for the member, or forgets it (`null`). */
  onConfirm(userId: string, fingerprint: string | null): void;
  /** Sends a command to this server; absent while it is not online. */
  request?: (msg: ClientMsg) => Promise<ServerMsg>;
}): MemberMenu {
  const { snapshot, me, onBlock, confirmed, onConfirm, request } = props;
  const [mod, setMod] = useState<ModAction | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const alive = useAlive();
  const fps = useFingerprints(snapshot.members);
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; items: MenuItem[]; label: string } | null>(null);
  const blocks = snapshot.whisper_blocks;
  const usableFp = (m: Member): string | null => {
    const fp = fps.get(keyOf(m)) || null;
    return fp !== null && fp !== NO_FP ? fp : null;
  };

  // The proof of consent: my own, and anyone's for who reads the log. Also
  // after the rules were switched off: the consents stay.
  const mayProof = (m: Member) => !!request && (m.user_id === me || (permsOf(snapshot, me) & PERM.VIEW_AUDIT) !== 0);

  const onContext = (m: Member, e: ReactMouseEvent) => {
    const usable = usableFp(m);
    const own = m.user_id === me;
    const items: MenuItem[] = own
      ? []
      : trustItem(trustOf(confirmed, m.user_id, usable))
          .filter((i) => !i.confirm || usable !== null)
          .map((i) => ({ label: i.label, onSelect: () => onConfirm(m.user_id, i.confirm ? usable : null) }));
    if (mayProof(m)) items.push({ label: CONSENT_ITEM, onSelect: () => setMod({ kind: "consent", userId: m.user_id }) });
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
  };

  // The member may have left while the dialog was open: then it closes.
  const target = mod ? snapshot.members.find((x) => x.user_id === mod.userId) : undefined;
  let dialog: ReactNode = null;
  if (mod && target && request) {
    const close = () => setMod(null);
    const fp = usableFp(target);
    switch (mod.kind) {
      case "roles":
        dialog = <MemberRolesDialog snapshot={snapshot} me={me} target={target} request={request} onClose={close} />;
        break;
      case "consent":
        dialog = <ConsentDialog userId={target.user_id} name={target.name} own={target.user_id === me} current={snapshot.onboarding.rules_version} request={request} onClose={close} />;
        break;
      case "move":
        dialog = <MoveDialog snapshot={snapshot} target={target} request={request} onClose={close} />;
        break;
      case "owner":
        dialog = <TransferOwnerDialog target={target} fingerprint={fp} request={request} onClose={close} />;
        break;
      case "kick":
      case "ban":
        dialog = <RemoveDialog target={target} fingerprint={fp} ban={mod.kind === "ban"} request={request} onClose={close} />;
        break;
    }
  }

  return {
    fingerprint: (m) => fps.get(keyOf(m)) || "…",
    trust: (m) => trustOf(confirmed, m.user_id, usableFp(m)),
    tip: (m) => (m.user_id !== me ? MEMBER_MENU_TIP : mayProof(m) ? `Rechtsklick: ${CONSENT_ITEM}` : undefined),
    onContext,
    notice: <ErrorLine code={err} />,
    overlays: (
      <>
        {menu && <Menu at={menu.at} items={menu.items} label={menu.label} onClose={() => setMenu(null)} />}
        {dialog}
      </>
    ),
  };
}
