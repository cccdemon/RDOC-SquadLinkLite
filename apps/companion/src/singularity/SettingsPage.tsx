// "Servereinstellungen": the server's settings as one page over the width of
// the server area, in place of tree, text and member column. On the left the
// sections the member's rights allow (rows like the channel tree), on the
// right the open section. The sections are the existing dialogs, placed in
// the page through `InPage` (their `Modal` renders as a section there).
//
// Closing (✕, Escape) and switching sections ask first while a dialog of the
// open section holds unsaved input. The sections follow the live snapshot: a
// right that goes away takes its section with it.

import { useEffect, useRef, useState } from "react";
import { leaveStep, nextSection, pageDirty, settingsSections, SECTION_LABEL, type PageLeave, type SettingsSection } from "../lib/settings";
import { permsOf, type ClientMsg, type ServerMsg, type ServerView, type Snapshot } from "../lib/singularity";
import { InPage, Modal, NameDialog, type Call } from "./common";
import { ConnNotice } from "./ConnNotice";
import { InvitesDialog } from "./InvitesDialog";
import { AuditDialog, BansDialog, PasswordDialog, RolesDialog } from "./Moderation";
import { OnboardingDialog } from "./Onboarding";

type Request = (msg: ClientMsg) => Promise<ServerMsg>;
type Slot = { onDirty(dirty: boolean): void };

const NOOP = () => {};

/** One `InPage` value per dialog, kept for the page's life, and what each
 *  reported last: the flags of a section are OR-ed, so one dialog saving
 *  does not clear another's mark. */
function useDirtyFlags() {
  const [flags, setFlags] = useState<Record<string, boolean>>({});
  const slots = useRef(new Map<string, Slot>());
  const slot = (key: string): Slot => {
    let s = slots.current.get(key);
    if (!s) {
      s = { onDirty: (dirty) => setFlags((f) => ((f[key] ?? false) === dirty ? f : { ...f, [key]: dirty })) };
      slots.current.set(key, s);
    }
    return s;
  };
  return { dirty: pageDirty(flags), slot };
}

export function SettingsPage(props: {
  view: ServerView;
  snapshot: Snapshot;
  me: string;
  request: Request;
  call: Call;
  /** Moves on when something outside asks the page to close (the Funk bar's
   *  "Chat"); the page asks first if something is unsaved. */
  closeAsk?: number;
  onClose(): void;
}) {
  const { view, snapshot, me, request, call } = props;
  const perms = permsOf(snapshot, me);
  const sections = settingsSections(perms);
  const [chosen, setChosen] = useState<SettingsSection | null>(() => nextSection(null, perms));
  // Re-evaluated on every snapshot: a section whose right is gone is never
  // drawn again (the page itself is closed by the server view once none is left).
  const section = nextSection(chosen, perms);
  const { dirty, slot } = useDirtyFlags();
  const [asking, setAsking] = useState<PageLeave | null>(null);
  const nav = useRef<HTMLElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const online = view.conn.state === "online";
  const refocus = useRef(false);

  const go = (leave: PageLeave) => {
    setAsking(null);
    if (leave.kind === "close") props.onClose();
    else {
      // After the question the focus was on its button, which is gone.
      refocus.current = asking !== null;
      setChosen(leave.to);
      if (content.current) content.current.scrollTop = 0;
    }
  };
  const leave = (l: PageLeave) => {
    const step = leaveStep(l, section, dirty);
    if (step === "ask") setAsking(l);
    else if (step === "go") go(l);
  };
  const focusEntry = () => nav.current?.querySelector<HTMLButtonElement>('button[aria-current="page"]')?.focus();
  const stay = () => {
    setAsking(null);
    focusEntry();
  };
  const leaveRef = useRef(leave);
  leaveRef.current = leave;

  // Focus on the open section's entry when the page opens.
  useEffect(() => {
    focusEntry();
  }, []);
  useEffect(() => {
    if (!refocus.current) return;
    refocus.current = false;
    focusEntry();
  }, [section]);

  // Escape closes the page, but not while a dialog or menu lies over it:
  // that one closes itself (and has handled the key already).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (document.querySelector(".sg-modal, .sg-menu")) return;
      e.preventDefault();
      leaveRef.current({ kind: "close" });
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  const closeSeen = useRef(props.closeAsk);
  useEffect(() => {
    if (props.closeAsk === closeSeen.current) return;
    closeSeen.current = props.closeAsk;
    leaveRef.current({ kind: "close" });
  }, [props.closeAsk]);

  let body: JSX.Element | null = null;
  switch (section) {
    case "general":
      body = (
        <>
          <InPage.Provider value={slot("server-name")}>
            <NameDialog
              title="Servername"
              label="Servername"
              initial={view.server_name}
              submitLabel="Ändern"
              onSubmit={(name) => request({ t: "set_server_name", name })}
              onClose={NOOP}
            />
          </InPage.Provider>
          <InPage.Provider value={slot("password")}>
            <PasswordDialog snapshot={snapshot} request={request} onClose={NOOP} />
          </InPage.Provider>
        </>
      );
      break;
    case "onboarding":
      body = (
        <InPage.Provider value={slot("onboarding")}>
          <OnboardingDialog snapshot={snapshot} me={me} request={request} call={call} onClose={NOOP} />
        </InPage.Provider>
      );
      break;
    case "roles":
      body = (
        <InPage.Provider value={slot("roles")}>
          <RolesDialog snapshot={snapshot} me={me} request={request} onClose={NOOP} />
        </InPage.Provider>
      );
      break;
    case "invites":
      body = (
        <InPage.Provider value={slot("invites")}>
          <InvitesDialog view={view} request={request} onClose={NOOP} />
        </InPage.Provider>
      );
      break;
    case "bans":
      body = (
        <InPage.Provider value={slot("bans")}>
          <BansDialog request={request} onClose={NOOP} />
        </InPage.Provider>
      );
      break;
    case "audit":
      body = (
        <InPage.Provider value={slot("audit")}>
          <AuditDialog request={request} onClose={NOOP} />
        </InPage.Provider>
      );
      break;
    case null:
      break;
  }

  return (
    <div className="sg-settings">
      <div className="sg-sethead">
        <h2>Servereinstellungen</h2>
        <button type="button" className="sg-ibtn sg-setclose" title="Schließen (Esc)" aria-label="Servereinstellungen schließen" onClick={() => leave({ kind: "close" })}>
          ✕
        </button>
      </div>
      <div className="sg-setbody">
        <nav ref={nav} className="sg-setnav" aria-label="Abschnitte">
          {sections.map((s) => (
            <div key={s} className={`sg-ch${s === section ? " sel" : ""}`}>
              <button type="button" className="sg-chbtn" aria-current={s === section ? "page" : undefined} onClick={() => leave({ kind: "section", to: s })}>
                <span className="sg-chname">{SECTION_LABEL[s]}</span>
              </button>
            </div>
          ))}
        </nav>
        <div ref={content} className="sg-setcontent">
          <div className="sg-setinner">
            {!online && <ConnNotice view={view} call={call} />}
            {body}
          </div>
        </div>
      </div>
      {asking && (
        <Modal label="Änderungen verwerfen?" onClose={stay}>
          <h4>Änderungen verwerfen?</h4>
          <div className="sg-s sg-s0">In „{section ? SECTION_LABEL[section] : ""}“ ist etwas nicht gespeichert. Es geht verloren, wenn du weitergehst.</div>
          <div className="sg-btnrow sg-gap">
            <button type="button" className="btn sm sg-danger" onClick={() => go(asking)}>
              Verwerfen
            </button>
            <button type="button" className="sg-link" autoFocus onClick={stay}>
              Abbrechen
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}
