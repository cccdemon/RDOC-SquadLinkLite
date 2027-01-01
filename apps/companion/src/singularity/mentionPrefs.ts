// The mention switches live in localStorage (`lib/notify.ts` names the
// keys). This is the one place that writes them, so that every view that
// shows a count (the tabs, the tree, the history) redraws when one flips.

import { useSyncExternalStore } from "react";
import { loadMentionPrefs, type MentionPrefs } from "../lib/notify";
import { loadJoinPrefs, type JoinPrefs } from "../lib/joincue";

let version = 0;
const listeners = new Set<() => void>();

function subscribe(f: () => void): () => void {
  listeners.add(f);
  return () => listeners.delete(f);
}

/** Redraws the caller whenever a switch was set here. */
export function useMentionSwitches(): number {
  return useSyncExternalStore(subscribe, () => version);
}

export function readMentionPrefs(serverId: string): MentionPrefs {
  return loadMentionPrefs((k) => localStorage.getItem(k), serverId);
}

export function readJoinPrefs(): JoinPrefs {
  return loadJoinPrefs((k) => localStorage.getItem(k));
}

/** Stores a switch: `value` null removes the key (its default). */
export function setMentionSwitch(key: string, value: "0" | "1" | null): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    /* ignore */
  }
  version++;
  for (const f of listeners) f();
}
