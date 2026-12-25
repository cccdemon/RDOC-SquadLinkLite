// GIF search at KLIPY: pure logic. The search runs from this client
// straight to KLIPY and the pictures are loaded straight from KLIPY, as
// KLIPY's terms require; that is the one place where the app talks to a
// third party because of chat content, and it only does so on a server
// whose operator set a key, and for showing only while the device switch
// is on.
//
// Everything that comes back from KLIPY, and every GIF reference in a
// message (which another member's client or the server could have made
// up), is checked here before an address reaches an <img>: only KLIPY's
// media hosts, only https, only a plain path to a .gif or .webp.

export const GIF_PROVIDER = "klipy";
export const GIF_API_HOST = "api.klipy.com";
export const GIF_MEDIA_HOSTS = ["static.klipy.com", "static1.klipy.com", "static2.klipy.com"];
/** Required by KLIPY's attribution rules: the search field's placeholder. */
export const GIF_SEARCH_PLACEHOLDER = "Search KLIPY";
export const GIF_PAGE = 24;
/** How long the search input must rest before the picker asks KLIPY. */
export const GIF_TYPE_DELAY_MS = 400;

/** A GIF reference as a message carries it (`GifRef` in the protocol). */
export interface GifRef {
  provider: string;
  id: string;
  title: string;
  url: string;
  width: number;
  height: number;
}

/** One search result: what is sent (`ref`) and the small picture shown in
 *  the picker. */
export interface GifChoice {
  ref: GifRef;
  thumb: string;
}

/** The same rule as `gif_url_ok` in the protocol crate. */
export function gifUrlOk(url: unknown): url is string {
  if (typeof url !== "string" || !url.startsWith("https://")) return false;
  const rest = url.slice("https://".length);
  const slash = rest.indexOf("/");
  if (slash < 0) return false;
  const host = rest.slice(0, slash);
  const path = rest.slice(slash + 1);
  return (
    GIF_MEDIA_HOSTS.includes(host) &&
    path.length > 0 &&
    path.length <= 300 &&
    !path.startsWith("/") &&
    /^[A-Za-z0-9/_.-]+$/.test(path) &&
    !path.includes("..") &&
    !path.includes("//") &&
    (path.endsWith(".gif") || path.endsWith(".webp"))
  );
}

const dim = (n: unknown): n is number => typeof n === "number" && Number.isInteger(n) && n >= 1 && n <= 4096;

/** The same rule as `gif_ok` in the protocol crate. */
export function gifOk(g: unknown): g is GifRef {
  if (typeof g !== "object" || g === null) return false;
  const r = g as Record<string, unknown>;
  return (
    r.provider === GIF_PROVIDER &&
    typeof r.id === "string" &&
    /^[A-Za-z0-9_-]{1,64}$/.test(r.id) &&
    typeof r.title === "string" &&
    [...r.title].length <= 200 &&
    !/[\u0000-\u001F\u007F-\u009F‪-‮⁦-⁩]/.test(r.title) &&
    gifUrlOk(r.url) &&
    dim(r.width) &&
    dim(r.height)
  );
}

/** A key as the server hands it out: letters and digits only, so it can
 *  go into the address as it is. */
export function gifKeyOk(key: unknown): key is string {
  return typeof key === "string" && /^[A-Za-z0-9]{16,128}$/.test(key);
}

/** The address of a search (or, without a query, of the trending list).
 *  Null without a usable key. Nothing about the user goes along: no
 *  customer id, no locale. */
export function gifSearchUrl(key: string, query: string, page: number): string | null {
  if (!gifKeyOk(key)) return null;
  const q = query.trim().slice(0, 100);
  const p = Math.max(1, Math.min(50, Math.floor(page) || 1));
  const common = `per_page=${GIF_PAGE}&page=${p}&content_filter=high&format_filter=gif,webp`;
  const base = `https://${GIF_API_HOST}/api/v1/${key}/gifs`;
  return q === "" ? `${base}/trending?${common}` : `${base}/search?q=${encodeURIComponent(q)}&${common}`;
}

interface Media {
  url: string;
  width: number;
  height: number;
  size: number;
}

function media(x: unknown): Media | null {
  if (typeof x !== "object" || x === null) return null;
  const m = x as Record<string, unknown>;
  if (!gifUrlOk(m.url) || !dim(m.width) || !dim(m.height)) return null;
  const size = typeof m.size === "number" && m.size > 0 ? m.size : Number.MAX_SAFE_INTEGER;
  return { url: m.url, width: m.width, height: m.height, size };
}

/** The first usable picture among sizes and formats, in the given order. */
function pick(file: Record<string, unknown>, sizes: string[], formats: string[], maxBytes: number): Media | null {
  for (const s of sizes) {
    const bySize = file[s];
    if (typeof bySize !== "object" || bySize === null) continue;
    for (const f of formats) {
      const m = media((bySize as Record<string, unknown>)[f]);
      if (m && m.size <= maxBytes) return m;
    }
  }
  return null;
}

/** Reads KLIPY's answer to a search: `{ result, data: { data: [...],
 *  has_next } }`. Only items of the type `gif` with a usable picture are
 *  kept; an advertisement (another shape, with HTML to show) or anything
 *  malformed is left out and never rendered. */
export function parseGifSearch(json: unknown): { choices: GifChoice[]; more: boolean } {
  const none = { choices: [], more: false };
  if (typeof json !== "object" || json === null) return none;
  const data = (json as Record<string, unknown>).data;
  if (typeof data !== "object" || data === null) return none;
  const d = data as Record<string, unknown>;
  if (!Array.isArray(d.data)) return none;
  const choices: GifChoice[] = [];
  for (const raw of d.data.slice(0, 50)) {
    if (typeof raw !== "object" || raw === null) continue;
    const it = raw as Record<string, unknown>;
    if (it.type !== "gif" || typeof it.file !== "object" || it.file === null) continue;
    const file = it.file as Record<string, unknown>;
    // In the message: a medium picture, the smaller format first, at most
    // 2 MB; in the picker: a small one.
    const shown = pick(file, ["md", "sm", "hd"], ["webp", "gif"], 2 * 1024 * 1024);
    const thumb = pick(file, ["sm", "xs", "md"], ["webp", "gif"], 512 * 1024);
    if (!shown || !thumb) continue;
    const id = typeof it.id === "number" || typeof it.id === "string" ? String(it.id) : "";
    const title = typeof it.title === "string" ? [...it.title.replace(/[\u0000-\u001F\u007F-\u009F‪-‮⁦-⁩]/g, "")].slice(0, 200).join("") : "";
    const ref: GifRef = { provider: GIF_PROVIDER, id, title, url: shown.url, width: shown.width, height: shown.height };
    if (gifOk(ref)) choices.push({ ref, thumb: thumb.url });
  }
  return { choices, more: d.has_next === true };
}

/** localStorage key of the device switch "GIFs von KLIPY laden". */
export const GIF_LOAD_STORAGE = "sa.sg.gifload";

/** The switch is on unless it was turned off on this device. */
export function gifLoadOn(stored: string | null): boolean {
  return stored !== "0";
}

export const GIF_PRIVACY_NOTE =
  "GIFs kommen direkt von KLIPY. KLIPY sieht dabei deine IP-Adresse und, wenn du suchst, deine Suchwörter.";
