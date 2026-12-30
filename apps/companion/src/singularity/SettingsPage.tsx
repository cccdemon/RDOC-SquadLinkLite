// "Servereinstellungen": the server's settings as one page over the width of
// the server area, in place of tree, text and member column. On the left the
// sections the member's rights allow (rows like the channel tree), on the
// right the open section. The sections are the existing dialogs, placed in
// the page through `InPage` (their `Modal` renders as a section there).
//
// Closing (✕, Escape), switching sections and switching to another tab
// (through `guard`) ask first while a dialog of the open section holds
// unsaved input or a one-time invite link. The sections follow the live snapshot: a
// right that goes away takes its section with it.

import { useEffect, useRef, useState } from "react";
import { leaveQuestion, leaveStep, nextSection, pageDirty, settingsSections, SECTION_LABEL, type DirtyMark, type PageLeave, type SettingsSection } from "../lib/settings";
import { permsOf, type ClientMsg, type ServerMsg, type ServerView, type Snapshot } from "../lib/singularity";
import { InPage, Modal, NameDialog, PageOnline, type Call, type PageSlot } from "./common";
import { ConnNotice } from "./ConnNotice";
import { InvitesDialog } from "./InvitesDialog";
import { AuditDialog, BansDialog, PasswordDialog, RolesDialog } from "./Moderation";
import { OnboardingDialog } from "./Onboarding";

type Request = (msg: ClientMsg) => Promise<ServerMsg>;

const NOOP = () => {};

/** One `InPage` value per dialog, kept for the page's life, and what each
 *  reported last: the flags of a section are OR-ed, so one dialog saving
 *  does not clear another's mark. */
function useDirtyFlags() {
  const [flags, setFlags] = useState<Record<string, DirtyMark>>({});
  const slots = useRef(new Map<string, PageSlot>());
  const slot = (key: string, sub = false): PageSlot => {
    let s = slots.current.get(key);
    if (!s) {
      s = {
        sub,
        onDirty: (dirty, note) => {
          const mark: DirtyMark = dirty ? (note ? { note } : true) : false;
          setFlags((f) => (JSON.stringify(f[key] ?? false) === JSON.stringify(mark) ? f : { ...f, [key]: mark }));
        },
      };
      slots.current.set(key, s);
    }
    return s;
  };
  return { flags, dirty: pageDirty(flags), slot };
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
  /** Hands the shell a way to ask before it shows another tab (null when
   *  the page goes): `ask(go)` runs `go` now, or after "Verwerfen". */
  guard?(ask: ((go: () => void) => void) | null): void;
  onClose(): void;
}) {
  const { view, snapshot, me, request, call } = props;
  const perms = permsOf(snapshot, me);
  const sections = settingsSections(perms);
  const [chosen, setChosen] = useState<SettingsSection | null>(() => nextSection(null, perms));
  // Re-evaluated on every snapshot: a section whose right is gone is never
  // drawn again (the page itself is closed by the server view once none is left).
  const section = nextSection(chosen, perms);
  const { flags, dirty, slot } = useDirtyFlags();
  const [asking, setAsking] = useState<PageLeave | null>(null);
  const nav = useRef<HTMLElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const online = view.conn.state === "online";
  const refocus = useRef(false);
  const root = useRef<HTMLDivElement>(null);
  // Moves on each time the connection comes back: the open lists load again.
  const [epoch, setEpoch] = useState(0);
  const wasOnline = useRef(online);
  useEffect(() => {
    if (online && !wasOnline.current) setEpoch((n) => n + 1);
    wasOnline.current = online;
  }, [online]);

  const go = (leave: PageLeave) => {
    setAsking(null);
    if (leave.kind === "close") props.onClose();
    else if (leave.kind === "away") leave.go();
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

  // Escape closes the page, but not while a dialog or menu lies over it
  // (that one closes itself and has handled the key already), the app's own
  // settings window included, and only for a key pressed in the page or with
  // the focus nowhere: Escape in the status line or a key capture is theirs.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (document.querySelector(".sg-modal, .sg-menu, .settings-overlay")) return;
      const t = e.target;
      if (!(t instanceof Node) || !(t === document.body || root.current?.contains(t))) return;
      e.preventDefault();
      leaveRef.current({ kind: "close" });
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  // The shell asks through this before another tab replaces the page.
  const guardRef = useRef(props.guard);
  guardRef.current = props.guard;
  useEffect(() => {
    const ask = (go: () => void) => leaveRef.current({ kind: "away", go });
    guardRef.current?.(ask);
    return () => guardRef.current?.(null);
  }, []);

  const closeSeen = useRef(props.closeAsk);
  useEffect(() => {
    if (props.closeAsk === closeSeen.current) return;
    closeSeen.current = props.closeAsk;
    leaveRef.current({ kind: "close" });
  }, [props.closeAsk]);

  const question = leaveQuestion(flags, section);

  let body: JSX.Element | null = null;
  switch (section) {
    case "general":
      body = (
        <section className="sg-page-sec sg-page-group" aria-label="Allgemein">
          <h3 className="sg-sech">Allgemein</h3>
          <InPage.Provider value={slot("server-name", true)}>
            <NameDialog
              title="Servername"
              label="Name"
              initial={view.server_name}
              submitLabel="Ändern"
              onSubmit={(name) => request({ t: "set_server_name", name })}
              onClose={NOOP}
            />
          </InPage.Provider>
          <InPage.Provider value={slot("password", true)}>
            <PasswordDialog snapshot={snapshot} request={request} onClose={NOOP} />
          </InPage.Provider>
        </section>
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
    <div ref={root} className="sg-settings">
      <div className="sg-sethead">
        <h2>
          Servereinstellungen <span className="sg-setsrv">· <bdi>{view.server_name}</bdi></span>
        </h2>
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
            <PageOnline.Provider value={epoch}>{body}</PageOnline.Provider>
          </div>
        </div>
      </div>
      {asking && (
        <Modal label={question.title} onClose={stay}>
          <h4>{question.title}</h4>
          <div className="sg-s sg-s0 sg-asktext">{question.text}</div>
          <div className="sg-btnrow sg-gap">
            <button type="button" className="btn sm sg-danger" onClick={() => go(asking)}>
              {question.discard}
            </button>
            <button type="button" className="btn alt sm" autoFocus onClick={stay}>
              {question.stay}
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}
