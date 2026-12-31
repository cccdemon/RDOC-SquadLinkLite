// Which app this build is. The beta is the same source, built with
// `vite build --mode beta` (`pnpm build:beta`, called by
// `src-tauri/tauri.beta.conf.json`); it offers server mode only.

export const BETA: boolean = import.meta.env.MODE === "beta";

export interface TabState {
  /** The vault's state is known. */
  ready: boolean;
  locked: boolean;
  /** The ids of the unlocked servers, in the order of their tabs. */
  servers: string[];
}

/** The tab to show when none is chosen, in an app without the "Mesh" tab:
 *  a server, else what is needed to get to one. "" = nothing to show yet. */
export function betaHome(s: TabState): "" | "unlock" | "add" | string {
  if (!s.ready) return "";
  if (s.locked) return "unlock";
  return s.servers[0] ?? "add";
}
