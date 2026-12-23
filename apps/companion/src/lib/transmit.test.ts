import { describe, expect, it } from "vitest";
import { TX_IDLE, controlTransmitting, isTransmitting, transmitIntent, transmitTarget, type TxState } from "./transmit";

const run = (...acts: Parameters<typeof transmitIntent>[1][]): TxState => acts.reduce(transmitIntent, TX_IDLE);

describe("transmitIntent", () => {
  it("hold then release is off", () => {
    expect(isTransmitting(run({ t: "down" }))).toBe(true);
    const s = run({ t: "down" }, { t: "up" });
    expect(s).toEqual({ held: false, latched: false, whisper: [] });
    expect(isTransmitting(s)).toBe(false);
  });
  it("a long hold latches and stays on after release", () => {
    const s = run({ t: "down" }, { t: "latch" }, { t: "up" });
    expect(s).toEqual({ held: false, latched: true, whisper: [] });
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

describe("transmitTarget", () => {
  it("PTT alone sends into the own channel", () => {
    expect(transmitTarget(TX_IDLE, false)).toBeNull();
    expect(transmitTarget(run({ t: "down" }), false)).toBe(0);
    expect(transmitTarget(run({ t: "down" }, { t: "up" }), false)).toBeNull();
    expect(transmitTarget(run({ t: "down" }, { t: "latch" }, { t: "up" }), false)).toBe(0);
  });
  it("a held whisper key sends to its list and not into the channel", () => {
    const s = run({ t: "whisper_down", slot: 3 });
    expect(transmitTarget(s, false)).toBe(3);
    expect(isTransmitting(s)).toBe(true);
    // Also with PTT held at the same time: one target, the whisper.
    expect(transmitTarget(run({ t: "down" }, { t: "whisper_down", slot: 3 }), false)).toBe(3);
    expect(transmitTarget(run({ t: "whisper_down", slot: 3 }, { t: "down" }), false)).toBe(3);
    expect(transmitTarget(run({ t: "whisper_down", slot: 9 }), false)).toBe(9);
  });
  it("of two held whisper keys the last pressed wins, and releasing it falls back to the other", () => {
    let s = run({ t: "whisper_down", slot: 1 }, { t: "whisper_down", slot: 2 });
    expect(transmitTarget(s, false)).toBe(2);
    s = transmitIntent(s, { t: "whisper_up", slot: 2 });
    expect(transmitTarget(s, false)).toBe(1);
    s = transmitIntent(s, { t: "whisper_up", slot: 1 });
    expect(transmitTarget(s, false)).toBeNull();
    // Releasing the older one first leaves the newer one sending.
    s = run({ t: "whisper_down", slot: 1 }, { t: "whisper_down", slot: 2 }, { t: "whisper_up", slot: 1 });
    expect(transmitTarget(s, false)).toBe(2);
    // A key repeat of the older one makes it the most recent.
    s = run({ t: "whisper_down", slot: 1 }, { t: "whisper_down", slot: 2 }, { t: "whisper_down", slot: 1 });
    expect(s.whisper).toEqual([2, 1]);
    expect(transmitTarget(s, false)).toBe(1);
  });
  it("latch plus whisper sends the whisper, and goes back to the channel on release", () => {
    let s = run({ t: "down" }, { t: "latch" }, { t: "up" }, { t: "whisper_down", slot: 4 });
    expect(transmitTarget(s, false)).toBe(4);
    s = transmitIntent(s, { t: "whisper_up", slot: 4 });
    expect(transmitTarget(s, false)).toBe(0);
  });
  it("a muted mic sends nowhere", () => {
    expect(transmitTarget(run({ t: "down" }), true)).toBeNull();
    expect(transmitTarget(run({ t: "whisper_down", slot: 2 }), true)).toBeNull();
    expect(transmitTarget(run({ t: "down" }, { t: "latch" }), true)).toBeNull();
  });
  it("stop clears everything, whisper keys included", () => {
    const s = run({ t: "down" }, { t: "latch" }, { t: "whisper_down", slot: 2 }, { t: "whisper_down", slot: 9 }, { t: "stop" });
    expect(s).toEqual(TX_IDLE);
    expect(transmitTarget(s, false)).toBeNull();
  });
  it("a whisper slot is never latched", () => {
    // Latching while a whisper key is held latches the channel, not the whisper.
    let s = run({ t: "whisper_down", slot: 5 }, { t: "latch" });
    expect(transmitTarget(s, false)).toBe(5);
    s = transmitIntent(s, { t: "whisper_up", slot: 5 });
    expect(s.whisper).toEqual([]);
    expect(transmitTarget(s, false)).toBe(0);
    // Unlatching ends the channel latch and leaves a held whisper alone.
    s = run({ t: "latch" }, { t: "whisper_down", slot: 5 }, { t: "unlatch" });
    expect(transmitTarget(s, false)).toBe(5);
    expect(transmitTarget(transmitIntent(s, { t: "whisper_up", slot: 5 }), false)).toBeNull();
  });
  it("a blocked channel sends nowhere, held, latched or after a whisper ends; a whisper still sends", () => {
    expect(transmitTarget(run({ t: "down" }), false, true)).toBeNull();
    expect(transmitTarget(run({ t: "down" }, { t: "latch" }, { t: "up" }), false, true)).toBeNull();
    const s = run({ t: "down" }, { t: "whisper_down", slot: 2 });
    expect(transmitTarget(s, false, true)).toBe(2);
    // Releasing the whisper does not fall back into the blocked channel.
    expect(transmitTarget(transmitIntent(s, { t: "whisper_up", slot: 2 }), false, true)).toBeNull();
    // Unblocked again (the user agreed), the held PTT sends.
    expect(transmitTarget(run({ t: "down" }), false, false)).toBe(0);
  });
  it("slots outside 1..9 and releases of keys that are not held change nothing", () => {
    for (const slot of [0, 10, -1, 1.5, NaN]) {
      expect(transmitIntent(TX_IDLE, { t: "whisper_down", slot })).toBe(TX_IDLE);
    }
    const s = run({ t: "whisper_down", slot: 2 });
    expect(transmitIntent(s, { t: "whisper_up", slot: 3 })).toBe(s);
    expect(transmitIntent(s, { t: "whisper_down", slot: 2 })).toBe(s);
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
