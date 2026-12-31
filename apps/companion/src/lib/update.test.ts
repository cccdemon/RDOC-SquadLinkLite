import { describe, expect, it } from "vitest";
import { NO_UPDATE, offerTitle, protoWarning, updateError, updateReducer, type Offer } from "./update";

const offer: Offer = { version: "0.5.0-beta.7", notes: "", needs_proto: null };

describe("update texts", () => {
  it("names the version, and the protocol only if it changes", () => {
    expect(offerTitle(offer)).toBe("Beta 0.5.0-beta.7 ist da.");
    expect(protoWarning(offer)).toBeNull();
    expect(protoWarning({ ...offer, needs_proto: 15 })).toBe(
      "Braucht Server mit Protokoll 15. Ältere Server erreichst du danach nicht mehr, bis sie aktualisiert sind.",
    );
  });
  it("has words for every code, also an unknown one", () => {
    expect(updateError("in-voice")).toContain("Erst den Funk verlassen");
    expect(updateError("whatever")).toContain("nicht geklappt");
    expect(updateError("whatever")).not.toContain("whatever");
  });
});

describe("updateReducer", () => {
  it("stays silent when the check at the start fails", () => {
    expect(updateReducer(NO_UPDATE, { t: "check-failed", manual: false })).toEqual(NO_UPDATE);
  });
  it("answers a check by hand in words", () => {
    const s = updateReducer(NO_UPDATE, { t: "check", manual: true });
    expect(s.checking).toBe(true);
    expect(updateReducer(s, { t: "checked", manual: true, offer: null })).toMatchObject({ checking: false, note: "Du hast die neueste Beta." });
    expect(updateReducer(s, { t: "check-failed", manual: true })).toMatchObject({ checking: false, note: "Keine Antwort. Bist du online?" });
  });
  it("keeps the bar away after 'Später' until asked by hand", () => {
    let s = updateReducer(NO_UPDATE, { t: "checked", manual: false, offer });
    s = updateReducer(s, { t: "later" });
    expect(updateReducer(s, { t: "checked", manual: false, offer }).hidden).toBe(true);
    expect(updateReducer(s, { t: "checked", manual: true, offer }).hidden).toBe(false);
  });
  it("shows the other version, and why, when the offer changed under the click", () => {
    const s = updateReducer(updateReducer({ ...NO_UPDATE, offer }, { t: "install" }), { t: "install-failed", code: "changed" });
    const next = { ...offer, version: "0.5.0-beta.8", needs_proto: 15 };
    expect(updateReducer(s, { t: "checked", manual: false, offer: next })).toMatchObject({ offer: next, percent: null, note: updateError("changed") });
  });
  it("does not lose a running download to a check or a second click", () => {
    let s = updateReducer({ ...NO_UPDATE, offer }, { t: "install" });
    s = updateReducer(s, { t: "progress", percent: 40 });
    expect(updateReducer(s, { t: "checked", manual: false, offer: null })).toMatchObject({ offer, percent: 40 });
    expect(updateReducer(s, { t: "install-failed", code: "busy" })).toEqual(s);
    expect(updateReducer(s, { t: "install-failed", code: "failed" }).percent).toBeNull();
  });
});
