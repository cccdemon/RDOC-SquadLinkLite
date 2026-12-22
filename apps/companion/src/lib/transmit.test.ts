import { describe, expect, it } from "vitest";
import { TX_IDLE, controlTransmitting, isTransmitting, transmitIntent, type TxState } from "./transmit";

const run = (...acts: Parameters<typeof transmitIntent>[1][]): TxState => acts.reduce(transmitIntent, TX_IDLE);

describe("transmitIntent", () => {
  it("hold then release is off", () => {
    expect(isTransmitting(run({ t: "down" }))).toBe(true);
    const s = run({ t: "down" }, { t: "up" });
    expect(s).toEqual({ held: false, latched: false });
    expect(isTransmitting(s)).toBe(false);
  });
  it("a long hold latches and stays on after release", () => {
    const s = run({ t: "down" }, { t: "latch" }, { t: "up" });
    expect(s).toEqual({ held: false, latched: true });
    expect(isTransmitting(s)).toBe(true);
  });
  it("a double tap of the global key latches; the next press unlatches", () => {
    let s = run({ t: "down" }, { t: "up" }, { t: "latch" });
    expect(s.latched).toBe(true);
    s = transmitIntent(s, { t: "unlatch" });
    expect(isTransmitting(s)).toBe(false);
  });
  it("stop (Funk ended, mute, left during a hold) clears held and latched", () => {
    expect(run({ t: "down" }, { t: "stop" })).toEqual(TX_IDLE);
    expect(run({ t: "down" }, { t: "latch" }, { t: "stop" })).toEqual(TX_IDLE);
    expect(run({ t: "down" }, { t: "latch" }, { t: "up" }, { t: "stop" })).toEqual(TX_IDLE);
  });
  it("returns the same object when nothing changes", () => {
    expect(transmitIntent(TX_IDLE, { t: "up" })).toBe(TX_IDLE);
    expect(transmitIntent(TX_IDLE, { t: "stop" })).toBe(TX_IDLE);
  });
});

describe("controlTransmitting", () => {
  it("in Funk the control API reports the transmit intent, unless muted", () => {
    expect(controlTransmitting(true, true, false, false)).toBe(true);
    expect(controlTransmitting(true, true, true, false)).toBe(false);
    expect(controlTransmitting(true, false, false, true)).toBe(false);
  });
  it("outside Funk it reports the mesh engine's status", () => {
    expect(controlTransmitting(false, true, false, false)).toBe(false);
    expect(controlTransmitting(false, false, false, true)).toBe(true);
  });
});
