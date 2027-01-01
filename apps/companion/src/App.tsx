import { useEffect, useReducer, useRef, useState, type MouseEvent as ReactMouseEvent, type PointerEvent as ReactPointerEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, emitTo } from "@tauri-apps/api/event";
import { getVersion } from "@tauri-apps/api/app";
import { currentMonitor, LogicalPosition, LogicalSize } from "@tauri-apps/api/window";
import { WebviewWindow } from "@tauri-apps/api/webviewWindow";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  IconKey,
  IconMicrophone,
  IconMicrophoneOff,
  IconSettings,
  IconShare2,
  IconVolume,
  IconVolumeOff,
  IconCheck,
} from "@tabler/icons-react";
import logo from "./rdoc-signet.svg";
import { isNewer, mdToText, topChangelogSection } from "./lib/version";
import { PTT_LATCH_MS, PTT_LONGPRESS_MS, pttLabel } from "./lib/bindings";
import {
  DEFAULT_CHANNEL,
  MAX_CHANNEL_LEN,
  appendCapped,
  canonChannel,
  cleanChannelName,
  cycleTarget,
  dedupeChannels,
} from "./lib/channels";
import {
  SESSION_BASE,
  baseFromInput,
  isTrustedLinkHost,
  linkHost,
  parseCode,
  parseDirectLink,
  sanitizeUid,
} from "./lib/links";
import {
  DSP_DEFAULT,
  DUCK_AMOUNT_DEFAULT,
  RADIO_DEFAULT,
  UI_SCALES,
  UI_SCALE_DEFAULT,
  duckAmountFromStored,
  mergeStoredConfig,
  uiScaleFromStored,
  type DspConfig,
  type RadioCfg,
} from "./lib/settings";
import {
  OVERLAY_DIMS,
  OVERLAY_POSITIONS,
  overlayPosition,
  type OverlayPos,
  type OverlaySize,
} from "./lib/overlay";
import {
  TALK_ALL,
  assignBinding,
  baseOf,
  dropCollidingTalkKeys,
  holdReducer,
  isWheelCode,
  loadTalkKeys,
  pointerOutside,
  removeTalkKey,
  stolenNotice,
  talkId,
  keyLabel,
  forwardKeyDown,
  talkTarget,
  type Bindings,
  type Slot,
} from "./lib/talkkeys";
import { meshConnectErrorText, talkIdSlot } from "./lib/singularity";
import { TX_IDLE, controlTransmitting, isTransmitting, transmitIntent, transmitTarget, type TxAction, type TxState } from "./lib/transmit";
import { ServerShell } from "./singularity/ServerShell";
import { Modal } from "./singularity/common";
import { useServerMode } from "./singularity/useServerMode";
import { UpdateBar, UpdateSettings, useBetaUpdate } from "./singularity/UpdateBar";
import { BETA } from "./lib/channel";
import { STREAMER_KEY } from "./lib/joincue";
import { readJoinPrefs, setMentionSwitch, useMentionSwitches } from "./singularity/mentionPrefs";

// Fixed binding slots, their storage keys and how the shell is told about them.
const FIXED_SLOTS: Slot[] = ["ptt", "ptt2", "chanPrev", "chanNext"];
const SLOT_STORAGE: Record<Slot, string> = {
  ptt: "sa.ptt",
  ptt2: "sa.ptt2",
  chanPrev: "sa.chanprev",
  chanNext: "sa.channext",
};
function pushSlot(s: Slot, code: string) {
  if (s === "ptt" || s === "ptt2") {
    invoke("set_ptt_binding", { slot: s === "ptt" ? 0 : 1, code: code || null }).catch(() => {});
  } else {
    invoke("set_chan_binding", { slot: s === "chanPrev" ? 0 : 1, code: code || null }).catch(() => {});
  }
}
const CAPTURE_HINT = "Drücke Taste / Maus / Gamepad…";
const CAPTURE_HINT_KEYS = "Drücke eine Taste…";
const FOCUS_ONLY_HINT = "Auf diesem System wirken Tasten nur, solange das subraum-Fenster im Vordergrund ist. Maus- und Gamepad-Tasten lassen sich hier nicht belegen.";

const REPO = "cccdemon/RDOC-SquadLinkLite";

// Display size (see lib/settings for the scale list). Native webview zoom
// scales layout and font together, which is what "the text is too small"
// actually asks for.
function loadUiScale(): number {
  try {
    return uiScaleFromStored(localStorage.getItem("sa.uiscale"));
  } catch {
    return UI_SCALE_DEFAULT;
  }
}

// Applies the zoom to this webview. Falls back to the CSS `zoom` property
// outside Tauri (`pnpm dev` in a browser), where the IPC call rejects.
async function applyUiScale(scale: number) {
  try {
    await getCurrentWebview().setZoom(scale);
  } catch {
    document.documentElement.style.zoom = String(scale);
  }
}

type Participant = {
  user_id: string;
  name: string;
  you: boolean;
  badge: string | null;
  speaking: boolean;
  channel: string;
  /// PQC session fingerprint to compare out of band; null for our own row.
  fingerprint: string | null;
  /// A live PQC session exists; the badge needs this AND a fingerprint.
  secure: boolean;
  /// False while the peer-to-peer link to this member is down: no audio, no
  /// chat, no channel announces. Shown explicitly instead of a silently mute row.
  linked: boolean;
  /// How I hear this member right now: via my home channel, because they talk
  /// into my channel from outside, or because they talk to everyone.
  heard: "home" | "channel" | "all" | null;
};
type ChatLine = { from: string; text: string };

type UiEvent =
  | { type: "roster"; participants: Participant[] }
  | { type: "chat"; from: string; text: string }
  | { type: "status"; connected: boolean; transmitting: boolean }
  | { type: "log"; text: string }
  | { type: "net"; peers: number; up_kbps: number; down_kbps: number }
  | { type: "rekeyed"; generation: number; by: string }
  | { type: "signaling"; up: boolean }
  | { type: "channel"; mine: string }
  | { type: "channels"; names: string[] }
  | { type: "channel_removed"; name: string }
  | { type: "room_audio"; gen: number | null; authority: boolean };

// ── Channel overlay (separate transparent, click-through window) ──────────────
// Create-if-needed / size / position (or destroy) the overlay window. The window
// is created lazily only while enabled and fully closed when disabled, so it
// costs no RAM/CPU when off. Logical coordinates; anchored to a corner/center of
// the current monitor with a small margin.
async function applyOverlayWindow(on: boolean, pos: OverlayPos, size: OverlaySize) {
  let w = await WebviewWindow.getByLabel("overlay");
  if (!on) {
    if (w) await w.close().catch(() => {}); // destroy → frees the WebView2 process
    return;
  }
  const d = OVERLAY_DIMS[size];
  if (!w) {
    w = new WebviewWindow("overlay", {
      url: "index.html",
      title: "subraum Overlay",
      width: d.w,
      height: d.h,
      transparent: true,
      decorations: false,
      alwaysOnTop: true,
      skipTaskbar: true,
      resizable: false,
      focus: false,
      shadow: false,
      visible: false,
    });
    // Wait until the window is actually created before positioning/showing it.
    await new Promise<void>((resolve) => {
      const done = () => resolve();
      w!.once("tauri://created", done);
      w!.once("tauri://error", done);
    });
  }
  await w.setSize(new LogicalSize(d.w, d.h)).catch(() => {});
  const mon = await currentMonitor().catch(() => null);
  const { x, y } = overlayPosition(mon, pos, size);
  await w.setPosition(new LogicalPosition(x, y)).catch(() => {});
  await w.setAlwaysOnTop(true).catch(() => {});
  await w.setIgnoreCursorEvents(true).catch(() => {});
  await w.show().catch(() => {});
}

export default function App() {
  const [connected, setConnected] = useState(false);
  const [transmitting, setTransmitting] = useState(false);
  const [participants, setParticipants] = useState<Participant[]>([]);
  // My current channel (frequency); persisted and re-applied on each connect.
  const [myChannel, setMyChannel] = useState<string>(() => {
    try {
      return localStorage.getItem("sa.channel") || DEFAULT_CHANNEL;
    } catch {
      return DEFAULT_CHANNEL;
    }
  });
  const [channelDraft, setChannelDraft] = useState<string>("");
  // Channels known this session: every channel I create or that a peer announces
  // stays in the switcher for the whole session, even after everyone leaves it
  // (a created channel doesn't vanish when its roster count hits zero).
  const [sessionChannels, setSessionChannels] = useState<string[]>([]);
  const rememberChannel = (name: string) => {
    const clean = cleanChannelName(name);
    if (!clean) return;
    setSessionChannels((prev) =>
      prev.some((c) => canonChannel(c) === canonChannel(clean)) ? prev : [...prev, clean]
    );
  };
  // Remove a channel from the session list. Only meaningful for an empty channel
  // (one with a live member re-appears from the roster union).
  const deleteChannel = (canon: string) => {
    if (canon === canonChannel(DEFAULT_CHANNEL)) return; // base channel is permanent
    // Refuse if anyone is currently on it (roster still shows members there).
    if (participants.some((p) => canonChannel(p.channel) === canon)) return;
    setSessionChannels((prev) => prev.filter((c) => canonChannel(c) !== canon));
    // Propagate the deletion to every peer (tombstoned engine-side so a stale
    // directory broadcast can't resurrect it on the others).
    invoke("remove_channel", { name: canon }).catch(() => {});
  };
  // Streamer mode: blur the shareable link + PIN so they can't be read on stream.
  // Copy buttons still copy the real values.
  // One switch with the server mode's settings (there it silences the join sound).
  useMentionSwitches();
  const streamerMode = readJoinPrefs().streamer;
  const toggleStreamer = () => setMentionSwitch(STREAMER_KEY, streamerMode ? "0" : "1");
  const [chat, setChat] = useState<ChatLine[]>([]);
  const [log, setLog] = useState("");
  const [connecting, setConnecting] = useState(false);
  // Deep link to a server outside TRUSTED_LINK_HOSTS, waiting for the user's OK.
  const [pendingLink, setPendingLink] = useState<{ raw: string; host: string } | null>(null);
  const [form, setForm] = useState(() => {
    try {
      const s = localStorage.getItem("sa.form");
      if (s) return JSON.parse(s);
    } catch {
      /* ignore */
    }
    return { name: "" };
  });
  const [msg, setMsg] = useState("");
  const chatEnd = useRef<HTMLDivElement>(null);

  // Session brokering (PIN-protected link).
  const [sessionInfo, setSessionInfo] = useState<{ link: string; pin: string; code: string } | null>(null);
  const [joinInput, setJoinInput] = useState("");
  const [joinPin, setJoinPin] = useState("");

  // Audio settings (gear): device choice + volumes.
  const [showSettings, setShowSettings] = useState(false);
  // Where the server shell puts its own section of the settings panel.
  const [sgSettingsSlot, setSgSettingsSlot] = useState<HTMLElement | null>(null);
  const [devices, setDevices] = useState<{ inputs: string[]; outputs: string[] }>({ inputs: [], outputs: [] });
  const [audioCfg, setAudioCfg] = useState<{ input: string; output: string }>(() => {
    try {
      const s = localStorage.getItem("sa.audio");
      if (s) return JSON.parse(s);
    } catch {
      /* ignore */
    }
    return { input: "", output: "" };
  });
  const [masterVol, setMasterVol] = useState(100); // percent
  const [peerVol, setPeerVol] = useState<Record<string, number>>({});
  const [net, setNet] = useState<{ peers: number; up: number; down: number } | null>(null);
  // Group-audio encryption: gen=null while negotiating the room key, else the
  // installed key generation; `authority` = this client mints/rotates the key.
  const [roomAudio, setRoomAudio] = useState<{ gen: number | null; authority: boolean }>({ gen: null, authority: false });
  const [keyInfo, setKeyInfo] = useState<{ gen: number; at: number }>({ gen: 1, at: 0 });
  const [rotating, setRotating] = useState(false);
  const [sigUp, setSigUp] = useState(true);
  const [resuming, setResuming] = useState(false);
  const [micMuted, setMicMuted] = useState(false);
  const micMutedRef = useRef(false);
  const [deaf, setDeaf] = useState(false);
  // The server voice channel I am in (server mode only); null = no Funk.
  const [funkInfo, setFunkInfo] = useState<{
    channel: string;
    leave(): Promise<void>;
    /** Whisper and commander keys the shell watches while in Funk. */
    talkKeys: { id: string; code: string }[];
    /** Who whispers to me, as ready-made lines (for the overlay). */
    whispers: string[];
    /** "Nur E2E senden": the own channel must not be sent into right now. */
    channelBlocked: boolean;
  } | null>(null);
  const funkBlocked = funkInfo?.channelBlocked ?? false;
  const funkChannel = funkInfo?.channel ?? null;
  // For handlers registered once: in Funk the shell's transmit is driven by
  // the transmit intent alone (the effect below), with its target.
  const inFunkRef = useRef(false);
  inFunkRef.current = funkChannel !== null;
  // "Leave Funk and join the mesh room?" before the mesh join.
  const [funkAsk, setFunkAsk] = useState(false);
  const [dsp, setDsp] = useState<DspConfig>(() => {
    try {
      return mergeStoredConfig(DSP_DEFAULT, localStorage.getItem("sa.dsp"));
    } catch {
      return DSP_DEFAULT;
    }
  });
  const [radioFx, setRadioFx] = useState<RadioCfg>(() => {
    try {
      return mergeStoredConfig(RADIO_DEFAULT, localStorage.getItem("sa.radiofx"));
    } catch {
      return RADIO_DEFAULT;
    }
  });
  const [monitoring, setMonitoring] = useState(false);
  const [netCheck, setNetCheck] = useState<{ signaling: boolean; can_send: boolean; can_receive: boolean; stun: boolean } | null>(null);
  const [checking, setChecking] = useState(false);
  const [settingsTab, setSettingsTab] = useState<"simple" | "expert">("simple");
  const [uiScale, setUiScale] = useState<number>(loadUiScale);
  // Channel overlay + cycle hotkeys.
  const [overlayOn, setOverlayOn] = useState<boolean>(() => {
    try { return localStorage.getItem("sa.ovl") === "1"; } catch { return false; }
  });
  const [overlayPos, setOverlayPos] = useState<OverlayPos>(() => {
    try { return (localStorage.getItem("sa.ovlpos") as OverlayPos) || "tc"; } catch { return "tc"; }
  });
  const [overlaySize, setOverlaySize] = useState<OverlaySize>(() => {
    try { return (localStorage.getItem("sa.ovlsize") as OverlaySize) || "m"; } catch { return "m"; }
  });
  const [chanPrev, setChanPrev] = useState<string>(() => {
    try { return localStorage.getItem("sa.chanprev") || ""; } catch { return ""; }
  });
  const [chanNext, setChanNext] = useState<string>(() => {
    try { return localStorage.getItem("sa.channext") || ""; } catch { return ""; }
  });
  const [capturingChan, setCapturingChan] = useState<number | null>(null);
  const [showKbps, setShowKbps] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sa.showkbps") !== "0"; // default: show
    } catch {
      return true;
    }
  });
  // Net bar (P2P count, bandwidth) — expert toggle, default OFF: the numbers
  // mean nothing to most users, and rekeying now sits in the header.
  const [showNetbar, setShowNetbar] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sa.shownetbar") === "1";
    } catch {
      return false;
    }
  });
  // Encryption footer — expert toggle, default OFF (pure tech detail).
  const [showEncFoot, setShowEncFoot] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sa.showencfoot") === "1";
    } catch {
      return false;
    }
  });
  // Compact push-to-talk button — default on; the big one crowds the roster.
  const [pttCompact, setPttCompact] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sa.pttcompact") !== "0";
    } catch {
      return true;
    }
  });
  // Latched (hands-free) transmit: double-tap the PTT key or long-press the
  // on-screen button. Replaces the old "Toggle senden" button.
  const [pttLatched, setPttLatched] = useState(false);
  const pttLatchedRef = useRef(false);
  const pttHeldRef = useRef(false);
  const pttHoldTimer = useRef<number | null>(null);
  // Short "copied" confirmation on the header invite button.
  const [copied, setCopied] = useState(false);
  const copiedTimer = useRef<number | null>(null);
  // Ref + state in one, plus the local latch cue (rising tone on, falling off).
  // Transmit intent (held / latched) as the webview asked for it: updated at
  // every set_transmit call site. Funk shows it; the mesh UI keeps showing the
  // engine's own status.
  const [tx, setTx] = useState<TxState>(TX_IDLE);
  const txRef = useRef<TxState>(TX_IDLE);
  const applyTx = (a: TxAction) => {
    const next = transmitIntent(txRef.current, a);
    if (next === txRef.current) return;
    txRef.current = next;
    setTx(next);
  };
  // The mesh's transmit switch. In Funk the intent decides where the voice
  // goes (own channel, a whisper list, the command circle), and one effect
  // tells the shell; a direct on/off here would cut a held whisper key.
  const shellTransmit = (on: boolean) => {
    if (inFunkRef.current) return;
    invoke("set_transmit", { on }).catch(() => {});
  };
  // A whisper or commander key (global key or hold button). Muted: locked,
  // like PTT; releases always pass.
  const whisperDown = (slot: number) => {
    if (micMutedRef.current || !inFunkRef.current) return;
    applyTx({ t: "whisper_down", slot });
  };
  const whisperUp = (slot: number) => applyTx({ t: "whisper_up", slot });
  const whisperRef = useRef({ whisperDown, whisperUp });
  whisperRef.current = { whisperDown, whisperUp };
  // The list editor waiting for a captured key.
  const whisperKeyDone = useRef<((code: string) => void) | null>(null);
  const setLatched = (on: boolean) => {
    applyTx({ t: on ? "latch" : "unlatch" });
    if (pttLatchedRef.current === on) return;
    pttLatchedRef.current = on;
    setPttLatched(on);
    invoke("ptt_latch_cue", { on }).catch(() => {});
  };
  // Everything off: long-press timer, hold, latch (with its cue), intent, and
  // the shell's transmit. Mute, every end of Funk and the end of a mesh
  // session go through here.
  const stopTransmit = () => {
    if (pttHoldTimer.current) {
      window.clearTimeout(pttHoldTimer.current);
      pttHoldTimer.current = null;
    }
    pttHeldRef.current = false;
    setLatched(false);
    applyTx({ t: "stop" });
    invoke("set_transmit", { on: false }).catch(() => {});
  };
  // For listeners registered once at mount.
  const stopTransmitRef = useRef(stopTransmit);
  stopTransmitRef.current = stopTransmit;
  const [lowBw, setLowBw] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sa.lowbw") === "1";
    } catch {
      return false;
    }
  });
  const [relayFb, setRelayFb] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sa.relayFallback") === "1"; // default OFF (serverless)
    } catch {
      return false;
    }
  });
  // Fleetplanner-Modus: opt-in manual direct-link entry (subraum:// deep links
  // always auto-connect regardless of this toggle).
  const [fpMode, setFpMode] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sa.fpmode") === "1";
    } catch {
      return false;
    }
  });
  const [directLink, setDirectLink] = useState("");
  const [appVersion, setAppVersion] = useState("");
  // MSIX/Store build → the Store updates the app, so the self-update prompt is
  // hidden (Store policy). Detected once at startup via Rust.
  const [storeBuild, setStoreBuild] = useState(false);
  const [update, setUpdate] = useState<{ version: string; notes: string } | null>(null);
  const [showUpdate, setShowUpdate] = useState(true);
  const [pttBinding, setPttBinding] = useState<string>(() => {
    try {
      return localStorage.getItem("sa.ptt") || "F8";
    } catch {
      return "F8";
    }
  });
  // Optional second PTT trigger (key / mouse / gamepad). Holding either transmits.
  const [pttBinding2, setPttBinding2] = useState<string>(() => {
    try {
      return localStorage.getItem("sa.ptt2") || "";
    } catch {
      return "";
    }
  });
  // null = idle; 0 or 1 = currently capturing a new binding for that slot.
  const [capturingSlot, setCapturingSlot] = useState<number | null>(null);
  // Talk keys: talk id ("all" / "c:<canon>") → binding code. Persisted; the
  // shell gets the whole list via `set_talk_keys` (effect below). Stored keys
  // that collide with the fixed slots (or each other) are dropped on load.
  const [talk, setTalk] = useState<Record<string, string>>(() => {
    try {
      return dropCollidingTalkKeys({
        ptt: pttBinding,
        ptt2: pttBinding2,
        chanPrev,
        chanNext,
        talk: loadTalkKeys(localStorage.getItem("sa.talkkeys")),
      }).talk;
    } catch {
      return {};
    }
  });
  // Held talk keys and chip hold buttons → the talk target sent to the engine.
  const [holds, dispatchHold] = useReducer(holdReducer, { keys: [], chips: [] });
  // Talk id whose key is being captured right now (null = none armed).
  const [capturingTalk, setCapturingTalk] = useState<string | null>(null);
  const capturingTalkRef = useRef<string | null>(null);
  // Right-click menu on a channel chip / the "📢 Alle" chip.
  const [talkMenu, setTalkMenu] = useState<{
    id: string;
    label: string;
    x: number;
    y: number;
    deletable: boolean;
    canon: string;
  } | null>(null);
  const talkMenuRef = useRef<HTMLDivElement>(null);
  // null until the shell has answered. Keys can be assigned either way; off
  // Windows they only work while this window has focus.
  const [globalHotkeys, setGlobalHotkeys] = useState<boolean | null>(null);
  // Current bindings for the once-registered listeners (no stale closures).
  // Updated on every render AND immediately by applyBindings, so two binding
  // events in a row never see the pre-first-event state.
  const bindingsRef = useRef<Bindings>({ ptt: "", ptt2: "", chanPrev: "", chanNext: "", talk: {} });
  bindingsRef.current = { ptt: pttBinding, ptt2: pttBinding2, chanPrev, chanNext, talk };
  const SLOT_SETTER: Record<Slot, (v: string) => void> = {
    ptt: setPttBinding,
    ptt2: setPttBinding2,
    chanPrev: setChanPrev,
    chanNext: setChanNext,
  };
  // The one place bindings change: state, storage and shell for every fixed
  // slot that differs; talk keys go to state, the `talk` effect pushes them.
  const applyBindings = (prev: Bindings, next: Bindings) => {
    bindingsRef.current = next;
    for (const s of FIXED_SLOTS) {
      if (prev[s] === next[s]) continue;
      SLOT_SETTER[s](next[s]);
      try {
        if (next[s]) localStorage.setItem(SLOT_STORAGE[s], next[s]);
        else localStorage.removeItem(SLOT_STORAGE[s]);
      } catch { /* ignore */ }
      pushSlot(s, next[s]);
    }
    if (JSON.stringify(prev.talk) !== JSON.stringify(next.talk)) setTalk(next.talk);
  };
  // Bind `code` to a fixed slot or a talk id through the collision rules. For
  // a fixed slot the shell already stored `code` itself, so a refusal has to
  // push the previous value back.
  const assignKey = (target: Slot | string, code: string) => {
    const prev = bindingsRef.current;
    const r = assignBinding(prev, target, code);
    if (!r.ok) {
      if ((FIXED_SLOTS as string[]).includes(target)) pushSlot(target as Slot, prev[target as Slot]);
      setLog(
        r.reason === "ptt"
          ? "Diese Taste gehört zur Sprechtaste (PTT) und kann nicht doppelt belegt werden."
          : "Höchstens 16 Sprechtasten."
      );
      return;
    }
    applyBindings(prev, r.next);
    const notice = stolenNotice(r.stolen);
    if (notice) setLog(notice);
  };
  const assignKeyRef = useRef(assignKey);
  assignKeyRef.current = assignKey;
  // End a talk-key capture that bound nothing (menu gone, click elsewhere,
  // Esc, disconnect, unmount) — an armed capture swallows the next key press.
  const cancelTalkCapture = () => {
    if (capturingTalkRef.current === null) return;
    capturingTalkRef.current = null;
    setCapturingTalk(null);
    invoke("cancel_talk_capture").catch(() => {});
  };
  const startTalkCapture = (id: string) => {
    setTalkMenu(null);
    capturingTalkRef.current = id;
    setCapturingTalk(id);
    invoke("start_talk_capture", { id }).catch(() => {});
  };
  // Auto-duck other apps (game etc.) while subraum voice is active (Windows).
  const [duckOthers, setDuckOthers] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sa.duck") !== "0";
    } catch {
      return true;
    }
  });
  // How much quieter other apps get while voice is active, in percent.
  const [duckAmount, setDuckAmount] = useState<number>(() => {
    try {
      return duckAmountFromStored(localStorage.getItem("sa.duckAmount"));
    } catch {
      return DUCK_AMOUNT_DEFAULT;
    }
  });
  // Local "Funk-Klick" earcon at the start of an incoming transmission, so you can
  // hear that audio is coming from subraum. Default on.
  const [earcon, setEarcon] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sa.earcon") !== "0";
    } catch {
      return true;
    }
  });
  // Funk-Klick volume, 0..200 % (1.0 = normal). Default 100 %.
  const [earconVol, setEarconVol] = useState<number>(() => {
    try {
      const v = parseInt(localStorage.getItem("sa.earconvol") || "100", 10);
      return Number.isFinite(v) ? Math.min(200, Math.max(0, v)) : 100;
    } catch {
      return 100;
    }
  });
  const onEarconVol = (v: number) => {
    setEarconVol(v);
    try { localStorage.setItem("sa.earconvol", String(v)); } catch { /* ignore */ }
    invoke("set_earcon_volume", { volume: v / 100 }).catch(() => {});
  };

  // Re-apply the stored zoom on every start: the webview does not keep it
  // across launches, so without this the setting silently reverts.
  useEffect(() => {
    void applyUiScale(uiScale);
  }, [uiScale]);

  const changeUiScale = (v: number) => {
    setUiScale(v);
    try { localStorage.setItem("sa.uiscale", String(v)); } catch { /* ignore */ }
  };

  // Load device list once (for the gear settings).
  useEffect(() => {
    invoke<[string[], string[]]>("list_audio_devices")
      .then(([inputs, outputs]) => setDevices({ inputs, outputs }))
      .catch(() => {});
  }, []);
  const saveAudioCfg = (next: { input: string; output: string }) => {
    setAudioCfg(next);
    try {
      localStorage.setItem("sa.audio", JSON.stringify(next));
    } catch {
      /* ignore */
    }
  };
  const onMaster = (v: number) => {
    setMasterVol(v);
    invoke("set_master_volume", { volume: deaf ? 0 : v / 100 }).catch(() => {});
  };
  // Self-mute mic: stop sending now + gate PTT (I still hear everyone).
  const toggleMic = () => {
    setMicMuted((m) => {
      const nv = !m;
      micMutedRef.current = nv;
      if (nv) {
        stopTransmit();
        // Mute locks every talk key too; a key still down after unmute stays
        // silent until it is pressed again.
        dispatchHold({ t: "mute" });
      }
      return nv;
    });
  };
  // Deafen: mute all output without losing the slider value.
  const toggleDeaf = () => {
    setDeaf((d) => {
      const nv = !d;
      invoke("set_master_volume", { volume: nv ? 0 : masterVol / 100 }).catch(() => {});
      return nv;
    });
  };
  const toggleLowBw = () => {
    setLowBw((v) => {
      const nv = !v;
      try {
        localStorage.setItem("sa.lowbw", nv ? "1" : "0");
      } catch {
        /* ignore */
      }
      invoke("set_low_bandwidth", { on: nv }).catch(() => {});
      return nv;
    });
  };
  const runNetCheck = () => {
    setChecking(true);
    setNetCheck(null);
    invoke<{ signaling: boolean; can_send: boolean; can_receive: boolean; stun: boolean }>("net_selfcheck", {
      server: "wss://subraum.cc/ws",
    })
      .then((r) => setNetCheck(r))
      .catch(() => setNetCheck(null))
      .finally(() => setChecking(false));
  };
  const toggleKbps = () => {
    setShowKbps((v) => {
      const nv = !v;
      try {
        localStorage.setItem("sa.showkbps", nv ? "1" : "0");
      } catch {
        /* ignore */
      }
      return nv;
    });
  };
  const toggleNetbar = () => {
    setShowNetbar((v) => {
      const nv = !v;
      try {
        localStorage.setItem("sa.shownetbar", nv ? "1" : "0");
      } catch {
        /* ignore */
      }
      return nv;
    });
  };
  const toggleEncFoot = () => {
    setShowEncFoot((v) => {
      const nv = !v;
      try {
        localStorage.setItem("sa.showencfoot", nv ? "1" : "0");
      } catch {
        /* ignore */
      }
      return nv;
    });
  };
  const togglePttCompact = () => {
    setPttCompact((v) => {
      const nv = !v;
      try {
        localStorage.setItem("sa.pttcompact", nv ? "1" : "0");
      } catch {
        /* ignore */
      }
      return nv;
    });
  };
  const toggleMonitor = () => {
    setMonitoring((m) => {
      const nv = !m;
      invoke("set_monitor", { on: nv }).catch(() => {});
      return nv;
    });
  };
  const onDisconnect = () => {
    const done = invoke("disconnect").catch(() => {});
    setMonitoring(false);
    setMicMuted(false);
    micMutedRef.current = false;
    setDeaf(false);
    setShowSettings(false);
    // The engine emits Status{connected:false}, which returns us to the start screen.
    return done;
  };
  const updateDsp = (patch: Partial<DspConfig>) => {
    setDsp((d) => {
      const nv = { ...d, ...patch };
      try {
        localStorage.setItem("sa.dsp", JSON.stringify(nv));
      } catch {
        /* ignore */
      }
      invoke("set_dsp", { cfg: nv }).catch(() => {});
      return nv;
    });
  };
  const updateRadio = (patch: Partial<RadioCfg>) => {
    setRadioFx((r) => {
      const nv = { ...r, ...patch };
      try {
        localStorage.setItem("sa.radiofx", JSON.stringify(nv));
      } catch {
        /* ignore */
      }
      invoke("set_radio_fx", { cfg: nv }).catch(() => {});
      return nv;
    });
  };
  const onPeerVol = (userId: string, v: number) => {
    setPeerVol((m) => ({ ...m, [userId]: v }));
    invoke("set_peer_volume", { userId, volume: v / 100 }).catch(() => {});
  };

  useEffect(() => {
    const un = listen<UiEvent>("ui", (e) => {
      const p = e.payload;
      if (p.type === "roster") setParticipants(p.participants);
      else if (p.type === "chat") setChat((c) => appendCapped(c, { from: p.from, text: p.text }));
      else if (p.type === "status") {
        setConnected(p.connected);
        setTransmitting(p.transmitting);
        if (p.connected) {
          setConnecting(false);
          setSigUp(true);
        } else {
          // Teardown: the engine sends no final roster, so clear per-session
          // state here. An empty roster also drops duckActive, which releases
          // the other apps' volume; roomAudio must not keep advertising PQC
          // on the start screen after the session is gone. A latch must not
          // outlive the session either.
          stopTransmitRef.current();
          setParticipants([]);
          setRoomAudio({ gen: null, authority: false });
        }
      } else if (p.type === "log") setLog(p.text);
      else if (p.type === "net") setNet({ peers: p.peers, up: p.up_kbps, down: p.down_kbps });
      else if (p.type === "rekeyed") {
        setKeyInfo({ gen: p.generation, at: Date.now() });
        setRotating(false);
        setLog(`🔑 Schlüssel rotiert (Generation #${p.generation}${p.by ? `, durch ${p.by}` : ""})`);
      } else if (p.type === "signaling") {
        setSigUp(p.up);
        if (p.up) setResuming(false);
      } else if (p.type === "channel") setMyChannel(p.mine);
      else if (p.type === "channels") p.names.forEach(rememberChannel);
      else if (p.type === "channel_removed") setSessionChannels((cs) => cs.filter((c) => canonChannel(c) !== p.name));
      else if (p.type === "room_audio") setRoomAudio({ gen: p.gen, authority: p.authority });
    });
    return () => {
      un.then((f) => f());
    };
  }, []);

  useEffect(() => {
    chatEnd.current?.scrollIntoView({ behavior: "smooth" });
  }, [chat]);

  // Configurable PTT via Windows Raw Input (Rust). The bound key/mouse button
  // emits "ptt" (down/up); "ptt-bound" fires after a rebind capture.
  useEffect(() => {
    invoke("set_ptt_binding", { slot: 0, code: pttBinding }).catch(() => {});
    invoke("set_ptt_binding", { slot: 1, code: pttBinding2 || null }).catch(() => {});
    let lastDown = 0;
    const offPtt = listen<boolean>("ptt", (e) => {
      if (micMutedRef.current) return; // self-muted: ignore push-to-talk
      const down = e.payload;
      if (!down) {
        // Key released: a latched session keeps transmitting.
        applyTx({ t: "up" });
        if (pttLatchedRef.current) return;
        shellTransmit(false);
        return;
      }
      if (pttLatchedRef.current) {
        // Any further press leaves the latch again.
        setLatched(false);
        shellTransmit(false);
        lastDown = 0;
        return;
      }
      const now = performance.now();
      if (now - lastDown < PTT_LATCH_MS) {
        // Second tap of a double-tap: latch transmit until the next press.
        setLatched(true);
        shellTransmit(true);
        lastDown = 0;
        return;
      }
      lastDown = now;
      applyTx({ t: "down" });
      shellTransmit(true);
    });
    // The shell has already stored the new code; assignKey checks collisions
    // and pushes the old value back on refusal.
    const offBound = listen<{ slot: number; code: string }>("ptt-bound", (e) => {
      const { slot, code } = e.payload;
      setCapturingSlot(null);
      assignKeyRef.current(slot === 1 ? "ptt2" : "ptt", code);
    });
    return () => {
      offPtt.then((f) => f());
      offBound.then((f) => f());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    getVersion().then(setAppVersion).catch(() => {});
    invoke<boolean>("is_store_build").then(setStoreBuild).catch(() => {});
  }, []);

  // Update check: compare the newest GitHub release (prereleases included) to the
  // running version; if newer, surface it with the changelog. Skipped in Store
  // builds — the Microsoft Store handles updates (self-update violates policy) —
  // and in the beta, which updates itself (UpdateBar).
  useEffect(() => {
    if (storeBuild || BETA) return;
    (async () => {
      try {
        const cur = await getVersion();
        const r = await fetch(`https://api.github.com/repos/${REPO}/releases?per_page=30`, {
          headers: { Accept: "application/vnd.github+json" },
        });
        const rels = await r.json();
        if (!Array.isArray(rels)) return;
        // The REST /releases order (created_at) is unreliable for force-pushed
        // tags — pick the highest semver ourselves instead of trusting [0].
        let lv: string | undefined;
        let body = "";
        for (const x of rels as { draft?: boolean; tag_name?: string; body?: string }[]) {
          if (x.draft) continue;
          const v = x.tag_name?.match(/(\d+\.\d+\.\d+)/)?.[1];
          if (v && (!lv || isNewer(v, lv))) {
            lv = v;
            body = x.body || "";
          }
        }
        if (!lv || !isNewer(lv, cur)) return;
        let notes: string = body;
        try {
          const cl = await fetch(`https://raw.githubusercontent.com/${REPO}/main/CHANGELOG.md`);
          notes = topChangelogSection(await cl.text()) || notes;
        } catch {
          /* fall back to release body */
        }
        setUpdate({ version: lv, notes: mdToText(notes) });
        setShowUpdate(true);
      } catch {
        /* offline / API error: silently skip */
      }
    })();
  }, [storeBuild]);

  // Push saved DSP settings to the engine once connected.
  useEffect(() => {
    if (connected) {
      invoke("set_dsp", { cfg: dsp }).catch(() => {});
      invoke("set_radio_fx", { cfg: radioFx }).catch(() => {});
      invoke("set_low_bandwidth", { on: lowBw }).catch(() => {});
      invoke("set_earcon", { on: earcon }).catch(() => {});
      invoke("set_earcon_volume", { volume: earconVol / 100 }).catch(() => {});
      // Fresh session → start the channel list from just my channel; peers'
      // channels + any I create get added as they're seen.
      setSessionChannels([myChannel]);
      // Re-apply the saved channel (engine starts on the default).
      if (canonChannel(myChannel) !== canonChannel(DEFAULT_CHANNEL)) {
        invoke("set_channel", { name: myChannel }).catch(() => {});
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [connected]);

  // Server Funk: the same saved settings, sent when a voice channel was entered.
  const pushFunkSettings = () => {
    invoke("set_dsp", { cfg: dsp }).catch(() => {});
    invoke("set_radio_fx", { cfg: radioFx }).catch(() => {});
    invoke("set_earcon", { on: earcon }).catch(() => {});
    invoke("set_earcon_volume", { volume: earconVol / 100 }).catch(() => {});
    invoke("set_master_volume", { volume: deaf ? 0 : masterVol / 100 }).catch(() => {});
  };

  // Persist the channel whenever it changes (switch or engine confirmation).
  useEffect(() => {
    try { localStorage.setItem("sa.channel", myChannel); } catch { /* ignore */ }
  }, [myChannel]);

  // Keep the session's channel list growing: remember my channel + every channel
  // a peer announces, so created channels stay selectable all session.
  useEffect(() => {
    rememberChannel(myChannel);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [myChannel]);
  useEffect(() => {
    participants.forEach((p) => rememberChannel(p.channel));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [participants]);

  // Switch to a (validated) channel: optimistic UI + tell the engine.
  const switchChannel = (name: string) => {
    const clean = cleanChannelName(name);
    if (!clean) return;
    rememberChannel(clean); // keep even a brand-new channel in the list right away
    if (canonChannel(clean) === canonChannel(myChannel)) return;
    setMyChannel(clean);
    invoke("set_channel", { name: clean }).catch(() => {});
  };

  // Ordered, deduped channel list (session-remembered + mine + live peers) —
  // the order the cycle hotkeys and the chips walk through.
  const orderedChannels = () =>
    dedupeChannels([...sessionChannels, myChannel, ...participants.map((p) => p.channel)]);
  // Cycle prev (-1) / next (+1). Kept in a ref so the (once-registered) global
  // hotkey listener always sees the current channel list, not a stale closure.
  const cycleRef = useRef<(dir: number) => void>(() => {});
  cycleRef.current = (dir: number) => {
    const target = cycleTarget(orderedChannels(), myChannel, dir);
    if (target !== null) switchChannel(target);
  };

  // Latest overlay state for the handshake below (a freshly-created overlay
  // window asks for the current channel/size once its listener is ready).
  // While in Funk the overlay shows the Funk channel instead.
  const overlayChannel = funkChannel ?? myChannel;
  // Who whispers to me right now (server voice), as ready-made lines.
  const overlayWhispersJson = JSON.stringify(funkInfo?.whispers ?? []);
  const overlayWhispers: string[] = JSON.parse(overlayWhispersJson);
  const overlayStateRef = useRef<{ channel: string; size: OverlaySize; whispers: string[] }>({ channel: overlayChannel, size: overlaySize, whispers: overlayWhispers });
  overlayStateRef.current = { channel: overlayChannel, size: overlaySize, whispers: overlayWhispers };

  // Apply the overlay window (show/size/position or hide) + persist the choice.
  useEffect(() => {
    applyOverlayWindow(overlayOn, overlayPos, overlaySize);
    try {
      localStorage.setItem("sa.ovl", overlayOn ? "1" : "0");
      localStorage.setItem("sa.ovlpos", overlayPos);
      localStorage.setItem("sa.ovlsize", overlaySize);
    } catch { /* ignore */ }
    if (overlayOn) emitTo("overlay", "overlay-update", { channel: overlayChannel, size: overlaySize, whispers: overlayWhispers }).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [overlayOn, overlayPos, overlaySize]);
  // Push the current channel to the overlay whenever it changes.
  useEffect(() => {
    if (overlayOn) emitTo("overlay", "overlay-update", { channel: overlayChannel, size: overlaySize, whispers: overlayWhispers }).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [overlayChannel, overlayWhispersJson]);

  // Channel-cycle hotkeys: push saved bindings + listen for global press edges.
  useEffect(() => {
    invoke("set_chan_binding", { slot: 0, code: chanPrev || null }).catch(() => {});
    invoke("set_chan_binding", { slot: 1, code: chanNext || null }).catch(() => {});
    const offCycle = listen<number>("chan-cycle", (e) => cycleRef.current(e.payload));
    const offBound = listen<{ slot: number; code: string }>("chan-bound", (e) => {
      const { slot, code } = e.payload;
      setCapturingChan(null);
      assignKeyRef.current(slot === 0 ? "chanPrev" : "chanNext", code);
    });
    // A freshly-created overlay window announces itself → send current state.
    const offReady = listen("overlay-ready", () => {
      emitTo("overlay", "overlay-update", overlayStateRef.current).catch(() => {});
    });
    return () => { offCycle.then((f) => f()); offBound.then((f) => f()); offReady.then((f) => f()); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // ── Local control API (Stream Deck / Companion) ─────────────────────────────
  // Commands arrive from Rust as a "ctl" event; PTT and chan-cycle reuse the
  // existing "ptt"/"chan-cycle" events, so mute-gating and channel validation
  // stay in the handlers above. Kept in a ref so the once-registered listener
  // always sees current state, not the mount-time closure.
  const ctlRef = useRef<(cmd: Record<string, unknown>) => void>(() => {});
  ctlRef.current = (cmd) => {
    switch (cmd.t) {
      case "mic-toggle": toggleMic(); break;
      case "deafen-toggle": toggleDeaf(); break;
      case "channel": if (typeof cmd.name === "string") switchChannel(cmd.name); break;
      case "rekey": if (connected && !rotating) rotateKey(); break;
      case "disconnect":
        if (connected) onDisconnect();
        else if (funkInfo) void funkInfo.leave();
        break;
      case "volume": {
        const v = Number(cmd.value);
        if (Number.isFinite(v)) onMaster(Math.round(Math.max(0, Math.min(200, v))));
        break;
      }
      case "volume-delta": {
        const d = Number(cmd.d);
        if (Number.isFinite(d)) onMaster(Math.round(Math.max(0, Math.min(200, masterVol + d))));
        break;
      }
    }
  };
  useEffect(() => {
    const off = listen<Record<string, unknown>>("ctl", (e) => ctlRef.current(e.payload));
    return () => { off.then((u) => u()); };
  }, []);

  // Report control-relevant state to the Rust side, which fans it out to every
  // connected controller (button feedback: TX light, mute state, channel name).
  // Also kept in a ref and re-sent on "ctl-refresh": a controller that
  // authenticates right after app start would otherwise see only the server's
  // default snapshot — the mount-time report can race the server's startup.
  const snapshotRef = useRef<Record<string, unknown>>({});
  useEffect(() => {
    snapshotRef.current = {
      // Funk counts as connected for controllers; its channel is shown.
      connected: connected || funkChannel !== null,
      // In Funk the mesh engine never sends; the transmit intent does.
      transmitting: controlTransmitting(funkChannel !== null, funkChannel !== null ? transmitTarget(tx, micMuted, funkBlocked) !== null : isTransmitting(tx), micMuted, transmitting),
      mic_muted: micMuted,
      deafened: deaf,
      channel: funkChannel ?? myChannel,
      channels: orderedChannels().slice(0, 32),
      volume: masterVol,
      rekeying: rotating,
    };
    invoke("control_state", { snapshot: snapshotRef.current }).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [connected, transmitting, tx, micMuted, deaf, myChannel, sessionChannels, participants, masterVol, rotating, funkChannel, funkBlocked]);
  useEffect(() => {
    const off = listen("ctl-refresh", () => {
      invoke("control_state", { snapshot: snapshotRef.current }).catch(() => {});
    });
    return () => { off.then((u) => u()); };
  }, []);
  const rebindChan = (slot: number) => {
    setCapturingChan(slot);
    invoke("start_chan_capture", { slot }).catch(() => {});
  };
  const clearChan = (slot: number) => {
    const prev = bindingsRef.current;
    applyBindings(prev, { ...prev, [slot === 0 ? "chanPrev" : "chanNext"]: "" });
    setCapturingChan(null);
  };
  const rebindPtt = (slot: number) => {
    setCapturingSlot(slot);
    invoke("start_ptt_capture", { slot }).catch(() => {});
  };
  const clearPtt2 = () => {
    const prev = bindingsRef.current;
    applyBindings(prev, { ...prev, ptt2: "" });
    setCapturingSlot(null);
  };

  // ── Talk keys: talk into another channel / to everyone ──────────────────────
  useEffect(() => {
    invoke<boolean>("has_global_hotkeys").then(setGlobalHotkeys).catch(() => setGlobalHotkeys(false));
  }, []);
  // Without global hotkeys (everything but Windows) the window's own key
  // events are the shell's only key source: keys then work while this
  // window has focus. On Windows the shell ignores these edges.
  const capturingAnyRef = useRef(false);
  capturingAnyRef.current = capturingSlot !== null || capturingChan !== null || capturingTalk !== null;
  useEffect(() => {
    if (globalHotkeys !== false) return;
    const typingIn = (t: EventTarget | null) =>
      t instanceof HTMLElement && (t.isContentEditable || t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT");
    const onDown = (e: KeyboardEvent) => {
      if (e.repeat) return;
      const code = keyLabel(e.code);
      if (code === null || !forwardKeyDown(code, typingIn(e.target), capturingAnyRef.current)) return;
      // The key being bound must not also click the focused button.
      if (capturingAnyRef.current) e.preventDefault();
      invoke("key_edge", { code, down: true }).catch(() => {});
    };
    const onUp = (e: KeyboardEvent) => {
      const code = keyLabel(e.code);
      if (code !== null) invoke("key_edge", { code, down: false }).catch(() => {});
    };
    // Key-ups never arrive once the window is in the background.
    const onBlur = () => invoke("keys_reset").catch(() => {});
    window.addEventListener("keydown", onDown, true);
    window.addEventListener("keyup", onUp, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onDown, true);
      window.removeEventListener("keyup", onUp, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [globalHotkeys]);
  // A webview reload keeps the engine running: start from silence so its last
  // transmit state / talk target cannot stay live.
  useEffect(() => {
    invoke("set_transmit", { on: false }).catch(() => {});
    invoke("set_talk_targets", { all: false, channels: [] }).catch(() => {});
  }, []);
  // The shell keeps no talk keys of its own: push the whole list on start and
  // on every change, and persist it.
  // In Funk the list also carries the whisper and commander keys.
  const funkKeysJson = JSON.stringify(funkInfo?.talkKeys ?? []);
  useEffect(() => {
    const funkKeys: { id: string; code: string }[] = JSON.parse(funkKeysJson);
    invoke("set_talk_keys", { keys: [...Object.entries(talk).map(([id, code]) => ({ id, code })), ...funkKeys] }).catch(() => {});
    try { localStorage.setItem("sa.talkkeys", JSON.stringify(talk)); } catch { /* ignore */ }
  }, [talk, funkKeysJson]);
  // Funk: the shell sends where the intent says, and nowhere else. A key
  // held for a target that reaches nobody sends nothing (the voice core
  // drops it); it never falls back to the channel.
  useEffect(() => {
    if (funkChannel === null) return;
    invoke("sg_voice_transmit_slot", { slot: transmitTarget(tx, micMuted, funkBlocked) }).catch(() => {});
  }, [tx, micMuted, funkChannel, funkBlocked]);
  useEffect(() => {
    const offKey = listen<{ id: string; down: boolean }>("talk-key", (e) => {
      const { id, down } = e.payload;
      // Muted: talk keys are locked, like PTT. Releases always pass.
      if (down && micMutedRef.current) return;
      // A whisper list's key or the commander key (server voice).
      const slot = talkIdSlot(id);
      if (slot !== null) {
        if (down) whisperRef.current.whisperDown(slot);
        else whisperRef.current.whisperUp(slot);
        return;
      }
      dispatchHold({ t: "key", id, down });
    });
    const offBound = listen<{ id: string; code: string | null }>("talk-bound", (e) => {
      const { id, code } = e.payload;
      // A capture we already cancelled (click elsewhere raced the key) binds nothing.
      if (capturingTalkRef.current !== id) return;
      capturingTalkRef.current = null;
      setCapturingTalk(null);
      if (code === null) return; // Esc
      // A plain left click is "click elsewhere", never a talk key: it would
      // make every click in the app talk.
      if (baseOf(code) === "Mouse:Left") {
        setLog("Linke Maustaste kann keine Sprechtaste sein.");
        return;
      }
      // A wheel tick is a momentary pulse: it cannot be held to talk.
      if (isWheelCode(code)) {
        setLog("Mausrad kann keine Sprechtaste sein.");
        return;
      }
      // A whisper list's key goes back to its editor (which checks clashes).
      if (talkIdSlot(id) !== null) {
        const done = whisperKeyDone.current;
        whisperKeyDone.current = null;
        done?.(code);
        return;
      }
      assignKeyRef.current(id, code);
    });
    // Chip holds die with focus (pointer-up may never arrive); held global
    // keys keep working, they are reported by the shell.
    const onBlur = () => {
      dispatchHold({ t: "blur" });
      setTalkMenu(null);
    };
    window.addEventListener("blur", onBlur);
    return () => {
      offKey.then((f) => f());
      offBound.then((f) => f());
      window.removeEventListener("blur", onBlur);
      // Unmount must not leave a capture armed in the shell.
      if (capturingTalkRef.current !== null) {
        capturingTalkRef.current = null;
        invoke("cancel_talk_capture").catch(() => {});
      }
    };
  }, []);
  // Chip hold buttons: pointer id → talk id. A window-level release (below)
  // catches a button that unmounted or got disabled while held.
  const chipPointers = useRef(new Map<number, string>());
  // Every (re)connect and every disconnect starts from no holds; a disconnect
  // also drops the menu and any armed capture.
  useEffect(() => {
    dispatchHold({ t: "reset" });
    chipPointers.current.clear();
    if (!connected) {
      setTalkMenu(null);
      cancelTalkCapture();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [connected]);
  // The effective target: also decides which chips light up, so a muted or
  // dormant hold (channel not in this session) does not.
  const effTarget = talkTarget(holds, dedupeChannels([...sessionChannels, myChannel]), micMuted);
  const lastTargetRef = useRef<string | null>(null);
  useEffect(() => {
    if (!connected) {
      lastTargetRef.current = null; // first target after connect is always sent
      return;
    }
    const json = JSON.stringify(effTarget);
    if (json === lastTargetRef.current) return;
    lastTargetRef.current = json;
    invoke("set_talk_targets", effTarget).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [holds, sessionChannels, myChannel, micMuted, connected]);
  useEffect(() => {
    const release = (e: PointerEvent) => {
      const id = chipPointers.current.get(e.pointerId);
      if (id === undefined) return;
      chipPointers.current.delete(e.pointerId);
      dispatchHold({ t: "chip", id, down: false });
    };
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
    return () => {
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
    };
  }, []);
  const chipRelease = (e: ReactPointerEvent<HTMLButtonElement>, id: string) => {
    chipPointers.current.delete(e.pointerId);
    dispatchHold({ t: "chip", id, down: false });
  };
  const holdProps = (id: string) => ({
    onPointerDown: (e: ReactPointerEvent<HTMLButtonElement>) => {
      if (e.button !== 0) return; // right button opens the menu, it does not talk
      try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* pointer already gone */ }
      chipPointers.current.set(e.pointerId, id);
      dispatchHold({ t: "chip", id, down: true });
    },
    // Pointer capture keeps pointerleave from firing, so dragging off the
    // button is detected here. Once released this way the hold stays off,
    // even if the pointer comes back: a new press is needed.
    onPointerMove: (e: ReactPointerEvent<HTMLButtonElement>) => {
      if (chipPointers.current.get(e.pointerId) !== id) return;
      if (!pointerOutside(e.currentTarget.getBoundingClientRect(), e.clientX, e.clientY)) return;
      chipRelease(e, id);
      try { e.currentTarget.releasePointerCapture(e.pointerId); } catch { /* already released */ }
    },
    onPointerUp: (e: ReactPointerEvent<HTMLButtonElement>) => chipRelease(e, id),
    onPointerCancel: (e: ReactPointerEvent<HTMLButtonElement>) => chipRelease(e, id),
    onLostPointerCapture: (e: ReactPointerEvent<HTMLButtonElement>) => chipRelease(e, id),
    // No native menu on a hold button; the event still bubbles to the chip
    // wrapper, which opens ours (Windows).
    onContextMenu: (e: ReactMouseEvent) => e.preventDefault(),
    disabled: micMuted || !connected,
  });
  // Menu: closes on a pointer-down outside it and on Esc (blur: see above).
  useEffect(() => {
    if (!talkMenu) return;
    const onDown = (e: PointerEvent) => {
      if (talkMenuRef.current?.contains(e.target as Node)) return;
      setTalkMenu(null);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setTalkMenu(null);
    };
    document.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [talkMenu]);
  // Capture armed: a left click anywhere or Esc in the window cancels it.
  // Other mouse buttons are left to the shell — they may be the key to bind.
  useEffect(() => {
    if (capturingTalk === null) return;
    const onDown = (e: PointerEvent) => {
      if (e.button === 0) cancelTalkCapture();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") cancelTalkCapture();
    };
    document.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [capturingTalk]);
  const openTalkMenu = (
    e: ReactMouseEvent,
    m: { id: string; label: string; deletable: boolean; canon: string }
  ) => {
    e.preventDefault();
    setTalkMenu({ ...m, x: e.clientX, y: e.clientY });
  };
  // Duck other apps while I transmit or any peer is speaking; restore on silence.
  const duckActive = duckOthers && (transmitting || participants.some((p) => !p.you && p.speaking));
  const duckRef = useRef(false);
  useEffect(() => {
    if (duckRef.current !== duckActive) {
      duckRef.current = duckActive;
      invoke("set_ducking", { active: duckActive }).catch(() => {});
    }
  }, [duckActive]);
  // Push the amount on mount too — the backend defaults to 75 and would otherwise
  // ignore a stored setting until the slider is touched.
  useEffect(() => {
    invoke("set_duck_amount", { percent: duckAmount }).catch(() => {});
  }, [duckAmount]);
  const rotateKey = () => {
    setRotating(true);
    invoke("rotate_key").catch(() => setRotating(false));
    // safety: clear the spinner even if no rekeyed event arrives
    setTimeout(() => setRotating(false), 8000);
  };
  const resumeSession = () => {
    setResuming(true);
    invoke("reconnect_session").catch(() => setResuming(false));
    setTimeout(() => setResuming(false), 8000);
  };

  const copy = (t: string) => navigator.clipboard?.writeText(t);
  // Header invite button: link + PIN straight to the clipboard, never on screen.
  const copyInvite = () => {
    if (!sessionInfo) return;
    copy(`${sessionInfo.link}
PIN: ${sessionInfo.pin}`);
    setCopied(true);
    if (copiedTimer.current) window.clearTimeout(copiedTimer.current);
    copiedTimer.current = window.setTimeout(() => setCopied(false), 1500);
  };

  // ── Session brokering (PIN-protected link via InitConnection REST) ──────────
  // parseCode / baseFromInput live in lib/links.
  const connectWith = async (ws: string, room: string, token: string | null, nameOverride?: string, userIdOverride?: string) => {
    const name = (nameOverride ?? form.name).trim() || "Commander";
    if (nameOverride) setForm((f: any) => ({ ...f, name }));
    // Stable identity. From a deep link this is the player's Discord name; sanitize
    // to the id charset the backend accepts ([A-Za-z0-9_.-]). Fallback: random.
    const uid = sanitizeUid(userIdOverride);
    try {
      localStorage.setItem("sa.form", JSON.stringify({ ...form, name }));
    } catch {
      /* ignore */
    }
    await invoke("connect", {
      server: ws,
      room,
      userId: uid || crypto.randomUUID().slice(0, 8),
      name,
      token: token || null,
      certSha256: null,
      inputDevice: audioCfg.input || null,
      outputDevice: audioCfg.output || null,
      relayEnabled: relayFb,
    });
  };
  const toggleRelayFb = () => {
    setRelayFb((v) => {
      const nv = !v;
      try {
        localStorage.setItem("sa.relayFallback", nv ? "1" : "0");
      } catch {
        /* ignore */
      }
      return nv;
    });
  };
  const createSession = async () => {
    setConnecting(true);
    setLog("");
    setChat([]);
    try {
      const r = await fetch(`${SESSION_BASE}/session`, { method: "POST" });
      if (!r.ok) throw new Error("Server " + r.status);
      const j = await r.json();
      setSessionInfo({ link: j.link, pin: j.pin, code: j.code });
      await connectWith(j.ws, j.room, j.token);
    } catch (e) {
      setLog(meshConnectErrorText(e));
      setConnecting(false);
    }
  };
  const joinSession = async () => {
    setConnecting(true);
    setLog("");
    setChat([]);
    try {
      const code = parseCode(joinInput);
      const base = baseFromInput(joinInput);
      const r = await fetch(`${base}/session/${encodeURIComponent(code)}/join`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ pin: joinPin.trim() }),
      });
      if (r.status === 403) throw new Error("Falsche PIN");
      if (r.status === 429) throw new Error("Zu viele Versuche — Session gesperrt");
      if (r.status === 404) throw new Error("Session nicht gefunden / abgelaufen");
      if (!r.ok) throw new Error("Server " + r.status);
      const j = await r.json();
      // Let a joiner re-share the EXACT same session: same code + same PIN.
      setSessionInfo({ link: `${base}/j/${code}`, pin: joinPin.trim(), code });
      await connectWith(j.ws, j.room, j.token);
    } catch (e) {
      setLog(meshConnectErrorText(e));
      setConnecting(false);
    }
  };

  // ── Direct-link config (Fleetplanner / subraum:// deep link) ──────────────
  // Format: subraum://connect?ws=<wss url>&room=<id>&token=<hex>&name=<>&uid=<>
  // Carries the full creds so neither link nor PIN entry is needed. `uid` is the
  // player's stable identity (e.g. Discord name); `name` is the display name.
  // `squadlink:` is the pre-rename scheme — same payload, still accepted so links
  // already handed out keep working. Parsing lives in lib/links (parseDirectLink).
  const connectedRef = useRef(connected);
  connectedRef.current = connected;
  const connectingRef = useRef(connecting);
  connectingRef.current = connecting;
  // Hosts a deep link may connect to without asking (lib/links TRUSTED_LINK_HOSTS).
  // Anything else needs a click.
  const connectDirect = async (raw: string, trusted = false) => {
    // A link while connected (or mid-connect) would start a second engine; the
    // backend refuses that too, but refusing here keeps the log message clear.
    if (connectedRef.current || connectingRef.current) {
      setLog("Direktlink ignoriert – erst die laufende Sitzung verlassen.");
      return;
    }
    const cfg = parseDirectLink(raw);
    if (!cfg) {
      setLog("Ungültiger subraum-Direktlink");
      return;
    }
    if (!trusted) {
      // hostname carries no port; lowercase so "Subraum.cc:443" still matches.
      const host = linkHost(cfg.ws);
      if (host === null) {
        setLog("Ungültiger subraum-Direktlink");
        return;
      }
      if (!isTrustedLinkHost(host)) {
        setPendingLink({ raw, host });
        return;
      }
    }
    setPendingLink(null);
    setConnecting(true);
    setLog("");
    setChat([]);
    setSessionInfo(null);
    try {
      await connectWith(cfg.ws, cfg.room, cfg.token, cfg.name, cfg.uid);
    } catch (e) {
      setLog(meshConnectErrorText(e));
      setConnecting(false);
    }
  };
  const toggleFpMode = () => {
    setFpMode((v) => {
      const nv = !v;
      try {
        localStorage.setItem("sa.fpmode", nv ? "1" : "0");
      } catch {
        /* ignore */
      }
      return nv;
    });
  };

  // Singularity server mode (sa.servermode, default off); also routes subraum://s/ links.
  const sgMode = useServerMode(setLog);
  const betaUpdate = useBetaUpdate();

  // subraum:// deep link (from Rust) → auto-connect with the carried creds.
  useEffect(() => {
    if (connected || connecting) setPendingLink(null);
  }, [connected, connecting]);
  const connectDirectRef = useRef(connectDirect);
  connectDirectRef.current = connectDirect;
  useEffect(() => {
    const off = listen<string>("deeplink", (e) => sgMode.route(e.payload) || connectDirectRef.current(e.payload));
    // Cold start: app launched by a subraum:// link (event fired before this
    // listener existed) → drain the stashed URL from Rust.
    invoke<string | null>("take_pending_deeplink")
      .then((url) => {
        if (url && !sgMode.route(url)) connectDirectRef.current(url);
      })
      .catch(() => {});
    return () => {
      off.then((f) => f());
    };
  }, []);

  // On-screen PTT: hold to talk, long-press to latch (replaces the old
  // "Toggle senden" button). A press while latched releases the latch.
  const pttDown = () => {
    if (micMutedRef.current) return;
    if (pttLatchedRef.current) {
      setLatched(false);
      shellTransmit(false);
      pttHeldRef.current = false;
      return;
    }
    pttHeldRef.current = true;
    applyTx({ t: "down" });
    shellTransmit(true);
    if (pttHoldTimer.current) window.clearTimeout(pttHoldTimer.current);
    pttHoldTimer.current = window.setTimeout(() => {
      if (pttHeldRef.current) setLatched(true); // held long enough → stays on
    }, PTT_LONGPRESS_MS);
  };
  const pttUp = () => {
    if (pttHoldTimer.current) {
      window.clearTimeout(pttHoldTimer.current);
      pttHoldTimer.current = null;
    }
    if (!pttHeldRef.current) return; // release without a matching press
    pttHeldRef.current = false;
    applyTx({ t: "up" });
    if (pttLatchedRef.current) return; // latched: keep transmitting
    shellTransmit(false);
  };
  const send = () => {
    const t = msg.trim();
    if (t) {
      invoke("send_chat", { text: t });
      setMsg("");
    }
  };

  const deviceSettings = (
    <div
      className="settings-overlay"
      onClick={(e) => {
        if (e.target === e.currentTarget) setShowSettings(false);
      }}
    >
    <div className="settings">
      <div className="setshead">
        <b>Einstellungen</b>
        <button className="x" title="Schließen" onClick={() => setShowSettings(false)}>×</button>
      </div>
      <div className="settabs">
        <button className={settingsTab === "simple" ? "on" : ""} onClick={() => setSettingsTab("simple")}>Einfach</button>
        <button className={settingsTab === "expert" ? "on" : ""} onClick={() => setSettingsTab("expert")}>Experte</button>
      </div>
      {BETA && <UpdateSettings update={betaUpdate} version={appVersion} />}
      <div ref={setSgSettingsSlot} />

      {settingsTab === "simple" && (
        <>
          <label>🔍 Darstellungsgröße</label>
          <div className="uiscale">
            {UI_SCALES.map((v) => (
              <button
                key={v}
                className={v === uiScale ? "on" : ""}
                onClick={() => changeUiScale(v)}
                aria-pressed={v === uiScale}
              >
                {Math.round(v * 100)} %
              </button>
            ))}
          </div>
          <div className="sub2">Vergrößert die gesamte Oberfläche, nicht nur die Schrift.</div>
          <label>🎤 Mikrofon</label>
          <select
            value={audioCfg.input}
            onChange={(e) => {
              saveAudioCfg({ ...audioCfg, input: e.target.value });
              invoke("set_input_device", { name: e.target.value || null }).catch(() => {});
            }}
          >
            <option value="">Standard-Gerät</option>
            {devices.inputs.map((d) => <option key={d} value={d}>{d}</option>)}
          </select>
          <label>🔊 Ausgabe</label>
          <select
            value={audioCfg.output}
            onChange={(e) => {
              saveAudioCfg({ ...audioCfg, output: e.target.value });
              invoke("set_output_device", { name: e.target.value || null }).catch(() => {});
            }}
          >
            <option value="">Standard-Gerät</option>
            {devices.outputs.map((d) => <option key={d} value={d}>{d}</option>)}
          </select>
          <label>🎙 Push-to-Talk</label>
          <div className="pttrow">
            <span className="pttcur">{capturingSlot === 0 ? (globalHotkeys === false ? CAPTURE_HINT_KEYS : CAPTURE_HINT) : pttLabel(pttBinding)}</span>
            <button className="btn sm" onClick={() => rebindPtt(0)} disabled={capturingSlot !== null}>Neu belegen</button>
          </div>
          <div className="pttrow">
            <span className="pttcur">{capturingSlot === 1 ? (globalHotkeys === false ? CAPTURE_HINT_KEYS : CAPTURE_HINT) : (pttBinding2 ? pttLabel(pttBinding2) : "— (optionale 2. Taste)")}</span>
            <button className="btn sm" onClick={() => rebindPtt(1)} disabled={capturingSlot !== null}>{pttBinding2 ? "Neu belegen" : "2. Taste"}</button>
            {pttBinding2 && <button className="btn sm" onClick={clearPtt2} disabled={capturingSlot !== null} title="Zweite Taste entfernen">✕</button>}
          </div>
          {globalHotkeys === false && <div className="sub2" style={{ opacity: 0.7 }}>{FOCUS_ONLY_HINT}</div>}
          <div className="sub2" style={{ opacity: 0.7 }}>
            Push-to-Talk: jede Taste, Maustaste, Mausrad, Gamepad-/Joystick-Taste (RAW) oder Modifier-Kombi (z.B. Shift+T) — bis zu zwei, beide senden. Geräteänderung wirkt sofort (auch während eines Gesprächs).
          </div>
          <label className="ckrow">
            <input
              type="checkbox"
              checked={duckOthers}
              onChange={(e) => {
                const on = e.target.checked;
                setDuckOthers(on);
                try { localStorage.setItem("sa.duck", on ? "1" : "0"); } catch { /* ignore */ }
                if (!on) invoke("set_ducking", { active: false }).catch(() => {});
              }}
            />{" "}
            Andere Apps automatisch leiser, wenn im subraum gesprochen wird (Windows)
          </label>
          <div className="volrow" style={{ opacity: duckOthers ? 1 : 0.45 }}>
            <span className="vlabel">🔉 Um wie viel leiser</span>
            <input
              type="range"
              min={0}
              max={100}
              value={duckAmount}
              disabled={!duckOthers}
              onChange={(e) => {
                const pct = Number(e.target.value);
                setDuckAmount(pct);
                try { localStorage.setItem("sa.duckAmount", String(pct)); } catch { /* ignore */ }
              }}
            />
            <span className="vval">{duckAmount}%</span>
          </div>
          <label className="ckrow">
            <input
              type="checkbox"
              checked={earcon}
              onChange={(e) => {
                const on = e.target.checked;
                setEarcon(on);
                try { localStorage.setItem("sa.earcon", on ? "1" : "0"); } catch { /* ignore */ }
                invoke("set_earcon", { on }).catch(() => {});
              }}
            />{" "}
            Funk-Klick abspielen, wenn jemand zu sprechen beginnt (akustische subraum-Kennung)
          </label>
          <div className="volrow" style={{ opacity: earcon ? 1 : 0.45 }}>
            <span className="vlabel">🔔 Klick-Lautstärke</span>
            <input
              type="range"
              min={0}
              max={200}
              value={earconVol}
              disabled={!earcon}
              onChange={(e) => onEarconVol(Number(e.target.value))}
            />
            <span className="vval">{earconVol}%</span>
          </div>

          <label>🎧 Mikrofon-Test</label>
          <button className={`btn sm ${monitoring ? "primary" : ""}`} onClick={toggleMonitor}>
            {monitoring ? "■ Test stoppen" : "▶ Eigenwiedergabe"}
          </button>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Du hörst dein eigenes Mikrofon (inkl. Aufbereitung). Headset empfohlen (sonst Rückkopplung).
          </div>
        </>
      )}

      {settingsTab === "expert" && (
        <>
          {sgMode.supported && !BETA && (
            <>
              <label className="ckrow">
                <input type="checkbox" checked={sgMode.on} onChange={(e) => sgMode.setOn(e.target.checked)} />{" "}
                Server-Modus (experimentell)
              </label>
              <div className="sub2" style={{ opacity: 0.7 }}>Verbindet subraum mit selbst gehosteten Singularity-Servern.</div>
            </>
          )}
          <label>📺 Kanal-Overlay</label>
          <button className={`btn sm ${overlayOn ? "primary" : ""}`} onClick={() => setOverlayOn((v) => !v)}>
            {overlayOn ? "An — Overlay sichtbar" : "Aus"}
          </button>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Kleines, klick-durchlässiges Overlay über dem Spiel — zeigt den aktuellen Kanal, blinkt beim Wechsel. Kein Game-Eingriff (separates Fenster).
          </div>
          <div className={`ovlcfg ${overlayOn ? "" : "ovlcfg-off"}`}>
            <div className="ovlrow">
              <span className="ovllbl">Position</span>
              <div className="ovlposgrid">
                {OVERLAY_POSITIONS.map((p) => (
                  <button
                    key={p.key}
                    className={`ovlposbtn ${overlayPos === p.key ? "on" : ""}`}
                    onClick={() => setOverlayPos(p.key)}
                    disabled={!overlayOn}
                    title={p.title}
                  >
                    {p.label}
                  </button>
                ))}
              </div>
            </div>
            <div className="ovlrow">
              <span className="ovllbl">Größe</span>
              <div className="ovlsizes">
                {(["s", "m", "l"] as OverlaySize[]).map((s) => (
                  <button
                    key={s}
                    className={`btn sm ${overlaySize === s ? "primary" : ""}`}
                    onClick={() => setOverlaySize(s)}
                    disabled={!overlayOn}
                  >
                    {s === "s" ? "Klein" : s === "m" ? "Mittel" : "Groß"}
                  </button>
                ))}
              </div>
            </div>
          </div>

          <label>📻 Kanal-Hotkeys (Cycle)</label>
          <div className="pttrow">
            <span className="pttcur">◀ {capturingChan === 0 ? "Drücke Taste…" : (chanPrev ? pttLabel(chanPrev) : "— (nicht belegt)")}</span>
            <button className="btn sm" onClick={() => rebindChan(0)} disabled={capturingChan !== null}>{chanPrev ? "Neu belegen" : "Belegen"}</button>
            {chanPrev && <button className="btn sm" onClick={() => clearChan(0)} disabled={capturingChan !== null} title="Entfernen">✕</button>}
          </div>
          <div className="pttrow">
            <span className="pttcur">▶ {capturingChan === 1 ? "Drücke Taste…" : (chanNext ? pttLabel(chanNext) : "— (nicht belegt)")}</span>
            <button className="btn sm" onClick={() => rebindChan(1)} disabled={capturingChan !== null}>{chanNext ? "Neu belegen" : "Belegen"}</button>
            {chanNext && <button className="btn sm" onClick={() => clearChan(1)} disabled={capturingChan !== null} title="Entfernen">✕</button>}
          </div>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Globale Tasten (RAW, auch im Vollbild-Game) zum Durchschalten der Session-Kanäle — vorheriger / nächster. Auch Mausrad, Gamepad-/Joystick-Taste oder Modifier-Kombi (z.B. Shift+T). Mausrad ▲/▼ eignet sich ideal zum Cyceln.
          </div>

          <label>🔑 Session-Verschlüsselung</label>
          <button className="btn sm" onClick={rotateKey} disabled={rotating || !connected}>
            {rotating ? "⏳ Verschlüssele neu…" : `Session neu verschlüsseln · #${keyInfo.gen}`}
          </button>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Erzeugt für alle Teilnehmer neue Schlüssel (DTLS-SRTP re-handshake). Nur während einer Session.
          </div>

          <label>🛰 TURN-Relay-Fallback</label>
          <button className={`btn sm ${relayFb ? "primary" : ""}`} onClick={toggleRelayFb}>
            {relayFb ? "An (nutzt Relay falls nötig)" : "Aus (nur direkt/STUN)"}
          </button>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Aus = nie über einen Relay; bei striktem NAT ggf. keine Verbindung. Greift beim nächsten Verbinden.
          </div>

          <label>🖥 Oberfläche</label>
          <button className={`btn sm ${showNetbar ? "primary" : ""}`} onClick={toggleNetbar}>
            {showNetbar ? "Netz-Leiste: sichtbar" : "Netz-Leiste: ausgeblendet"}
          </button>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Die Zeile mit P2P-Anzahl und Bandbreite bzw. Funk-Licht.
          </div>
          <button className={`btn sm ${showEncFoot ? "primary" : ""}`} onClick={toggleEncFoot}>
            {showEncFoot ? "Verschlüsselungs-Zeile: sichtbar" : "Verschlüsselungs-Zeile: ausgeblendet"}
          </button>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Die Fußzeile mit DTLS-SRTP/SCTP, Schlüssel-Generation und Voice-Verschlüsselung.
          </div>
          <button className={`btn sm ${pttCompact ? "primary" : ""}`} onClick={togglePttCompact}>
            {pttCompact ? "Push-to-Talk-Button: klein" : "Push-to-Talk-Button: groß"}
          </button>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Klein spart Platz für die Teilnehmerliste. Dauersenden schaltest du per Langdruck auf den
            Button oder 2× schnellem Tippen der PTT-Taste — beides mit lokalem Ton als Bestätigung.
          </div>

          <label>📊 Bandbreiten-Anzeige (kbps)</label>
          <button className={`btn sm ${showKbps ? "primary" : ""}`} onClick={toggleKbps}>
            {showKbps ? "Anzeigen" : "Ausgeblendet (Sende-/Empfangslicht)"}
          </button>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Aus = statt kbps ein kleines Sende-(rot)/Empfangs-(grün)-Licht.
          </div>

          <label>🐢 Low-Bandwidth-Modus</label>
          <button className={`btn sm ${lowBw ? "primary" : ""}`} onClick={toggleLowBw}>
            {lowBw ? "An — ≈14 kbps + Stille-Unterdrückung" : "Aus"}
          </button>
          <div className="sub2" style={{ opacity: 0.7 }}>
            Niedrige Opus-Bitrate + DTX (Stille sendet nichts) für schwache Verbindungen.
          </div>

          <label>🧪 Netzwerk-Selbsttest</label>
          <button className="btn sm" onClick={runNetCheck} disabled={checking}>
            {checking ? "Teste… (bis ~10 s)" : "Test starten"}
          </button>
          {netCheck && (
            <div className="netcheck">
              <div>Signaling-Server: {netCheck.signaling ? "✅ ja" : "❌ nein"}</div>
              <div>Kann senden: {netCheck.can_send ? "✅ ja" : "❌ nein"}</div>
              <div>Kann empfangen: {netCheck.can_receive ? "✅ ja" : "❌ nein"}</div>
              <div>Internet / STUN: {netCheck.stun ? "✅ ja" : "❌ nein"}</div>
            </div>
          )}

          <label>🎚 Audio-Aufbereitung</label>
          <div className="dsp">
        <div className="dsphead">
          <label className="chk"><input type="checkbox" checked={dsp.gate} onChange={(e) => updateDsp({ gate: e.target.checked })} /> Noise Gate</label>
        </div>
        <div className="dsprow">
          <span>Schwelle</span>
          <input type="range" min={0} max={80} value={Math.round(dsp.gate_threshold * 1000)} disabled={!dsp.gate} onChange={(e) => updateDsp({ gate_threshold: Number(e.target.value) / 1000 })} />
          <span className="vval">{Math.round(dsp.gate_threshold * 1000)}</span>
        </div>

        <div className="dsphead">
          <label className="chk"><input type="checkbox" checked={dsp.compressor} onChange={(e) => updateDsp({ compressor: e.target.checked })} /> Kompressor</label>
        </div>
        <div className="dsprow">
          <span>Schwelle</span>
          <input type="range" min={5} max={50} value={Math.round(dsp.comp_threshold * 100)} disabled={!dsp.compressor} onChange={(e) => updateDsp({ comp_threshold: Number(e.target.value) / 100 })} />
          <span className="vval">{Math.round(dsp.comp_threshold * 100)}</span>
        </div>
        <div className="dsprow">
          <span>Ratio</span>
          <input type="range" min={10} max={100} value={Math.round(dsp.comp_ratio * 10)} disabled={!dsp.compressor} onChange={(e) => updateDsp({ comp_ratio: Number(e.target.value) / 10 })} />
          <span className="vval">{(dsp.comp_ratio).toFixed(1)}:1</span>
        </div>
        <div className="dsprow">
          <span>Makeup</span>
          <input type="range" min={10} max={30} value={Math.round(dsp.comp_makeup * 10)} disabled={!dsp.compressor} onChange={(e) => updateDsp({ comp_makeup: Number(e.target.value) / 10 })} />
          <span className="vval">{(dsp.comp_makeup).toFixed(1)}×</span>
        </div>

        <div className="dsphead">
          <label className="chk"><input type="checkbox" checked={dsp.limiter} onChange={(e) => updateDsp({ limiter: e.target.checked })} /> Limiter (gegen Knacken)</label>
        </div>
        <div className="dsprow">
          <span>Ceiling</span>
          <input type="range" min={50} max={100} value={Math.round(dsp.limiter_ceiling * 100)} disabled={!dsp.limiter} onChange={(e) => updateDsp({ limiter_ceiling: Number(e.target.value) / 100 })} />
          <span className="vval">{Math.round(dsp.limiter_ceiling * 100)}%</span>
        </div>
      </div>

          <label>📻 Funk-Effekt</label>
          <div className="dsp">
        <div className="dsphead">
          <label className="chk"><input type="checkbox" checked={radioFx.enabled} onChange={(e) => updateRadio({ enabled: e.target.checked })} /> Funk-Effekt (Bandpass + leichte Saturation)</label>
        </div>
        <div className="sub2" style={{ opacity: 0.7 }}>
          Färbt alle eingehenden Stimmen wie ein Funkgerät. Wirkt nur bei dir — was du sendest, bleibt unverändert.
        </div>
        <div className="dsprow">
          <span>FX Tiefen abschneiden</span>
          <input type="range" min={50} max={1000} step={10} value={Math.round(radioFx.low_cut)} disabled={!radioFx.enabled} onChange={(e) => updateRadio({ low_cut: Number(e.target.value) })} />
          <span className="vval">{Math.round(radioFx.low_cut)} Hz</span>
        </div>
        <div className="dsprow">
          <span>FX Höhen abschneiden</span>
          <input type="range" min={1200} max={12000} step={100} value={Math.round(radioFx.high_cut)} disabled={!radioFx.enabled} onChange={(e) => updateRadio({ high_cut: Number(e.target.value) })} />
          <span className="vval">{radioFx.high_cut >= 1000 ? (radioFx.high_cut / 1000).toFixed(1) + " kHz" : Math.round(radioFx.high_cut) + " Hz"}</span>
        </div>
        <div className="dsprow">
          <span>Saturation</span>
          <input type="range" min={0} max={100} value={Math.round(radioFx.saturation * 100)} disabled={!radioFx.enabled} onChange={(e) => updateRadio({ saturation: Number(e.target.value) / 100 })} />
          <span className="vval">{Math.round(radioFx.saturation * 100)}%</span>
        </div>
        <div className="dsprow">
          <span>FX Destruction</span>
          <input type="range" min={0} max={100} value={Math.round(radioFx.destruction * 100)} disabled={!radioFx.enabled} onChange={(e) => updateRadio({ destruction: Number(e.target.value) / 100 })} />
          <span className="vval">{Math.round(radioFx.destruction * 100)}%</span>
        </div>
      </div>
        </>
      )}
    </div>
    </div>
  );
  const rotatedAt = keyInfo.at
    ? new Date(keyInfo.at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
    : null;
  const pqcVoice = roomAudio.gen != null;
  const encFooter = (
    <div className="encfoot">
      🔒 Encryption: <b>DTLS-SRTP{pqcVoice ? " + PQC" : ""}</b> (Audio) · <b>DTLS-SCTP</b> (Chat) · <b>TLS/wss</b> (Signaling)
      — Ende-zu-Ende P2P, encrypted by default &amp; by session
      <span className="keygen">
        {" · "}Schlüssel-Generation <b>#{keyInfo.gen}</b>
        {rotatedAt ? ` (rotiert ${rotatedAt})` : ""}
      </span>
      {connected && (
        <span className={`pqcvoice ${pqcVoice ? "on" : "neg"}`} title="Post-Quantum-Verschlüsselung der Sprache (ML-KEM-768 Raum-Schlüssel, verteilt über die pairwise PQC-Sessions)">
          {" · "}
          {pqcVoice ? (
            <>🛡️ Voice quantensicher <b>#{roomAudio.gen}</b>{roomAudio.authority ? " ★" : ""}</>
          ) : (
            <>🛡️ Voice-Verschlüsselung: aushandeln…</>
          )}
        </span>
      )}
      {appVersion && <span className="ver"> · v{appVersion}</span>}
    </div>
  );

  const updateBanner =
    update && showUpdate && !storeBuild ? (
      <div className="updbar">
        <div className="updhead">
          <b>⬆ Neue Version {update.version} verfügbar</b>
          <button className="x" title="Schließen" onClick={() => setShowUpdate(false)}>×</button>
        </div>
        <div className="updnotes">{update.notes}</div>
        <div className="updact">
          <button className="btn alt" onClick={() => invoke("open_download").catch(() => {})}>Herunterladen</button>
          <button className="btn" onClick={() => setShowUpdate(false)}>Später</button>
        </div>
      </div>
    ) : null;

  const sgShell = (mesh: JSX.Element) =>
    sgMode.active ? (
      <ServerShell
        mesh={mesh}
        audio={{
          meshConnected: connected,
          leaveMesh: async () => {
            await onDisconnect();
          },
          micMuted,
          deafened: deaf,
          toggleMic,
          toggleDeaf,
          transmitting: isTransmitting(tx),
          latched: tx.latched,
          pttDown,
          pttUp,
          target: transmitTarget(tx, micMuted, funkBlocked),
          whisperDown,
          whisperUp,
          keys: {
            available: true,
            focusOnly: globalHotkeys === false,
            bindings: [
              { label: "Sprechtaste", code: pttBinding || null },
              { label: "zweite Sprechtaste", code: pttBinding2 || null },
              { label: "Kanal zurück", code: chanPrev || null },
              { label: "Kanal vor", code: chanNext || null },
              ...Object.entries(talk).map(([id, code]) => ({ label: id === TALK_ALL ? "Sprechtaste „Alle“" : `Sprechtaste ${id.slice(2)}`, code })),
            ],
            capture: (id, done) => {
              whisperKeyDone.current = done;
              startTalkCapture(id);
            },
            cancel: () => {
              whisperKeyDone.current = null;
              cancelTalkCapture();
            },
          },
          stopTransmit,
          pushSettings: pushFunkSettings,
          onFunkChange: setFunkInfo,
        }}
        pendingLink={sgMode.link}
        onLinkConsumed={sgMode.consumeLink}
        notice={sgMode.notice}
        onNoticeDismissed={sgMode.dismissNotice}
        settings={showSettings ? deviceSettings : null}
        settingsSlot={showSettings ? sgSettingsSlot : null}
        banner={BETA ? <UpdateBar update={betaUpdate} inVoice={funkInfo !== null} /> : null}
        onSettings={() => setShowSettings(true)}
        onCloseSettings={() => setShowSettings(false)}
      />
    ) : (
      mesh
    );

  if (!connected) {
    return sgShell(
      <div className="screen center">
        {updateBanner}
        <div className="card connect">
          <div className="brandrow">
            <div className="brandwrap">
              <img src={logo} className="applogo" alt="RDOC" />
              <div className="brand">sub<span>raum</span></div>
            </div>
            <button
              className="hbtn"
              title="Audio-Einstellungen"
              aria-label="Einstellungen"
              onClick={() => setShowSettings((s) => !s)}
            >
              <IconSettings size={17} />
            </button>
          </div>
          <div className="sub">encrypted communication{appVersion ? ` · v${appVersion}` : ""}</div>
          {showSettings && !sgMode.active && deviceSettings}

          <div className="testmode">
            <button className="btn sm" onClick={runNetCheck} disabled={checking}>
              {checking ? "🧪 Teste Netzwerk… (bis ~10 s)" : "🧪 Testmode — Verbindung prüfen"}
            </button>
            {netCheck && (() => {
              const core = netCheck.can_send && netCheck.can_receive;
              const allOk = core && netCheck.signaling && netCheck.stun;
              const yn = (b: boolean) => (b ? "✅" : "❌");
              return (
                <div className={`testverdict ${allOk ? "ok" : core ? "warn" : "bad"}`}>
                  <div className="tvhead">
                    {allOk
                      ? "✅ Alles funktioniert"
                      : core
                        ? "⚠️ P2P läuft — mit Einschränkung"
                        : "❌ Grundfunktion gestört"}
                  </div>
                  <div className="tvrow">{yn(netCheck.can_send)} Senden · {yn(netCheck.can_receive)} Empfangen</div>
                  <div className="tvrow">{yn(netCheck.stun)} Internet/STUN · {yn(netCheck.signaling)} Signaling-Server</div>
                  {!core && <div className="tvhint">P2P-Datenpfad blockiert — Firewall/VPN prüfen.</div>}
                  {core && !netCheck.stun && <div className="tvhint">Kein STUN — hinter striktem NAT evtl. Relay nötig.</div>}
                </div>
              );
            })()}
          </div>

          <label>Name</label>
          <input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} placeholder="Commander" />

          <div className="session">
            <div className="sub2">
              <b>Host:</b> Session erstellen → <b>Link + 6-stellige PIN</b> an die Mitspieler geben.
              <br /><b>Mitspieler:</b> Link/Code + PIN eingeben — komplett ohne Konfiguration.
            </div>
            <button className="btn primary" onClick={createSession} disabled={connecting}>
              {connecting ? "…" : "SESSION ERSTELLEN (HOST)"}
            </button>
            {sessionInfo && (
              <div className="sessbox">
                <div className="sesshead">
                  <label style={{ margin: 0 }}>Link — an Mitspieler</label>
                  <button
                    type="button"
                    className={`streamtoggle ${streamerMode ? "on" : ""}`}
                    onClick={toggleStreamer}
                    title="Streamer-Modus: Link + PIN verbergen"
                  >
                    {streamerMode ? "🕶 Verborgen" : "👁 Sichtbar"}
                  </button>
                </div>
                <input readOnly value={sessionInfo.link} className={`mono ${streamerMode ? "redacted" : ""}`} onFocus={(e) => e.currentTarget.select()} />
                <label>PIN — separat weitergeben</label>
                <div className={`pin mono ${streamerMode ? "redacted" : ""}`}>{sessionInfo.pin}</div>
                <button className="btn sm" onClick={() => copy(`${sessionInfo.link}\nPIN: ${sessionInfo.pin}`)}>
                  LINK + PIN KOPIEREN
                </button>
                <div className="sub2" style={{ marginTop: "0.5rem", opacity: 0.7 }}>
                  Link und PIN gelten, solange jemand im Raum ist, höchstens 24 Stunden. Der Raum selbst läuft nicht ab:
                  Wer seine Zugangsdaten schon hat, kann auch danach wieder beitreten.
                </div>
              </div>
            )}
            <div className="sub2" style={{ marginTop: "1rem", opacity: 0.7 }}>— oder beitreten —</div>
            <label>Link oder Code</label>
            <input value={joinInput} onChange={(e) => setJoinInput(e.target.value)} placeholder="https://…/j/abc oder abc" className="mono" spellCheck={false} />
            <label>PIN (6-stellig)</label>
            <input value={joinPin} onChange={(e) => setJoinPin(e.target.value)} inputMode="numeric" maxLength={6} placeholder="123456" />
            <button
              className="btn alt"
              onClick={funkChannel !== null ? () => setFunkAsk(true) : joinSession}
              disabled={connecting || !joinInput.trim() || joinPin.trim().length < 6}
            >
              {connecting ? "VERBINDE…" : "BEITRETEN"}
            </button>
          </div>
          {fpMode && (
            <div className="fpbox">
              <div className="sub2">
                <b>Fleetplanner-Modus</b> — Direkt-Link einfügen und verbinden. Kein Code, keine PIN.
              </div>
              <label>subraum-Direktlink</label>
              <input
                value={directLink}
                onChange={(e) => setDirectLink(e.target.value)}
                placeholder="subraum://connect?ws=…&room=…&token=…"
                className="mono"
                spellCheck={false}
              />
              <button className="btn alt" onClick={() => connectDirect(directLink)} disabled={connecting || !directLink.trim()}>
                {connecting ? "VERBINDE…" : "DIREKT VERBINDEN"}
              </button>
            </div>
          )}
          {pendingLink && !connected && !connecting && (
            <div className="err linkconfirm">
              <div>
                Dieser Link verbindet mit einem fremden Server: <b>{pendingLink.host}</b>
              </div>
              <div>Der Server sieht deine IP-Adresse und deinen Namen und vermittelt die Verbindung.</div>
              <div className="linkconfirm-btns">
                <button className="btn sm" onClick={() => connectDirect(pendingLink.raw, true)}>
                  Verbinden
                </button>
                <button
                  className="btn sm"
                  onClick={() => {
                    setPendingLink(null);
                    setLog("Direktlink abgebrochen.");
                  }}
                >
                  Abbrechen
                </button>
              </div>
            </div>
          )}
          {log && <div className="err">{log}</div>}
          {funkAsk && (
            <Modal label="Mesh-Raum betreten" onClose={() => setFunkAsk(false)}>
              <h4>Mesh-Raum betreten</h4>
              <div className="sg-s sg-s0">Du bist in einem Funk-Kanal. Funk verlassen und Raum betreten?</div>
              <button
                type="button"
                className="btn primary sg-wide"
                onClick={() => {
                  setFunkAsk(false);
                  (funkInfo ? funkInfo.leave() : Promise.resolve()).then(joinSession);
                }}
              >
                Verlassen und betreten
              </button>
              <div className="sg-row">
                <button type="button" className="sg-link" autoFocus onClick={() => setFunkAsk(false)}>
                  Abbrechen
                </button>
              </div>
            </Modal>
          )}
          {encFooter}
        </div>
        <button
          className={`fpcorner ${fpMode ? "on" : ""}`}
          title={fpMode ? "Fleetplanner-Modus: an" : "Fleetplanner-Modus"}
          onClick={toggleFpMode}
        >
          ⛴
        </button>
      </div>
    );
  }

  const estPeers = participants.filter((p) => !p.you && p.badge).length;
  const p2pCount = net?.peers ?? estPeers;
  const up = net ? net.up : estPeers * 32;
  const down = net ? net.down : estPeers * 32;
  const measured = net != null;
  // Receiving = measurable incoming audio, else any peer marked speaking.
  const receiving = net ? net.down > 4 : participants.some((p) => !p.you && p.speaking);

  return sgShell(
    <div className="screen app">
      <header>
        <div className="brand">sub<span>raum</span></div>
        <div className="hactions">
          {sessionInfo && (
            <button
              className={`hbtn ${copied ? "done" : ""}`}
              title="Einladung kopieren (Link + PIN in die Zwischenablage)"
              aria-label="Session teilen"
              onClick={copyInvite}
            >
              {copied ? <IconCheck size={17} /> : <IconShare2 size={17} />}
            </button>
          )}
          <button
            className="hbtn key"
            title="Session neu verschlüsseln — erzeugt für alle Teilnehmer neue Schlüssel"
            aria-label="Session neu verschlüsseln"
            onClick={rotateKey}
            disabled={rotating || !connected}
          >
            <IconKey size={17} />
          </button>
          <button
            className={`hbtn ${micMuted ? "warn" : "on"}`}
            title={micMuted ? "Mikrofon stumm — klicken zum Aktivieren" : "Mikrofon an — klicken zum Stummschalten"}
            aria-label="Mikrofon an/aus"
            onClick={toggleMic}
          >
            {micMuted ? <IconMicrophoneOff size={17} /> : <IconMicrophone size={17} />}
          </button>
          <button
            className={`hbtn ${deaf ? "warn" : "on"}`}
            title={deaf ? "Ton aus — klicken zum Aktivieren" : "Ton an — klicken zum Stummschalten"}
            aria-label="Ton an/aus"
            onClick={toggleDeaf}
          >
            {deaf ? <IconVolumeOff size={17} /> : <IconVolume size={17} />}
          </button>
          <button
            className="hbtn"
            title="Audio-Einstellungen"
            aria-label="Einstellungen"
            onClick={() => setShowSettings((s) => !s)}
          >
            <IconSettings size={17} />
          </button>
          <button className="leave" title="Session verlassen" onClick={onDisconnect}>Verlassen</button>
          <span className="hsep" />
          {/* Status carries no label here: the dot is the last thing in the row,
              so nothing else can claim its colour. Title keeps it readable. */}
          <span
            className={`dot ${transmitting ? "tx" : "ok"}`}
            title={transmitting ? "Senden" : "Verbunden"}
            aria-label={transmitting ? "Senden" : "Verbunden"}
            role="img"
          />
        </div>
      </header>
      {updateBanner}
      {showSettings && !sgMode.active && deviceSettings}

      {!sigUp && (
        <div className="sigbanner">
          <span>⚠ Signaling verloren — automatischer Reconnect läuft… (P2P-Audio läuft weiter)</span>
          <button className="btn sm" onClick={resumeSession} disabled={resuming}>
            {resuming ? "Verbinde…" : "Jetzt wiederverbinden"}
          </button>
        </div>
      )}

      {showNetbar && (
      <div className="netbar">
        <span>P2P: <b>{p2pCount}</b></span>
        {showKbps ? (
          <>
            <span>↑ {measured ? "" : "~"}{up} kbps</span>
            <span>↓ {measured ? "" : "~"}{down} kbps</span>
            <span className="netest">({measured ? "gemessen" : "geschätzt"})</span>
          </>
        ) : (
          <span className="txrx" title="Funk: rot = Senden, grün = Empfangen">
            <span
              className={`txlight ${
                transmitting && receiving ? "both" : transmitting ? "send" : receiving ? "recv" : ""
              }`}
            />
            <span className="txrxlbl">Funk</span>
          </span>
        )}
        {lowBw && <span className="lowbw" title="Low-Bandwidth-Modus aktiv">🐢 Low-BW</span>}
      </div>
      )}

      <div className="volrow">
        <span className="vlabel">🔊 Gesamt</span>
        <input type="range" min={0} max={200} value={masterVol} onChange={(e) => onMaster(Number(e.target.value))} />
        <span className="vval">{masterVol}%</span>
      </div>

      <main>
        <section className="roster">
          {/* Link + PIN stay off screen while connected — the header 📋 button
              copies them. Nothing to redact, nothing to leak on stream. */}
          <div className="hsec">📻 Kanal · {myChannel}</div>
          <div className="chanbar">
            <div className="chanchips">
              {/* Talk to everyone: the chip itself is the hold button. */}
              <span
                className="chanchipwrap"
                onContextMenu={(e) => openTalkMenu(e, { id: TALK_ALL, label: "📢 Alle", deletable: false, canon: "" })}
              >
                <button
                  className={`chanchip talkall ${effTarget.all ? "talking" : ""}`}
                  {...holdProps(TALK_ALL)}
                  title="Gedrückt halten: an alle im Raum sprechen"
                  aria-label="An alle sprechen (gedrückt halten)"
                >
                  {capturingTalk === TALK_ALL
                    ? CAPTURE_HINT
                    : `📢 Alle${talk[TALK_ALL] ? ` · ${pttLabel(talk[TALK_ALL])}` : ""}`}
                </button>
              </span>
              {(() => {
                // Live occupancy per channel (canonical key → count).
                const counts = participants.reduce<Record<string, number>>((m, p) => {
                  const k = canonChannel(p.channel);
                  m[k] = (m[k] || 0) + 1;
                  return m;
                }, {});
                // Union of session-remembered channels + any live ones, deduped.
                const seen = new Set<string>();
                const chips: { label: string; canon: string; count: number }[] = [];
                for (const label of [...sessionChannels, myChannel, ...participants.map((p) => p.channel)]) {
                  const k = canonChannel(label);
                  if (!k || seen.has(k)) continue;
                  seen.add(k);
                  chips.push({ label, canon: k, count: counts[k] || 0 });
                }
                return chips.map((c) => {
                  const isMine = canonChannel(myChannel) === c.canon;
                  // Deletable only when EMPTY (nobody on it — count includes me)
                  // and not the base channel (the default is permanent).
                  const deletable = c.count === 0 && c.canon !== canonChannel(DEFAULT_CHANNEL);
                  const id = talkId(c.label);
                  const key = talk[id];
                  return (
                    <span
                      key={c.canon}
                      className="chanchipwrap"
                      onContextMenu={(e) => openTalkMenu(e, { id, label: c.label, deletable, canon: c.canon })}
                    >
                      <button
                        className={`chanchip ${isMine ? "active" : ""} ${effTarget.channels.includes(c.canon) ? "talking" : ""}`}
                        onClick={() => switchChannel(c.label)}
                        title={`Auf Kanal "${c.label}" wechseln`}
                      >
                        {capturingTalk === id
                          ? CAPTURE_HINT
                          : `${c.label} · ${c.count}${key ? ` · ${pttLabel(key)}` : ""}`}
                      </button>
                      <button
                        className="chantalk"
                        {...holdProps(id)}
                        title={`Gedrückt halten: in Kanal "${c.label}" sprechen`}
                        aria-label={`In Kanal ${c.label} sprechen (gedrückt halten)`}
                      >
                        🎙
                      </button>
                      {deletable && (
                        <button
                          className="chandel"
                          onClick={() => deleteChannel(c.canon)}
                          title={`Kanal "${c.label}" entfernen`}
                          aria-label={`Kanal ${c.label} entfernen`}
                        >
                          ×
                        </button>
                      )}
                    </span>
                  );
                });
              })()}
            </div>
            {talkMenu && (
              <div
                ref={talkMenuRef}
                className="chanmenu"
                role="menu"
                style={{
                  left: Math.max(0, Math.min(talkMenu.x, window.innerWidth - 220)),
                  top: Math.max(0, Math.min(talkMenu.y, window.innerHeight - 120)),
                }}
                onContextMenu={(e) => e.preventDefault()}
              >
                <button
                  role="menuitem"
                  title={`Eine Taste, Maus- oder Gamepad-Taste belegen, die in „${talkMenu.label}“ spricht`}
                  aria-label={`Sprechtaste für ${talkMenu.label} zuweisen`}
                  onClick={() => startTalkCapture(talkMenu.id)}
                >
                  Sprechtaste zuweisen…
                </button>
                {talk[talkMenu.id] && (
                  <button
                    role="menuitem"
                    title={`Sprechtaste ${pttLabel(talk[talkMenu.id])} entfernen`}
                    aria-label={`Sprechtaste für ${talkMenu.label} entfernen`}
                    onClick={() => {
                      const id = talkMenu.id;
                      setTalkMenu(null);
                      const prev = bindingsRef.current;
                      applyBindings(prev, removeTalkKey(prev, id));
                    }}
                  >
                    Sprechtaste entfernen
                  </button>
                )}
                {talkMenu.deletable && (
                  <button
                    role="menuitem"
                    title={`Kanal „${talkMenu.label}“ entfernen`}
                    aria-label={`Kanal ${talkMenu.label} entfernen`}
                    onClick={() => {
                      const canon = talkMenu.canon;
                      setTalkMenu(null);
                      deleteChannel(canon);
                    }}
                  >
                    Kanal entfernen
                  </button>
                )}
              </div>
            )}
            <form
              className="channew"
              onSubmit={(e) => {
                e.preventDefault();
                switchChannel(channelDraft);
                setChannelDraft("");
              }}
            >
              <input
                value={channelDraft}
                maxLength={MAX_CHANNEL_LEN}
                placeholder="Neuer Kanal…"
                onChange={(e) => setChannelDraft(e.target.value)}
              />
              <button type="submit" className="btn sm" disabled={!channelDraft.trim()}>
                Wechseln
              </button>
            </form>
          </div>
          <div className="hsec">Teilnehmer · {participants.length}</div>
          <div className="peerlist">
          {participants.map((p) => {
            const sameChan = canonChannel(p.channel) === canonChannel(myChannel);
            // Someone outside my channel talking to me: not dimmed while it lasts.
            const heard = !p.you && !sameChan && (p.heard === "channel" || p.heard === "all") ? p.heard : null;
            return (
            <div key={p.user_id} className={`peer ${p.speaking ? "speaking" : ""} ${sameChan || heard ? "" : "offchannel"} ${p.you || p.linked ? "" : "unlinked"}`}>
              <div className="peerhead">
                <span className={`talk ${p.speaking ? "on" : ""}`} />
                <span className="pname">
                  {p.name}
                  {p.you && <span className="me"> (du)</span>}
                </span>
                {heard && (
                  <span className="badge heard">{heard === "all" ? "📢 an alle" : "➜ an euren Kanal"}</span>
                )}
                <span className={`badge chan ${sameChan ? "same" : "other"}`} title={`Kanal: ${p.channel}`}>
                  📻 {p.channel}
                </span>
                {p.badge && (
                  <span className={`badge ${p.badge.includes("RELAY") ? "relay" : "direct"}`}>
                    {p.badge}
                  </span>
                )}
                {p.secure && p.fingerprint && (
                  <span className="badge pqc" title={`PQC-Fingerabdruck dieser Verbindung. Stimmt er mit dem überein, den ${p.name} sieht, hört niemand Drittes mit.
${p.fingerprint}`}>
                    🔒 {p.fingerprint.slice(0, 9)}
                  </span>
                )}
                {!p.you && !p.linked && (
                  <span
                    className="badge nolink"
                    title="Keine direkte Verbindung — ihr hört euch gegenseitig nicht und seht die Kanäle des anderen nicht. Neuaufbau läuft automatisch."
                  >
                    KEINE VERBINDUNG
                  </span>
                )}
              </div>
              {!p.you && (
                <div className="peervol">
                  <span className="vmini">🔊</span>
                  <input
                    type="range"
                    min={0}
                    max={200}
                    value={peerVol[p.user_id] ?? 100}
                    onChange={(e) => onPeerVol(p.user_id, Number(e.target.value))}
                  />
                  <span className="vval">{peerVol[p.user_id] ?? 100}%</span>
                </div>
              )}
            </div>
            );
          })}
          </div>
          <button
            className={`ptt ${pttCompact ? "compact" : ""} ${transmitting ? "live" : ""} ${micMuted ? "muted" : ""} ${pttLatched ? "latched" : ""}`}
            onPointerDown={pttDown}
            onPointerUp={pttUp}
            onPointerCancel={pttUp}
            onPointerLeave={pttUp}
            onContextMenu={(e) => e.preventDefault()}
            disabled={micMuted}
          >
            {micMuted
              ? "🔇 MIKRO STUMM"
              : pttLatched
                ? "🔒 DAUERSENDEN"
                : transmitting
                  ? "● SENDEN AKTIV"
                  : "PUSH TO TALK"}
            <span className="ptthint">
              {pttLatched
                ? "Klicken oder Taste drücken zum Beenden"
                : `${pttBinding2 ? `${pttLabel(pttBinding)} / ${pttLabel(pttBinding2)}` : pttLabel(pttBinding)} halten · lang drücken = Dauersenden`}
            </span>
          </button>
        </section>

        <section className="chat">
          <div className="hsec">Chat</div>
          <div className="chatlog">
            {chat.map((c, i) => (
              <div key={i} className="line">
                <span className="from">{c.from}</span>
                <span className="text">{c.text}</span>
              </div>
            ))}
            <div ref={chatEnd} />
          </div>
          <div className="chatin">
            <input
              value={msg}
              onChange={(e) => setMsg(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && send()}
              placeholder="Nachricht an alle…"
            />
            <button className="btn" onClick={send}>SENDEN</button>
          </div>
        </section>
      </main>
      {log && <div className="footlog">{log}</div>}
      {showEncFoot && encFooter}
    </div>
  );
}
