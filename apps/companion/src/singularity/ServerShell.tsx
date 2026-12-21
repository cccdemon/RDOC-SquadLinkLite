// Tab shell around the existing app while server mode is on: wordmark, then
// the tabs "Mesh", one per server (or "Entsperren" while the vault is locked),
// then "+". The Mesh tab is the unchanged app; it stays mounted (hidden) while
// another tab is open, so nothing in it resets, and it works in every vault
// state.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { errorText, tabMark, type ServerLink, type ServerView } from "../lib/singularity";
import { AddServerDialog } from "./AddServerDialog";
import { ConnNotice, UnsavedNotice } from "./ConnNotice";
import { VaultDialog } from "./VaultDialog";
import { asCode, type Call } from "./common";
import { useSingularity } from "./useSingularity";
import "./singularity.css";

const TAB_KEY = "sa.sgtab";
const MESH = "mesh";
const ADD = "add";
const UNLOCK = "unlock";

function storedTab(): string {
  try {
    return localStorage.getItem(TAB_KEY) || MESH;
  } catch {
    return MESH;
  }
}

/** Servers in the same order as the shell's `sg_state` (name, then id). */
function sortedViews(views: Record<string, ServerView>): ServerView[] {
  return Object.values(views).sort(
    (a, b) => a.server_name.localeCompare(b.server_name) || (a.server_id < b.server_id ? -1 : a.server_id > b.server_id ? 1 : 0),
  );
}

/** Placeholder body of a server tab. Task 12 replaces the centre with the real
 *  server view; the two notices on top stay. */
function ServerBody({ view, call }: { view: ServerView; call: Call }) {
  return (
    <div className="sg-empty">
      {!view.saved && (
        <UnsavedNotice
          exportSlot={null /* Task 12: export button (sg_export with this server's id) goes here */}
        />
      )}
      <ConnNotice view={view} call={call} />
      <div className="sg-emptyname">{view.server_name}</div>
      <div className="sg-mono sg-dim">{view.url}</div>
    </div>
  );
}

export function ServerShell(props: {
  mesh: ReactNode;
  pendingLink: ServerLink | null;
  onLinkConsumed(): void;
  /** A link notice from useServerMode (e.g. an invalid server link). */
  notice?: string | null;
  onNoticeDismissed?(): void;
}) {
  const sg = useSingularity(true);
  const { vault, vaultError, views, call, failure } = sg;

  const [tab, setTabState] = useState<string>(storedTab);
  const setTab = (t: string) => {
    setTabState(t);
    try {
      localStorage.setItem(TAB_KEY, t);
    } catch {
      /* ignore */
    }
  };

  // A subraum://s/… deep link: open "+" with the link filled in. The seq
  // remounts the dialog so a second link starts a fresh flow.
  const [prefill, setPrefill] = useState<{ link: ServerLink; seq: number } | null>(null);
  // A link while the feature is unavailable cannot be followed; say so here,
  // the mesh log line is not visible from every tab.
  const [linkNotice, setLinkNotice] = useState<string | null>(null);
  const { pendingLink, onLinkConsumed } = props;
  useEffect(() => {
    if (!pendingLink) return;
    if (failure) {
      setLinkNotice(errorText(failure));
    } else {
      setLinkNotice(null);
      setPrefill((p) => ({ link: pendingLink, seq: (p?.seq ?? 0) + 1 }));
      setTab(ADD);
    }
    onLinkConsumed();
  }, [pendingLink, onLinkConsumed, failure]);
  const notice = linkNotice ?? props.notice ?? null;
  const dismissNotice = () => {
    setLinkNotice(null);
    props.onNoticeDismissed?.();
  };

  // Remembered passphrase: unlock silently once. A failure falls back to the
  // "Entsperren" tab, which shows what went wrong (e.g. a damaged file).
  const [autoErr, setAutoErr] = useState<string | null>(null);
  const autoTried = useRef(false);
  useEffect(() => {
    if (!vault || autoTried.current) return;
    if (vault.exists && !vault.unlocked && vault.remembered) {
      autoTried.current = true;
      call("sg_vault_unlock", { passphrase: null, remember: true }).catch((e) => {
        const code = asCode(e);
        if (code !== "busy" && !code.startsWith("error:")) setAutoErr(code);
      });
    }
  }, [vault, call]);

  const servers = vault?.unlocked ? sortedViews(views) : [];
  const locked = !!vault && vault.exists && !vault.unlocked;

  // The tab actually shown; the stored one is kept so a server tab comes back
  // once the vault is unlocked and the views are seeded.
  let shown = MESH;
  if (!failure && vault) {
    if (tab === ADD) shown = ADD;
    else if (tab === UNLOCK) shown = locked ? UNLOCK : servers[0]?.server_id ?? MESH;
    else if (views[tab] && vault.unlocked) shown = tab;
  }
  const current = shown !== MESH && shown !== ADD && shown !== UNLOCK ? views[shown] : undefined;

  const tabButton = (id: string, label: ReactNode, mark?: string) => (
    <button
      key={id}
      type="button"
      role="tab"
      aria-selected={shown === id}
      className={`sg-tab${shown === id ? " on" : ""}`}
      onClick={() => setTab(id)}
    >
      {label}
      {mark ? <i className={mark === "…" ? "wait" : ""}>{mark}</i> : null}
    </button>
  );

  let body: ReactNode = null;
  if (shown === ADD && vault) {
    body = (
      <div className="sg-center">
        {vault.unlocked ? (
          <AddServerDialog
            key={prefill?.seq ?? 0}
            call={call}
            prefill={prefill?.link ?? null}
            onJoined={(id) => setTab(id)}
            onClose={() => setTab(MESH)}
          />
        ) : (
          <VaultDialog
            key={vault.exists ? `unlock:${autoErr ?? ""}` : "create"}
            mode={vault.exists ? "unlock" : "create"}
            status={vault}
            call={call}
            initialError={vault.exists ? autoErr : null}
            onDone={sg.refreshVault}
            onCancel={() => setTab(MESH)}
          />
        )}
      </div>
    );
  } else if (shown === UNLOCK && vault) {
    body = (
      <div className="sg-center">
        <VaultDialog
          key={autoErr ?? ""}
          mode="unlock"
          status={vault}
          call={call}
          initialError={autoErr}
          onDone={sg.refreshVault}
          onCancel={() => setTab(MESH)}
        />
      </div>
    );
  } else if (current) {
    body = <ServerBody view={current} call={call} />;
  }

  return (
    <div className="sg-shell">
      <div className="sg-head">
        <div className="brand sg-brand">
          sub<span>raum</span>
        </div>
        <div className="sg-tabs" role="tablist" aria-label="Server">
          {tabButton(MESH, "Mesh")}
          {failure ? (
            <span className="sg-unavail" role="status">
              {errorText(failure)}
            </span>
          ) : vaultError && !vault ? (
            <span className="sg-unavail" role="alert">
              {errorText(vaultError)}{" "}
              <button type="button" className="btn alt sm sg-retry" onClick={sg.refreshVault}>
                Erneut versuchen
              </button>
            </span>
          ) : vault ? (
            <>
              {locked
                ? tabButton(UNLOCK, "Entsperren")
                : servers.map((v) => tabButton(v.server_id, v.server_name, tabMark(v)))}
              {tabButton(ADD, "+")}
            </>
          ) : null}
        </div>
      </div>
      {notice && (
        <div className="sg-noticebar" role="status">
          <span>{notice}</span>
          <button type="button" className="sg-link" onClick={dismissNotice}>
            Schließen
          </button>
        </div>
      )}
      <div className="sg-body">
        <div className="sg-pane" hidden={shown !== MESH}>
          {props.mesh}
        </div>
        {body}
      </div>
    </div>
  );
}
