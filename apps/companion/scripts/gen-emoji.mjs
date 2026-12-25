// Writes src/lib/emoji-data.json: the emoji the picker offers, with German
// names and search words. Run by hand when the list should change, never
// by the build:
//
//   node scripts/gen-emoji.mjs <dir>
//
// <dir> holds three files of the Unicode Consortium (not committed):
//   emoji-test.txt   https://unicode.org/Public/emoji/16.0/emoji-test.txt
//   de.xml           cldr/common/annotations/de.xml          (release-46)
//   de-derived.xml   cldr/common/annotationsDerived/de.xml   (release-46)
//
// Kept: fully-qualified emoji up to MAX_VERSION, without the skin-tone
// variants (the picker offers the neutral form) and without the group of
// bare components.

import { readFileSync, writeFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const MAX_VERSION = 15.0; // newer ones are missing from many system fonts
const SOURCES = { emoji: "Unicode Emoji 16.0 (emoji-test.txt)", names: "CLDR 46, German annotations" };
const GROUPS = {
  "Smileys & Emotion": "Smileys und Gefühle",
  "People & Body": "Menschen und Körper",
  "Animals & Nature": "Tiere und Natur",
  "Food & Drink": "Essen und Trinken",
  "Travel & Places": "Reisen und Orte",
  Activities: "Aktivitäten",
  Objects: "Objekte",
  Symbols: "Symbole",
  Flags: "Flaggen",
};

const dir = process.argv[2];
if (!dir) {
  console.error("usage: node scripts/gen-emoji.mjs <dir with emoji-test.txt, de.xml, de-derived.xml>");
  process.exit(2);
}

const unxml = (s) => s.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&apos;/g, "'").replace(/&amp;/g, "&");
const bare = (s) => s.replace(/️/g, "");

/** cp (without variation selectors) -> { name, words } */
const names = new Map();
for (const file of ["de.xml", "de-derived.xml"]) {
  const xml = readFileSync(join(dir, file), "utf8");
  for (const m of xml.matchAll(/<annotation cp="([^"]+)"([^>]*)>([^<]*)<\/annotation>/g)) {
    const cp = bare(unxml(m[1]));
    const entry = names.get(cp) ?? { name: null, words: [] };
    if (m[2].includes('type="tts"')) entry.name = unxml(m[3]).trim();
    else entry.words = unxml(m[3]).split("|").map((w) => w.trim()).filter(Boolean);
    names.set(cp, entry);
  }
}

const groups = [];
let current = null;
let missing = 0;
for (const line of readFileSync(join(dir, "emoji-test.txt"), "utf8").split("\n")) {
  const g = /^# group: (.+)$/.exec(line);
  if (g) {
    current = GROUPS[g[1]] ? { name: GROUPS[g[1]], items: [] } : null;
    if (current) groups.push(current);
    continue;
  }
  const m = /^([0-9A-F ]+?)\s*; fully-qualified\s*# \S+ E(\d+\.\d+) /.exec(line);
  if (!m || !current) continue;
  const cps = m[1].split(" ").map((h) => parseInt(h, 16));
  if (parseFloat(m[2]) > MAX_VERSION) continue;
  if (cps.some((c) => c >= 0x1f3fb && c <= 0x1f3ff)) continue;
  const char = String.fromCodePoint(...cps);
  const n = names.get(bare(char));
  if (!n || !n.name) {
    missing++;
    continue;
  }
  const name = n.name.toLowerCase();
  const words = [...new Set(n.words.map((w) => w.toLowerCase()))].filter((w) => w !== name);
  current.items.push([char, n.name, words.join(" ")]);
}

const out = { sources: SOURCES, groups };
const target = join(dirname(fileURLToPath(import.meta.url)), "..", "src", "lib", "emoji-data.json");
writeFileSync(target, JSON.stringify(out) + "\n");
const total = groups.reduce((a, g) => a + g.items.length, 0);
console.log(`${total} emoji in ${groups.length} groups, ${missing} without a German name skipped -> ${target}`);
