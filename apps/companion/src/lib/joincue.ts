// The sound when somebody joins the voice channel I am in. Pure: the shell
// compares who was there with who is there now and plays the cue (Rust) when
// `joinCue` says so.

import type { Funk, VoiceStateInfo } from "./singularity";

/** Device: play the sound. Default on ("0" turns it off). */
export const JOIN_SOUND_KEY = "sa.sg.join.sound";
/** Device: streamer mode, shared with the session box of the mesh ("1" = on).
 *  While it is on nobody's arrival is heard on the stream. */
export const STREAMER_KEY = "sa.streamer";

export interface JoinPrefs {
  sound: boolean;
  streamer: boolean;
}

export function loadJoinPrefs(get: (key: string) => string | null): JoinPrefs {
  const read = (key: string) => {
    try {
      return get(key);
    } catch {
      return null;
    }
  };
  return { sound: read(JOIN_SOUND_KEY) !== "0", streamer: read(STREAMER_KEY) === "1" };
}

/** Who else is in my channel, while my session runs. */
export interface Occupants {
  serverId: string;
  channelId: string;
  users: string[];
}

/** null while I am in no channel: joining, interrupted, or the server's list
 *  does not show me there yet. Whoever is there when I arrive (again) is the
 *  starting point, not a newcomer. */
export function occupantsOf(funk: Pick<Funk, "serverId" | "channelId" | "state"> | null, voice: VoiceStateInfo[] | undefined, me: string | undefined): Occupants | null {
  if (!funk || funk.state !== "in" || !voice || !me) return null;
  const here = voice.filter((v) => v.channel_id === funk.channelId).map((v) => v.user_id);
  if (!here.includes(me)) return null;
  return { serverId: funk.serverId, channelId: funk.channelId, users: here.filter((u) => u !== me) };
}

/** Whether somebody is new in the channel I was already in. */
export function someoneJoined(before: Occupants | null, now: Occupants | null): boolean {
  if (!before || !now || before.serverId !== now.serverId || before.channelId !== now.channelId) return false;
  return now.users.some((u) => !before.users.includes(u));
}

/** At most one cue in this time: a mass rejoin is not a drum roll. */
export const JOIN_CUE_GAP_MS = 1500;

export function joinCue(joined: boolean, prefs: JoinPrefs, sinceLastMs: number): boolean {
  return joined && prefs.sound && !prefs.streamer && sinceLastMs >= JOIN_CUE_GAP_MS;
}
