import { describe, expect, it } from "vitest";
import { GIF_SEARCH_PLACEHOLDER, gifKeyOk, gifLoadOn, gifOk, gifSearchUrl, gifUrlOk, parseGifSearch, type GifRef } from "./gifs";

const KEY = "nNru7roHuMEyzOvP0123456789abcdef";
const m = (url: string, w = 220, h = 220, size = 100000) => ({ url, width: w, height: h, size });
const item = (over: Record<string, unknown> = {}) => ({
  id: 4551195970372378,
  slug: "greetings",
  title: "Greetings: Man Waving Hello",
  type: "gif",
  file: {
    hd: { gif: m("https://static.klipy.com/ii/a/hd.gif", 498, 498, 2614179), webp: m("https://static.klipy.com/ii/a/hd.webp", 498, 498, 138188) },
    md: { gif: m("https://static.klipy.com/ii/a/md.gif", 640, 640, 873745), webp: m("https://static.klipy.com/ii/a/md.webp", 640, 640, 435968) },
    sm: { gif: m("https://static.klipy.com/ii/a/sm.gif", 220, 220, 149153), webp: m("https://static.klipy.com/ii/a/sm.webp", 220, 220, 109048) },
    xs: { gif: m("https://static.klipy.com/ii/a/xs.gif", 90, 90, 32170), webp: m("https://static.klipy.com/ii/a/xs.webp", 90, 90, 33528) },
  },
  ...over,
});
const answer = (items: unknown[], has_next = false) => ({ result: true, data: { data: items, current_page: 1, per_page: 24, has_next } });
const ref: GifRef = { provider: "klipy", id: "42", title: "Hallo", url: "https://static.klipy.com/ii/a/md.webp", width: 640, height: 640 };

describe("addresses", () => {
  it("only KLIPY's media hosts, https, a plain path to a gif or webp", () => {
    for (const ok of ["https://static.klipy.com/a/b_c-d.gif", "https://static1.klipy.com/x.webp", "https://static2.klipy.com/ii/0a/1b/Zz9.gif"]) expect(gifUrlOk(ok), ok).toBe(true);
    for (const bad of [
      "",
      null,
      42,
      "http://static.klipy.com/a.gif",
      "https://static.klipy.com",
      "https://static.klipy.com/",
      "https://static.klipy.com/a.png",
      "https://static.klipy.com/a.gif?x=1",
      "https://static.klipy.com/a.gif#x",
      "https://static.klipy.com/../a.gif",
      "https://static.klipy.com//evil.example/a.gif",
      "https://static.klipy.com/a b.gif",
      "https://static.klipy.com/%2e%2e/a.gif",
      "https://static.klipy.com.evil.example/a.gif",
      "https://evil.example/static.klipy.com/a.gif",
      "https://static.klipy.com@evil.example/a.gif",
      "https://static.klipy.com:8443/a.gif",
      "https://STATIC.klipy.com/a.gif",
      "https://static3.klipy.com/a.gif",
      "https://api.klipy.com/a.gif",
      "javascript:alert(1)//static.klipy.com/a.gif",
      "data:image/gif;base64,AAAA",
      `https://static.klipy.com/${"a".repeat(300)}.gif`,
    ]) {
      expect(gifUrlOk(bad), String(bad)).toBe(false);
    }
  });
  it("a reference from a message is checked whole", () => {
    expect(gifOk(ref)).toBe(true);
    expect(gifOk({ ...ref, title: "" })).toBe(true);
    for (const bad of [
      null,
      "x",
      { ...ref, provider: "giphy" },
      { ...ref, id: "" },
      { ...ref, id: "a b" },
      { ...ref, id: 42 },
      { ...ref, title: "x".repeat(201) },
      { ...ref, title: "a‮b" },
      { ...ref, url: "https://evil.example/a.gif" },
      { ...ref, width: 0 },
      { ...ref, height: 5000 },
      { ...ref, width: 1.5 },
      { ...ref, width: "640" },
    ]) {
      expect(gifOk(bad), JSON.stringify(bad)).toBe(false);
    }
  });
});

describe("search address", () => {
  it("search with a query, trending without, nothing about the user", () => {
    expect(gifSearchUrl(KEY, " hello world ", 1)).toBe(`https://api.klipy.com/api/v1/${KEY}/gifs/search?q=hello%20world&per_page=24&page=1&content_filter=high&format_filter=gif,webp`);
    expect(gifSearchUrl(KEY, "", 2)).toBe(`https://api.klipy.com/api/v1/${KEY}/gifs/trending?per_page=24&page=2&content_filter=high&format_filter=gif,webp`);
    const u = gifSearchUrl(KEY, "a&b=c#d/../e", 0)!;
    expect(u).toContain("q=a%26b%3Dc%23d%2F..%2Fe&");
    expect(u).toContain("page=1&");
    expect(u).not.toContain("customer_id");
    expect(gifSearchUrl(KEY, "x", 9999)).toContain("page=50&");
  });
  it("a key that is not plain letters and digits is never put into an address", () => {
    for (const bad of ["", "kurz", "mit/slash00000000000", "../../../etc/passwd00", "a".repeat(129), null, 5]) {
      expect(gifKeyOk(bad), String(bad)).toBe(false);
      expect(gifSearchUrl(bad as string, "x", 1)).toBeNull();
    }
    expect(gifKeyOk(KEY)).toBe(true);
  });
  it("KLIPY's required placeholder", () => {
    expect(GIF_SEARCH_PLACEHOLDER).toBe("Search KLIPY");
  });
});

describe("answer", () => {
  it("items become choices: a medium picture to send, a small one to show", () => {
    const { choices, more } = parseGifSearch(answer([item()], true));
    expect(more).toBe(true);
    expect(choices).toEqual([
      {
        ref: { provider: "klipy", id: "4551195970372378", title: "Greetings: Man Waving Hello", url: "https://static.klipy.com/ii/a/md.webp", width: 640, height: 640 },
        thumb: "https://static.klipy.com/ii/a/sm.webp",
      },
    ]);
    expect(gifOk(choices[0].ref)).toBe(true);
  });
  it("a picture that is too heavy falls back to a lighter one", () => {
    const big = item();
    (big.file.md.webp as { size: number }).size = 3 * 1024 * 1024;
    (big.file.md.gif as { size: number }).size = 5 * 1024 * 1024;
    expect(parseGifSearch(answer([big])).choices[0].ref.url).toBe("https://static.klipy.com/ii/a/sm.webp");
  });
  it("advertisements, other types and anything pointing elsewhere are left out", () => {
    const ad = { type: "ad", content: "<script>alert(1)</script>", width: 300, height: 250 };
    const clip = item({ type: "clip" });
    const evil = item();
    for (const s of Object.values(evil.file)) for (const f of Object.values(s)) (f as { url: string }).url = "https://evil.example/x.gif";
    const half = item({ file: { md: { webp: m("https://static.klipy.com/ok.webp") } } });
    const { choices } = parseGifSearch(answer([ad, clip, evil, null, "x", item({ file: null }), half, item({ id: "ok-1" })]));
    // `half` has a picture to send and the same one serves as the small one; the last is complete.
    expect(choices.map((c) => c.ref.id)).toEqual(["4551195970372378", "ok-1"]);
    expect(choices.every((c) => gifUrlOk(c.thumb) && gifOk(c.ref))).toBe(true);
  });
  it("a hostile title is cut and cleaned, a bad id drops the item", () => {
    const { choices } = parseGifSearch(answer([item({ title: `a\u0000b‮c${"x".repeat(500)}` }), item({ id: "a b" }), item({ id: {} })]));
    expect(choices.length).toBe(1);
    expect(choices[0].ref.title.startsWith("abc")).toBe(true);
    expect([...choices[0].ref.title].length).toBe(200);
  });
  it("anything that is not KLIPY's shape gives nothing", () => {
    for (const bad of [null, 5, "x", [], {}, { data: null }, { data: {} }, { data: { data: "x" } }, { result: false }]) {
      expect(parseGifSearch(bad)).toEqual({ choices: [], more: false });
    }
  });
});

describe("device switch", () => {
  it("on unless turned off", () => {
    expect(gifLoadOn(null)).toBe(true);
    expect(gifLoadOn("1")).toBe(true);
    expect(gifLoadOn("0")).toBe(false);
  });
});
