import { describe, expect, it } from "vitest";
import {
  CMD_KEY_STORAGE,
  COMMAND_SLOT,
  TRUST_BADGE,
  confirmedKey,
  distrustedUsers,
  loadConfirmed,
  trustItem,
  trustOf,
  STANDARD_BLOCKED_TEXT,
  e2eOnlyKey,
  standardBlocked,
  trustForShell,
  nextTrustRev,
  TRUST_FAILED_TEXT,
  TRUST_PENDING_TEXT,
  GONE_TAG,
  NOBODY_REACHABLE,
  SERVER_DECIDES,
  WHISPER_FOOTER,
  blockItem,
  cleanWhisperList,
  commanderItems,
  commanderLostText,
  droppedNotice,
  errorText as errText,
  freeSlot,
  funkTalkKeys,
  heldText,
  isCommander,
  listEntries,
  listsForShell,
  loadWhisperLists,
  holdTip,
  sendingLabel,
  talkLabel,
  talkIdSlot,
  targetCount,
  unexpectedRecipients,
  whisperKeyClash,
  whisperLine,
  whisperListsKey,
  type WhisperList,
} from "./singularity";
import {
  NAME_MAX,
  PERM,
  applyDelta,
  buildTree,
  cleanName,
  clampPeerVol,
  dropTarget,
  encFooterText,
  funkInE2e,
  modeMismatchText,
  encryptionItem,
  errorPayload,
  errorText,
  fileErrorText,
  fingerprintOf,
  funkEndsTransmit,
  funkReducer,
  funkStatusLabel,
  hasOwner,
  meshConnectErrorText,
  occupantTags,
  parsePeerVol,
  peerVolKey,
  inviteLink,
  kindLabel,
  modeNotice,
  occupantsOf,
  channelOccupants,
  longHidden,
  nextHiddenDue,
  shortId,
  trackSince,
  unlistedNotice,
  unlistedPeers,
  voiceCurrentGone,
  parseServerLink,
  permsOf,
  reduce,
  tabMark,
  voiceLeftText,
  type Category,
  type Channel,
  type ClientEvent,
  type Funk,
  type VoiceEvent,
  type Member,
  type ServerMsg,
  type ServerView,
  type Snapshot,
  type TreeCategory,
  type Views,
} from "./singularity";

const cat = (id: string, position: number): Category => ({ id, name: `cat-${id}`, position, restricted: false });
const chan = (id: string, category_id: string, position = 0): Channel => ({
  id,
  category_id,
  kind: "voice",
  name: `ch-${id}`,
  position,
  e2e: false,
  restricted: false,
});
const member = (user_id: string, roles: string[], online: boolean): Member => ({
  user_id,
  name: user_id,
  sign_pub: "c2ln",
  kem_pub: "a2Vt",
  online,
  roles,
  server_muted: false,
  pending: false,
});
const snap = (): Snapshot => ({
  server_id: "sid",
  server_name: "Srv",
  me: "a",
  categories: [cat("c1", 0)],
  channels: [chan("h1", "c1")],
  roles: [
    { id: "owner", name: "Owner", perms: 65535, builtin: true, rank: 1000, self_assign: false },
    { id: "member", name: "Member", perms: 3, builtin: true, rank: 0, self_assign: false },
  ],
  members: [member("a", ["owner"], true), member("b", ["member"], false)],
  voice: [],
  whisper_blocks: [],
  text_heads: [],
  gif_key: null,
  password_set: false,
  onboarding: { questions_rev: 0, has_questions: false, rules_version: null, start_channel: null },
  consent_due: null,
  mentions: [],
});
const view = (s: Snapshot | null = snap(), conn: ServerView["conn"] = { state: "online" }): ServerView => ({
  server_id: "sid",
  url: "wss://a.example/ws",
  cert_sha256: null,
  server_name: "Srv",
  user_id: "a",
  conn,
  snapshot: s,
  saved: true,
});

function deepFreeze<T>(o: T): T {
  if (o && typeof o === "object") {
    Object.freeze(o);
    for (const v of Object.values(o as object)) deepFreeze(v);
  }
  return o;
}

describe("PERM", () => {
  it("matches the frozen Rust bits", () => {
    expect(PERM.MANAGE_CHANNELS).toBe(64);
    expect(PERM.MANAGE_SERVER).toBe(16384);
    expect(NAME_MAX).toBe(64);
  });
});

describe("parseServerLink", () => {
  it("parses host, invite and fingerprint", () =>
    expect(parseServerLink(" subraum://s/Raumdock.org/k7Qm-2a?fp=" + "AB".repeat(32) + " ")).toEqual({
      url: "wss://raumdock.org/ws",
      invite: "k7Qm-2a",
      certSha256: "ab".repeat(32),
    }));
  it("accepts the port bounds", () => {
    expect(parseServerLink("subraum://s/a.example:1/abc")?.url).toBe("wss://a.example:1/ws");
    expect(parseServerLink("subraum://s/a.example:65535/abc")?.url).toBe("wss://a.example:65535/ws");
  });
  it("has no fingerprint by default", () => expect(parseServerLink("SUBRAUM://s/a.example/abc")?.certSha256).toBeNull());
  it("keeps the port", () => expect(parseServerLink("subraum://s/a.example:8443/abc")?.url).toBe("wss://a.example:8443/ws"));
  it("uses ws for loopback only", () => {
    expect(parseServerLink("subraum://s/127.0.0.1:9/abc")?.url).toBe("ws://127.0.0.1:9/ws");
    expect(parseServerLink("subraum://s/localhost/abc")?.url).toBe("ws://localhost/ws");
    expect(parseServerLink("subraum://s/[::1]:5/abc")?.url).toBe("ws://[::1]:5/ws");
    expect(parseServerLink("subraum://s/127.0.0.1.evil.example/abc")?.url).toBe("wss://127.0.0.1.evil.example/ws");
  });
  it("rejects everything else", () => {
    for (const s of [
      "",
      "subraum://j/abc",
      "squadlink://s/a.example/abc",
      "https://a.example/s/abc",
      "subraum://s/a.example/",
      "subraum://s/a.example/a b",
      "subraum://s/a.example/abc?fp=xyz",
      "subraum://s//abc",
      "subraum://s/a.example/abc/extra",
      "subraum://s/a.example/" + "x".repeat(65),
      "subraum://s/user@a.example/abc",
      "subraum://s/good.example@evil.example/inv",
      "subraum://s/a%2eexample/abc",
      "subraum://s/a\\b.example/abc",
      "subraum://s/a.example./abc",
      "subraum://s/a..example/abc",
      "subraum://s/a.example:0/abc",
      "subraum://s/a.example:65536/abc",
      "subraum://s/a.example:99999/abc",
      "subraum://s/a.example/abc?fp=" + "ab".repeat(32) + "&x=1",
      "subraum://s/" + "a".repeat(300) + ".example/abc",
    ])
      expect(parseServerLink(s), s).toBeNull();
  });
});

describe("cleanName", () => {
  it("trims", () => expect(cleanName("  Brücke ")).toBe("Brücke"));
  it("rejects blank", () => expect(cleanName("   ")).toBeNull());
  it("accepts 64 chars, rejects 65", () => {
    expect(cleanName("x".repeat(64))).toBe("x".repeat(64));
    expect(cleanName("x".repeat(65))).toBeNull();
  });
  it("counts code points, not bytes", () => expect(cleanName("ü".repeat(64))).toBe("ü".repeat(64)));
  it("counts an astral char as one", () => expect(cleanName("😀".repeat(64))).toBe("😀".repeat(64)));
  it("rejects control characters", () => expect(cleanName("a\nb")).toBeNull());
  it("rejects bidi overrides and isolates", () => {
    expect(cleanName("a\u202Eb")).toBeNull();
    expect(cleanName("a\u2066b")).toBeNull();
  });
  it("keeps markup as text", () => expect(cleanName("<b>x</b>")).toBe("<b>x</b>"));
});

describe("buildTree", () => {
  it("sorts by position and groups channels", () => {
    const s = snap();
    s.categories = [cat("late", 1), cat("early", 0)];
    s.channels = [chan("b2", "early", 1), chan("l1", "late", 0), chan("orphan", "gone", 0), chan("b1", "early", 0)];
    const tree = buildTree(deepFreeze(s));
    expect(tree.map((t) => t.category.id)).toEqual(["early", "late"]);
    expect(tree[0].channels.map((c) => c.id)).toEqual(["b1", "b2"]);
    expect(tree[1].channels.map((c) => c.id)).toEqual(["l1"]);
    expect(tree.flatMap((t) => t.channels).some((c) => c.id === "orphan")).toBe(false);
  });
});

describe("applyDelta / reduce", () => {
  it("mirrors the Rust reducer", () => {
    let s: Snapshot = deepFreeze(snap());
    const step = (m: ServerMsg) => {
      s = deepFreeze(applyDelta(s, m));
    };
    step({ t: "category_upserted", category: cat("c2", 1) });
    expect(s.categories.length).toBe(2);
    const renamed = { ...cat("c1", 5), name: "new" };
    step({ t: "category_upserted", category: renamed });
    expect(s.categories.length).toBe(2);
    expect(s.categories[0]).toEqual(renamed);
    step({ t: "category_deleted", id: "c2" });
    expect(s.categories.length).toBe(1);

    const forum: Channel = { ...chan("h1", "c1"), kind: "forum" };
    step({ t: "channel_upserted", channel: forum });
    expect(s.channels).toEqual([forum]);
    step({ t: "channel_upserted", channel: chan("h2", "c1") });
    expect(s.channels.length).toBe(2);
    step({ t: "channel_deleted", id: "h1" });
    expect(s.channels.map((c) => c.id)).toEqual(["h2"]);

    const bee = { ...member("b", ["member"], true), name: "Bee" };
    step({ t: "member_upserted", member: bee });
    expect(s.members.length).toBe(2);
    expect(s.members[1]).toEqual(bee);
    step({ t: "member_upserted", member: member("c", [], false) });
    expect(s.members.length).toBe(3);
    step({ t: "member_left", user_id: "c" });
    expect(s.members.length).toBe(2);

    step({ t: "presence", user_id: "b", online: false });
    expect(s.members[1].online).toBe(false);
    step({ t: "server_renamed", name: "Neu" });
    expect(s.server_name).toBe("Neu");

    const before = s;
    expect(applyDelta(s, { t: "ok", req: 1 })).toBe(before);
    expect(applyDelta(s, { t: "pong", req: 1 })).toBe(before);
    // presence for an unknown member changes nothing
    expect(applyDelta(s, { t: "presence", user_id: "ghost", online: true })).toEqual(before);
  });

  it("view replaces, delta patches, removed deletes", () => {
    const v1 = view();
    let views: Views = reduce({}, { t: "view", view: v1 });
    expect(views.sid).toEqual(v1);
    const v2 = view(snap(), { state: "offline" });
    views = reduce(views, { t: "view", view: v2 });
    expect(views.sid.conn).toEqual({ state: "offline" });

    views = reduce(views, { t: "delta", server_id: "sid", msg: { t: "server_renamed", name: "X" } });
    expect(views.sid.snapshot?.server_name).toBe("X");
    expect(views.sid.server_name).toBe("X");

    const unchanged = reduce(views, { t: "delta", server_id: "nope", msg: { t: "server_renamed", name: "Y" } });
    expect(unchanged).toBe(views);

    // a view without a snapshot still takes the new server name, other deltas leave it alone
    const bare: Views = { sid: view(null) };
    const renamed = reduce(bare, { t: "delta", server_id: "sid", msg: { t: "server_renamed", name: "Y" } });
    expect(renamed.sid.server_name).toBe("Y");
    expect(renamed.sid.snapshot).toBeNull();
    expect(reduce(bare, { t: "delta", server_id: "sid", msg: { t: "member_left", user_id: "b" } })).toBe(bare);

    views = reduce(views, { t: "removed", server_id: "sid" });
    expect("sid" in views).toBe(false);
    expect(reduce(views, { t: "removed", server_id: "sid" })).toBe(views);
  });

  it("leaves views alone for vault events", () => {
    const views: Views = { sid: view() };
    const ev: ClientEvent = { t: "vault", status: { exists: true, unlocked: true, remember_available: false, remembered: false } };
    expect(reduce(views, ev)).toBe(views);
  });

  it("does not mutate its input", () => {
    const views: Views = deepFreeze({ sid: view() });
    expect(() => {
      reduce(views, { t: "delta", server_id: "sid", msg: { t: "channel_upserted", channel: chan("h9", "c1") } });
      reduce(views, { t: "delta", server_id: "sid", msg: { t: "member_left", user_id: "b" } });
      reduce(views, { t: "view", view: view() });
      reduce(views, { t: "removed", server_id: "sid" });
    }).not.toThrow();
    expect(views.sid.snapshot?.channels.length).toBe(1);
    const s = deepFreeze(snap());
    expect(() => applyDelta(s, { t: "presence", user_id: "b", online: true })).not.toThrow();
  });
});

describe("perms", () => {
  it("computes the OR of the role perms", () => {
    const s = snap();
    expect(permsOf(s, "a")).toBe(65535);
    expect(permsOf(s, "b")).toBe(3);
    expect(permsOf(s, "b")).toBe(PERM.SEE_CHANNEL | PERM.JOIN);
    expect(permsOf(s, "nobody")).toBe(0);
  });
  it("hasOwner flips after the owner left", () => {
    const s = snap();
    expect(hasOwner(s)).toBe(true);
    expect(hasOwner(applyDelta(s, { t: "member_left", user_id: "a" }))).toBe(false);
  });
});

describe("kindLabel", () => {
  it("labels every kind", () => {
    expect(kindLabel("voice")).toBe("FUNK");
    expect(kindLabel("text")).toBe("TEXT");
    expect(kindLabel("forum")).toBe("FORUM");
  });
});

describe("tabMark", () => {
  it("maps every connection state", () => {
    expect(tabMark(view(snap(), { state: "online" }))).toBe("");
    expect(tabMark(view(snap(), { state: "connecting" }))).toBe("…");
    expect(tabMark(view(snap(), { state: "offline" }))).toBe("OFFLINE");
    expect(tabMark(view(snap(), { state: "stopped", code: "left" }))).toBe("GESTOPPT");
    expect(tabMark(view(snap(), { state: "cert_changed", expected: "a", presented: "b" }))).toBe("ZERT");
  });
});

describe("errorText", () => {
  const codes = [
    "protocol-mismatch", "bad-signature", "unknown-user", "superseded", "left", "too-many-attempts",
    "bad-invite", "bad-password", "bad-owner-code", "forbidden", "invalid", "limit", "not-found", "not-empty",
    "last-owner", "locked", "wrong-passphrase", "vault-corrupt", "vault-newer", "vault-io", "already-member",
    "offline", "timeout", "server-id-changed", "join-expired", "unavailable", "busy", "invalid-fingerprint",
    "invalid-passphrase", "invalid-url", "invalid-invite", "invalid-password", "invalid-name", "invalid-server-id",
    "invalid-request", "channel-full", "not-in-voice", "mesh-active", "funk-active", "audio", "voice-busy", "bad-kem-signature",
    "mode-changed", "reset", "cert-untrusted:abc", "cert-changed:abc", "error:whatever",
  ];
  it("covers every code", () => {
    for (const c of codes) {
      const t = errorText(c);
      expect(t, c).not.toContain("Unbekannter");
      expect(t.length, c).toBeGreaterThan(5);
    }
    expect(errorText("zzz")).toBe("Unbekannter Fehler (zzz)");
    expect(errorText("")).toBe("Unbekannter Fehler ()");
    expect(errorText("weird:thing")).toBe("Unbekannter Fehler (weird:thing)");
  });
  it("maps prefixed forms by their prefix", () => {
    expect(errorText("cert-untrusted:abc")).toBe(errorText("cert-untrusted:def"));
    expect(errorText("cert-changed:abc")).toBe(errorText("cert-changed:"));
    expect(errorText("error:unknown server")).toBe(errorText("error:x"));
  });
  it("busy reads as try again", () => {
    expect(errorText("busy")).toMatch(/gleich|Moment/);
    expect(errorText("busy")).not.toMatch(/fehl/i);
  });
  it("too-many-attempts matches the server's ten-minute window", () => {
    expect(errorText("too-many-attempts")).toBe(
      "Zu viele Fehlversuche. Bitte warte ein paar Minuten und versuche es dann erneut.",
    );
  });
  it("invalid-fingerprint is true for malformed and mismatching values", () => {
    expect(errorText("invalid-fingerprint")).toBe(
      "Dieser Zertifikat-Fingerabdruck ist ungültig oder gehört nicht zum aktuellen Zertifikat des Servers.",
    );
  });
});

describe("fileErrorText", () => {
  it("speaks of the file for the vault codes", () => {
    expect(fileErrorText("vault-corrupt")).toBe("Diese Datei ist beschädigt oder keine subraum-Identitätsdatei.");
    expect(fileErrorText("vault-newer")).toBe("Diese Datei stammt aus einer neueren subraum-Version.");
    expect(fileErrorText("wrong-passphrase")).toBe("Die Passphrase passt nicht zu dieser Datei.");
    for (const c of ["vault-corrupt", "vault-newer", "wrong-passphrase"]) {
      expect(fileErrorText(c)).not.toMatch(/Schlüsselbund/);
    }
  });
  it("falls back to errorText", () => {
    for (const c of ["vault-io", "busy", "locked", "error:x", "zzz"]) expect(fileErrorText(c)).toBe(errorText(c));
  });
});

describe("errorPayload", () => {
  it("returns the part after the first colon", () => {
    expect(errorPayload("cert-untrusted:ab12")).toBe("ab12");
    expect(errorPayload("cert-changed:ab12")).toBe("ab12");
    expect(errorPayload("error:the certificate changed: accept it first")).toBe("the certificate changed: accept it first");
  });
  it("is null for plain codes", () => {
    expect(errorPayload("busy")).toBeNull();
    expect(errorPayload("")).toBeNull();
  });
});

describe("fingerprintOf", () => {
  const b64 = (n: number, v: number) => btoa(String.fromCharCode(...new Array(n).fill(v)));
  it("matches the Rust format", async () => {
    // Reference: SHA-256(32x0x01 || 1216x0x02), first 10 bytes, upper hex, groups of 4
    // (computed independently with python3 hashlib and sha256sum in the subraum-test image).
    expect(await fingerprintOf(b64(32, 1), b64(1216, 2))).toBe("0FE2 1EA9 84B2 92D8 7C2D");
  });
  it("differs when a key differs", async () => {
    expect(await fingerprintOf(b64(32, 1), b64(1216, 3))).not.toBe("0FE2 1EA9 84B2 92D8 7C2D");
  });
});

describe("dropTarget", () => {
  // tree: A[a1,a2], B[b1]
  const tree: TreeCategory[] = [
    { category: cat("A", 0), channels: [chan("a1", "A", 0), chan("a2", "A", 1)] },
    { category: cat("B", 1), channels: [chan("b1", "B", 0)] },
  ];
  const ch = (id: string) => ({ kind: "channel" as const, id });
  const ca = (id: string) => ({ kind: "category" as const, id });
  it("moves a channel within its category", () => expect(dropTarget(tree, ch("a1"), ch("a2"), true)).toEqual({ categoryId: "A", position: 1 }));
  it("moves a channel into another category", () => expect(dropTarget(tree, ch("a1"), ch("b1"), false)).toEqual({ categoryId: "B", position: 0 }));
  it("drops a channel on a category heading at its end", () => expect(dropTarget(tree, ch("a1"), ca("B"), true)).toEqual({ categoryId: "B", position: 1 }));
  it("reorders categories", () => expect(dropTarget(tree, ca("B"), ca("A"), false)).toEqual({ categoryId: null, position: 0 }));
  it("returns null for a no-op", () => {
    expect(dropTarget(tree, ch("a1"), ch("a1"), true)).toBeNull();
    expect(dropTarget(tree, ch("a1"), ch("a2"), false)).toBeNull();
  });
  it("never drops a category into a channel", () => expect(dropTarget(tree, ca("A"), ch("b1"), true)).toEqual({ categoryId: null, position: 1 }));
  it("moves a channel up within its category", () => expect(dropTarget(tree, ch("a2"), ch("a1"), false)).toEqual({ categoryId: "A", position: 0 }));
  it("drops a channel on a category heading's top edge at its start", () =>
    expect(dropTarget(tree, ch("b1"), ca("A"), false)).toEqual({ categoryId: "A", position: 0 }));
  it("returns null for a category dropped on its own place or channel", () => {
    expect(dropTarget(tree, ca("A"), ca("A"), true)).toBeNull();
    expect(dropTarget(tree, ca("A"), ca("B"), false)).toBeNull();
    expect(dropTarget(tree, ca("A"), ch("a2"), true)).toBeNull();
  });
  it("returns null for unknown ids", () => {
    expect(dropTarget(tree, ch("zz"), ch("a1"), true)).toBeNull();
    expect(dropTarget(tree, ch("a1"), ch("zz"), true)).toBeNull();
    expect(dropTarget(tree, ca("zz"), ca("A"), true)).toBeNull();
  });
  it("is a no-op for a channel dropped at the end of the category it already ends", () =>
    expect(dropTarget(tree, ch("b1"), ca("B"), true)).toBeNull());
});

describe("inviteLink", () => {
  const FP = "ab".repeat(32);
  it("builds a link from a wss url", () =>
    expect(inviteLink("wss://chat.example.org/ws", "abc123", null)).toBe("subraum://s/chat.example.org/abc123"));
  it("keeps the port and appends the pinned fingerprint", () =>
    expect(inviteLink("wss://chat.example.org:8443/ws", "abc", FP)).toBe(`subraum://s/chat.example.org:8443/abc?fp=${FP}`));
  it("refuses what the parser would not read back", () => {
    expect(inviteLink("https://chat.example.org/ws", "abc", null)).toBeNull();
    expect(inviteLink("wss://chat.example.org/other", "abc", null)).toBeNull();
    expect(inviteLink("wss://chat.example.org/ws", "a/b", null)).toBeNull();
    expect(inviteLink("wss://chat.example.org/ws", "abc", "xyz")).toBeNull();
    // ws:// is only read back for loopback hosts
    expect(inviteLink("ws://chat.example.org/ws", "abc", null)).toBeNull();
  });
  const cases: [string, string, string | null][] = [
    ["wss://chat.example.org/ws", "k7qmabcdefghijklmnopqrstuv", null],
    ["wss://chat.example.org:8443/ws", "k7qm", FP],
    ["ws://127.0.0.1:9000/ws", "abc-def", null],
    ["ws://localhost/ws", "abc", FP],
    ["wss://[2001:db8::1]:8443/ws", "abc", FP],
    ["ws://[::1]:9000/ws", "abc", null],
  ];
  for (const [url, code, fp] of cases) {
    it(`round-trips through parseServerLink: ${url}`, () => {
      const link = inviteLink(url, code, fp);
      expect(link).not.toBeNull();
      expect(parseServerLink(link!)).toEqual({ url, invite: code, certSha256: fp });
    });
  }
});

// ------------------------------------------------------------------- funk

const vs = (user_id: string, channel_id: string) => ({ user_id, channel_id, muted: false, deafened: false, commander: false, server_muted: false });
const nameOf = (id: string) => (id === "a" ? "Anna" : id === "b" ? "Bert" : id);

describe("voice state in the snapshot", () => {
  it("tracks who is in which voice channel", () => {
    let s = deepFreeze(snap());
    s = applyDelta(s, { t: "voice_state", user_id: "a", state: vs("a", "h1") });
    s = applyDelta(s, { t: "voice_state", user_id: "b", state: vs("b", "h1") });
    expect(s.voice.map((v) => v.user_id)).toEqual(["a", "b"]);
    s = applyDelta(s, { t: "voice_state", user_id: "a", state: { ...vs("a", "h2"), muted: true } });
    expect(s.voice.find((v) => v.user_id === "a")).toEqual({ ...vs("a", "h2"), muted: true });
    expect(s.voice.length).toBe(2);
    s = applyDelta(s, { t: "voice_state", user_id: "a", state: null });
    expect(s.voice.map((v) => v.user_id)).toEqual(["b"]);
    s = applyDelta(s, { t: "member_left", user_id: "b" });
    expect(s.voice).toEqual([]);
    s = applyDelta(s, { t: "voice_state", user_id: "a", state: vs("a", "h1") });
    s = applyDelta(s, { t: "channel_deleted", id: "h1" });
    expect(s.voice).toEqual([]);
  });
  it("leaves voice-internal messages alone and reduce ignores voice events", () => {
    const s = deepFreeze(snap());
    expect(applyDelta(s, { t: "voice_peer_left", user_id: "b" })).toBe(s);
    expect(applyDelta(s, { t: "voice_ended", reason: "superseded" })).toBe(s);
    const views: Views = { sid: view(s) };
    expect(reduce(views, { t: "voice", server_id: "sid", ev: { t: "interrupted" } })).toBe(views);
  });
  it("lists occupants sorted by name", () => {
    const s = snap();
    s.members = [member("a", [], true), member("b", [], true), member("c", [], true)];
    s.members[0].name = "Zed";
    s.members[1].name = "Anna";
    s.members[2].name = "Mia";
    s.voice = [vs("a", "h1"), vs("b", "h1"), vs("c", "h2")];
    expect(occupantsOf(s, "h1").map((o) => o.member.name)).toEqual(["Anna", "Zed"]);
    expect(occupantsOf(s, "h1")[0].state).toEqual(vs("b", "h1"));
    expect(occupantsOf(s, "none")).toEqual([]);
  });
});

describe("funkReducer", () => {
  const ev = (e: VoiceEvent) => ({ t: "voice", serverId: "S", ev: e }) as const;
  const joined = (): Funk => {
    let f = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    f = funkReducer(f, { t: "commit", serverId: "S", channelId: "h1" }, nameOf);
    return f!;
  };
  it("join → commit → interrupted → joined → left", () => {
    let f = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    expect(f).toEqual({
      serverId: "S", channelId: "h1", state: "joining", udp: null, speaking: {}, keyMissing: {}, lossBad: false, e2e: null, notices: [], peers: {},
      targets: {}, whispers: [], commanderLost: null, locked: null, distrusted: [],
    });
    f = funkReducer(f, { t: "commit", serverId: "S", channelId: "h1" }, nameOf);
    expect(f?.state).toBe("in");
    f = funkReducer(f, ev({ t: "speaking", user_id: "b", on: true }), nameOf);
    f = funkReducer(f, ev({ t: "interrupted" }), nameOf);
    expect(f?.state).toBe("interrupted");
    expect(f?.speaking).toEqual({});
    f = funkReducer(f, ev({ t: "joined", channel_id: "h1", e2e: false }), nameOf);
    expect(f?.state).toBe("in");
    f = funkReducer(f, ev({ t: "speaking", user_id: "b", on: true }), nameOf);
    f = funkReducer(f, ev({ t: "left", reason: "left" }), nameOf);
    expect(f).toBeNull();
  });
  it("speaking and key-missing follow the events", () => {
    let f: Funk | null = joined();
    f = funkReducer(f, ev({ t: "speaking", user_id: "b", on: true }), nameOf);
    f = funkReducer(f, ev({ t: "key_missing", user_id: "c", missing: true }), nameOf);
    f = funkReducer(f, ev({ t: "transport", udp: true }), nameOf);
    f = funkReducer(f, ev({ t: "loss", bad: true }), nameOf);
    expect(f).toMatchObject({ speaking: { b: true }, keyMissing: { c: true }, udp: true, lossBad: true });
    f = funkReducer(f, ev({ t: "speaking", user_id: "b", on: false }), nameOf);
    f = funkReducer(f, ev({ t: "key_missing", user_id: "c", missing: false }), nameOf);
    f = funkReducer(f, ev({ t: "loss", bad: false }), nameOf);
    expect(f).toMatchObject({ speaking: {}, keyMissing: {}, lossBad: false });
    const again = funkReducer(f, ev({ t: "joined", channel_id: "h1", e2e: false }), nameOf);
    expect(again?.keyMissing).toEqual({});
  });
  it("ignores events of another server", () => {
    const f = joined();
    expect(funkReducer(f, { t: "voice", serverId: "OTHER", ev: { t: "left", reason: "left" } }, nameOf)).toBe(f);
    expect(funkReducer(f, { t: "removed", serverId: "OTHER" }, nameOf)).toBe(f);
    expect(funkReducer(null, ev({ t: "joined", channel_id: "h1", e2e: false }), nameOf)).toBeNull();
  });
  it("mode change adds a notice with the member's name, at most five kept", () => {
    let f: Funk | null = joined();
    for (let i = 0; i < 7; i++) {
      f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h1", e2e: i % 2 === 0, by: i === 6 ? "b" : "a" }), nameOf);
    }
    expect(f?.notices.length).toBe(5);
    expect(f?.notices[4]).toBe(modeNotice(true, "Bert"));
    expect(f?.notices[3]).toBe(modeNotice(false, "Anna"));
  });
  it("ignores a mode change of another channel", () => {
    const f = joined();
    expect(funkReducer(f, ev({ t: "mode_changed", channel_id: "h2", e2e: true, by: "a" }), nameOf)).toBe(f);
  });
  it("dismisses one notice by index", () => {
    let f: Funk | null = joined();
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h1", e2e: true, by: "a" }), nameOf);
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h1", e2e: false, by: "b" }), nameOf);
    f = funkReducer(f, { t: "dismiss_notice", index: 0 }, nameOf);
    expect(f?.notices).toEqual([modeNotice(false, "Bert")]);
    expect(funkReducer(f, { t: "dismiss_notice", index: 5 }, nameOf)).toBe(f);
    expect(funkReducer(null, { t: "dismiss_notice", index: 0 }, nameOf)).toBeNull();
  });
  it("a failed join returns to null", () => {
    const f = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    expect(funkReducer(f, { t: "join_failed" }, nameOf)).toBeNull();
    expect(funkReducer(joined(), { t: "removed", serverId: "S" }, nameOf)).toBeNull();
  });
  it("mode notices use the exact wording", () => {
    expect(modeNotice(true, "Anna")).toBe("Anna hat den verschlüsselten Modus eingeschaltet. E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten.");
    expect(modeNotice(false, "Anna")).toBe("Anna hat den verschlüsselten Modus ausgeschaltet. Der Server kann diesen Kanal jetzt mithören.");
  });
  it("name-less mode notices use the exact wording", () => {
    expect(modeNotice(true, "")).toBe("Der verschlüsselte Modus wurde eingeschaltet. E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten.");
    expect(modeNotice(false, "")).toBe("Der verschlüsselte Modus wurde ausgeschaltet. Der Server kann diesen Kanal jetzt mithören.");
    let f: Funk | null = joined();
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h1", e2e: true, by: "" }), nameOf);
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h1", e2e: false, by: "unknown" }), () => "");
    expect(f?.notices).toEqual([modeNotice(true, ""), modeNotice(false, "")]);
  });
  it("joined sets e2e, mode_changed follows only my channel, commit resets", () => {
    let f: Funk | null = joined();
    expect(f.e2e).toBeNull();
    f = funkReducer(f, ev({ t: "joined", channel_id: "h1", e2e: true }), nameOf);
    expect(f?.e2e).toBe(true);
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h2", e2e: false, by: "a" }), nameOf);
    expect(f?.e2e).toBe(true);
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h1", e2e: false, by: "a" }), nameOf);
    expect(f?.e2e).toBe(false);
    f = funkReducer(f, ev({ t: "interrupted" }), nameOf);
    f = funkReducer(f, ev({ t: "joined", channel_id: "h1", e2e: true }), nameOf);
    expect(f?.e2e).toBe(true);
    f = funkReducer(f, { t: "commit", serverId: "S", channelId: "h1" }, nameOf);
    expect(f?.e2e).toBeNull();
  });
  it("a joined event that beats the join call is kept for the commit", () => {
    let f = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    f = funkReducer(f, ev({ t: "joined", channel_id: "hX", e2e: true }), nameOf);
    expect(f?.e2e).toBeNull();
    f = funkReducer(f, ev({ t: "joined", channel_id: "h1", e2e: true }), nameOf);
    f = funkReducer(f, { t: "commit", serverId: "S", channelId: "h1" }, nameOf);
    expect(f).toMatchObject({ state: "in", e2e: true });
  });
  it("during a join only mode_changed after a kept joined is applied; commit keeps its notice", () => {
    let f = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h1", e2e: false, by: "a" }), nameOf);
    expect(f?.e2e).toBeNull();
    expect(f?.notices).toEqual([]);
    f = funkReducer(f, ev({ t: "joined", channel_id: "h1", e2e: true }), nameOf);
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h2", e2e: false, by: "a" }), nameOf);
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h1", e2e: false, by: "a" }), nameOf);
    f = funkReducer(f, { t: "commit", serverId: "S", channelId: "h1" }, nameOf);
    expect(f).toMatchObject({ state: "in", e2e: false, notices: [modeNotice(false, "Anna")] });
  });
  it("interrupted clears e2e", () => {
    let f: Funk | null = funkReducer(joined(), ev({ t: "joined", channel_id: "h1", e2e: true }), nameOf);
    expect(f?.e2e).toBe(true);
    f = funkReducer(f, ev({ t: "interrupted" }), nameOf);
    expect(f).toMatchObject({ state: "interrupted", e2e: null });
  });
  it("modeMismatchText", () => {
    expect(modeMismatchText(null, true)).toBeNull();
    expect(modeMismatchText(true, undefined)).toBeNull();
    expect(modeMismatchText(true, true)).toBeNull();
    expect(modeMismatchText(false, false)).toBeNull();
    expect(modeMismatchText(true, false)).toBe("Anzeige und tatsächlicher Modus weichen ab. Maßgeblich ist: verschlüsselter Modus");
    expect(modeMismatchText(false, true)).toBe("Anzeige und tatsächlicher Modus weichen ab. Maßgeblich ist: Standard, Server kann mithören");
  });
  it("the footer follows funk.e2e of a session on this server", () => {
    const f = { ...joined(), e2e: true };
    expect(funkInE2e(f, "S")).toBe(true);
    expect(funkInE2e(f, "T")).toBe(false);
    expect(funkInE2e({ ...f, e2e: false }, "S")).toBe(false);
    expect(funkInE2e({ ...f, e2e: null }, "S")).toBe(false);
    expect(funkInE2e(null, "S")).toBe(false);
  });
  it("voiceLeftText", () => {
    expect(voiceLeftText("left")).toBeNull();
    expect(voiceLeftText("channel-deleted")).toBe("Der Kanal wurde gelöscht.");
    expect(voiceLeftText("superseded")).toBe("Du hast dich an einem anderen Gerät angemeldet.");
    expect(voiceLeftText("reset")).toBe("Der Kanal wurde neu gestartet. Bitte erneut betreten.");
    expect(voiceLeftText("no-access")).toBe("Du hast keinen Zugang mehr zu diesem Kanal.");
    expect(voiceLeftText("audio")).toBe(errorText("audio"));
    expect(PERM.MANAGE_VOICE_ENCRYPTION).toBe(32768);
  });
});

describe("funk view helpers", () => {
  const base = (): Funk => funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf)!;
  it("funkStatusLabel names the transport", () => {
    const f = base();
    expect(funkStatusLabel(f)).toBe("Verbinde…");
    expect(funkStatusLabel({ ...f, state: "in", udp: null })).toBe("Verbinde…");
    expect(funkStatusLabel({ ...f, state: "in", udp: true })).toBe("UDP");
    expect(funkStatusLabel({ ...f, state: "in", udp: false })).toBe("Rückfall");
    expect(funkStatusLabel({ ...f, state: "interrupted", udp: true })).toBe("Unterbrochen");
    expect(funkStatusLabel({ ...f, state: "joining", udp: true })).toBe("Verbinde…");
  });
  it("encryptionItem needs the right and a voice channel", () => {
    const voice = chan("h1", "c1");
    expect(encryptionItem(PERM.MANAGE_CHANNELS | PERM.JOIN, voice)).toBeNull();
    expect(encryptionItem(PERM.MANAGE_VOICE_ENCRYPTION, { ...voice, kind: "text" })).toBeNull();
    expect(encryptionItem(PERM.MANAGE_VOICE_ENCRYPTION, voice)).toEqual({
      label: "Verschlüsselten Modus einschalten",
      on: true,
      checked: false,
    });
    expect(encryptionItem(65535, { ...voice, e2e: true })).toEqual({
      label: "Verschlüsselten Modus ausschalten",
      on: false,
      checked: true,
    });
  });
  it("occupantTags lists the states in a fixed order", () => {
    expect(occupantTags(vs("a", "h1"), false)).toEqual([]);
    expect(occupantTags({ ...vs("a", "h1"), muted: true }, false)).toEqual(["Mikro aus"]);
    expect(occupantTags({ ...vs("a", "h1"), muted: true, deafened: true }, true)).toEqual(["Mikro aus", "Ton aus", "Schlüssel fehlt"]);
    expect(occupantTags(vs("a", "h1"), true)).toEqual(["Schlüssel fehlt"]);
    expect(occupantTags({ ...vs("a", "h1"), server_muted: true, muted: true }, false)).toEqual(["vom Moderator stumm", "Mikro aus"]);
  });
  it("meshConnectErrorText explains funk-active and passes everything else through", () => {
    expect(meshConnectErrorText("funk-active")).toBe("Du bist noch in einem Funk-Kanal auf einem Server.");
    expect(meshConnectErrorText(new Error("Falsche PIN"))).toBe("Error: Falsche PIN");
    expect(meshConnectErrorText("Server 500")).toBe("Server 500");
  });
});

describe("funk sessions (fix round 1)", () => {
  const ev = (e: VoiceEvent) => ({ t: "voice", serverId: "S", ev: e }) as const;
  const commit = (channelId: string) => ({ t: "commit", serverId: "S", channelId }) as const;
  it("a switch survives the old session's late events", () => {
    let f = funkReducer(null, { t: "join", serverId: "S", channelId: "A" }, nameOf);
    f = funkReducer(f, commit("A"), nameOf);
    f = funkReducer(f, ev({ t: "transport", udp: true }), nameOf);
    expect(f).toMatchObject({ channelId: "A", state: "in", udp: true });
    // switch to B: A's events arrive while B's join is still on its way
    f = funkReducer(f, { t: "join", serverId: "S", channelId: "B" }, nameOf);
    for (const e of [
      { t: "left", reason: "left" },
      { t: "transport", udp: false },
      { t: "speaking", user_id: "b", on: true },
      { t: "key_missing", user_id: "b", missing: true },
      { t: "loss", bad: true },
      { t: "joined", channel_id: "A" },
    ] as VoiceEvent[]) {
      f = funkReducer(f, ev(e), nameOf);
    }
    expect(f).toMatchObject({ channelId: "B", state: "joining", udp: null, speaking: {}, keyMissing: {}, lossBad: false });
    f = funkReducer(f, commit("B"), nameOf);
    expect(f).toEqual({
      serverId: "S", channelId: "B", state: "in", udp: null, speaking: {}, keyMissing: {}, lossBad: false, e2e: null, notices: [], peers: {},
      targets: {}, whispers: [], commanderLost: null, locked: null, distrusted: [],
    });
    // after the commit a left ends the session
    expect(funkReducer(f, ev({ t: "left", reason: "reset" }), nameOf)).toBeNull();
  });
  it("commit works even when the state was dropped meanwhile", () => {
    expect(funkReducer(null, commit("B"), nameOf)).toMatchObject({ serverId: "S", channelId: "B", state: "in" });
    const other = funkReducer(null, { t: "join", serverId: "S", channelId: "A" }, nameOf);
    expect(funkReducer(other, commit("B"), nameOf)?.channelId).toBe("B");
  });
  it("funkEndsTransmit: every end, switch and interruption stops sending", () => {
    const a = funkReducer(funkReducer(null, { t: "join", serverId: "S", channelId: "A" }, nameOf), commit("A"), nameOf)!;
    expect(funkEndsTransmit(a, null)).toBe(true); // left / removed / Verlassen during a hold
    expect(funkEndsTransmit(a, { ...a, channelId: "B" })).toBe(true);
    expect(funkEndsTransmit(a, { ...a, serverId: "T" })).toBe(true);
    expect(funkEndsTransmit(a, { ...a, state: "interrupted" })).toBe(true);
    expect(funkEndsTransmit(a, { ...a, udp: true })).toBe(false);
    expect(funkEndsTransmit(null, a)).toBe(false);
    expect(funkEndsTransmit({ ...a, state: "interrupted" }, { ...a, state: "interrupted" })).toBe(false);
  });
  it("footer text follows my channel's mode", () => {
    expect(encFooterText(false)).toBe("Funk Standard: Server kann mithören · E2E-Kanäle: Server kann nicht mithören · Text für Serverbetreiber lesbar");
    expect(encFooterText(true)).toBe("Funk in diesem Kanal: E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten. · Text für Serverbetreiber lesbar");
  });
  it("per-person volume: key and clamping", () => {
    expect(peerVolKey("S1", "u-1")).toBe("sa.sgvol.S1.u-1");
    expect(parsePeerVol(null)).toBeNull();
    expect(parsePeerVol("abc")).toBeNull();
    expect(parsePeerVol("150")).toBe(150);
    expect(parsePeerVol("250")).toBe(200);
    expect(parsePeerVol("-3")).toBe(0);
    expect(parsePeerVol("47.6")).toBe(48);
    expect(clampPeerVol(Number.NaN)).toBe(100);
    expect(clampPeerVol(201)).toBe(200);
  });
});

describe("key recipients (final review B-C1)", () => {
  const ev = (e: VoiceEvent) => ({ t: "voice", serverId: "S", ev: e }) as const;
  const peer = (user_id: string, on: boolean) => ev({ t: "peer", user_id, on });
  const inH1 = (): Funk =>
    funkReducer(funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf), { t: "commit", serverId: "S", channelId: "h1" }, nameOf)!;

  it("peer events build the recipient set", () => {
    let f: Funk | null = inH1();
    expect(f.peers).toEqual({});
    f = funkReducer(f, peer("b", true), nameOf);
    f = funkReducer(f, peer("c", true), nameOf);
    expect(f?.peers).toEqual({ b: true, c: true });
    f = funkReducer(f, peer("b", false), nameOf);
    expect(f?.peers).toEqual({ c: true });
  });
  it("while joining, peers count only after the target's joined; commit keeps them", () => {
    let f = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    f = funkReducer(f, peer("old", true), nameOf); // the session being left
    expect(f?.peers).toEqual({});
    f = funkReducer(f, ev({ t: "joined", channel_id: "h1", e2e: true }), nameOf);
    f = funkReducer(f, peer("b", true), nameOf);
    f = funkReducer(f, { t: "commit", serverId: "S", channelId: "h1" }, nameOf);
    expect(f).toMatchObject({ state: "in", e2e: true, peers: { b: true } });
    // a commit for another channel starts clean
    let g = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    g = funkReducer(g, ev({ t: "joined", channel_id: "h1", e2e: false }), nameOf);
    g = funkReducer(g, peer("b", true), nameOf);
    expect(funkReducer(g, { t: "commit", serverId: "S", channelId: "h2" }, nameOf)?.peers).toEqual({});
  });
  it("interrupted resets the peers; the rejoin rebuilds them", () => {
    let f: Funk | null = funkReducer(inH1(), peer("b", true), nameOf);
    f = funkReducer(f, ev({ t: "interrupted" }), nameOf);
    expect(f?.peers).toEqual({});
    f = funkReducer(f, ev({ t: "joined", channel_id: "h1", e2e: true }), nameOf);
    f = funkReducer(f, peer("c", true), nameOf);
    expect(f?.peers).toEqual({ c: true });
  });
  it("the occupant list is the union of the snapshot and my peers", () => {
    const s = snap();
    s.members = [member("a", [], true), member("b", [], true), member("c", [], true)];
    s.members[1].name = "Bert";
    s.members[2].name = "Cora";
    s.voice = [vs("a", "h1"), vs("b", "h1"), vs("c", "h2")];
    const peers = { b: true, c: true, "zz-unknown-user-id": true } as Record<string, true>;
    const occ = channelOccupants(s, "h1", peers);
    expect(occ.map((o) => o.userId)).toEqual(["a", "b", "c", "zz-unknown-user-id"]);
    expect(occ.find((o) => o.userId === "c")).toMatchObject({ member: { name: "Cora" }, state: null });
    expect(occ.find((o) => o.userId === "zz-unknown-user-id")).toMatchObject({ member: null, state: null });
    expect(occ.find((o) => o.userId === "b")?.state).toEqual(vs("b", "h1"));
    // without a session (or for another channel) only the snapshot counts
    expect(channelOccupants(s, "h1", null).map((o) => o.userId)).toEqual(["a", "b"]);
    expect(unlistedPeers(s, "h1", peers)).toEqual(["c", "zz-unknown-user-id"]);
    expect(unlistedPeers(s, "h1", { b: true })).toEqual([]);
    expect(shortId("zz-unknown-user-id")).toBe("zz-unkno");
  });
  it("an unlisted recipient is tagged like a missing key", () => {
    expect(occupantTags(null, false, true)).toEqual(["nicht in der Kanalliste"]);
    expect(occupantTags(null, true, true)).toEqual(["Schlüssel fehlt", "nicht in der Kanalliste"]);
    expect(occupantTags(vs("a", "h1"), false, false)).toEqual([]);
  });
  it("the occupant tag needs no grace, only the bar notice waits", () => {
    // A server toggling the list faster than the grace cannot keep the tag away.
    const s = snap();
    s.members = [member("c", [], true)];
    const ids = unlistedPeers(s, "h1", { c: true });
    expect(ids).toEqual(["c"]);
    const occ = channelOccupants(s, "h1", { c: true });
    expect(occupantTags(occ[0].state, false, ids.includes(occ[0].userId))).toEqual(["nicht in der Kanalliste"]);
    expect(longHidden(trackSince({}, ids, 0), ids, 0)).toEqual([]);
  });
  it("a mismatch counts for the bar only after it lasted more than 2 s", () => {
    let since = trackSince({}, ["b"], 1000);
    expect(since).toEqual({ b: 1000 });
    expect(longHidden(since, ["b"], 3000)).toEqual([]);
    expect(nextHiddenDue(since, ["b"], 3000)).toBe(1);
    expect(longHidden(since, ["b"], 3001)).toEqual(["b"]);
    expect(nextHiddenDue(since, ["b"], 3001)).toBeNull();
    // still mismatching: the first time is kept; a new one starts its own clock
    since = trackSince(since, ["b", "c"], 2500);
    expect(since).toEqual({ b: 1000, c: 2500 });
    expect(longHidden(since, ["b", "c"], 3500)).toEqual(["b"]);
    expect(nextHiddenDue(since, ["b", "c"], 3500)).toBe(1001);
    // resolved: forgotten, a later mismatch starts again
    since = trackSince(since, ["c"], 4000);
    expect(since).toEqual({ c: 2500 });
    since = trackSince(since, ["b", "c"], 4100);
    expect(longHidden(since, ["b", "c"], 5000)).toEqual(["c"]);
    // ids no longer mismatching never count, even with an old entry
    expect(longHidden({ b: 0 }, [], 10000)).toEqual([]);
    expect(nextHiddenDue({}, [], 0)).toBeNull();
  });
  it("the bar notice names the count, singular and plural, by mode", () => {
    expect(unlistedNotice(0, true)).toBeNull();
    expect(unlistedNotice(1, true)).toBe("Dein Client sendet Schlüssel an einen Teilnehmer, den der Server nicht im Kanal anzeigt.");
    expect(unlistedNotice(3, true)).toBe("Dein Client sendet Schlüssel an 3 Teilnehmer, die der Server nicht im Kanal anzeigt.");
    expect(unlistedNotice(1, false)).toBe("Dein Client führt einen Teilnehmer im Kanal, den der Server nicht anzeigt.");
    expect(unlistedNotice(2, null)).toBe("Dein Client führt 2 Teilnehmer im Kanal, die der Server nicht anzeigt.");
  });
});

describe("final review (C items)", () => {
  const ev = (e: VoiceEvent) => ({ t: "voice", serverId: "S", ev: e }) as const;
  const inH1 = (): Funk =>
    funkReducer(funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf), { t: "commit", serverId: "S", channelId: "h1" }, nameOf)!;

  it("C-I1: a mode change across a reconnect gives one name-less notice", () => {
    let f: Funk | null = funkReducer(inH1(), ev({ t: "joined", channel_id: "h1", e2e: true }), nameOf);
    f = funkReducer(f, ev({ t: "interrupted" }), nameOf);
    f = funkReducer(f, ev({ t: "joined", channel_id: "h1", e2e: false }), nameOf);
    f = funkReducer(f, ev({ t: "mode_changed", channel_id: "h1", e2e: false, by: "" }), nameOf);
    expect(f?.notices).toEqual([modeNotice(false, "")]);
    expect(f?.e2e).toBe(false);
    expect(f?.state).toBe("in");
  });
  it("C-M2: interrupted forgets the transport and the loss warning", () => {
    let f: Funk | null = funkReducer(inH1(), ev({ t: "transport", udp: true }), nameOf);
    f = funkReducer(f, ev({ t: "loss", bad: true }), nameOf);
    f = funkReducer(f, ev({ t: "interrupted" }), nameOf);
    expect(f).toMatchObject({ udp: null, lossBad: false });
  });
  it("C-M1: restore takes mode and transport from the shell", () => {
    const f = funkReducer(null, { t: "restore", serverId: "S", channelId: "h1", e2e: true, udp: false }, nameOf);
    expect(f).toEqual({
      serverId: "S", channelId: "h1", state: "in", udp: false, speaking: {}, keyMissing: {}, lossBad: false, e2e: true, notices: [], peers: {},
      targets: {}, whispers: [], commanderLost: null, locked: null, distrusted: [],
    });
    const g = funkReducer(null, { t: "restore", serverId: "S", channelId: "h1", e2e: null, udp: null }, nameOf);
    expect(g).toMatchObject({ e2e: null, udp: null });
  });
  it("C-M5: a session the shell no longer has is over", () => {
    expect(voiceCurrentGone(null, "S", "h1")).toBe(true);
    expect(voiceCurrentGone({ server_id: "S", channel_id: "h2", e2e: null, udp: null }, "S", "h1")).toBe(true);
    expect(voiceCurrentGone({ server_id: "T", channel_id: "h1", e2e: null, udp: null }, "S", "h1")).toBe(true);
    expect(voiceCurrentGone({ server_id: "S", channel_id: "h1", e2e: true, udp: true }, "S", "h1")).toBe(false);
  });
  it("C-M7: voice texts", () => {
    expect(errorText("voice-busy")).toBe("Funk ist gerade beschäftigt. Versuche es gleich noch einmal.");
    expect(errorText("bad-identity")).toBe("Die Identität für diesen Server konnte nicht geladen werden.");
    expect(errorText("invalid-device")).toBe("Das gewählte Audiogerät ist ungültig.");
    expect(errorText("invalid-channel-id")).toBe("Ungültiger Kanal.");
    expect(voiceLeftText("mode-changed")).toBe("Der Modus des Kanals hat sich geändert. Bitte erneut betreten.");
    expect(voiceLeftText("reset")).toBe("Der Kanal wurde neu gestartet. Bitte erneut betreten.");
  });
});

// ------------------------------------------------------------------ whispers

const wl = (slot: number, name: string, channels: string[] = [], users: string[] = [], key: string | null = null): WhisperList => ({
  slot, name, channels, users, pins: {}, key,
});

describe("whisper lists", () => {
  it("storage keys", () => {
    expect(whisperListsKey("S1")).toBe("sa.sg.whisper.S1");
    expect(CMD_KEY_STORAGE).toBe("sa.sg.cmdkey");
    expect(COMMAND_SLOT).toBe(9);
  });
  it("cleaning trims the name, dedupes ids and refuses malformed lists", () => {
    expect(cleanWhisperList({ slot: 2, name: "  Alle Staffeln ", channels: ["h1", "h1", "h2"], users: ["b"], key: "KeyF" })).toEqual(
      wl(2, "Alle Staffeln", ["h1", "h2"], ["b"], "KeyF"),
    );
    expect(cleanWhisperList({ slot: 1, name: "x", channels: [], users: [], key: "" })?.key).toBeNull();
    expect(cleanWhisperList({ slot: 1, name: "x".repeat(80), channels: [], users: [] })?.name).toHaveLength(32);
    for (const bad of [
      null,
      "x",
      { slot: 0, name: "x", channels: [], users: [] },
      { slot: 9, name: "x", channels: [], users: [] },
      { slot: 1.5, name: "x", channels: [], users: [] },
      { slot: 1, name: "   ", channels: [], users: [] },
      { slot: 1, name: "x", channels: "h1", users: [] },
      { slot: 1, name: "x", channels: [1], users: [] },
      { slot: 1, name: "x", channels: [""], users: [] },
      { slot: 1, name: "x", channels: Array.from({ length: 33 }, (_, i) => `c${i}`), users: [] },
      { slot: 1, name: "x", channels: [], users: Array.from({ length: 65 }, (_, i) => `u${i}`) },
    ]) {
      expect(cleanWhisperList(bad)).toBeNull();
    }
  });
  it("loading drops malformed entries, keeps one list per slot and sorts by slot", () => {
    expect(loadWhisperLists(null)).toEqual([]);
    expect(loadWhisperLists("not json")).toEqual([]);
    expect(loadWhisperLists("{}")).toEqual([]);
    const raw = JSON.stringify([wl(3, "C"), { slot: 12, name: "bad" }, wl(1, "A", ["h1"]), wl(3, "Doppelt"), "junk"]);
    expect(loadWhisperLists(raw)).toEqual([wl(1, "A", ["h1"]), wl(3, "C")]);
    const many = JSON.stringify(Array.from({ length: 12 }, (_, i) => wl((i % 8) + 1, `L${i}`)));
    expect(loadWhisperLists(many)).toHaveLength(8);
  });
  it("freeSlot is the lowest unused slot", () => {
    expect(freeSlot([])).toBe(1);
    expect(freeSlot([wl(1, "A"), wl(3, "C")])).toBe(2);
    expect(freeSlot(Array.from({ length: 8 }, (_, i) => wl(i + 1, "x")))).toBeNull();
  });
  it("the shell gets slots, channels and persons, nothing local", () => {
    expect(listsForShell([wl(2, "Geheim", ["h1"], ["b"], "KeyF")])).toEqual([{ slot: 2, channels: ["h1"], users: ["b"] }]);
  });
  it("entries carry current names and mark what no longer exists", () => {
    const s = snap();
    const e = listEntries(s, wl(1, "L", ["h1", "weg-kanal-0001"], ["b", "weg-user-0001"]));
    expect(e.channels[0]).toMatchObject({ id: "h1", gone: false });
    expect(e.channels[0].name).toBe(s.channels[0].name);
    expect(e.channels[1].gone).toBe(true);
    expect(e.users[0]).toMatchObject({ id: "b", gone: false });
    expect(e.users[1].gone).toBe(true);
    expect(GONE_TAG).toBe("gibt es nicht mehr");
  });
  it("a key already in use is refused with the name of what uses it", () => {
    const lists = [wl(1, "Staffel", [], [], "KeyF"), wl(2, "Stab", [], [], null)];
    const bindings = [{ label: "Sprechtaste", code: "Space" }, { label: "Stumm", code: null }];
    expect(whisperKeyClash(lists, "KeyG", bindings, "KeyF", 2)).toBe("Flüsterliste „Staffel“");
    expect(whisperKeyClash(lists, "KeyG", bindings, "KeyF", 1)).toBeNull();
    expect(whisperKeyClash(lists, "KeyG", bindings, "KeyG", 2)).toBe("Führungskreis");
    expect(whisperKeyClash(lists, "KeyG", bindings, "KeyG", COMMAND_SLOT)).toBeNull();
    expect(whisperKeyClash(lists, "KeyG", bindings, "Space", 2)).toBe("Sprechtaste");
    expect(whisperKeyClash(lists, "KeyG", bindings, "KeyF", COMMAND_SLOT)).toBe("Flüsterliste „Staffel“");
    expect(whisperKeyClash(lists, null, bindings, "KeyX", 2)).toBeNull();
  });
  it("talk keys for the shell: one per list with a key, the commander key only for a commander", () => {
    const lists = [wl(1, "A", [], [], "KeyF"), wl(2, "B"), wl(8, "H", [], [], "KeyH")];
    expect(funkTalkKeys(lists, "KeyG", false)).toEqual([{ id: "w:1", code: "KeyF" }, { id: "w:8", code: "KeyH" }]);
    expect(funkTalkKeys(lists, "KeyG", true)).toEqual([{ id: "w:1", code: "KeyF" }, { id: "w:8", code: "KeyH" }, { id: "cmd", code: "KeyG" }]);
    expect(funkTalkKeys([], null, true)).toEqual([]);
    expect(talkIdSlot("w:1")).toBe(1);
    expect(talkIdSlot("w:8")).toBe(8);
    expect(talkIdSlot("cmd")).toBe(9);
    for (const bad of ["w:0", "w:9", "w:", "all", "c:alpha", "w:11", "CMD"]) expect(talkIdSlot(bad)).toBeNull();
  });
});

describe("whisper state in the Funk reducer", () => {
  const inFunk = (): Funk => {
    let f = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "joined", channel_id: "h1", e2e: false } }, nameOf);
    return funkReducer(f, { t: "commit", serverId: "S", channelId: "h1" }, nameOf)!;
  };
  const ev = (f: Funk | null, e: VoiceEvent) => funkReducer(f, { t: "voice", serverId: "S", ev: e }, nameOf);
  it("a target event replaces that slot and keeps held recipients apart", () => {
    let f = ev(inFunk(), {
      t: "target", slot: 2,
      recipients: [{ user_id: "b", kind: "direct", held: null }, { user_id: "x", kind: "direct", held: "not-listed" }],
      dropped: ["h9"],
    })!;
    expect(f.targets[2]).toEqual({
      recipients: [{ userId: "b", kind: "direct", held: null }, { userId: "x", kind: "direct", held: "not-listed" }],
      dropped: ["h9"],
    });
    expect(targetCount(f, 2)).toBe(1);
    expect(targetCount(f, 3)).toBe(0);
    expect(targetCount(null, 2)).toBe(0);
    f = ev(f, { t: "target", slot: 2, recipients: [], dropped: [] })!;
    expect(targetCount(f, 2)).toBe(0);
    f = ev(f, { t: "target", slot: 9, recipients: [{ user_id: "b", kind: "command", held: null }], dropped: [] })!;
    expect(targetCount(f, 9)).toBe(1);
  });
  it("whisper lines appear, flag a missing key and go", () => {
    let f = ev(inFunk(), { t: "whisper", user_id: "b", kind: "direct", on: true })!;
    expect(f.whispers).toEqual([{ userId: "b", kind: "direct", active: true, keyMissing: false }]);
    f = ev(f, { t: "whisper", user_id: "b", kind: "direct", on: false })!;
    expect(f.whispers).toEqual([]);
    // A whisper that cannot be opened is shown as such, until the key arrives.
    f = ev(f, { t: "whisper_key_missing", user_id: "b", kind: "announce", missing: true })!;
    expect(f.whispers).toEqual([{ userId: "b", kind: "announce", active: false, keyMissing: true }]);
    f = ev(f, { t: "whisper", user_id: "b", kind: "announce", on: true })!;
    expect(f.whispers).toEqual([{ userId: "b", kind: "announce", active: true, keyMissing: false }]);
    f = ev(f, { t: "whisper_key_missing", user_id: "b", kind: "announce", missing: false })!;
    f = ev(f, { t: "whisper", user_id: "b", kind: "announce", on: false })!;
    expect(f.whispers).toEqual([]);
    // Two kinds of the same person are two lines.
    f = ev(f, { t: "whisper", user_id: "b", kind: "direct", on: true })!;
    f = ev(f, { t: "whisper", user_id: "b", kind: "command", on: true })!;
    expect(f.whispers.map((w) => w.kind)).toEqual(["direct", "command"]);
  });
  it("an interruption and a new session clear targets and lines; leaving clears all", () => {
    let f = ev(inFunk(), { t: "target", slot: 1, recipients: [{ user_id: "b", kind: "direct", held: null }], dropped: [] })!;
    f = ev(f, { t: "whisper", user_id: "b", kind: "direct", on: true })!;
    const cut = ev(f, { t: "interrupted" })!;
    expect(cut.targets).toEqual({});
    expect(cut.whispers).toEqual([]);
    const again = ev(cut, { t: "joined", channel_id: "h1", e2e: false })!;
    expect(again.targets).toEqual({});
    expect(ev(again, { t: "left", reason: "left" })).toBeNull();
  });
  it("a refused commander restore is kept until dismissed, also across the rejoin", () => {
    let f = ev(inFunk(), { t: "interrupted" })!;
    f = ev(f, { t: "joined", channel_id: "h1", e2e: false })!;
    f = ev(f, { t: "commander_lost", taken: true })!;
    expect(f.commanderLost).toBe("taken");
    expect(ev(f, { t: "commander_lost", taken: false })!.commanderLost).toBe("refused");
    f = funkReducer(f, { t: "dismiss_commander_lost" }, nameOf)!;
    expect(f.commanderLost).toBeNull();
    expect(funkReducer(f, { t: "dismiss_commander_lost" }, nameOf)).toBe(f);
    expect(commanderLostText("taken")).toContain("einen anderen");
    expect(commanderLostText("refused")).toContain("nicht wieder übernehmen");
  });
  it("while a join is on its way, whisper events count only after its joined", () => {
    let f = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    // Still the old session's.
    f = ev(f, { t: "target", slot: 1, recipients: [{ user_id: "b", kind: "direct", held: null }], dropped: [] });
    expect(f!.targets).toEqual({});
    f = ev(f, { t: "joined", channel_id: "h1", e2e: false });
    f = ev(f, { t: "target", slot: 1, recipients: [{ user_id: "b", kind: "direct", held: null }], dropped: [] });
    expect(targetCount(f, 1)).toBe(1);
    const committed = funkReducer(f, { t: "commit", serverId: "S", channelId: "h1" }, nameOf);
    expect(targetCount(committed, 1)).toBe(1);
  });
});

describe("whisper texts and menus", () => {
  it("receive lines", () => {
    expect(whisperLine("Anna", "direct", false)).toBe("◂ Anna · an dich");
    expect(holdTip([])).toBe("Halten zum Flüstern. Dein eigener Kanal hört dich dabei nicht.");
    expect(holdTip(["Kira", "Mo"])).toBe("Halten zum Flüstern. Dein eigener Kanal hört dich dabei nicht. Es hört dich: Kira, Mo.");
    expect(holdTip(["a", "b", "c"], 2)).toMatch(/Es hört dich: a, b und 1 weitere\.$/);
    expect(whisperLine("Anna", "announce", false)).toBe("◂ Anna · Durchsage");
    expect(whisperLine("Anna", "command", false)).toBe("◂ Anna · Führungskreis");
    expect(whisperLine("Anna", "direct", true)).toBe("◂ Anna · Schlüssel fehlt");
  });
  it("sending label names the target", () => {
    const lists = [wl(2, "Alle Staffeln")];
    expect(sendingLabel(0, lists)).toBe("SENDET");
    // The talk button never claims to send for a member a moderator muted.
    expect(talkLabel({ serverMuted: false, latched: false, live: false })).toBe("Sprechen");
    expect(talkLabel({ serverMuted: false, latched: false, live: true })).toBe("SENDET");
    expect(talkLabel({ serverMuted: false, latched: true, live: true })).toBe("DAUERSENDEN");
    expect(talkLabel({ serverMuted: true, latched: true, live: true })).toBe("Stumm (Moderation)");
    expect(sendingLabel(2, lists)).toBe("SENDET an Alle Staffeln");
    expect(sendingLabel(9, lists)).toBe("SENDET an Führungskreis");
    expect(sendingLabel(5, lists)).toBe("SENDET");
  });
  it("fixed wording", () => {
    expect(WHISPER_FOOTER).toBe("Flüstern kann der Server nicht mithören. Er sieht, wer wem flüstert.");
    expect(SERVER_DECIDES).toBe("Wer in einem Kanal ist und wer Commander ist, bestimmt der Server.");
    expect(NOBODY_REACHABLE).toBe("niemand erreichbar");
    expect(droppedNotice("Hangar")).toBe("Kanal Hangar zu groß, nicht erreicht");
    expect(errText("commander-taken")).toBe("Dieser Kanal hat schon einen Commander.");
    expect(heldText("not-listed")).toBe("nicht freigegeben: vom Server genannt, aber nicht in deiner Liste");
    expect(heldText("not-in-channel")).toBe("nicht freigegeben: vom Server genannt, aber nicht in deiner Liste");
    expect(heldText("unusable")).toContain("Schlüssel");
    expect(heldText("no-view")).toContain("Kanalliste");
    expect(heldText("not-commander")).toContain("Commander");
  });
  it("recipients my list does not explain are found", () => {
    const s = { voice: [vs("b", "h1"), vs("c", "h2")] };
    const list = { channels: ["h1"], users: ["d"] };
    const r = (userId: string) => ({ userId, kind: "announce" as const, held: null });
    expect(unexpectedRecipients(s, list, [r("b"), r("c"), r("d"), r("x")])).toEqual(["c", "x"]);
    expect(unexpectedRecipients(s, { channels: [], users: ["b"] }, [r("b"), r("c")])).toEqual(["c"]);
  });
  it("commander menu entries follow the rights and the channel list", () => {
    const voice = [vs("a", "h1"), { ...vs("b", "h1"), commander: true }, vs("c", "h2")];
    const s = { voice };
    expect(isCommander(s, "b")).toBe(true);
    expect(isCommander(s, "a")).toBe(false);
    const all = PERM.CHANNEL_COMMANDER + PERM.MANAGE_COMMANDERS;
    // Myself.
    expect(commanderItems(PERM.CHANNEL_COMMANDER, "a", "a", s)).toEqual([{ label: "Commander werden", userId: "a", on: true }]);
    expect(commanderItems(0, "a", "a", s)).toEqual([]);
    expect(commanderItems(0, "b", "b", s)).toEqual([{ label: "Commander abgeben", userId: "b", on: false }]);
    // Others need MANAGE_COMMANDERS.
    expect(commanderItems(all, "a", "c", s)).toEqual([{ label: "Zum Commander machen", userId: "c", on: true }]);
    expect(commanderItems(all, "a", "b", s)).toEqual([{ label: "Commander entziehen", userId: "b", on: false }]);
    expect(commanderItems(PERM.CHANNEL_COMMANDER, "a", "c", s)).toEqual([]);
    // Nobody outside voice can be a commander.
    expect(commanderItems(all, "a", "z", s)).toEqual([]);
    expect(PERM.MANAGE_COMMANDERS).toBe(65536);
  });
  it("block entry toggles and is absent for myself", () => {
    expect(blockItem([], "a", "b")).toEqual({ label: "Flüstern blockieren", on: true });
    expect(blockItem(["b"], "a", "b")).toEqual({ label: "Flüstern wieder erlauben", on: false });
    expect(blockItem(["b"], "a", "a")).toBeNull();
  });
  it("the snapshot tracks my block list and the commander flag", () => {
    let s = deepFreeze(snap());
    s = applyDelta(s, { t: "whisper_block", req: 1, user_id: "b", on: true });
    s = applyDelta(s, { t: "whisper_block", req: 2, user_id: "b", on: true });
    expect(s.whisper_blocks).toEqual(["b"]);
    s = applyDelta(s, { t: "voice_state", user_id: "b", state: { ...vs("b", "h1"), commander: true } });
    expect(isCommander(s, "b")).toBe(true);
    s = applyDelta(s, { t: "member_left", user_id: "b" });
    expect(s.whisper_blocks).toEqual([]);
    expect(isCommander(s, "b")).toBe(false);
    s = applyDelta(s, { t: "whisper_block", req: 3, user_id: "c", on: true });
    s = applyDelta(s, { t: "whisper_block", req: 4, user_id: "c", on: false });
    expect(s.whisper_blocks).toEqual([]);
    // The voice-session messages never touch the snapshot.
    const before = s;
    expect(applyDelta(s, { t: "voice_target", req: null, slot: 9, members: [], dropped: [] })).toBe(before);
    expect(applyDelta(s, { t: "voice_target_dropped", slot: 1, dropped: [] })).toBe(before);
  });
});

describe("text heads in the snapshot", () => {
  const m = (channel_id: string, seq: number) => ({ origin: "s", id: `m${seq}`, channel_id, seq, author: "a", at: 1, edited_at: null, text: "x", reply: null, files: [], previews: [], gif: null, reactions: [], mentions: { everyone: false, roles: [] } });
  it("follow new messages, mine and others', and never move back", () => {
    let s = applyDelta(snap(), { t: "msg_posted", message: m("h1", 1) });
    s = applyDelta(s, { t: "msg_sent", req: 3, message: m("h1", 2) });
    s = applyDelta(s, { t: "msg_posted", message: m("h2", 7) });
    expect([...s.text_heads].sort((a, b) => a.channel_id.localeCompare(b.channel_id))).toEqual([
      { channel_id: "h1", last_seq: 2 },
      { channel_id: "h2", last_seq: 7 },
    ]);
    const same = applyDelta(s, { t: "msg_posted", message: m("h1", 1) });
    expect(same).toBe(s);
  });
  it("edits, deletions and pages do not touch the snapshot; a deleted channel loses its head", () => {
    const s = applyDelta(snap(), { t: "msg_posted", message: m("h1", 1) });
    expect(applyDelta(s, { t: "msg_changed", message: { ...m("h1", 1), text: null } })).toBe(s);
    expect(applyDelta(s, { t: "msg_page", req: 1, channel_id: "h1", messages: [], more: false })).toBe(s);
    expect(applyDelta(s, { t: "channel_deleted", id: "h1" }).text_heads).toEqual([]);
    expect(PERM.MANAGE_MESSAGES).toBe(131072);
  });
});

describe("Nur E2E senden", () => {
  const funk = (over: Partial<Funk>): Funk => ({
    ...funkReducer(funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf), { t: "commit", serverId: "S", channelId: "h1" }, nameOf)!,
    ...over,
  });
  it("storage key and text", () => {
    expect(e2eOnlyKey("S1")).toBe("sa.sg.e2eonly.S1");
    expect(STANDARD_BLOCKED_TEXT).toContain("Standard-Modus");
  });
  it("off, or outside Funk, nothing is blocked", () => {
    expect(standardBlocked(null, true)).toBe(false);
    expect(standardBlocked(funk({ e2e: false, locked: true }), false)).toBe(false);
  });
  it("an encrypted channel is never blocked", () => {
    expect(standardBlocked(funk({ e2e: true }), true)).toBe(false);
  });
  it("a standard channel is blocked until the voice core reports it free", () => {
    let f: Funk | null = funk({ e2e: false });
    // Nothing reported yet for this session: blocked.
    expect(standardBlocked(f, true)).toBe(true);
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "channel_lock", locked: true } }, nameOf);
    expect(standardBlocked(f, true)).toBe(true);
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "channel_lock", locked: false } }, nameOf);
    expect(standardBlocked(f, true)).toBe(false);
  });
  it("the answer to my agreement frees the channel, also when no event follows", () => {
    let f: Funk | null = funk({ e2e: false });
    f = funkReducer(f, { t: "standard_allowed" }, nameOf);
    expect(f!.locked).toBe(false);
    expect(standardBlocked(f, true)).toBe(false);
    expect(funkReducer(f, { t: "standard_allowed" }, nameOf)).toBe(f);
    expect(funkReducer(null, { t: "standard_allowed" }, nameOf)).toBeNull();
  });
  it("a new session knows nothing of an old agreement: a reconnect asks again", () => {
    let f: Funk | null = funk({ e2e: false, locked: false });
    expect(standardBlocked(f, true)).toBe(false);
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "interrupted" } }, nameOf);
    expect(f!.locked).toBeNull();
    expect(standardBlocked(f, true)).toBe(true);
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "joined", channel_id: "h1", e2e: false } }, nameOf);
    expect(standardBlocked(f, true)).toBe(true);
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "channel_lock", locked: true } }, nameOf);
    expect(standardBlocked(f, true)).toBe(true);
  });
  it("the lock of a session that is still joining is kept once its mode is known", () => {
    let f: Funk | null = funkReducer(null, { t: "join", serverId: "S", channelId: "h1" }, nameOf);
    // An older session's report is dropped.
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "channel_lock", locked: false } }, nameOf);
    expect(f!.locked).toBeNull();
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "joined", channel_id: "h1", e2e: false } }, nameOf);
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "channel_lock", locked: true } }, nameOf);
    f = funkReducer(f, { t: "commit", serverId: "S", channelId: "h1" }, nameOf);
    expect(f!.locked).toBe(true);
  });
});

describe("whisper setup for the shell", () => {
  const wl = (slot: number, users: string[], pins: Record<string, string>): WhisperList => ({ slot, name: `L${slot}`, channels: [], users, pins, key: null });
  it("lists and every expected fingerprint travel together", () => {
    const t = trustForShell([wl(2, ["b", "c"], { b: "AAAA", c: "CCCC" }), wl(1, ["b", "d"], { b: "BBBB" })], { z: "EEEE", b: "AAAA" });
    expect(t.lists).toEqual([
      { slot: 2, channels: [], users: ["b", "c"] },
      { slot: 1, channels: [], users: ["b", "d"] },
    ]);
    // b is expected with both fingerprints it was chosen with (one of them
    // is wrong whatever it shows), an unpinned person (d) with none, and a
    // confirmed contact outside every list is in it too.
    expect(t.expected).toEqual([
      { user: "b", fingerprint: "AAAA" },
      { user: "b", fingerprint: "BBBB" },
      { user: "c", fingerprint: "CCCC" },
      { user: "z", fingerprint: "EEEE" },
    ]);
  });
  it("equal setups serialize equally, whatever the order of the confirmations", () => {
    const a = trustForShell([wl(1, ["b"], { b: "AAAA" })], { x: "1", y: "2" });
    const b = trustForShell([wl(1, ["b"], { b: "AAAA" })], { y: "2", x: "1" });
    expect(JSON.stringify(a)).toBe(JSON.stringify(b));
    expect(trustForShell([], {})).toEqual({ lists: [], expected: [] });
    // A stored value that is no fingerprint is expected as one nobody shows.
    expect(trustForShell([], { x: "—", y: "", z: "4F2A 91C0" }).expected).toEqual([
      { user: "x", fingerprint: "00" },
      { user: "y", fingerprint: "00" },
      { user: "z", fingerprint: "4F2A 91C0" },
    ]);
  });
  it("a revision is always newer than the last one and than an earlier run", () => {
    expect(nextTrustRev(0, 1700000000000.7)).toBe(1700000000000);
    expect(nextTrustRev(1700000000000, 1700000000000)).toBe(1700000000001);
    // The clock went back: still newer.
    expect(nextTrustRev(1700000000005, 1600000000000)).toBe(1700000000006);
  });
  it("the core's report of who it holds back is kept, a new one replaces it", () => {
    let f: Funk | null = funkReducer(null, { t: "restore", serverId: "S", channelId: "h1", e2e: true, udp: true }, () => "");
    expect(f!.distrusted).toEqual([]);
    f = funkReducer(f, { t: "trust_ack", distrusted: ["b"] }, () => "");
    expect(f!.distrusted).toEqual(["b"]);
    f = funkReducer(f, { t: "voice", serverId: "S", ev: { t: "trust", rev: 7, distrusted: ["b", "c"] } }, () => "");
    expect(f!.distrusted).toEqual(["b", "c"]);
    expect(heldText("no-trust")).toContain("noch nicht bestätigt");
    expect(TRUST_FAILED_TEXT).toContain("gesperrt");
    expect(TRUST_PENDING_TEXT).toContain("gesperrt");
  });
});

describe("confirmed contacts", () => {
  it("storage", () => {
    expect(confirmedKey("S1")).toBe("sa.sg.confirmed.S1");
    expect(loadConfirmed(null)).toEqual({});
    expect(loadConfirmed("x")).toEqual({});
    expect(loadConfirmed("[1]")).toEqual({});
    expect(loadConfirmed(JSON.stringify({ a: "FP-A", b: 7, "": "x", c: "" }))).toEqual({ a: "FP-A" });
  });
  it("unknown, confirmed and changed are told apart", () => {
    const c = { b: "FP-B" };
    expect(trustOf(c, "a", "FP-A")).toBe("unknown");
    expect(trustOf(c, "b", "FP-B")).toBe("confirmed");
    expect(trustOf(c, "b", "FP-X")).toBe("changed");
    // Confirmed once, current fingerprint not computed yet: not trusted yet.
    expect(trustOf(c, "b", null)).toBe("checking");
    expect(trustOf(c, "toString", "x")).toBe("unknown");
    expect(TRUST_BADGE.confirmed).toBe("BESTÄTIGT");
    expect(TRUST_BADGE.changed).toBe("GEÄNDERT");
    expect(TRUST_BADGE.unknown).toBeNull();
  });
  it("a changed or unchecked contact gets no whisper key; a never confirmed one is not affected", () => {
    const c = { b: "FP-B", c: "FP-C", d: "FP-D" };
    const fps: Record<string, string | null> = { a: "FP-A", b: "FP-B", c: "FP-NEU", d: null };
    expect(distrustedUsers(c, (id) => fps[id] ?? null)).toEqual(["c", "d"]);
    expect(distrustedUsers({}, () => null)).toEqual([]);
    // A member that left and came back with other keys (same id) shows as changed.
    expect(distrustedUsers({ b: "FP-B" }, () => "FP-ANDERS")).toEqual(["b"]);
    expect(heldText("changed")).toContain("Fingerabdruck");
  });
  it("menu entries per state", () => {
    expect(trustItem("unknown")).toEqual([{ label: "Fingerabdruck bestätigen", confirm: true }]);
    expect(trustItem("confirmed")).toEqual([{ label: "Bestätigung aufheben", confirm: false }]);
    expect(trustItem("changed").map((i) => i.label)).toEqual(["Neuen Fingerabdruck bestätigen", "Bestätigung aufheben"]);
    expect(trustItem("checking")).toEqual([]);
  });
});

import { modeEntries as _modeEntries, whisperMode as _whisperMode } from "./singularity";

describe("whisper modes", () => {
  it("a list of channels only is a room list, everything else a group list", () => {
    expect(_whisperMode({ channels: ["c"], users: [] })).toBe("room");
    expect(_whisperMode({ channels: [], users: ["u"] })).toBe("group");
    expect(_whisperMode({ channels: [], users: [] })).toBe("group");
    // A list from before the modes that holds both.
    expect(_whisperMode({ channels: ["c"], users: ["u"] })).toBe("group");
  });
  it("a mode keeps its own kind of entry only", () => {
    expect(_modeEntries("group", ["c"], ["u"])).toEqual({ channels: [], users: ["u"] });
    expect(_modeEntries("room", ["c"], ["u"])).toEqual({ channels: ["c"], users: [] });
  });
});

import { pinMismatches as _pinMismatches, pinUsers as _pinUsers } from "./singularity";

describe("whisper list pins", () => {
  const cur = (m: Record<string, string>) => (id: string) => m[id] ?? null;
  it("a chosen person keeps its first fingerprint, a new one gets the current", () => {
    expect(_pinUsers(["a", "b", "c"], { a: "OLD" }, cur({ a: "NEW", b: "B1" }))).toEqual({ a: "OLD", b: "B1" });
  });
  it("a person removed from the list loses its pin", () => {
    expect(_pinUsers(["b"], { a: "A1", b: "B1" }, cur({}))).toEqual({ b: "B1" });
  });
  it("a pinned person with another or no fingerprint is a mismatch; an unpinned one is not", () => {
    const lists: { users: string[]; pins: Record<string, string> }[] = [
      { users: ["a", "b", "c"], pins: { a: "A1", b: "B1" } },
      { users: ["d"], pins: { d: "D1" } },
    ];
    expect(_pinMismatches(lists, cur({ a: "A1", b: "B2", c: "C9" }))).toEqual(["b", "d"]);
  });
  it("stored pins survive cleaning only for listed users", () => {
    expect(cleanWhisperList({ slot: 1, name: "x", channels: [], users: ["a"], pins: { a: "A1", z: "Z1", b: 3 } })?.pins).toEqual({ a: "A1" });
    expect(cleanWhisperList({ slot: 1, name: "x", channels: [], users: ["a"] })?.pins).toEqual({});
  });
});

describe("protocol 13: mention heads and the events that leave the snapshot alone", () => {
  const head = (channel_id: string, direct: number, broad: number) => ({ channel_id, direct, broad });

  it("a mention replaces the head of its channel", () => {
    let s = applyDelta(snap(), { t: "mentioned", channel_id: "h1", id: "m1", seq: 4, author: "b", broad: false, head: head("h1", 1, 0) });
    expect(s.mentions).toEqual([head("h1", 1, 0)]);
    s = applyDelta(s, { t: "mentioned", channel_id: "h1", id: "m2", seq: 5, author: "b", broad: true, head: head("h1", 1, 1) });
    s = applyDelta(s, { t: "mentioned", channel_id: "h2", id: "m3", seq: 1, author: "b", broad: true, head: head("h2", 0, 1) });
    expect(s.mentions).toEqual([head("h1", 1, 1), head("h2", 0, 1)]);
  });

  it("a head without a count is removed", () => {
    const s0 = { ...snap(), mentions: [head("h1", 2, 1), head("h2", 0, 1)] };
    const s = applyDelta(s0, { t: "mentions_changed", head: head("h1", 0, 0) });
    expect(s.mentions).toEqual([head("h2", 0, 1)]);
    expect(applyDelta(s, { t: "mentions_changed", head: head("h2", 0, 3) }).mentions).toEqual([head("h2", 0, 3)]);
    // Nothing known, nothing to remove: the very same snapshot.
    const s1 = snap();
    expect(applyDelta(s1, { t: "mentions_changed", head: head("h9", 0, 0) })).toBe(s1);
  });

  it("a deleted channel takes its head with it", () => {
    const s0 = { ...snap(), mentions: [head("h1", 2, 1), head("h2", 0, 1)] };
    expect(applyDelta(s0, { t: "channel_deleted", id: "h1" }).mentions).toEqual([head("h2", 0, 1)]);
  });

  it("reactions and viewers do not touch the snapshot", () => {
    const s = snap();
    expect(applyDelta(s, { t: "msg_reaction", channel_id: "h1", id: "m", emoji: "👍", user_id: "b", on: true })).toBe(s);
    expect(applyDelta(s, { t: "viewers_changed", channel_id: "h1" })).toBe(s);
    expect(applyDelta(s, { t: "viewers", req: 1, channel_id: "h1", users: ["a"] })).toBe(s);
  });
});
