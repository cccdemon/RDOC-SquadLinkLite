import { describe, expect, it } from "vitest";
import {
  EXCERPT_MAX_CHARS,
  QUERY_MAX_CHARS,
  queryOk,
  INLINE_IMAGE_MAX_BYTES,
  MESSAGE_FILES_MAX,
  canSend,
  showsInline,
  sizeLabel,
  TEXT_E2E_FUNK_NOTICE,
  TEXT_KEEP,
  excerptOf,
  TEXT_OPERATOR_NOTICE,
  composerKey,
  dayKey,
  dayLabel,
  lastReadKey,
  loadLastRead,
  markRead,
  olderBound,
  retryable,
  textCount,
  textErrorText,
  textReducer,
  timeLabel,
  unreadChannels,
  TAKE_MAX_BYTES,
  attachBlock,
  isFileDrag,
  pasteAttaches,
  pastedName,
  sniffImage,
  takeNameHeader,
  takeRoom,
  takeSizeBlock,
  type TextMessage,
  type TextState,
  firstNewSeq,
  unreadMark,
  applyReaction,
} from "./sgtext";

const msg = (seq: number, text: string | null = `m${seq}`, channel = "c1"): TextMessage => ({
  origin: "srv",
  id: `id${channel}${seq}`,
  channel_id: channel,
  seq,
  author: "a",
  at: 1_700_000_000_000 + seq,
  edited_at: null,
  text,
  reply: null,
  files: [],
  previews: [],
  gif: null,
  reactions: [],
  mentions: { everyone: false, roles: [] },
});
const range = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => msg(from + i));
const seqs = (s: TextState, c = "c1") => s[c].messages.map((m) => m.seq);

describe("history", () => {
  it("opening a channel loads the newest page", () => {
    let s = textReducer({}, { t: "loading", channelId: "c1" });
    expect(s.c1).toEqual({ messages: [], more: null, loading: true, error: null });
    s = textReducer(s, { t: "page", channelId: "c1", before: null, messages: range(71, 120), more: true });
    expect(seqs(s)).toEqual(range(71, 120).map((m) => m.seq));
    expect(s.c1).toMatchObject({ more: true, loading: false });
    expect(olderBound(s.c1)).toBe(71);
    expect(olderBound(undefined)).toBeNull();
  });
  it("older pages go in front, and the last one says there is no more", () => {
    let s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: range(51, 60), more: true });
    s = textReducer(s, { t: "page", channelId: "c1", before: 51, messages: range(1, 50), more: false });
    expect(seqs(s)).toEqual(range(1, 60).map((m) => m.seq));
    expect(s.c1.more).toBe(false);
  });
  it("a failed request is kept apart from what is loaded", () => {
    let s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: range(1, 3), more: false });
    s = textReducer(textReducer(s, { t: "loading", channelId: "c1" }), { t: "failed", channelId: "c1", code: "offline" });
    expect(s.c1).toMatchObject({ loading: false, error: "offline" });
    expect(seqs(s)).toEqual([1, 2, 3]);
    expect(textReducer(s, { t: "loading", channelId: "c1" }).c1.error).toBeNull();
  });
  it("new messages append, changes replace", () => {
    let s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: range(1, 3), more: false });
    s = textReducer(s, { t: "message", message: msg(4) });
    expect(seqs(s)).toEqual([1, 2, 3, 4]);
    // The same message again (my own answer and a late event) is one message.
    s = textReducer(s, { t: "message", message: msg(4) });
    expect(seqs(s)).toEqual([1, 2, 3, 4]);
    s = textReducer(s, { t: "message", message: { ...msg(2, "geändert"), edited_at: 5 } });
    expect(s.c1.messages[1]).toMatchObject({ seq: 2, text: "geändert", edited_at: 5 });
    s = textReducer(s, { t: "message", message: msg(3, null) });
    expect(s.c1.messages[2].text).toBeNull();
    expect(seqs(s)).toEqual([1, 2, 3, 4]);
  });
  it("the first message of an empty, loaded channel is kept", () => {
    let s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: [], more: false });
    s = textReducer(s, { t: "message", message: msg(1) });
    expect(seqs(s)).toEqual([1]);
  });
  it("a message for a channel that is not open, or still loading its first page, is not kept", () => {
    expect(textReducer({}, { t: "message", message: msg(1) })).toEqual({});
    const loading = textReducer({}, { t: "loading", channelId: "c1" });
    expect(textReducer(loading, { t: "message", message: msg(9) })).toBe(loading);
  });
  it("a message that would leave a hole is not kept, nor a change to one that is not loaded", () => {
    const s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: range(10, 12), more: true });
    expect(textReducer(s, { t: "message", message: msg(14) })).toBe(s);
    expect(textReducer(s, { t: "message", message: msg(3, "alt") })).toBe(s);
  });
  it("the newest page after an outage closes a small gap and replaces across a big one", () => {
    const s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: range(1, 10), more: false });
    // Touching: merged, and what was known about older messages stays.
    const touching = textReducer(s, { t: "page", channelId: "c1", before: null, messages: range(8, 14), more: true });
    expect(seqs(touching)).toEqual(range(1, 14).map((m) => m.seq));
    expect(touching.c1.more).toBe(false);
    // Not touching: 11..39 are unknown, so the old part goes.
    const apart = textReducer(s, { t: "page", channelId: "c1", before: null, messages: range(40, 60), more: true });
    expect(seqs(apart)).toEqual(range(40, 60).map((m) => m.seq));
    expect(apart.c1.more).toBe(true);
  });
  it("a page never takes another channel's messages", () => {
    const s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: [msg(1), msg(1, "fremd", "c2")], more: false });
    expect(s.c1.messages).toEqual([msg(1)]);
  });
  it("at most TEXT_KEEP messages stay; the oldest go and can be loaded again", () => {
    let s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: range(1, TEXT_KEEP), more: false });
    s = textReducer(s, { t: "message", message: msg(TEXT_KEEP + 1) });
    expect(s.c1.messages.length).toBe(TEXT_KEEP);
    expect(s.c1.messages[0].seq).toBe(2);
    expect(s.c1.more).toBe(true);
  });
  it("drop and reset", () => {
    let s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: range(1, 2), more: false });
    s = textReducer(s, { t: "page", channelId: "c2", before: null, messages: [msg(1, "x", "c2")], more: false });
    expect(Object.keys(textReducer(s, { t: "drop", channelId: "c1" }))).toEqual(["c2"]);
    expect(textReducer(s, { t: "drop", channelId: "nope" })).toBe(s);
    expect(textReducer(s, { t: "reset" })).toEqual({});
  });
});

describe("replies", () => {
  const answer = (seq: number, to: TextMessage): TextMessage => ({
    ...msg(seq),
    reply: { id: to.id, seq: to.seq, author: to.author, excerpt: to.text === null ? null : excerptOf(to.text) },
  });
  it("the excerpt is one short line, cut like the server cuts it", () => {
    expect(excerptOf("  Lage\n\n ruhig\t hier ")).toBe("Lage ruhig hier");
    expect(excerptOf("")).toBe("");
    expect(excerptOf("ä".repeat(EXCERPT_MAX_CHARS))).toBe("ä".repeat(EXCERPT_MAX_CHARS));
    const cut = excerptOf("😀".repeat(EXCERPT_MAX_CHARS + 5));
    expect([...cut].length).toBe(EXCERPT_MAX_CHARS);
    expect(cut.endsWith("…")).toBe(true);
  });
  it("an answer keeps what it answers; an edit or a deletion there shows in the loaded answers", () => {
    let s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: [msg(1), msg(2)], more: false });
    s = textReducer(s, { t: "message", message: answer(3, msg(1)) });
    expect(s.c1.messages[2].reply).toEqual({ id: "idc11", seq: 1, author: "a", excerpt: "m1" });
    s = textReducer(s, { t: "message", message: { ...msg(1, "neu  und\nlang"), edited_at: 9 } });
    expect(s.c1.messages[2].reply?.excerpt).toBe("neu und lang");
    expect(s.c1.messages[1].reply).toBeNull();
    s = textReducer(s, { t: "message", message: msg(1, null) });
    expect(s.c1.messages[2].reply).toEqual({ id: "idc11", seq: 1, author: "a", excerpt: null });
    expect(s.c1.messages[2].text).toBe("m3");
  });
  it("also when the answered message itself is not loaded", () => {
    const old = msg(3);
    let s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: [msg(10), answer(11, old)], more: true });
    s = textReducer(s, { t: "message", message: msg(3, null) });
    expect(s.c1.messages.map((m) => m.seq)).toEqual([10, 11]);
    expect(s.c1.messages[1].reply?.excerpt).toBeNull();
    // A change that touches nothing loaded changes nothing.
    expect(textReducer(s, { t: "message", message: msg(4, "x") })).toBe(s);
  });
});

describe("files", () => {
  const file = (image: string | null, size: number) => ({ id: "f", name: "x", size, image });
  it("only real picture types below the size limit are shown inline", () => {
    for (const t of ["image/png", "image/jpeg", "image/gif", "image/webp"]) expect(showsInline(file(t, 1000)), t).toBe(true);
    expect(showsInline(file(null, 1000))).toBe(false);
    expect(showsInline(file("image/svg+xml", 1000))).toBe(false);
    expect(showsInline(file("text/html", 1000))).toBe(false);
    expect(showsInline(file("image/png", INLINE_IMAGE_MAX_BYTES))).toBe(true);
    expect(showsInline(file("image/png", INLINE_IMAGE_MAX_BYTES + 1))).toBe(false);
    expect(showsInline(file("image/png", 0))).toBe(false);
  });
  it("sizes read like a person would say them", () => {
    expect(sizeLabel(0)).toBe("0 B");
    expect(sizeLabel(812)).toBe("812 B");
    expect(sizeLabel(1024)).toBe("1,0 kB");
    expect(sizeLabel(3482)).toBe("3,4 kB");
    expect(sizeLabel(12 * 1024 * 1024)).toBe("12 MB");
    expect(sizeLabel(1.25 * 1024 ** 3)).toBe("1,3 GB");
    expect(sizeLabel(-1)).toBe("–");
    expect(sizeLabel(NaN)).toBe("–");
  });
  it("a message needs a text or a file", () => {
    expect(canSend("hallo", 0)).toBe(true);
    expect(canSend("  ", 0)).toBe(false);
    expect(canSend("  ", 1)).toBe(true);
    expect(canSend("mit Text", 3)).toBe(true);
    expect(canSend("x".repeat(4001), 1)).toBe(false);
    expect(canSend("", MESSAGE_FILES_MAX)).toBe(true);
    expect(canSend("", MESSAGE_FILES_MAX + 1)).toBe(false);
  });
  it("texts for the new failures", () => {
    expect(textErrorText("transfer")).toContain("übertragen");
    expect(textErrorText("file-read")).toContain("lesen");
    expect(retryable("transfer")).toBe(true);
    expect(retryable("file-read")).toBe(false);
  });
});

describe("search", () => {
  it("a query needs two to a hundred characters", () => {
    expect(queryOk("ab")).toBe(true);
    expect(queryOk("  ä😀 ")).toBe(true);
    expect(queryOk(" a ")).toBe(false);
    expect(queryOk("")).toBe(false);
    expect(queryOk("x".repeat(QUERY_MAX_CHARS))).toBe(true);
    expect(queryOk("x".repeat(QUERY_MAX_CHARS + 1))).toBe(false);
  });
  it("a preview arrives as a change of its message", () => {
    let s = textReducer({}, { t: "page", channelId: "c1", before: null, messages: [msg(1)], more: false });
    const preview = { url: "https://a.example/", site: null, title: "T", description: null, image: "f1" };
    s = textReducer(s, { t: "message", message: { ...msg(1), previews: [preview] } });
    expect(s.c1.messages[0].previews).toEqual([preview]);
  });
});

describe("unread", () => {
  it("a channel is unread while its head is beyond what was read", () => {
    const heads = [
      { channel_id: "a", last_seq: 5 },
      { channel_id: "b", last_seq: 2 },
      { channel_id: "c", last_seq: 1 },
    ];
    expect([...unreadChannels(heads, { a: 5, b: 1 })].sort()).toEqual(["b", "c"]);
    expect(unreadChannels([], { a: 1 }).size).toBe(0);
  });
  it("marking read never goes backwards and forgets deleted channels", () => {
    const read = { a: 5, gone: 9 };
    expect(markRead(read, "a", 3)).toBe(read);
    expect(markRead(read, "a", 7)).toEqual({ a: 7, gone: 9 });
    expect(markRead(read, "b", 1, ["a", "b"])).toEqual({ a: 5, b: 1 });
    // Nothing newer, but a stale entry: cleaned.
    expect(markRead(read, "a", 5, ["a"])).toEqual({ a: 5 });
  });
  it("the stored map is validated", () => {
    expect(lastReadKey("S")).toBe("sa.sg.read.S");
    expect(loadLastRead(null)).toEqual({});
    expect(loadLastRead("kaputt")).toEqual({});
    expect(loadLastRead("[1,2]")).toEqual({});
    expect(loadLastRead(JSON.stringify({ a: 3, b: -1, c: "4", d: 1.5, "": 2, e: 0 }))).toEqual({ a: 3, e: 0 });
  });
});

describe("composer", () => {
  it("Enter sends, Shift+Enter breaks, composing is left alone", () => {
    expect(composerKey({ key: "Enter", shiftKey: false })).toBe("send");
    expect(composerKey({ key: "Enter", shiftKey: true })).toBe("newline");
    expect(composerKey({ key: "Enter", shiftKey: false, isComposing: true })).toBeNull();
    expect(composerKey({ key: "a", shiftKey: false })).toBeNull();
  });
  it("counts like the server and refuses what it would refuse", () => {
    expect(textCount("  hallo \n")).toEqual({ chars: 5, ok: true });
    expect(textCount("a\r\nb")).toEqual({ chars: 3, ok: true });
    expect(textCount("😀ä")).toEqual({ chars: 2, ok: true });
    expect(textCount("   ")).toEqual({ chars: 0, ok: false });
    expect(textCount("x".repeat(4000)).ok).toBe(true);
    expect(textCount("x".repeat(4001))).toEqual({ chars: 4001, ok: false });
    expect(textCount("a\u0000b").ok).toBe(false);
    expect(textCount("a‮b").ok).toBe(false);
    expect(textCount("a\tb\nc").ok).toBe(true);
  });
  it("only an unconfirmed send is tried again", () => {
    expect(["offline", "timeout", "limit"].every(retryable)).toBe(true);
    expect(["forbidden", "invalid", "not-found"].some(retryable)).toBe(false);
    expect(textErrorText("forbidden")).toContain("nicht schreiben");
    expect(textErrorText("offline")).toContain("nicht bestätigt");
    expect(textErrorText("unbekannt")).toBe("Das hat nicht geklappt.");
  });
  it("the notices say who can read", () => {
    expect(TEXT_OPERATOR_NOTICE).toBe("Text und Dateien kann der Betreiber dieses Servers lesen.");
    expect(TEXT_E2E_FUNK_NOTICE).toBe("Der Funk in diesem Kanal ist Ende-zu-Ende verschlüsselt, dieser Chat nicht.");
  });
});

describe("time", () => {
  const at = (y: number, mo: number, d: number, h: number, mi: number) => new Date(y, mo - 1, d, h, mi).getTime();
  it("labels by distance", () => {
    const now = at(2026, 12, 23, 20, 0);
    expect(timeLabel(at(2026, 12, 23, 9, 5), now)).toBe("09:05");
    expect(timeLabel(at(2026, 12, 22, 23, 59), now)).toBe("22.12. 23:59");
    expect(timeLabel(at(2025, 1, 2, 3, 4), now)).toBe("02.01.2025 03:04");
  });
  it("day separators", () => {
    const now = at(2026, 12, 23, 0, 30);
    expect(dayLabel(at(2026, 12, 23, 0, 1), now)).toBe("Heute");
    expect(dayLabel(at(2026, 12, 22, 23, 59), now)).toBe("Gestern");
    expect(dayLabel(at(2026, 12, 21, 12, 0), now)).toBe("21.12.2026");
    expect(dayKey(at(2026, 1, 5, 12, 0))).toBe("2026-01-05");
  });
});

describe("dropped and pasted files", () => {
  const bytes = (...xs: (number | string)[]) => new Uint8Array(xs.flatMap((x) => (typeof x === "number" ? [x] : Array.from(x).map((c) => c.charCodeAt(0)))));
  const png = bytes(0x89, "PNG\r\n", 0x1a, "\n", 0, 0, 0, 13, "IHDR");
  it("a file drag is one that carries Files", () => {
    expect(isFileDrag(["Files"])).toBe(true);
    expect(isFileDrag(["text/uri-list", "Files"])).toBe(true);
    expect(isFileDrag(["text/plain"])).toBe(false);
    expect(isFileDrag([])).toBe(false);
    expect(isFileDrag(null)).toBe(false);
    expect(isFileDrag({ length: 1, 0: "Files" })).toBe(true);
  });
  it("a paste attaches files unless it is text from an office program", () => {
    expect(pasteAttaches(["Files"], 1)).toBe(true);
    expect(pasteAttaches(["text/html", "Files"], 1)).toBe(true);
    expect(pasteAttaches(["text/plain", "Files"], 1)).toBe(true);
    expect(pasteAttaches(["text/plain", "text/html", "Files"], 1)).toBe(false);
    expect(pasteAttaches(["text/plain", "text/rtf", "Files"], 1)).toBe(false);
    expect(pasteAttaches(["text/plain"], 0)).toBe(false);
    expect(pasteAttaches(null, 2)).toBe(true);
  });
  it("sniffs the four image types by their first bytes", () => {
    expect(sniffImage(png)).toBe("image/png");
    expect(sniffImage(bytes(0xff, 0xd8, 0xff, 0xe0, 0, 0x10))).toBe("image/jpeg");
    expect(sniffImage(bytes("GIF89a", 1, 0))).toBe("image/gif");
    expect(sniffImage(bytes("GIF87a"))).toBe("image/gif");
    expect(sniffImage(bytes("RIFF", 0x10, 0, 0, 0, "WEBPVP8 "))).toBe("image/webp");
    for (const no of [bytes(), bytes("<svg xmlns"), bytes("RIFF", 0, 0, 0, 0, "WAVE"), bytes("RIFF", 0, 0, 0, 0, "WEB"), bytes(0x89, "PN"), bytes("GIF88a"), bytes("%PDF-1.7")]) {
      expect(sniffImage(no)).toBeNull();
    }
  });
  it("names a paste without a name by time and sniffed type", () => {
    const now = new Date(2026, 11, 24, 9, 5, 7);
    expect(pastedName("", png, now)).toBe("Einfügung-2026-12-24-090507.png");
    expect(pastedName("image.png", bytes(0xff, 0xd8, 0xff), now)).toBe("Einfügung-2026-12-24-090507.jpg");
    expect(pastedName("  ", bytes("GIF89a"), now)).toBe("Einfügung-2026-12-24-090507.gif");
    expect(pastedName("Image.TIFF", bytes("II*", 0), now)).toBe("Einfügung-2026-12-24-090507.bin");
    expect(pastedName("", bytes("%PDF"), now)).toBe("Einfügung-2026-12-24-090507.bin");
    // A real name is kept, whatever the content is.
    expect(pastedName("Plan.pdf", png, now)).toBe("Plan.pdf");
    expect(pastedName("image2.png", png, now)).toBe("image2.png");
  });
  it("takes only what still fits into the message", () => {
    expect(takeRoom(0, 3)).toEqual({ take: 3, left: 0 });
    expect(takeRoom(8, 5)).toEqual({ take: 2, left: 3 });
    expect(takeRoom(MESSAGE_FILES_MAX, 1)).toEqual({ take: 0, left: 1 });
    expect(takeRoom(12, 2)).toEqual({ take: 0, left: 2 });
    expect(takeRoom(0, 0)).toEqual({ take: 0, left: 0 });
    expect(takeRoom(0, 25)).toEqual({ take: 10, left: 15 });
  });
  it("says why nothing can be attached", () => {
    expect(attachBlock(true, true, true)).toBeNull();
    expect(attachBlock(false, true, true)).toBe("forbidden");
    expect(attachBlock(true, false, true)).toBe("attach-forbidden");
    expect(attachBlock(true, true, false)).toBe("attach-offline");
    expect(attachBlock(false, false, false)).toBe("forbidden");
    for (const code of ["attach-forbidden", "attach-offline", "file-empty", "take-limit", "take-many"]) {
      expect(textErrorText(code)).not.toBe(textErrorText("?"));
    }
  });
  it("bounds what goes through the webview", () => {
    expect(takeSizeBlock(0)).toBe("file-empty");
    expect(takeSizeBlock(1)).toBeNull();
    expect(takeSizeBlock(TAKE_MAX_BYTES)).toBeNull();
    expect(takeSizeBlock(TAKE_MAX_BYTES + 1)).toBe("take-limit");
  });
  it("puts the name into a header as ASCII", () => {
    expect(takeNameHeader("Einfügung 1.png")).toBe("Einf%C3%BCgung%201.png");
    expect(takeNameHeader("a/b\\c\n")).toBe("a%2Fb%5Cc%0A");
    expect(takeNameHeader("ü".repeat(500))).toBe("%C3%BC".repeat(200));
    expect(/^[\x21-\x7e]*$/.test(takeNameHeader("😀 日本.txt"))).toBe(true);
  });
});

describe("the divider for what is new", () => {
  const heads = [
    { channel_id: "a", last_seq: 9 },
    { channel_id: "b", last_seq: 4 },
  ];
  it("stands at the read mark only when something newer waits", () => {
    expect(unreadMark(heads, { a: 5 }, "a")).toBe(5);
    expect(unreadMark(heads, { a: 9 }, "a")).toBeNull();
    // A first visit and a channel without messages get none.
    expect(unreadMark(heads, {}, "b")).toBeNull();
    expect(unreadMark(heads, { c: 2 }, "c")).toBeNull();
  });
  it("is drawn above the first loaded message beyond the mark", () => {
    const msgs = [{ seq: 4 }, { seq: 5 }, { seq: 6 }, { seq: 7 }];
    expect(firstNewSeq(msgs, 5)).toBe(6);
    expect(firstNewSeq(msgs, 7)).toBeNull();
    expect(firstNewSeq(msgs, 1)).toBe(4);
    expect(firstNewSeq(msgs, null)).toBeNull();
  });
});

describe("reactions", () => {
  const open = (): TextState => textReducer({}, { t: "page", channelId: "c1", before: null, messages: range(1, 3), more: false });
  const react = (s: TextState, id: string, emoji: string, userId: string, on: boolean, channelId = "c1") => textReducer(s, { t: "reaction", channelId, id, emoji, userId, on });
  const of = (s: TextState, seq: number) => s.c1.messages.find((m) => m.seq === seq)?.reactions;

  it("adds in order: a new emoji at the end, a user at the end of its emoji", () => {
    let s = react(open(), "idc12", "👍", "a", true);
    s = react(s, "idc12", "🎉", "b", true);
    s = react(s, "idc12", "👍", "b", true);
    expect(of(s, 2)).toEqual([
      { emoji: "👍", users: ["a", "b"] },
      { emoji: "🎉", users: ["b"] },
    ]);
    expect(of(s, 1)).toEqual([]);
  });

  it("takes back, and drops an emoji nobody is left on", () => {
    let s = react(open(), "idc12", "👍", "a", true);
    s = react(s, "idc12", "👍", "b", true);
    s = react(s, "idc12", "👍", "a", false);
    expect(of(s, 2)).toEqual([{ emoji: "👍", users: ["b"] }]);
    s = react(s, "idc12", "👍", "b", false);
    expect(of(s, 2)).toEqual([]);
  });

  it("is idempotent: the same event twice changes nothing", () => {
    const once = react(open(), "idc12", "👍", "a", true);
    expect(react(once, "idc12", "👍", "a", true)).toBe(once);
    const fresh = open();
    expect(react(fresh, "idc12", "👍", "a", false)).toBe(fresh);
    expect(applyReaction([], "👍", "a", false)).toEqual([]);
  });

  it("ignores a message that is not loaded, a channel that was never opened, a deleted message", () => {
    const s = open();
    expect(react(s, "nope", "👍", "a", true)).toBe(s);
    expect(react(s, "idc12", "👍", "a", true, "c9")).toBe(s);
    const gone = textReducer(s, { t: "message", message: msg(2, null) });
    expect(react(gone, "idc12", "👍", "a", true)).toBe(gone);
  });

  it("a changed message brings its own reactions", () => {
    let s = react(open(), "idc12", "👍", "a", true);
    s = textReducer(s, { t: "message", message: { ...msg(2, "neu"), reactions: [{ emoji: "🎉", users: ["b"] }] } });
    expect(of(s, 2)).toEqual([{ emoji: "🎉", users: ["b"] }]);
  });
});
