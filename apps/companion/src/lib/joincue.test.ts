import { describe, expect, it } from "vitest";
import { JOIN_CUE_GAP_MS, JOIN_SOUND_KEY, STREAMER_KEY, joinCue, loadJoinPrefs, occupantsOf, someoneJoined } from "./joincue";
import type { VoiceStateInfo } from "./singularity";

const vs = (user_id: string, channel_id = "c1"): VoiceStateInfo => ({ user_id, channel_id, muted: false, deafened: false, commander: false, server_muted: false });
const funk = { serverId: "s", channelId: "c1", state: "in" as const };
const at = (...v: VoiceStateInfo[]) => occupantsOf(funk, v, "me");

describe("somebody joins my channel", () => {
  it("is a person who was not there before", () => {
    expect(someoneJoined(at(vs("me")), at(vs("me"), vs("a")))).toBe(true);
  });
  it("is not me, not somebody leaving, not a changed state", () => {
    expect(someoneJoined(null, at(vs("me"), vs("a")))).toBe(false);
    expect(someoneJoined(at(vs("me"), vs("a")), at(vs("me")))).toBe(false);
    expect(someoneJoined(at(vs("me"), vs("a")), at(vs("me"), { ...vs("a"), muted: true }))).toBe(false);
  });
  it("is not somebody in another channel, but is somebody who comes over from one", () => {
    const other = at(vs("me"), vs("a", "c2"));
    expect(someoneJoined(at(vs("me")), other)).toBe(false);
    expect(someoneJoined(other, at(vs("me"), vs("a")))).toBe(true);
  });
  it("is not who was there when I switched the channel", () => {
    const next = occupantsOf({ ...funk, channelId: "c2" }, [vs("me", "c2"), vs("b", "c2")], "me");
    expect(someoneJoined(at(vs("me")), next)).toBe(false);
  });
  it("has no starting point while joining, interrupted, or not listed yet", () => {
    expect(occupantsOf({ ...funk, state: "joining" }, [vs("me")], "me")).toBeNull();
    expect(occupantsOf({ ...funk, state: "interrupted" }, [vs("me")], "me")).toBeNull();
    expect(at(vs("a"))).toBeNull();
    expect(occupantsOf(null, [vs("me")], "me")).toBeNull();
    expect(occupantsOf(funk, undefined, "me")).toBeNull();
  });
});

describe("the cue", () => {
  const on = { sound: true, streamer: false };
  it("plays for a join, and is silent in streamer mode or switched off", () => {
    expect(joinCue(true, on, JOIN_CUE_GAP_MS)).toBe(true);
    expect(joinCue(false, on, Infinity)).toBe(false);
    expect(joinCue(true, { ...on, streamer: true }, Infinity)).toBe(false);
    expect(joinCue(true, { ...on, sound: false }, Infinity)).toBe(false);
  });
  it("is not repeated at once", () => {
    expect(joinCue(true, on, JOIN_CUE_GAP_MS - 1)).toBe(false);
  });
  it("is on and the streamer mode off unless set; unreadable storage is the default", () => {
    expect(loadJoinPrefs(() => null)).toEqual(on);
    const store: Record<string, string> = { [JOIN_SOUND_KEY]: "0", [STREAMER_KEY]: "1" };
    expect(loadJoinPrefs((k) => store[k] ?? null)).toEqual({ sound: false, streamer: true });
    expect(
      loadJoinPrefs(() => {
        throw new Error("no storage");
      }),
    ).toEqual(on);
  });
});
