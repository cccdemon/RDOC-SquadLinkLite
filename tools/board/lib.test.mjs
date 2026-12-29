import test from "node:test";
import assert from "node:assert/strict";
import { parseBoard, splitTitle } from "./lib.mjs";

const board = (body, reg) => parseBoard(`Stand: heute.\n## 2. Bereich\n${body}`, reg);
const get = (b, id) => b.tasks.find((t) => t.id === id);

test("every checkbox line is a tile, with or without a comment", () => {
  const b = board("- [ ] Neu\n- [x] Alt <!-- id: A -->\n- [~] Halb\n- kein Kästchen");
  assert.deepEqual(b.tasks.map((t) => [t.id, t.state]), [["neu", "offen"], ["A", "fertig"], ["halb", "arbeit"]]);
  assert.deepEqual(b.errors, []);
});

test("an open dependency blocks, a built one does not", () => {
  const b = board("- [ ] a <!-- id: A -->\n- [x] b <!-- id: B | stand: gemacht -->\n- [ ] c <!-- id: C | nach: A, B -->");
  assert.deepEqual(get(b, "C").blockedBy, ["A"]);
});

test("a finished task stays unverified until its check is ticked", () => {
  const body = (m) => `- [x] a <!-- id: A -->\n- [${m}] prüfen <!-- id: P | prüft: A -->`;
  assert.equal(get(board(body(" ")), "A").state, "gemacht");
  assert.equal(get(board(body("x")), "A").state, "fertig");
});

test("a requirement only the register knows gets a tile", () => {
  const b = board("- [ ] B1: da", "| B1 | **Da** | x |\n| B2 | **Neu.** Text | x |");
  assert.equal(get(b, "B2").title, "B2 Neu");
  assert.equal(b.tasks.length, 2);
});

test("unknown reference, duplicate id, cycle and unknown key are errors", () => {
  assert.match(board("- [ ] a <!-- id: A | nach: X -->").errors[0], /„X“/);
  assert.match(board("- [ ] a\n- [ ] a").errors[0], /doppelt/);
  assert.match(board("- [ ] a <!-- id: A | nach: B -->\n- [ ] b <!-- id: B | nach: A -->").errors[0], /Kreis/);
  assert.match(board("- [ ] a <!-- nahc: B -->").errors[0], /unbekannte Angabe/);
});

test("titles", () => {
  assert.deepEqual(splitTitle("**B4 Forum** (Teil 5): x"), ["B4 Forum", "(Teil 5): x"]);
  assert.deepEqual(splitTitle("B2: Kanalsymbole (am Bildschirm)"), ["B2: Kanalsymbole", "(am Bildschirm)"]);
});
