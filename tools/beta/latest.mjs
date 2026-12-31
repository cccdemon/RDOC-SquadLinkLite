// What the beta app reads to learn of a newer version (`latest.json` of the
// updater plugin, plus our field `singularity_proto`), and which old
// installers may go. Used by .github/workflows/beta.yml.
//
//   node tools/beta/latest.mjs proto
//   node tools/beta/latest.mjs json <version> <installer url> <signature file>   (notes in $NOTES)
//   node tools/beta/latest.mjs stale                                            (asset names on stdin)

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const VERSION = /^\d+\.\d+\.\d+-beta\.(\d+)$/;
const INSTALLER = /^subraum-beta_\d+\.\d+\.\d+-beta\.(\d+)_x64-setup\.exe$/;
export const KEEP = 3;

export function latest({ version, notes, url, signature, proto, date }) {
  if (!VERSION.test(version)) throw new Error(`not a beta version: ${version}`);
  if (!signature?.trim()) throw new Error("the installer is not signed");
  if (!Number.isInteger(proto) || proto < 1) throw new Error(`no protocol: ${proto}`);
  if (!url.startsWith("https://")) throw new Error(`not https: ${url}`);
  return {
    version,
    notes: notes ?? "",
    pub_date: date,
    singularity_proto: proto,
    platforms: { "windows-x86_64": { url, signature: signature.trim() } },
  };
}

/** The Singularity protocol of a source text of the crate. */
export function protocolOf(source) {
  const m = source.match(/^pub const SINGULARITY_PROTOCOL_VERSION: u32 = (\d+);/m);
  if (!m) throw new Error("SINGULARITY_PROTOCOL_VERSION not found");
  return Number(m[1]);
}

/** Versioned installers beyond the newest `keep`. Names nothing else: the
 *  fixed-name copy, the server package and latest.json always stay. */
export function stale(names, keep = KEEP) {
  return names
    .map((name) => ({ name, run: Number(name.match(INSTALLER)?.[1] ?? NaN) }))
    .filter((x) => !Number.isNaN(x.run))
    .sort((a, b) => b.run - a.run)
    .slice(keep)
    .map((x) => x.name);
}

function proto() {
  return protocolOf(readFileSync(new URL("../../crates/singularity-protocol/src/lib.rs", import.meta.url), "utf8"));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [cmd, ...args] = process.argv.slice(2);
  if (cmd === "proto") {
    console.log(proto());
  } else if (cmd === "json" && args.length === 3) {
    const [version, url, sig] = args;
    const signature = readFileSync(sig, "utf8");
    const date = new Date().toISOString();
    console.log(JSON.stringify(latest({ version, url, signature, date, proto: proto(), notes: process.env.NOTES }), null, 2));
  } else if (cmd === "stale") {
    for (const n of stale(readFileSync(0, "utf8").split(/\r?\n/))) console.log(n);
  } else {
    console.error("usage: latest.mjs proto | json <version> <url> <signature file> | stale");
    process.exit(2);
  }
}
