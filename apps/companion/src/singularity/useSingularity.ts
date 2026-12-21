// State hook for the Singularity server mode: listens on the shell's
// "singularity" event, folds it with `reduce`, and seeds the views from
// `sg_state` on mount and whenever the vault becomes unlocked.
//
// Only mounted while server mode is on (inside ServerShell), so with the mode
// off no sg_* command beyond `sg_supported` is ever sent.

import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { reduce, type ClientEvent, type ServerView, type VaultStatus, type Views } from "../lib/singularity";
import { asCode, type Call } from "./common";

export interface Singularity {
  /** null until the first `sg_vault_status` answer. */
  vault: VaultStatus | null;
  /** Error of the last `sg_vault_status` other than `unavailable`; cleared by
   *  `refreshVault` and by any vault event. */
  vaultError: string | null;
  views: Views;
  /** invoke wrapper; rejects with the shell's error string. */
  call: Call;
  /** `"unavailable"` when the feature could not start on this machine. */
  failure: string | null;
  /** Re-reads `sg_vault_status` (the shell also pushes "vault" events). */
  refreshVault(): void;
}

function toViews(list: ServerView[]): Views {
  const out: Views = {};
  for (const v of list) out[v.server_id] = v;
  return out;
}

export function useSingularity(enabled: boolean): Singularity {
  const [vault, setVault] = useState<VaultStatus | null>(null);
  const [vaultError, setVaultError] = useState<string | null>(null);
  const [views, setViews] = useState<Views>({});
  const [failure, setFailure] = useState<string | null>(null);

  const call = useCallback(<T,>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
    return invoke<T>(cmd, args).catch((e: unknown) => {
      const code = asCode(e);
      if (code === "unavailable") setFailure(code);
      throw code;
    });
  }, []) as Call;

  const refreshVault = useCallback(() => {
    setVaultError(null);
    call<VaultStatus>("sg_vault_status")
      .then((s) => {
        setVaultError(null);
        setVault(s);
      })
      .catch((e: unknown) => {
        // "unavailable" is recorded by call() as `failure`.
        const code = asCode(e);
        if (code !== "unavailable") setVaultError(code);
      });
  }, [call]);

  // Events that arrive while an sg_state answer is in flight are replayed on
  // top of it, so the seed never rolls a newer event back. Only the newest
  // seed may land: an older, slower answer is dropped (its events are in the
  // newer seed's buffer as well, since `seeding` points at the newest).
  const seeding = useRef<ClientEvent[] | null>(null);
  const seed = useCallback(() => {
    const buf: ClientEvent[] = [];
    seeding.current = buf;
    call<ServerView[]>("sg_state")
      .then((list) => {
        if (seeding.current !== buf) return; // superseded by a newer seed
        seeding.current = null;
        let v = toViews(list);
        for (const ev of buf) v = reduce(v, ev);
        setViews(v);
      })
      .catch(() => {
        if (seeding.current === buf) seeding.current = null;
      });
  }, [call]);

  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    const off = listen<ClientEvent>("singularity", (e) => {
      if (!alive) return;
      const ev = e.payload;
      if (ev.t === "vault") {
        setVaultError(null);
        setVault(ev.status);
        return;
      }
      seeding.current?.push(ev);
      setViews((v) => reduce(v, ev));
    });
    // Seed only once the listener is in place, so nothing falls in between.
    off.then(() => {
      if (!alive) return;
      refreshVault();
      seed();
    });
    return () => {
      alive = false;
      off.then((f) => f());
    };
  }, [enabled, refreshVault, seed]);

  // Re-seed when the vault flips to unlocked (the servers start then).
  const unlocked = vault?.unlocked === true;
  const wasUnlocked = useRef(unlocked);
  useEffect(() => {
    if (enabled && unlocked && !wasUnlocked.current) seed();
    wasUnlocked.current = unlocked;
  }, [enabled, unlocked, seed]);

  return { vault, vaultError, views, call, failure, refreshVault };
}
