// The server-mode switch as App.tsx sees it: the persisted on/off flag
// (localStorage "sa.servermode", default off), whether this build supports it
// (`sg_supported`, the only sg_* command sent while the mode is off), and the
// routing of `subraum://s/…` deep links.

import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { parseServerLink, type ServerLink } from "../lib/singularity";

const KEY = "sa.servermode";
export const NEEDS_SERVER_MODE = "Dieser Link braucht den Server-Modus (Einstellungen → Server-Modus).";
export const BAD_SERVER_LINK = "Kein gültiger Einladungslink.";

/** A deep link meant for a Singularity server (`subraum://s/…`). */
export function isServerLinkText(raw: string): boolean {
  return /^subraum:\/\/s\//i.test(raw.trim());
}

export interface ServerMode {
  /** `sg_supported()` answered true; the switch is hidden otherwise. */
  supported: boolean;
  /** The stored switch position. */
  on: boolean;
  /** Render the shell: switched on and not known to be unsupported. */
  active: boolean;
  setOn(on: boolean): void;
  /** A server link waiting for the shell's "+" tab. */
  link: ServerLink | null;
  consumeLink(): void;
  /** A link notice for the shell too (the mesh log line is hidden while a
   *  server tab is open). */
  notice: string | null;
  dismissNotice(): void;
  /** Handles `raw` if it is a server link (true) — else the caller handles it. */
  route(raw: string): boolean;
}

export function useServerMode(notice: (text: string) => void): ServerMode {
  const [on, setOnState] = useState(() => {
    try {
      return localStorage.getItem(KEY) === "1";
    } catch {
      return false;
    }
  });
  // null = not answered yet; assume supported meanwhile so a desktop user with
  // the mode on does not see the window jump once the answer arrives.
  const [supported, setSupported] = useState<boolean | null>(null);
  const [link, setLink] = useState<ServerLink | null>(null);
  const [shellNotice, setShellNotice] = useState<string | null>(null);

  useEffect(() => {
    invoke<boolean>("sg_supported")
      .then((s) => setSupported(s === true))
      .catch(() => setSupported(false));
  }, []);

  const active = on && supported !== false;
  const activeRef = useRef(active);
  activeRef.current = active;
  const noticeRef = useRef(notice);
  noticeRef.current = notice;

  const setOn = useCallback((v: boolean) => {
    setOnState(v);
    try {
      localStorage.setItem(KEY, v ? "1" : "0");
    } catch {
      /* ignore */
    }
  }, []);

  const route = useCallback((raw: string): boolean => {
    if (!isServerLinkText(raw)) return false;
    if (!activeRef.current) {
      noticeRef.current(NEEDS_SERVER_MODE);
      return true;
    }
    const l = parseServerLink(raw);
    if (!l) {
      noticeRef.current(BAD_SERVER_LINK);
      setShellNotice(BAD_SERVER_LINK);
    } else {
      setShellNotice(null);
      setLink(l);
    }
    return true;
  }, []);

  const consumeLink = useCallback(() => setLink(null), []);
  const dismissNotice = useCallback(() => setShellNotice(null), []);

  return {
    supported: supported === true,
    on,
    active,
    setOn,
    link,
    consumeLink,
    notice: shellNotice,
    dismissNotice,
    route,
  };
}
