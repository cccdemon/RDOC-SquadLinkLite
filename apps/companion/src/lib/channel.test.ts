import { describe, expect, it } from "vitest";
import { BETA, betaHome } from "./channel";

describe("channel", () => {
  it("is the released app unless built in mode beta", () => {
    expect(BETA).toBe(false);
  });
  it("opens the beta on a server, else on the way to one", () => {
    expect(betaHome({ ready: true, locked: false, servers: ["a", "b"] })).toBe("a");
    expect(betaHome({ ready: true, locked: true, servers: [] })).toBe("unlock");
    expect(betaHome({ ready: true, locked: false, servers: [] })).toBe("add");
    expect(betaHome({ ready: false, locked: false, servers: [] })).toBe("");
  });
});
