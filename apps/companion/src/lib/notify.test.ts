import { describe, expect, it } from "vitest";
import {
  NOTIFY_KEY,
  RECENT_KEEP,
  SOUND_KEY,
  broadMuteKey,
  countAria,
  countLabel,
  loadMentionPrefs,
  mentionShown,
  mentionSignals,
  muteKey,
  notifyText,
  recentPut,
  recentText,
  shouldNotify,
  shownCount,
  tabCount,
  type MentionPrefs,
} from "./notify";
import type { Names } from "./mentions";

const U1 = "11111111-1111-4111-8111-111111111111";
const R1 = "55555555-5555-4555-8555-555555555555";
const names: Names = { user: (id) => (id === U1 ? "Kira" : null), channel: () => null, role: (id) => (id === R1 ? "Raidlead" : id === "moderator" ? "Moderator" : null) };
const on: MentionPrefs = { notify: true, sound: true, muted: false, broadMuted: false };
const head = (direct: number, broad: number, channel_id = "c") => ({ channel_id, direct, broad });

describe("switches", () => {
  it("defaults: device switches on, server switches off", () => {
    expect(loadMentionPrefs(() => null, "s")).toEqual(on);
  });

  it("reads each switch from its own key, per server", () => {
    const store: Record<string, string> = { [NOTIFY_KEY]: "0", [SOUND_KEY]: "0", [muteKey("s1")]: "1", [broadMuteKey("s2")]: "1" };
    const get = (k: string) => store[k] ?? null;
    expect(loadMentionPrefs(get, "s1")).toEqual({ notify: false, sound: false, muted: true, broadMuted: false });
    expect(loadMentionPrefs(get, "s2")).toEqual({ notify: false, sound: false, muted: false, broadMuted: true });
    expect(muteKey("s1")).not.toBe(broadMuteKey("s1"));
  });

  it("survives a storage that throws", () => {
    expect(
      loadMentionPrefs(() => {
        throw new Error("no storage");
      }, "s"),
    ).toEqual(on);
  });
});

describe("counts (D3: a muted kind is not counted)", () => {
  it("adds direct and broad, unless muted", () => {
    expect(shownCount(head(2, 3), on)).toBe(5);
    expect(shownCount(head(2, 3), { muted: false, broadMuted: true })).toBe(2);
    expect(shownCount(head(2, 3), { muted: true, broadMuted: false })).toBe(0);
    expect(shownCount(undefined, on)).toBe(0);
  });

  it("sums a server's channels for its tab", () => {
    const heads = [head(1, 0, "a"), head(0, 4, "b")];
    expect(tabCount(heads, on)).toBe(5);
    expect(tabCount(heads, { muted: false, broadMuted: true })).toBe(1);
    expect(tabCount(heads, { muted: true, broadMuted: true })).toBe(0);
    expect(tabCount([], on)).toBe(0);
  });

  it("labels a count", () => {
    expect(countLabel(0)).toBe("");
    expect(countLabel(3)).toBe("3");
    expect(countLabel(99)).toBe("99");
    expect(countLabel(100)).toBe("99+");
    expect(countAria(1)).toBe("1 ungelesene Erwähnung");
    expect(countAria(3)).toBe("3 ungelesene Erwähnungen");
    expect(countAria(250)).toBe("99+ ungelesene Erwähnungen");
  });

  it("takes the highlight away with the mute", () => {
    expect(mentionShown("direct", on)).toBe(true);
    expect(mentionShown("broad", on)).toBe(true);
    expect(mentionShown("direct", { muted: false, broadMuted: true })).toBe(true);
    expect(mentionShown("broad", { muted: false, broadMuted: true })).toBe(false);
    expect(mentionShown("direct", { muted: true, broadMuted: false })).toBe(false);
  });
});

describe("what tells me about a mention", () => {
  const ev = { channel_id: "c", broad: false };
  const away = { focused: false, shownChannel: "c" };

  it("everything while the window is not focused", () => {
    expect(mentionSignals(ev, on, away)).toEqual({ attention: true, toast: true, sound: true });
    expect(shouldNotify(ev, on, away)).toBe(true);
  });

  it("nothing for the channel I am reading", () => {
    expect(mentionSignals(ev, on, { focused: true, shownChannel: "c" })).toEqual({ attention: false, toast: false, sound: false });
    expect(shouldNotify(ev, on, { focused: true, shownChannel: "c" })).toBe(false);
  });

  it("only the sound while I am in another channel of the focused window", () => {
    expect(mentionSignals(ev, on, { focused: true, shownChannel: "other" })).toEqual({ attention: false, toast: false, sound: true });
    expect(mentionSignals(ev, on, { focused: true, shownChannel: null })).toEqual({ attention: false, toast: false, sound: true });
  });

  it("follows the device switches one by one", () => {
    expect(mentionSignals(ev, { ...on, notify: false }, away)).toEqual({ attention: true, toast: false, sound: true });
    expect(mentionSignals(ev, { ...on, sound: false }, away)).toEqual({ attention: true, toast: true, sound: false });
  });

  it("never when muted", () => {
    expect(shouldNotify(ev, { ...on, muted: true }, away)).toBe(false);
    expect(shouldNotify({ channel_id: "c", broad: true }, { ...on, muted: true }, away)).toBe(false);
    // Roles and everyone muted: a mention by name still comes through.
    expect(shouldNotify({ channel_id: "c", broad: true }, { ...on, broadMuted: true }, away)).toBe(false);
    expect(shouldNotify(ev, { ...on, broadMuted: true }, away)).toBe(true);
  });
});

describe("the text of the notification (D2)", () => {
  it("says who and where, and for a broad mention that it was one", () => {
    expect(notifyText({ broad: false }, "Kira", "raid-planung", null, names)).toEqual({ title: "Kira hat dich in raid-planung erwähnt", body: "" });
    expect(notifyText({ broad: true }, "Kira", "raid-planung", null, names).title).toBe("Kira hat in raid-planung eine Rolle oder alle erwähnt");
  });

  it("writes every mention out and leaves no token", () => {
    const text = `Hallo <@${U1}>, <@&${R1}> und <@&moderator> und <@everyone>, auch <@&99999999-9999-4999-8999-999999999999>`;
    const { body } = notifyText({ broad: false }, "Tom", "x", text, names);
    expect(body).toBe("Hallo @Kira, @Raidlead und @Moderator und @alle, auch @unbekannte-rolle");
    expect(body).not.toMatch(/<[@#]/);
  });

  it("is plain text: marks stay marks, nothing is markup", () => {
    const { body } = notifyText({ broad: false }, "Tom", "x", "**fett** <b>x</b> [a](https://evil.example)", names);
    expect(body).toBe("**fett** <b>x</b> [a](https://evil.example)");
  });

  it("keeps covered text covered and is one line of at most 140 characters", () => {
    expect(notifyText({ broad: false }, "Tom", "x", "Ende: ||Der Gärtner||\nzweite Zeile", names).body).toBe("Ende: ▮▮▮ zweite Zeile");
    const long = notifyText({ broad: false }, "Tom", "x", "a".repeat(500), names).body;
    expect([...long].length).toBe(140);
    expect(long.endsWith("…")).toBe(true);
    // A cut never leaves half a token: the tokens are written out first.
    const many = notifyText({ broad: false }, "Tom", "x", `${"x".repeat(120)} <@${U1}> <@${U1}> <@${U1}>`, names).body;
    expect(many).not.toMatch(/<@/);
  });

  it("takes control and bidi characters out of the title", () => {
    expect(notifyText({ broad: false }, "Ki\u202era", "a\nb", null, names).title).toBe("Ki ra hat dich in a b erwähnt");
  });
});

describe("the newest messages, for the text of a notification", () => {
  it("finds a text by id and forgets the oldest", () => {
    let list = recentPut([], { id: "m1", text: "eins" });
    list = recentPut(list, { id: "m2", text: null });
    expect(recentText(list, "m1")).toBe("eins");
    expect(recentText(list, "m2")).toBeNull();
    expect(recentText(list, "nope")).toBeNull();
    list = recentPut(list, { id: "m1", text: "neu" });
    expect(list.length).toBe(2);
    expect(recentText(list, "m1")).toBe("neu");
    for (let i = 0; i < RECENT_KEEP; i++) list = recentPut(list, { id: `x${i}`, text: "t" });
    expect(list.length).toBe(RECENT_KEEP);
    expect(recentText(list, "m1")).toBeNull();
  });
});
