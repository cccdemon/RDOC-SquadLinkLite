import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { latest, protocolOf, stale } from "./latest.mjs";

const ok = { version: "0.5.0-beta.7", notes: "x", url: "https://example.org/a.exe", signature: "c2ln\n", proto: 14, date: "2026-12-31T00:00:00.000Z" };

test("latest.json has what the updater and the bar read", () => {
  assert.deepEqual(latest(ok), {
    version: "0.5.0-beta.7",
    notes: "x",
    pub_date: "2026-12-31T00:00:00.000Z",
    singularity_proto: 14,
    platforms: { "windows-x86_64": { url: "https://example.org/a.exe", signature: "c2ln" } },
  });
});

test("nothing is offered without a signature, a beta version, a protocol or https", () => {
  for (const bad of [{ signature: " " }, { signature: undefined }, { version: "0.5.0" }, { version: "0.5.0-beta" }, { proto: NaN }, { url: "http://example.org/a.exe" }]) {
    assert.throws(() => latest({ ...ok, ...bad }), JSON.stringify(bad));
  }
});

test("the protocol is read from the crate", () => {
  const src = readFileSync(new URL("../../crates/singularity-protocol/src/lib.rs", import.meta.url), "utf8");
  assert.ok(protocolOf(src) >= 14);
  assert.throws(() => protocolOf("nothing here"));
});

test("only old versioned installers go, by number and not by text", () => {
  const f = (n) => `subraum-beta_0.5.0-beta.${n}_x64-setup.exe`;
  const names = [f(9), f(10), f(2), f(11), "subraum-beta-setup.exe", "latest.json", "subraum-server-beta.zip", ""];
  assert.deepEqual(stale(names), [f(2)]);
  assert.deepEqual(stale([f(1)]), []);
  assert.deepEqual(stale([]), []);
});
