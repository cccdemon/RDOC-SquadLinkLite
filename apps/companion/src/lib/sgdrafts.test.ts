import { describe, expect, it } from "vitest";
import { DraftStore, emptyDraft, heldHandles, isEmptyDraft } from "./sgdrafts";
import type { PendingText } from "./sgtext";

const file = (handle: string, id: string | null = null) => ({ handle, name: handle, size: 1, id });
const pend = (nonce: string, state: "sending" | "failed", files = [] as ReturnType<typeof file>[]): PendingText => ({ nonce, channelId: "c", text: "x", replyTo: null, files, state, code: null });

describe("drafts", () => {
  it("keeps a record per server and channel", () => {
    const s = new DraftStore();
    expect(isEmptyDraft(s.get("a", "c"))).toBe(true);
    s.put("a", "c", { ...emptyDraft(), draft: "halb fertig" });
    s.put("b", "c", { ...emptyDraft(), draft: "anderer Server" });
    expect(s.get("a", "c").draft).toBe("halb fertig");
    expect(s.get("b", "c").draft).toBe("anderer Server");
    expect(s.get("a", "d").draft).toBe("");
    expect(s.channelsWithDrafts("a")).toEqual(["c"]);
    // An emptied record is gone.
    s.put("a", "c", emptyDraft());
    expect(s.channelsWithDrafts("a")).toEqual([]);
  });

  it("counts picks alone as nothing, files and failed messages as something", () => {
    expect(isEmptyDraft({ ...emptyDraft(), picks: [{ label: "@K", kind: "@", id: "u" }] })).toBe(true);
    expect(isEmptyDraft({ ...emptyDraft(), picked: [file("h1")] })).toBe(false);
    expect(isEmptyDraft({ ...emptyDraft(), pending: [pend("n", "failed")] })).toBe(false);
  });

  it("takes the report of a send whose view is gone", () => {
    const s = new DraftStore();
    s.put("a", "c", { ...emptyDraft(), pending: [pend("n1", "sending"), pend("n2", "sending")] });
    s.updatePending("a", "c", (ps) => ps.filter((p) => p.nonce !== "n1"));
    s.updatePending("a", "c", (ps) => ps.map((p) => ({ ...p, state: "failed", code: "timeout" })));
    expect(s.get("a", "c").pending.map((p) => [p.nonce, p.state, p.code])).toEqual([["n2", "failed", "timeout"]]);
    s.updatePending("a", "c", () => []);
    expect(s.channelsWithDrafts("a")).toEqual([]);
  });

  it("names the handles to release when a server goes", () => {
    const s = new DraftStore();
    const rec = { ...emptyDraft(), picked: [file("h1")], pending: [pend("n", "failed", [file("h2"), file("h3", "uploaded")]), pend("m", "sending", [file("h4")])] };
    expect(heldHandles(rec)).toEqual(["h1", "h2"]);
    s.put("a", "c", rec);
    s.put("ab", "c", { ...emptyDraft(), picked: [file("other")] });
    expect(s.dropServer("a")).toEqual(["h1", "h2"]);
    expect(s.channelsWithDrafts("a")).toEqual([]);
    expect(s.get("ab", "c").picked).toHaveLength(1);
  });
});
