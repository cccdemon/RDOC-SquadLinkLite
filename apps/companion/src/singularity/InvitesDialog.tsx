// Invites of a server (MANAGE_INVITES): the list, revoking, and a new invite.
// The server returns a new invite's code exactly once (only its hash is
// stored), so the full link is shown right after creation and is gone when
// the dialog closes.

import { useEffect, useRef, useState, type FormEvent } from "react";
import { inviteLink, type ClientMsg, type Invite, type ServerMsg, type ServerView } from "../lib/singularity";
import { ErrorLine, Modal, asCode, useAlive, useInPage, useOnReconnect } from "./common";

type Request = (msg: ClientMsg) => Promise<ServerMsg>;

const MAX_HOURS = 8760;
const LINK_ONCE = "Der Einladungslink wird nur dieses eine Mal angezeigt. Wenn du weitergehst, ist er weg; die Einladung selbst bleibt gültig.";
const U32_MAX = 4294967295;

/** A reply of the wrong kind: shown as an error instead of being ignored. */
function unexpected(tag: string): string {
  return `error:unerwartete Antwort (${tag})`;
}

function when(secs: number): string {
  return new Date(secs * 1000).toLocaleString("de-DE", { dateStyle: "short", timeStyle: "short" });
}

function stateOf(inv: Invite, now: number): string {
  if (inv.revoked) return "widerrufen";
  if (inv.expires_at !== null && inv.expires_at <= now) return "abgelaufen";
  if (inv.max_uses !== null && inv.uses >= inv.max_uses) return "aufgebraucht";
  return "aktiv";
}

/** "" = not set; otherwise a whole number in [min, max], or undefined for any
 *  other input. */
function wholeIn(raw: string, min: number, max: number): number | null | undefined {
  const t = raw.trim();
  if (t === "") return null;
  if (!/^\d+$/.test(t)) return undefined;
  const n = Number(t);
  return n >= min && n <= max ? n : undefined;
}

export function InvitesDialog(props: { view: ServerView; request: Request; onClose(): void }) {
  const { view, request } = props;
  const inPage = useInPage();
  const alive = useAlive();
  const [invites, setInvites] = useState<Invite[] | null>(null);
  const [listErr, setListErr] = useState<string | null>(null);
  const [hours, setHours] = useState("");
  const [uses, setUses] = useState("");
  const [local, setLocal] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const [created, setCreated] = useState<{ link: string | null; code: string } | null>(null);
  const [copied, setCopied] = useState<boolean | null>(null);
  const linkRef = useRef<HTMLInputElement>(null);
  const [revoking, setRevoking] = useState<string | null>(null);
  // Revoking is asked once more, per invite.
  const [revokeAsk, setRevokeAsk] = useState<string | null>(null);

  // Latest load wins: an older, slower answer must not overwrite a newer one.
  const loadSeq = useRef(0);
  const load = async () => {
    const seq = ++loadSeq.current;
    setListErr(null);
    try {
      const r = await request({ t: "list_invites" });
      if (!alive.current || seq !== loadSeq.current) return;
      if (r.t === "invites") setInvites([...r.invites].sort((a, b) => b.created_at - a.created_at));
      else setListErr(unexpected(r.t));
    } catch (e) {
      if (alive.current && seq === loadSeq.current) setListErr(asCode(e));
    }
  };
  useEffect(() => {
    void load(); // once per opening
  }, []);
  useOnReconnect(() => void load());

  const create = async (e: FormEvent) => {
    e.preventDefault();
    if (working) return;
    setLocal(null);
    setErr(null);
    const h = wholeIn(hours, 1, MAX_HOURS);
    if (h === undefined) {
      setLocal(`Gültig (Stunden): eine ganze Zahl von 1 bis ${MAX_HOURS}, oder leer für unbegrenzt.`);
      return;
    }
    const u = wholeIn(uses, 1, U32_MAX);
    if (u === undefined) {
      setLocal("Max. Nutzungen: eine ganze Zahl ab 1, oder leer für unbegrenzt.");
      return;
    }
    setWorking(true);
    try {
      const r = await request({ t: "create_invite", expires_in_secs: h === null ? null : h * 3600, max_uses: u });
      if (!alive.current) return;
      setWorking(false);
      if (r.t === "invite_created") {
        setCreated({ link: inviteLink(view.url, r.code, view.cert_sha256), code: r.code });
        setCopied(null);
        setHours("");
        setUses("");
        void load();
      } else {
        setErr(unexpected(r.t));
      }
    } catch (e2) {
      if (!alive.current) return;
      setWorking(false);
      setErr(asCode(e2));
    }
  };

  const revoke = async (id: string) => {
    if (revoking !== null) return; // one at a time, no double clicks
    setErr(null);
    setRevoking(id);
    try {
      await request({ t: "revoke_invite", id });
      if (alive.current) {
        setRevokeAsk(null);
        void load();
      }
    } catch (e) {
      if (alive.current) setErr(asCode(e));
    } finally {
      if (alive.current) setRevoking(null);
    }
  };

  const copy = async () => {
    if (!created?.link) return;
    try {
      if (!navigator.clipboard) throw new Error("no clipboard");
      await navigator.clipboard.writeText(created.link);
      if (alive.current) setCopied(true);
    } catch {
      if (!alive.current) return;
      // No clipboard: leave the link selected for Ctrl+C.
      setCopied(false);
      linkRef.current?.focus();
      linkRef.current?.select();
    }
  };

  const now = Date.now() / 1000;

  return (
    // While the one-time link is on screen, only "Schließen" closes the dialog.
    <Modal label="Einladungen" onClose={props.onClose} dismissable={created === null} pendingNote={LINK_ONCE}>
      <h4>Einladungen</h4>
      {created && (
        <div className="sg-created">
          <label htmlFor="sg-inv-link">Neue Einladung</label>
          {created.link ? (
            <>
              <input id="sg-inv-link" ref={linkRef} className="mono" readOnly value={created.link} onFocus={(e) => e.currentTarget.select()} />
              <div className="sg-btnrow">
                <button type="button" className="btn alt sm" onClick={copy}>
                  Kopieren
                </button>
                {copied === true && <span className="sg-dim">Kopiert.</span>}
                {copied === false && <span className="sg-dim">Kopieren ging nicht. Der Link ist markiert: Strg+C.</span>}
              </div>
            </>
          ) : (
            <>
              <input id="sg-inv-link" ref={linkRef} className="mono" readOnly value={created.code} />
              <div className="err sg-err" role="alert">
                Aus der Serveradresse ließ sich kein Link bauen. Das ist der Einladungscode.
              </div>
            </>
          )}
          <div className="sg-notice warn">Kopiere den Link jetzt: Er wird nur dieses eine Mal angezeigt.</div>
          {/* On the settings page nothing closes the dialog: this puts the
              link away, so leaving the page no longer asks. */}
          {inPage && (
            <div className="sg-btnrow sg-gap">
              <button type="button" className="sg-link" onClick={() => setCreated(null)}>
                Link ausblenden
              </button>
            </div>
          )}
        </div>
      )}

      <form onSubmit={create}>
        <div className="sg-invform">
          <div>
            <label htmlFor="sg-inv-hours">
              Gültig (Stunden) <span className="sg-opt">optional</span>
            </label>
            <input id="sg-inv-hours" inputMode="numeric" autoComplete="off" value={hours} onChange={(e) => setHours(e.target.value)} />
          </div>
          <div>
            <label htmlFor="sg-inv-uses">
              Max. Nutzungen <span className="sg-opt">optional</span>
            </label>
            <input id="sg-inv-uses" inputMode="numeric" autoComplete="off" value={uses} onChange={(e) => setUses(e.target.value)} />
          </div>
        </div>
        {local && (
          <div className="err sg-err" role="alert">
            {local}
          </div>
        )}
        <ErrorLine code={err} />
        <button className="btn primary sg-wide sg-due" type="submit" disabled={working}>
          {working ? "Bitte warten …" : "Neue Einladung"}
        </button>
      </form>

      <div className="hsec">Bestehende Einladungen</div>
      {listErr ? (
        <div className="sg-loaderr">
          <ErrorLine code={listErr} />
          <button type="button" className="btn alt sm" onClick={() => void load()}>
            Erneut laden
          </button>
        </div>
      ) : (
        invites === null && <div className="sg-dim">Lade …</div>
      )}
      {invites !== null && invites.length === 0 && <div className="sg-dim">Keine Einladungen.</div>}
      {invites !== null && invites.length > 0 && (
        <div className="sg-invlist">
          {invites.map((inv) => {
            const st = stateOf(inv, now);
            return (
              <div key={inv.id} className={`sg-inv${st === "aktiv" ? "" : " off"}`}>
                <div className="sg-invmeta">
                  <span>Erstellt {when(inv.created_at)}</span>
                  <span>{inv.expires_at === null ? "läuft nicht ab" : `bis ${when(inv.expires_at)}`}</span>
                  <span>
                    {inv.uses} / {inv.max_uses === null ? "∞" : inv.max_uses} genutzt
                  </span>
                </div>
                <span className="sg-invstate">{st}</span>
                {st === "aktiv" && revokeAsk !== inv.id && (
                  <button type="button" className="sg-link sg-danger" onClick={() => setRevokeAsk(inv.id)} disabled={revoking !== null}>
                    Widerrufen
                  </button>
                )}
                {st === "aktiv" && revokeAsk === inv.id && (
                  <span className="sg-btnrow">
                    <button type="button" className="btn sm sg-danger" onClick={() => void revoke(inv.id)} disabled={revoking !== null}>
                      Wirklich widerrufen
                    </button>
                    <button type="button" className="sg-link" autoFocus onClick={() => setRevokeAsk(null)}>
                      Abbrechen
                    </button>
                  </span>
                )}
              </div>
            );
          })}
        </div>
      )}
      {!inPage && (
        <div className="sg-row">
          <button type="button" className="sg-link" onClick={props.onClose}>
            Schließen
          </button>
        </div>
      )}
    </Modal>
  );
}
