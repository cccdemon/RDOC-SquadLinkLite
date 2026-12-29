// Renders docs/ToDo-und-Done.md as the task board docs/board.html.
//   node tools/board/build.mjs   # exit 1 on a broken reference
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { parseBoard } from "./lib.mjs";

const at = (p) => fileURLToPath(new URL(p, import.meta.url));
const read = (p) => readFileSync(at(p), "utf8");

const board = parseBoard(
  read("../../docs/ToDo-und-Done.md"),
  read("../../docs/superpowers/plans/2026-12-25-anforderungen.md"),
);

if (board.errors.length) {
  console.error("Board nicht gebaut, bitte docs/ToDo-und-Done.md berichtigen:\n- " + board.errors.join("\n- "));
  process.exit(1);
}

const data = JSON.stringify({ stand: board.stand, tasks: board.tasks }).replace(/</g, "\\u003c");
const html = read("./template.html").replace("/*DATA*/null", () => data);
const out = at("../../docs/board.html");
if (!existsSync(out) || readFileSync(out, "utf8") !== html) writeFileSync(out, html);
console.log(`docs/board.html: ${board.tasks.length} Kacheln`);
