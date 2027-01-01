//! Tauri shell for subraum. Thin layer over companion-core: commands
//! drive the engine, engine state is forwarded to the webview as "ui" events.
//!
//! Entry point is `run()` — desktop `main.rs` calls it directly; on mobile
//! (Android/iOS) Tauri generates the platform entry that invokes it via
//! `#[tauri::mobile_entry_point]`.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use companion_core::serverless::Serverless;
use companion_core::{start, Engine, EngineConfig, Sink, UiEvent};
use tauri::{AppHandle, Emitter, Manager, State};

mod channel;
mod control;
mod funk;
mod singularity;
mod update;

struct AppState {
    engine: Mutex<Option<Engine>>,
    serverless: Mutex<Option<Arc<Serverless>>>,
    /// Server voice (Singularity Funk); excludes `engine` and `serverless`.
    funk: Mutex<Option<funk::Funk>>,
    /// Join marker and session number the voice event sink stamps events
    /// with, so a late event of an old session never ends a newer Funk.
    /// Lock order: `voice_mark` before `funk`, never the other way round.
    voice_mark: Mutex<funk::VoiceMark>,
    /// Held by session starts (mesh, serverless, Funk) from the `busy` check
    /// until the new session is stored, so two starts cannot both see "free"
    /// and open two audio rigs. Never taken by stop/transmit/setter commands.
    /// `mention_cue` takes it with `try_lock` while it has the output device
    /// open without a session (about 0.4 s); a start waits that long.
    audio_owner: tokio::sync::Mutex<()>,
    /// Local control API (Stream Deck etc.); None until the server is up.
    control: Mutex<Option<Arc<control::ControlServer>>>,
}

// ── Configurable PTT via Windows Raw Input (keyboard + mouse buttons) ─────────
// Raw Input (RIDEV_INPUTSINK) is delivered straight off the device stack, so it
// keeps firing while a fullscreen / elevated game (e.g. Star Citizen) holds the
// foreground — unlike a WH_KEYBOARD_LL hook, which UIPI blocks for elevated apps.
static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
// Deep link the app was *launched* with (cold start). The webview drains this
// via `take_pending_deeplink` on mount, since a Rust-side emit at startup races
// ahead of the JS event listener and would be dropped.
static PENDING_DEEPLINK: OnceLock<Mutex<Option<String>>> = OnceLock::new();
// Two independent PTT bindings (slots 0 + 1). Holding EITHER transmits — some
// users want a redundant key / mouse button / gamepad trigger. Default slot 0 =
// F8, slot 1 unset. Codes: keyboard "F8"/"KeyR", "Mouse:Left", gamepad "Pad:N".
static PTT_BINDINGS: OnceLock<Mutex<[Option<String>; 2]>> = OnceLock::new();
static PTT_CAPTURE_SLOT: AtomicI32 = AtomicI32::new(-1); // -1 idle, 0/1 = capturing slot
static PTT_SLOT_DOWN: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

/// Transmit state merged from every PTT source: the keyboard/mouse/pad
/// bindings (`key`) and the local control API, e.g. Stream Deck (`ctl`).
/// Transmitting while EITHER is held; `emitted` is what the webview last saw.
#[derive(Default)]
struct PttSources {
    key: bool,
    ctl: bool,
    emitted: bool,
}

impl PttSources {
    /// Record the sources that changed (`None` = unchanged). Returns
    /// `Some(combined)` only when the combined state differs from the last
    /// one handed out, so a source releasing while the other still holds
    /// emits nothing.
    fn update(&mut self, key: Option<bool>, ctl: Option<bool>) -> Option<bool> {
        if let Some(k) = key {
            self.key = k;
        }
        if let Some(c) = ctl {
            self.ctl = c;
        }
        let combined = self.key || self.ctl;
        if combined == self.emitted {
            return None;
        }
        self.emitted = combined;
        Some(combined)
    }
}

static PTT_SOURCES: Mutex<PttSources> = Mutex::new(PttSources { key: false, ctl: false, emitted: false });

/// Merge a source change into the combined PTT state and tell the webview
/// when it flips. The lock is held across the emit so edges reach the
/// webview in the order they were merged.
fn publish_ptt(key: Option<bool>, ctl: Option<bool>) {
    let mut src = PTT_SOURCES.lock().unwrap();
    if let Some(combined) = src.update(key, ctl) {
        if let Some(app) = APP_HANDLE.get() {
            let _ = app.emit("ptt", combined);
        }
    }
}

// Channel-cycle hotkeys (slot 0 = prev, slot 1 = next). A press edge emits
// `chan-cycle` (-1 / +1); the webview steps through the session's channel list.
// Default unset — the user binds them in settings.
static CHAN_BINDINGS: OnceLock<Mutex<[Option<String>; 2]>> = OnceLock::new();
static CHAN_CAPTURE_SLOT: AtomicI32 = AtomicI32::new(-1);
static CHAN_SLOT_DOWN: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
// True iff at least one channel-cycle key is bound. Lets `handle_raw` skip the
// channel block entirely (no lock, no loop) on every input event when unused.
static CHAN_ANY_BOUND: AtomicBool = AtomicBool::new(false);

fn ptt_bindings() -> &'static Mutex<[Option<String>; 2]> {
    PTT_BINDINGS.get_or_init(|| Mutex::new([Some("F8".into()), None]))
}
fn chan_bindings() -> &'static Mutex<[Option<String>; 2]> {
    CHAN_BINDINGS.get_or_init(|| Mutex::new([None, None]))
}
/// Recompute the "any channel key bound" fast-path flag after a binding change.
fn refresh_chan_bound() {
    let any = chan_bindings().lock().unwrap().iter().any(|x| x.is_some());
    CHAN_ANY_BOUND.store(any, Ordering::Relaxed);
}

// ── Talk keys: one global key per channel (or "all"), edges go to the webview ─
// The shell owns no talk logic. It keeps a dynamic list of bindings, tells the
// webview when one goes down / up (`talk-key`), and the webview decides what a
// held key means and forwards the resulting target via `set_talk_targets`.
const MAX_TALK_KEYS: usize = 16;

#[derive(Debug, PartialEq)]
struct TalkKey {
    id: String,
    code: String,
    /// The base key (without modifiers) is physically down.
    base_down: bool,
    /// Last reported state: base down AND required modifiers held.
    active: bool,
}

#[derive(serde::Deserialize)]
struct TalkKeyIn {
    id: String,
    code: String,
}

static TALK_KEYS: Mutex<Vec<TalkKey>> = Mutex::new(Vec::new());
// True iff at least one talk key is bound; lets `handle_raw` skip the block.
static TALK_ANY_BOUND: AtomicBool = AtomicBool::new(false);
// Id of the talk key being captured, if any.
static TALK_CAPTURE: Mutex<Option<String>> = Mutex::new(None);
// True while a capture is armed; `handle_raw` only locks `TALK_CAPTURE` then.
static TALK_CAPTURE_ARMED: AtomicBool = AtomicBool::new(false);

/// "all" or "c:<1..=MAX_CHANNEL_LEN chars, no control chars>" (mesh), and
/// for server voice "cmd" (command circle) or "w:1" .. "w:8" (whisper
/// lists). The webview owns what a held key means; this only names it.
fn valid_talk_id(id: &str) -> bool {
    id == "all"
        || id == "cmd"
        || id.strip_prefix("c:").is_some_and(valid_channel)
        || id.strip_prefix("w:").is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8"))
}

/// Validate + cap the list from the webview: invalid ids / codes are dropped,
/// the first of a duplicated id wins.
fn clean_talk_keys(keys: Vec<TalkKeyIn>) -> Vec<TalkKey> {
    let mut out: Vec<TalkKey> = Vec::new();
    for k in keys {
        if !valid_talk_id(&k.id) || binding_code(Some(k.code.clone())).is_none() || out.iter().any(|o| o.id == k.id) {
            continue;
        }
        out.push(TalkKey { id: k.id, code: k.code, base_down: false, active: false });
        if out.len() == MAX_TALK_KEYS {
            break;
        }
    }
    out
}

/// Swap the list. An id with an unchanged code keeps its held state; the
/// others start fresh. Returns the ids that were active and are gone or
/// re-coded, so the caller can emit their release.
fn replace_talk_keys(cur: &mut Vec<TalkKey>, mut next: Vec<TalkKey>) -> Vec<String> {
    let mut released = Vec::new();
    for old in cur.iter() {
        match next.iter_mut().find(|n| n.id == old.id && n.code == old.code) {
            Some(n) => {
                n.base_down = old.base_down;
                n.active = old.active;
            }
            None if old.active => released.push(old.id.clone()),
            None => {}
        }
    }
    *cur = next;
    released
}

/// One raw edge. Returns (id, now_active) for every key whose state flipped.
/// Active = base key down AND required modifiers held; recomputed for every
/// key on every edge, so releasing a modifier releases a chord.
#[cfg_attr(not(windows), allow(dead_code))]
fn talk_edges(keys: &mut [TalkKey], code: &str, down: bool, held: Mods) -> Vec<(String, bool)> {
    let mut flips = Vec::new();
    for k in keys.iter_mut() {
        let (req, base) = parse_binding(&k.code);
        if base == code {
            k.base_down = down;
        }
        let active = k.base_down && mods_ok(req, held);
        if active != k.active {
            k.active = active;
            flips.push((k.id.clone(), active));
        }
    }
    flips
}

/// Forget every held key (a capture is about to swallow their key-ups).
/// Returns, in list order, the ids that were active and need a release edge.
fn release_all_talk_keys(keys: &mut [TalkKey]) -> Vec<String> {
    let mut released = Vec::new();
    for k in keys.iter_mut() {
        if k.active {
            released.push(k.id.clone());
        }
        k.base_down = false;
        k.active = false;
    }
    released
}

/// Whether an armed capture swallows this edge. Only presses: a release must
/// still reach PTT / talk-key processing, or a key held while the capture was
/// armed would never see its key-up and keep transmitting.
#[cfg_attr(not(windows), allow(dead_code))]
fn capture_consumes(down: bool) -> bool {
    down
}

/// Clean the target channel list from the webview, failing toward silence:
/// each name is trimmed, invalid ones are dropped, the rest capped at
/// `MAX_TARGET_TAGS`. Never rejects the call, so the engine cannot keep an
/// older, wider target.
fn clean_talk_targets(channels: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = channels
        .into_iter()
        .map(|c| c.trim().to_string())
        .filter(|c| valid_channel(c))
        .collect();
    out.truncate(companion_core::target::MAX_TARGET_TAGS);
    out
}

fn emit_talk_key(id: &str, down: bool) {
    if let Some(app) = APP_HANDLE.get() {
        let _ = app.emit("talk-key", serde_json::json!({ "id": id, "down": down }));
    }
}

// ── Modifier chords (Ctrl / Alt / Shift / Meta + a base key) ──────────────────
// Live modifier state, updated from every keyboard edge. A binding may be a plain
// key ("F8") or a chord ("Shift+KeyT", "Ctrl+Shift+Mouse:Left"); a chord fires
// only while its required modifiers are held.
//
// The live state and `handle_raw` are fed by the Windows Raw Input thread
// (global: works while a game has focus) and, on every other target, by the
// webview's key events through `key_edge` (only while the window has focus).
static MOD_SHIFT: AtomicBool = AtomicBool::new(false);
static MOD_CTRL: AtomicBool = AtomicBool::new(false);
static MOD_ALT: AtomicBool = AtomicBool::new(false);
static MOD_META: AtomicBool = AtomicBool::new(false);

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Mods {
    shift: bool,
    ctrl: bool,
    alt: bool,
    meta: bool,
}

/// Which modifier group a raw key label belongs to (None = not a modifier).
#[cfg_attr(not(windows), allow(dead_code))]
fn mod_of_label(code: &str) -> Option<&'static str> {
    match code {
        "ShiftLeft" | "ShiftRight" => Some("Shift"),
        "ControlLeft" | "ControlRight" => Some("Ctrl"),
        "Alt" | "AltGr" => Some("Alt"),
        "MetaLeft" | "MetaRight" => Some("Meta"),
        _ => None,
    }
}

fn held_mods() -> Mods {
    Mods {
        shift: MOD_SHIFT.load(Ordering::SeqCst),
        ctrl: MOD_CTRL.load(Ordering::SeqCst),
        alt: MOD_ALT.load(Ordering::SeqCst),
        meta: MOD_META.load(Ordering::SeqCst),
    }
}

/// All required modifiers held? (Extra held modifiers are tolerated.)
#[cfg_attr(not(windows), allow(dead_code))]
fn mods_ok(req: Mods, held: Mods) -> bool {
    (!req.shift || held.shift)
        && (!req.ctrl || held.ctrl)
        && (!req.alt || held.alt)
        && (!req.meta || held.meta)
}

/// Split a binding string into its required modifiers + base key.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_binding(s: &str) -> (Mods, String) {
    let mut m = Mods::default();
    let mut rest = s;
    while let Some((tok, r)) = rest.split_once('+') {
        match tok {
            "Shift" => m.shift = true,
            "Ctrl" => m.ctrl = true,
            "Alt" => m.alt = true,
            "Meta" => m.meta = true,
            _ => break, // not a modifier → part of the base key
        }
        rest = r;
    }
    (m, rest.to_string())
}

/// Build a canonical chord label from the held modifiers + a base key.
#[cfg_attr(not(windows), allow(dead_code))]
fn build_combo(base: &str, m: Mods) -> String {
    let mut s = String::new();
    if m.ctrl {
        s.push_str("Ctrl+");
    }
    if m.alt {
        s.push_str("Alt+");
    }
    if m.shift {
        s.push_str("Shift+");
    }
    if m.meta {
        s.push_str("Meta+");
    }
    s.push_str(base);
    s
}

/// Process one raw key/mouse edge. In capture mode the next press becomes the
/// new binding (emitted as `ptt-bound`); otherwise edges on the bound code
/// toggle transmit via the `ptt` event. De-duped so key auto-repeat (and
/// duplicate button flags in one packet) don't spam the IPC channel.
fn handle_raw(code: String, down: bool) {
    // Track modifier state first (chords gate on it). Modifier keys can still be
    // a plain binding on their own.
    match mod_of_label(&code) {
        Some("Shift") => MOD_SHIFT.store(down, Ordering::SeqCst),
        Some("Ctrl") => MOD_CTRL.store(down, Ordering::SeqCst),
        Some("Alt") => MOD_ALT.store(down, Ordering::SeqCst),
        Some("Meta") => MOD_META.store(down, Ordering::SeqCst),
        _ => {}
    }
    let is_mod = mod_of_label(&code).is_some();

    // ── Capture: the first non-modifier press binds the slot as a chord ──────
    // Every capture consumes presses only; releases fall through below.
    let cap = PTT_CAPTURE_SLOT.load(Ordering::SeqCst);
    if cap >= 0 && capture_consumes(down) {
        if !is_mod {
            PTT_CAPTURE_SLOT.store(-1, Ordering::SeqCst);
            let slot = (cap as usize).min(1);
            let combo = build_combo(&code, held_mods());
            PTT_SLOT_DOWN[slot].store(false, Ordering::SeqCst);
            ptt_bindings().lock().unwrap()[slot] = Some(combo.clone());
            if let Some(app) = APP_HANDLE.get() {
                let _ = app.emit("ptt-bound", serde_json::json!({ "slot": slot, "code": combo }));
            }
        }
        return;
    }
    let ccap = CHAN_CAPTURE_SLOT.load(Ordering::SeqCst);
    if ccap >= 0 && capture_consumes(down) {
        if !is_mod {
            CHAN_CAPTURE_SLOT.store(-1, Ordering::SeqCst);
            let slot = (ccap as usize).min(1);
            let combo = build_combo(&code, held_mods());
            CHAN_SLOT_DOWN[slot].store(false, Ordering::SeqCst);
            chan_bindings().lock().unwrap()[slot] = Some(combo.clone());
            refresh_chan_bound();
            if let Some(app) = APP_HANDLE.get() {
                let _ = app.emit("chan-bound", serde_json::json!({ "slot": slot, "code": combo }));
            }
        }
        return;
    }
    // Talk-key capture: reported to the webview, NOT stored here — the webview
    // resolves collisions and answers with `set_talk_keys`. Esc cancels (code null).
    if TALK_CAPTURE_ARMED.load(Ordering::SeqCst) && capture_consumes(down) {
        if !is_mod {
            let id = {
                let mut tcap = TALK_CAPTURE.lock().unwrap();
                TALK_CAPTURE_ARMED.store(false, Ordering::SeqCst);
                tcap.take()
            };
            if let Some(id) = id {
                let combo = if code == "Escape" { None } else { Some(build_combo(&code, held_mods())) };
                if let Some(app) = APP_HANDLE.get() {
                    let _ = app.emit("talk-bound", serde_json::json!({ "id": id, "code": combo }));
                }
            }
        }
        return;
    }

    let held = held_mods();

    // ── PTT: transmit while a bound chord's base key is held AND its modifiers
    // are held. Recomputed on EVERY edge (incl. modifier edges), so releasing a
    // required modifier also stops transmit. ─────────────────────────────────
    let combined = {
        let b = ptt_bindings().lock().unwrap();
        for i in 0..2 {
            if let Some(bind) = b[i].as_deref() {
                let (_m, base) = parse_binding(bind);
                if base == code {
                    PTT_SLOT_DOWN[i].store(down, Ordering::SeqCst);
                }
            }
        }
        (0..2).any(|i| {
            b[i]
                .as_deref()
                .map(|bind| {
                    let (m, _base) = parse_binding(bind);
                    PTT_SLOT_DOWN[i].load(Ordering::SeqCst) && mods_ok(m, held)
                })
                .unwrap_or(false)
        })
    };
    publish_ptt(Some(combined), None);

    // ── Channel cycle: fire once on the base's press edge with modifiers held.
    // Fast-path: skip the lock + loop entirely when no cycle key is bound. ────
    if CHAN_ANY_BOUND.load(Ordering::Relaxed) {
        let b = chan_bindings().lock().unwrap();
        for i in 0..2 {
            if let Some(bind) = b[i].as_deref() {
                let (m, base) = parse_binding(bind);
                if base == code {
                    let was = CHAN_SLOT_DOWN[i].swap(down, Ordering::SeqCst);
                    if down && !was && mods_ok(m, held) {
                        if let Some(app) = APP_HANDLE.get() {
                            let _ = app.emit("chan-cycle", if i == 0 { -1 } else { 1 });
                        }
                    }
                }
            }
        }
    }

    // ── Talk keys: report held/released edges (modifier edges included). ──────
    if TALK_ANY_BOUND.load(Ordering::Relaxed) {
        let mut keys = TALK_KEYS.lock().unwrap();
        for (id, active) in talk_edges(&mut keys, &code, down, held) {
            emit_talk_key(&id, active);
        }
    }
}

#[cfg(windows)]
fn start_raw_input() {
    std::thread::spawn(|| unsafe { raw_input::run() });
}

/// Global key capture is Windows-only; elsewhere the webview feeds `key_edge`.
#[cfg(not(windows))]
fn start_raw_input() {}

/// A key label as the webview may send it: a `KeyboardEvent.code` spelling
/// ("KeyT", "F8", "ShiftLeft") or the shell's own "Alt"/"AltGr".
fn key_label_ok(code: &str) -> bool {
    !code.is_empty() && code.len() <= 32 && code.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// One key edge seen by the webview while the window has focus. Off Windows
/// this is the only key source; on Windows Raw Input already reports every
/// key, so the edge is ignored there (it would count twice).
#[tauri::command]
fn key_edge(code: String, down: bool) {
    if !key_label_ok(&code) {
        return;
    }
    #[cfg(not(windows))]
    handle_raw(code, down);
    #[cfg(windows)]
    let _ = down;
}

/// The window lost focus: its key-ups will never arrive, so nothing may stay
/// held. Ignored on Windows, where Raw Input keeps reporting.
#[tauri::command]
fn keys_reset() {
    #[cfg(not(windows))]
    {
        for m in [&MOD_SHIFT, &MOD_CTRL, &MOD_ALT, &MOD_META] {
            m.store(false, Ordering::SeqCst);
        }
        for d in PTT_SLOT_DOWN.iter().chain(CHAN_SLOT_DOWN.iter()) {
            d.store(false, Ordering::SeqCst);
        }
        publish_ptt(Some(false), None);
        let released = release_all_talk_keys(&mut TALK_KEYS.lock().unwrap());
        for id in released {
            emit_talk_key(&id, false);
        }
    }
}

#[cfg(windows)]
mod raw_input {
    use super::handle_raw;
    use std::collections::HashMap;
    use std::ptr::null_mut;
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HidP_GetButtonCaps, HidP_GetCaps, HidP_GetUsages, HidP_MaxUsageListLength, HidP_Input,
        HIDP_BUTTON_CAPS, HIDP_CAPS,
    };
    use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT,
        RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK, RIM_TYPEKEYBOARD, RIM_TYPEHID,
        RIM_TYPEMOUSE,
    };

    // NTSTATUS success + the GetRawInputDeviceInfoW command for preparsed HID data
    // (defined locally to avoid depending on their exact windows-sys export path).
    const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;
    const RIDI_PREPARSEDDATA: u32 = 0x2000_0005;

    // Per-device caches: HID preparsed descriptor + last-pressed button usages,
    // keyed by the raw-input device HANDLE (as usize). Used to diff button edges.
    static PREPARSED: OnceLock<Mutex<HashMap<usize, Vec<u8>>>> = OnceLock::new();
    static HID_PRESSED: OnceLock<Mutex<HashMap<usize, Vec<u16>>>> = OnceLock::new();
    fn preparsed_cache() -> &'static Mutex<HashMap<usize, Vec<u8>>> {
        PREPARSED.get_or_init(|| Mutex::new(HashMap::new()))
    }
    fn pressed_cache() -> &'static Mutex<HashMap<usize, Vec<u16>>> {
        HID_PRESSED.get_or_init(|| Mutex::new(HashMap::new()))
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
        TranslateMessage, HWND_MESSAGE, MSG, WM_INPUT, WNDCLASSW,
    };

    const RI_KEY_BREAK: u16 = 0x01; // RAWKEYBOARD.Flags bit 0 = key up
    const MOUSE_BTN: [(u16, &str, bool); 10] = [
        (0x0001, "Mouse:Left", true),
        (0x0002, "Mouse:Left", false),
        (0x0004, "Mouse:Right", true),
        (0x0008, "Mouse:Right", false),
        (0x0010, "Mouse:Middle", true),
        (0x0020, "Mouse:Middle", false),
        (0x0040, "Mouse:Unknown(1)", true), // XBUTTON1 = Mouse4
        (0x0080, "Mouse:Unknown(1)", false),
        (0x0100, "Mouse:Unknown(2)", true), // XBUTTON2 = Mouse5
        (0x0200, "Mouse:Unknown(2)", false),
    ];

    /// rdev-compatible labels so previously saved bindings (default "F8") match.
    fn vk_label(vk: u16) -> Option<String> {
        let s: &str = match vk {
            0x08 => "Backspace",
            0x09 => "Tab",
            0x0D => "Return",
            0x13 => "Pause",
            0x14 => "CapsLock",
            0x1B => "Escape",
            0x20 => "Space",
            0x21 => "PageUp",
            0x22 => "PageDown",
            0x23 => "End",
            0x24 => "Home",
            0x25 => "LeftArrow",
            0x26 => "UpArrow",
            0x27 => "RightArrow",
            0x28 => "DownArrow",
            0x2D => "Insert",
            0x2E => "Delete",
            0x10 => "ShiftLeft",
            0x11 => "ControlLeft",
            0x12 => "Alt",
            0xA0 => "ShiftLeft",
            0xA1 => "ShiftRight",
            0xA2 => "ControlLeft",
            0xA3 => "ControlRight",
            0xA4 => "Alt",
            0xA5 => "AltGr",
            0x5B => "MetaLeft",
            0x5C => "MetaRight",
            0x90 => "NumLock",
            0x91 => "ScrollLock",
            0x6A => "KpMultiply",
            0x6B => "KpPlus",
            0x6D => "KpMinus",
            0x6E => "KpDelete",
            0x6F => "KpDivide",
            0xBA => "SemiColon",
            0xBB => "Equal",
            0xBC => "Comma",
            0xBD => "Minus",
            0xBE => "Dot",
            0xBF => "Slash",
            0xC0 => "BackQuote",
            0xDB => "LeftBracket",
            0xDC => "BackSlash",
            0xDD => "RightBracket",
            0xDE => "Quote",
            0x30..=0x39 => return Some(format!("Num{}", vk - 0x30)), // top-row digits
            0x41..=0x5A => return Some(format!("Key{}", (vk as u8 - 0x41 + b'A') as char)),
            0x60..=0x69 => return Some(format!("Kp{}", vk - 0x60)), // numpad digits
            0x70..=0x87 => return Some(format!("F{}", vk - 0x70 + 1)), // F1..F24
            _ => return Some(format!("Vk{vk}")),
        };
        Some(s.to_string())
    }

    pub unsafe fn run() {
        let hinstance = GetModuleHandleW(null_mut());
        let class_name: Vec<u16> = "subraumRawInput\0".encode_utf16().collect();
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinstance;
        wc.lpszClassName = class_name.as_ptr();
        RegisterClassW(&wc);

        // Message-only window: receives WM_INPUT but never shows / takes focus.
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            hinstance,
            null_mut(),
        );
        if hwnd.is_null() {
            return;
        }

        let devices = [
            // Generic-desktop / keyboard (usage page 0x01, usage 0x06).
            RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd },
            // Generic-desktop / mouse (usage page 0x01, usage 0x02).
            RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd },
            // Generic-desktop / joystick (0x01/0x04) + gamepad (0x01/0x05) for PTT.
            RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x04, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd },
            RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x05, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd },
        ];
        RegisterRawInputDevices(
            devices.as_ptr(),
            devices.len() as u32,
            std::mem::size_of::<RAWINPUTDEVICE>() as u32,
        );

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_INPUT {
            process_input(lparam as HRAWINPUT);
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe fn process_input(hri: HRAWINPUT) {
        let header_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        let mut size: u32 = 0;
        if GetRawInputData(hri, RID_INPUT, null_mut(), &mut size, header_size) != 0 || size == 0 {
            return;
        }
        let mut buf = vec![0u8; size as usize];
        let got = GetRawInputData(hri, RID_INPUT, buf.as_mut_ptr() as *mut _, &mut size, header_size);
        if got == u32::MAX || (got as usize) < std::mem::size_of::<RAWINPUTHEADER>() {
            return;
        }
        let ri = &*(buf.as_ptr() as *const RAWINPUT);
        match ri.header.dwType {
            t if t == RIM_TYPEKEYBOARD => {
                let kb = &ri.data.keyboard;
                if kb.VKey == 0 || kb.VKey == 0xFF {
                    return; // fake / overrun key
                }
                let down = kb.Flags & RI_KEY_BREAK == 0;
                if let Some(code) = vk_label(kb.VKey) {
                    handle_raw(code, down);
                }
            }
            t if t == RIM_TYPEMOUSE => {
                let flags = ri.data.mouse.Anonymous.Anonymous.usButtonFlags;
                for (mask, code, down) in MOUSE_BTN {
                    if flags & mask != 0 {
                        handle_raw(code.to_string(), down);
                    }
                }
                // Scroll wheels (also VKB/HOTAS thumb encoders that present as a
                // mouse wheel). A wheel tick is momentary → emit a press pulse so
                // it can trigger a channel-cycle. usButtonData is a signed delta.
                const RI_MOUSE_WHEEL: u16 = 0x0400;
                const RI_MOUSE_HWHEEL: u16 = 0x0800;
                if flags & (RI_MOUSE_WHEEL | RI_MOUSE_HWHEEL) != 0 {
                    let delta = ri.data.mouse.Anonymous.Anonymous.usButtonData as i16;
                    let code = if flags & RI_MOUSE_WHEEL != 0 {
                        if delta > 0 { "Mouse:WheelUp" } else { "Mouse:WheelDown" }
                    } else if delta > 0 {
                        "Mouse:WheelRight"
                    } else {
                        "Mouse:WheelLeft"
                    };
                    handle_raw(code.to_string(), true);
                    handle_raw(code.to_string(), false);
                }
            }
            t if t == RIM_TYPEHID => process_hid(ri),
            _ => {}
        }
    }

    /// Fetch (and cache) the HID preparsed descriptor for a device.
    unsafe fn get_preparsed(hdev: HANDLE) -> Vec<u8> {
        let key = hdev as usize;
        if let Some(v) = preparsed_cache().lock().unwrap().get(&key) {
            return v.clone();
        }
        let mut size: u32 = 0;
        if GetRawInputDeviceInfoW(hdev, RIDI_PREPARSEDDATA, null_mut(), &mut size) != 0 || size == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u8; size as usize];
        let got = GetRawInputDeviceInfoW(hdev, RIDI_PREPARSEDDATA, buf.as_mut_ptr() as *mut _, &mut size);
        if got == u32::MAX {
            return Vec::new();
        }
        preparsed_cache().lock().unwrap().insert(key, buf.clone());
        buf
    }

    /// Parse a gamepad/joystick HID packet: extract the currently-pressed button
    /// usages via HidP and emit press/release edges as "Pad:<usage>" codes.
    unsafe fn process_hid(ri: &RAWINPUT) {
        let hdev = ri.header.hDevice;
        let hid = &ri.data.hid;
        let size = hid.dwSizeHid as usize;
        let count = hid.dwCount as usize;
        if size == 0 || count == 0 {
            return;
        }
        let pp = get_preparsed(hdev);
        if pp.is_empty() {
            return;
        }
        let pp_ptr = pp.as_ptr();
        let mut caps: HIDP_CAPS = std::mem::zeroed();
        if HidP_GetCaps(pp_ptr as _, &mut caps) != HIDP_STATUS_SUCCESS || caps.NumberInputButtonCaps == 0 {
            return;
        }
        let mut bcaps = vec![std::mem::zeroed::<HIDP_BUTTON_CAPS>(); caps.NumberInputButtonCaps as usize];
        let mut blen = caps.NumberInputButtonCaps;
        if HidP_GetButtonCaps(HidP_Input, bcaps.as_mut_ptr(), &mut blen, pp_ptr as _) != HIDP_STATUS_SUCCESS
            || blen == 0
        {
            return;
        }
        let usage_page = bcaps[0].UsagePage;
        let maxn = HidP_MaxUsageListLength(HidP_Input, usage_page, pp_ptr as _);
        if maxn == 0 {
            return;
        }
        let base = hid.bRawData.as_ptr();
        for r in 0..count {
            let report = base.add(r * size) as *mut u8;
            let mut usages = vec![0u16; maxn as usize];
            let mut ulen = maxn;
            if HidP_GetUsages(HidP_Input, usage_page, 0, usages.as_mut_ptr(), &mut ulen, pp_ptr as _, report as _, size as u32)
                != HIDP_STATUS_SUCCESS
            {
                continue;
            }
            usages.truncate(ulen as usize);
            diff_buttons(hdev as usize, &usages);
        }
    }

    /// Emit press/release edges by diffing this report's pressed usages against
    /// the device's previous set.
    fn diff_buttons(key: usize, now: &[u16]) {
        let prev = pressed_cache().lock().unwrap().get(&key).cloned().unwrap_or_default();
        for u in now {
            if !prev.contains(u) {
                handle_raw(format!("Pad:{u}"), true);
            }
        }
        for u in &prev {
            if !now.contains(u) {
                handle_raw(format!("Pad:{u}"), false);
            }
        }
        pressed_cache().lock().unwrap().insert(key, now.to_vec());
    }
}

// ── Audio ducking: lower other apps' volume while subraum voice is active ───
// Windows-only (WASAPI per-session volume). The frontend drives `set_ducking`
// from the combined "I'm transmitting OR a peer is speaking" state.
#[cfg(windows)]
mod ducking {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::{Mutex, OnceLock};
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{
        eMultimedia, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
        ISimpleAudioVolume, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    // How far to lower other apps, in percent (0 = unchanged, 100 = silent).
    // 75 keeps the previous hardcoded behaviour (drop to 25% of original).
    static DUCK_PERCENT: AtomicU32 = AtomicU32::new(75);
    // Whether ducking is applied right now, so an amount change can re-apply live.
    static ACTIVE: AtomicBool = AtomicBool::new(false);

    fn factor() -> f32 {
        1.0 - DUCK_PERCENT.load(Ordering::Relaxed).min(100) as f32 / 100.0
    }

    // pid -> original master volume, captured the moment ducking turns on.
    fn saved() -> &'static Mutex<HashMap<u32, f32>> {
        static S: OnceLock<Mutex<HashMap<u32, f32>>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Set how much other apps get lowered. Re-applies immediately if voice is
    /// already active, so dragging the slider is audible while someone talks.
    /// Safe because `run` scales from the *saved* original, not the current level.
    pub fn set_amount(percent: u32) {
        DUCK_PERCENT.store(percent.min(100), Ordering::Relaxed);
        if ACTIVE.load(Ordering::Relaxed) {
            set(true);
        }
    }

    /// Lower (active) or restore (inactive) every OTHER app's audio session.
    /// Edges go to ONE long-lived worker thread (MTA, so it never disturbs
    /// Tauri's apartment) and are applied strictly in order — a release can
    /// never be overtaken by an earlier press, as separate threads could.
    pub fn set(active: bool) {
        ACTIVE.store(active, Ordering::Relaxed);
        let _ = sender().lock().unwrap().send(active);
    }

    /// Queue into the worker; spawns it (once) on first use.
    fn sender() -> &'static Mutex<Sender<bool>> {
        static TX: OnceLock<Mutex<Sender<bool>>> = OnceLock::new();
        TX.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<bool>();
            std::thread::spawn(move || unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                for active in rx {
                    let _ = run(active);
                }
            });
            Mutex::new(tx)
        })
    }

    /// Apply one ducking edge. Must run on the worker thread (COM is
    /// initialised there once, not per call).
    unsafe fn run(active: bool) -> windows::core::Result<()> {
        let enumr: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = enumr.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let mgr: IAudioSessionManager2 = dev.Activate(CLSCTX_ALL, None)?;
        let sessions = mgr.GetSessionEnumerator()?;
        let count = sessions.GetCount()?;
        let me = std::process::id();
        for i in 0..count {
            let ctrl = sessions.GetSession(i)?;
            let ctrl2: IAudioSessionControl2 = ctrl.cast()?;
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            if pid == 0 || pid == me {
                continue; // skip the system session and our own
            }
            let vol: ISimpleAudioVolume = ctrl.cast()?;
            if active {
                let cur = vol.GetMasterVolume()?;
                let orig = *saved().lock().unwrap().entry(pid).or_insert(cur);
                let _ = vol.SetMasterVolume(orig * factor(), std::ptr::null());
            } else if let Some(orig) = saved().lock().unwrap().remove(&pid) {
                let _ = vol.SetMasterVolume(orig, std::ptr::null());
            }
        }
        if !active {
            saved().lock().unwrap().clear();
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod ducking {
    pub fn set(_active: bool) {}
    pub fn set_amount(_percent: u32) {}
}

/// Duck/restore other apps' audio. No-op off Windows.
#[tauri::command]
fn set_ducking(active: bool) {
    ducking::set(active);
}

/// How much to lower other apps while voice is active, in percent
/// (0 = unchanged, 100 = silent). Clamped Rust-side.
#[tauri::command]
fn set_duck_amount(percent: u32) {
    ducking::set_amount(percent);
}

/// A binding code as the webview sends it ("F8", "Mouse:Left", "Pad:3",
/// "Ctrl+Shift+KeyT"): kept only when non-empty and bounded, else unbound.
fn binding_code(code: Option<String>) -> Option<String> {
    code.filter(|c| !c.is_empty() && c.len() <= 64)
}

#[tauri::command]
fn set_ptt_binding(slot: usize, code: Option<String>) {
    if slot >= 2 {
        return;
    }
    let code = binding_code(code);
    PTT_SLOT_DOWN[slot].store(false, Ordering::SeqCst); // clear any stuck state on rebind
    ptt_bindings().lock().unwrap()[slot] = code;
}

#[tauri::command]
fn start_ptt_capture(slot: usize) {
    if slot < 2 {
        PTT_CAPTURE_SLOT.store(slot as i32, Ordering::SeqCst);
    }
}

/// Bind a channel-cycle hotkey: slot 0 = previous, slot 1 = next.
#[tauri::command]
fn set_chan_binding(slot: usize, code: Option<String>) {
    if slot >= 2 {
        return;
    }
    let code = binding_code(code);
    CHAN_SLOT_DOWN[slot].store(false, Ordering::SeqCst);
    chan_bindings().lock().unwrap()[slot] = code;
    refresh_chan_bound();
}

/// Arm capture: the next global key/button press binds channel-cycle `slot`.
#[tauri::command]
fn start_chan_capture(slot: usize) {
    if slot < 2 {
        CHAN_CAPTURE_SLOT.store(slot as i32, Ordering::SeqCst);
    }
}

/// Replace the whole talk-key list. Keys that were held and are gone or
/// re-coded get a release edge so the webview never keeps a stuck target.
#[tauri::command]
fn set_talk_keys(keys: Vec<TalkKeyIn>) {
    let released = {
        let mut cur = TALK_KEYS.lock().unwrap();
        let released = replace_talk_keys(&mut cur, clean_talk_keys(keys));
        TALK_ANY_BOUND.store(!cur.is_empty(), Ordering::Relaxed);
        released
    };
    for id in released {
        emit_talk_key(&id, false);
    }
}

/// Arm capture: the next global key/button press is reported as `talk-bound`
/// for `id`. The shell does not store it — the webview answers `set_talk_keys`.
#[tauri::command]
fn start_talk_capture(id: String) {
    if !valid_talk_id(&id) {
        return;
    }
    // The capture swallows raw edges, so a key held now would never see its
    // key-up: release everything first, or the webview keeps a stuck target.
    let released = release_all_talk_keys(&mut TALK_KEYS.lock().unwrap());
    *TALK_CAPTURE.lock().unwrap() = Some(id);
    TALK_CAPTURE_ARMED.store(true, Ordering::SeqCst);
    for id in released {
        emit_talk_key(&id, false);
    }
}

#[tauri::command]
fn cancel_talk_capture() {
    TALK_CAPTURE_ARMED.store(false, Ordering::SeqCst);
    *TALK_CAPTURE.lock().unwrap() = None;
}

/// Where the transmitted voice goes while a talk key is held. Invalid names
/// are dropped, never the call; a no-op in serverless mode (no channels there).
#[tauri::command]
fn set_talk_targets(state: State<AppState>, all: bool, channels: Vec<String>) {
    let channels = clean_talk_targets(channels);
    if state.serverless.lock().unwrap().is_some() {
        return;
    }
    if let Some(e) = state.engine.lock().unwrap().as_ref() {
        e.set_talk_targets(all, channels);
    }
}

/// Whether global (out-of-focus) hotkeys exist on this platform.
#[tauri::command]
fn has_global_hotkeys() -> bool {
    cfg!(windows)
}

fn make_sink(app: &AppHandle) -> Sink {
    let app = app.clone();
    Arc::new(move |ev: UiEvent| {
        let _ = app.emit("ui", ev);
    })
}

const MAX_CHAT_LEN: usize = 2000;

/// Identifier guard: non-empty, bounded, safe charset.
fn valid_id(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}
/// Like `valid_id` but also allows '.' — a deep-link `user_id` may be a Discord
/// name, which can contain a dot.
fn valid_user_id(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}
/// Display name: 1–64 chars, no control chars (the rule `connect` applies).
fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= 64 && !s.chars().any(|c| c.is_control())
}
/// Upper bound for a serverless SDP code (base64 of an SDP is a few KiB).
pub(crate) const MAX_CODE_LEN: usize = 32 * 1024;
/// Serverless code guard: non-empty, bounded, base64 alphabet plus whitespace
/// (chat apps wrap long pastes; the engine strips it).
fn valid_code(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_CODE_LEN
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=') || c.is_whitespace())
}
fn valid_hex(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_hexdigit())
}
/// Channel (frequency) name rule shared by `set_channel` / `remove_channel`:
/// 1–MAX_CHANNEL_LEN chars after trimming, no control chars.
fn valid_channel(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= companion_core::MAX_CHANNEL_LEN && !name.chars().any(|c| c.is_control())
}
/// Room token from the webview: trimmed; empty → none; otherwise ≤128 hex chars.
fn clean_token(token: Option<String>) -> Result<Option<String>, String> {
    match token.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
        Some(t) if valid_hex(&t, 128) => Ok(Some(t)),
        Some(_) => Err("invalid token".into()),
        None => Ok(None),
    }
}
/// Pinned server cert: trimmed; empty → none; otherwise exactly 64 hex chars (SHA-256).
fn clean_cert(cert: Option<String>) -> Result<Option<String>, String> {
    match cert.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()) {
        Some(c) if c.len() == 64 && valid_hex(&c, 64) => Ok(Some(c)),
        Some(_) => Err("invalid cert_sha256 (64 hex chars)".into()),
        None => Ok(None),
    }
}
/// Audio device name at connect time: trimmed; empty → default device;
/// anything over 256 bytes is refused (cpal names are far shorter).
fn clean_device(d: Option<String>) -> Result<Option<String>, String> {
    match d.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        Some(s) if s.len() <= 256 => Ok(Some(s)),
        Some(_) => Err("invalid device name".into()),
        None => Ok(None),
    }
}
/// Live device switch: same trim/empty rule, but an overlong name simply falls
/// back to the default device instead of erroring (nothing to report back to).
fn live_device(name: Option<String>) -> Option<String> {
    name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s.len() <= 256)
}
/// Chat text as sent on the wire: capped at MAX_CHAT_LEN chars; whitespace-only → nothing.
fn bounded_chat(text: &str) -> Option<String> {
    let text: String = text.chars().take(MAX_CHAT_LEN).collect();
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}
/// A finite value clamped to [lo, hi]; NaN/±inf fall back to `dflt`.
fn norm_f32(v: f32, lo: f32, hi: f32, dflt: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        dflt
    }
}
/// Normalize a DSP config at the IPC boundary: reject NaN/inf, clamp to sane ranges.
fn normalize_dsp(mut cfg: companion_core::audio::DspConfig) -> companion_core::audio::DspConfig {
    cfg.gate_threshold = norm_f32(cfg.gate_threshold, 0.0, 0.5, 0.015);
    cfg.comp_threshold = norm_f32(cfg.comp_threshold, 0.01, 1.0, 0.15);
    cfg.comp_ratio = norm_f32(cfg.comp_ratio, 1.0, 20.0, 3.0);
    cfg.comp_makeup = norm_f32(cfg.comp_makeup, 0.1, 4.0, 1.4);
    cfg.limiter_ceiling = norm_f32(cfg.limiter_ceiling, 0.05, 1.0, 0.97);
    cfg
}
/// Normalize the radio-effect config like `normalize_dsp`. The clamp ranges
/// alone keep a real passband (low cut ≤ 1 kHz < 1.2 kHz ≤ high cut), so the
/// cascade can never collapse into a near-mute band.
fn normalize_radio(mut cfg: companion_core::audio::RadioCfg) -> companion_core::audio::RadioCfg {
    cfg.low_cut = norm_f32(cfg.low_cut, 50.0, 1000.0, 300.0);
    cfg.high_cut = norm_f32(cfg.high_cut, 1200.0, 12000.0, 3400.0);
    cfg.saturation = norm_f32(cfg.saturation, 0.0, 1.0, 0.35);
    cfg.destruction = norm_f32(cfg.destruction, 0.0, 1.0, 0.15);
    cfg
}
/// Upper bound for the webview's control-state snapshot (a status blob, not a
/// channel for bulk data).
const MAX_CONTROL_STATE: usize = 16 * 1024;
/// True when a snapshot is small enough to cache and fan out to controllers.
fn control_state_ok(snapshot: &serde_json::Value) -> bool {
    serde_json::to_string(snapshot).map(|s| s.len() <= MAX_CONTROL_STATE).unwrap_or(false)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // one IPC call = one connect form; splitting it would only move the fields into a struct
async fn connect(
    app: AppHandle,
    state: State<'_, AppState>,
    server: String,
    room: String,
    user_id: String,
    name: String,
    token: Option<String>,
    cert_sha256: Option<String>,
    input_device: Option<String>,
    output_device: Option<String>,
    relay_enabled: Option<bool>,
) -> Result<(), String> {
    // Held until the engine is stored (lock rule in funk.rs).
    let _owner = state.audio_owner.lock().await;
    funk::may_start_mesh(&funk::busy(&state))?;
    // ── Rust-side validation (never trust the webview) ──────────────────────
    let relay_enabled = relay_enabled.unwrap_or(false);
    let server = server.trim().to_string();
    if !companion_core::signaling::server_url_ok(&server) {
        return Err("invalid server URL — use wss:// or loopback ws://".into());
    }
    if !valid_id(&room, 64) {
        return Err("invalid room".into());
    }
    if !valid_user_id(&user_id, 64) {
        return Err("invalid user_id".into());
    }
    let name = name.trim().to_string();
    if !valid_name(&name) {
        return Err("invalid name (1–64 chars, no control chars)".into());
    }
    let token = clean_token(token)?;
    let cert_sha256 = clean_cert(cert_sha256)?;
    let input_device = clean_device(input_device)?;
    let output_device = clean_device(output_device)?;

    // One engine at a time. A deep link arriving mid-session would otherwise
    // stack a second engine, and the first one's teardown Status knocks the UI
    // off the session that is still running.
    if state.engine.lock().unwrap().is_some() {
        return Err("already connected — disconnect first".into());
    }
    // Transmit/chat consult the serverless slot first; a stale one would eat them.
    *state.serverless.lock().unwrap() = None;

    let engine = start(
        EngineConfig { server, room, user_id, name, token, cert_sha256, input_device, output_device, relay_enabled },
        make_sink(&app),
    )
    .await
    .map_err(|e| e.to_string())?;
    *state.engine.lock().unwrap() = Some(engine);
    Ok(())
}

// ── Serverless 1:1 (copy-paste SDP) ───────────────────────────────────────
#[tauri::command]
async fn serverless_offer(app: AppHandle, state: State<'_, AppState>, name: String) -> Result<String, String> {
    let _owner = state.audio_owner.lock().await;
    funk::may_start_mesh(&funk::busy(&state))?;
    let name = name.trim().to_string();
    if !valid_name(&name) {
        return Err("invalid name (1–64 chars, no control chars)".into());
    }
    let (s, code) = Serverless::create_offer(make_sink(&app), name).await.map_err(|e| e.to_string())?;
    *state.serverless.lock().unwrap() = Some(Arc::new(s));
    Ok(code)
}

#[tauri::command]
async fn serverless_accept_offer(app: AppHandle, state: State<'_, AppState>, name: String, code: String) -> Result<String, String> {
    let _owner = state.audio_owner.lock().await;
    funk::may_start_mesh(&funk::busy(&state))?;
    let name = name.trim().to_string();
    if !valid_name(&name) {
        return Err("invalid name (1–64 chars, no control chars)".into());
    }
    if !valid_code(&code) {
        return Err("invalid code".into());
    }
    let (s, answer) = Serverless::accept_offer(code, make_sink(&app), name).await.map_err(|e| e.to_string())?;
    *state.serverless.lock().unwrap() = Some(Arc::new(s));
    Ok(answer)
}

#[tauri::command]
async fn serverless_accept_answer(state: State<'_, AppState>, code: String) -> Result<(), String> {
    if !valid_code(&code) {
        return Err("invalid code".into());
    }
    let s = state.serverless.lock().unwrap().clone();
    match s {
        Some(s) => s.accept_answer(code).await.map_err(|e| e.to_string()),
        None => Err("keine offene Serverless-Sitzung".into()),
    }
}

#[tauri::command]
fn toggle_transmit(state: State<AppState>) {
    if let Some(s) = state.serverless.lock().unwrap().as_ref() {
        s.toggle_transmit();
        return;
    }
    route_audio(&state, |e| e.toggle_transmit(), |f| f.toggle_transmit());
}

#[tauri::command]
fn set_transmit(state: State<AppState>, on: bool) {
    if let Some(s) = state.serverless.lock().unwrap().as_ref() {
        s.set_transmit(on);
        return;
    }
    route_audio(&state, |e| e.set_transmit(on), |f| f.set_transmit(on));
}

/// Audio controls go to the mesh engine when one runs, else to the Funk rig
/// (the two never coexist). Each slot is locked on its own, never nested.
fn route_audio(state: &AppState, mesh: impl FnOnce(&Engine), funk: impl FnOnce(&funk::Funk)) {
    if let Some(e) = state.engine.lock().unwrap().as_ref() {
        mesh(e);
        return;
    }
    if let Some(f) = state.funk.lock().unwrap().as_ref() {
        funk(f);
    }
}

#[tauri::command]
fn send_chat(state: State<AppState>, text: String) {
    // Bound the message length (defense against oversized webview input).
    let Some(text) = bounded_chat(&text) else { return };
    if let Some(s) = state.serverless.lock().unwrap().as_ref() {
        s.send_chat(text);
        return;
    }
    if let Some(e) = state.engine.lock().unwrap().as_ref() {
        e.send_chat(text);
    }
}

/// Clamp incoming volume to a sane gain range (also clamped in core).
fn clamp_vol(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 2.0)
    } else {
        1.0
    }
}

#[tauri::command]
fn set_master_volume(state: State<AppState>, volume: f32) {
    let v = clamp_vol(volume);
    route_audio(&state, |e| e.set_master_volume(v), |f| f.set_master_volume(v));
}

#[tauri::command]
fn set_peer_volume(state: State<AppState>, user_id: String, volume: f32) -> Result<(), String> {
    if !valid_user_id(&user_id, 64) {
        return Err("invalid user_id".into());
    }
    let v = clamp_vol(volume);
    // In Funk the key is the member's Singularity user id (the speaker id).
    route_audio(&state, |e| e.set_peer_volume(&user_id, v), |f| f.set_peer_volume(&user_id, v));
    Ok(())
}

#[tauri::command]
fn list_audio_devices() -> (Vec<String>, Vec<String>) {
    companion_core::audio::list_devices()
}

#[tauri::command]
fn rotate_key(state: State<AppState>) {
    if let Some(e) = state.engine.lock().unwrap().as_ref() {
        e.rotate_key();
    }
}

#[tauri::command]
fn reconnect_session(state: State<AppState>) {
    if let Some(e) = state.engine.lock().unwrap().as_ref() {
        e.reconnect();
    }
}

/// Switch to a named channel (frequency). Validated at the IPC boundary; the
/// engine announces it to all peers and re-gates incoming audio.
#[tauri::command]
fn set_channel(state: State<AppState>, name: String) -> Result<(), String> {
    let name = name.trim().to_string();
    if !valid_channel(&name) {
        return Err("invalid channel (1–32 chars, no control chars)".into());
    }
    if let Some(e) = state.engine.lock().unwrap().as_ref() {
        e.set_channel(name);
    }
    Ok(())
}

/// Delete an (empty) channel from the shared directory. The engine drops it,
/// tombstones it, and tells every peer to do the same.
#[tauri::command]
fn remove_channel(state: State<AppState>, name: String) -> Result<(), String> {
    let name = name.trim().to_string();
    if !valid_channel(&name) {
        return Err("invalid channel (1–32 chars, no control chars)".into());
    }
    if let Some(e) = state.engine.lock().unwrap().as_ref() {
        e.remove_channel(name);
    }
    Ok(())
}

#[tauri::command]
fn set_dsp(state: State<AppState>, cfg: companion_core::audio::DspConfig) {
    let cfg = normalize_dsp(cfg);
    route_audio(&state, |e| e.set_dsp(cfg), |f| f.set_dsp(cfg));
}

/// Receive-bus radio effect ("Funk-Effekt"): band-limit + saturation +
/// degradation on incoming voice. Normalized at the IPC boundary like set_dsp.
#[tauri::command]
fn set_radio_fx(state: State<AppState>, cfg: companion_core::audio::RadioCfg) {
    let cfg = normalize_radio(cfg);
    route_audio(&state, |e| e.set_radio(cfg), |f| f.set_radio(cfg));
}

/// The webview reports its control-relevant state (connected, transmitting,
/// mute, deafen, channel, channel list, volume); fanned out to every
/// authenticated controller. Size-capped: this is a status blob, not a channel
/// for bulk data.
#[tauri::command]
fn control_state(state: State<AppState>, snapshot: serde_json::Value) {
    if !control_state_ok(&snapshot) {
        return;
    }
    if let Some(srv) = state.control.lock().unwrap().as_ref() {
        srv.publish_state(snapshot);
    }
}

#[tauri::command]
fn set_monitor(state: State<AppState>, on: bool) {
    route_audio(&state, |e| e.set_monitor(on), |f| f.set_monitor(on));
}

/// Toggle the local "Funk-Klick" earcon played at the start of incoming transmissions.
#[tauri::command]
fn set_earcon(state: State<AppState>, on: bool) {
    route_audio(&state, |e| e.set_earcon(on), |f| f.set_earcon(on));
}

/// Volume of the local "Funk-Klick" earcon (0.0 mute … 1.0 normal … 2.0 +6 dB).
#[tauri::command]
fn set_earcon_volume(state: State<AppState>, volume: f32) {
    let v = clamp_vol(volume);
    route_audio(&state, |e| e.set_earcon_volume(v), |f| f.set_earcon_volume(v));
}

/// Local confirmation tone for latched ("hands-free") push-to-talk.
#[tauri::command]
fn ptt_latch_cue(state: State<AppState>, on: bool) {
    route_audio(&state, |e| e.ptt_latch_cue(on), |f| f.ptt_latch_cue(on));
}

/// Somebody joined my voice channel (Singularity). Only mixed into the running
/// Funk session; without one there is no channel to join and nothing plays.
#[tauri::command]
fn join_cue(state: State<AppState>) {
    play_join_cue(&state);
}

fn play_join_cue(state: &AppState) {
    route_audio(state, |_| {}, |f| f.join_cue());
}

/// Sound for a mention (Singularity). With a session running (mesh or server
/// voice) the cue is mixed into that session's output: nothing is opened and
/// nothing is interrupted. Without one, the output device alone is opened for
/// the length of the cue (about 0.4 s, never the microphone) and closed again.
///
/// The standalone path holds `audio_owner` while the device is open: a
/// session start that arrives in that moment waits for the cue to end rather
/// than opening the device a second time, and a cue never starts while a
/// session start is under way. A cue that finds the lock taken (a start, or
/// another cue) is dropped: at most one plays at a time. In a serverless 1:1
/// session there is no cue (that mode exposes no mixer input).
#[tauri::command]
async fn mention_cue(state: State<'_, AppState>, output_device: Option<String>, volume: f32) -> Result<(), String> {
    let volume = clamp_vol(volume);
    let output_device = clean_device(output_device)?;
    let Ok(_owner) = state.audio_owner.try_lock() else { return Ok(()) };
    if funk::busy(&state) != funk::Busy::Free {
        route_audio(&state, |e| e.mention_cue(volume), |f| f.mention_cue(volume));
        return Ok(());
    }
    // `_owner` lives until the blocking task is done: the device is closed
    // before any session start gets past its `busy` check.
    let played = tauri::async_runtime::spawn_blocking(move || companion_core::audio::play_cue(output_device.as_deref(), volume)).await;
    match played {
        Ok(Ok(())) => Ok(()),
        // No output device, or it refused the stream: the mark and the
        // notification still tell the user. Detail to the log only.
        Ok(Err(e)) => {
            eprintln!("mention cue: {e}");
            Err("audio".into())
        }
        Err(_) => Err("audio".into()),
    }
}

#[tauri::command]
fn set_low_bandwidth(state: State<AppState>, on: bool) {
    if let Some(e) = state.engine.lock().unwrap().as_ref() {
        e.set_low_bandwidth(on);
    }
}

/// Switch capture/playback device LIVE while connected (empty string = default).
/// When not connected it's a no-op — the saved choice is applied on next connect.
#[tauri::command]
fn set_input_device(state: State<AppState>, name: Option<String>) {
    let name = live_device(name);
    let (a, b) = (name.clone(), name); // one per closure; only one of them runs
    route_audio(&state, |e| e.set_input_device(a), |f| f.set_input_device(b));
}

#[tauri::command]
fn set_output_device(state: State<AppState>, name: Option<String>) {
    let name = live_device(name);
    let (a, b) = (name.clone(), name);
    route_audio(&state, |e| e.set_output_device(a), |f| f.set_output_device(b));
}

/// Leave the session: drop the engine (stops mesh + audio threads) → the engine
/// task emits Status{connected:false}, returning the UI to the start screen.
#[tauri::command]
fn disconnect(state: State<AppState>) {
    *state.engine.lock().unwrap() = None;
    *state.serverless.lock().unwrap() = None;
}

/// Network self-check (pre-session): can we send/receive WebRTC data, is STUN
/// reachable, is the signaling server reachable.
#[tauri::command]
async fn net_selfcheck(server: String) -> Result<companion_core::selfcheck::SelfCheck, String> {
    let server = server.trim().to_string();
    if !companion_core::signaling::server_url_ok(&server) {
        return Err("invalid server URL".into());
    }
    Ok(companion_core::selfcheck::run(&server, None).await)
}

fn pending_deeplink() -> &'static Mutex<Option<String>> {
    PENDING_DEEPLINK.get_or_init(|| Mutex::new(None))
}

/// Deep-link schemes we answer to. `subraum://` is current; `squadlink://` is the
/// pre-rename scheme, kept so links already handed out (Fleetplanner entries,
/// pinned messages) keep working. Both carry the identical query format.
const DEEPLINK_SCHEMES: [&str; 2] = ["subraum://", "squadlink://"];

/// True for an argv entry that is one of our deep links.
fn is_deeplink(arg: &str) -> bool {
    DEEPLINK_SCHEMES.iter().any(|s| arg.starts_with(s))
}

/// True when running inside an MSIX package (Microsoft Store build). Used to skip
/// registry-based deep-link registration (the package manifest declares the
/// `subraum` + `squadlink` protocols) and to hide the self-update UI (the Store
/// updates the app).
#[cfg(windows)]
fn is_packaged() -> bool {
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    const APPMODEL_ERROR_NO_PACKAGE: u32 = 15700;
    let mut len: u32 = 0;
    let rc = unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) };
    rc != APPMODEL_ERROR_NO_PACKAGE
}
#[cfg(not(windows))]
fn is_packaged() -> bool {
    false
}

/// Webview reads this on mount to suppress the self-update prompt in Store builds.
#[tauri::command]
fn is_store_build() -> bool {
    is_packaged()
}

/// Drained once by the webview on mount: the subraum:// URL (if any) the app
/// was cold-started with. Returns None on a normal launch.
#[tauri::command]
fn take_pending_deeplink() -> Option<String> {
    pending_deeplink().lock().unwrap().take()
}

/// Open the public download page in the system browser (for the update prompt).
/// Uses ShellExecuteW rather than shelling out to cmd.exe — the latter trips the
/// Store's "blocked executable" check (a cmd.exe reference in the binary).
#[tauri::command]
fn open_download() {
    open_url("https://subraum.cc/download/");
}

/// Whether `url` may be handed to the system's URL opener: an absolute
/// `http://` or `https://` address with a host, at most 2000 bytes, made of
/// printable ASCII only (the UI passes the URL parser's normalised form, in
/// which everything else is percent-encoded) and without the characters
/// that could end the address early or mean something to a launcher.
/// Message text comes from strangers: nothing else ever reaches `open_url`.
fn link_ok(url: &str) -> bool {
    let rest = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(r), _) | (None, Some(r)) => r,
        (None, None) => return false,
    };
    let host_ok = rest.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'[');
    url.len() <= 2000 && host_ok && url.bytes().all(|b| (0x21..=0x7e).contains(&b) && !matches!(b, b'"' | b'<' | b'>' | b'\\' | b'`' | b'^' | b'|'))
}

/// Opens a link from a message in the system browser. Only what `link_ok`
/// accepts; never inside the webview.
#[tauri::command]
fn open_link(url: String) -> Result<(), String> {
    if !link_ok(&url) {
        return Err("invalid".into());
    }
    open_url(&url);
    Ok(())
}

#[cfg(windows)]
fn open_url(url: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(target_os = "macos")]
fn open_url(url: &str) {
    let _ = std::process::Command::new("open").arg(url).spawn();
}

// Linux (and, for lack of a launcher, Android: the spawn fails silently there).
#[cfg(all(not(windows), not(target_os = "macos")))]
fn open_url(url: &str) {
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// Turn off WebView2's browser accelerator keys for a window.
///
/// WebView2 brings Edge's key bindings along, and they surface as bugs in an
/// app that is not a browser: F3 opens the find bar over the session UI, F7
/// pops the caret-browsing prompt, F5/Ctrl+R reload the shell out from under a
/// live call. Both F3 and F7 were reported by users. They are handled by the
/// host before the DOM sees them, so `preventDefault()` in the webview cannot
/// suppress them — the one switch that does is on `ICoreWebView2Settings3`.
/// It covers only browser-specific accelerators; text editing (Ctrl+C/V/X/A)
/// and our own hotkeys are unaffected.
///
/// webkitgtk and WKWebView have no such bindings, hence Windows-only with a
/// no-op fallback.
#[cfg(windows)]
fn disable_browser_accelerators(win: &tauri::WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
    use windows_core::Interface;

    let _ = win.with_webview(|webview| unsafe {
        let controller = webview.controller();
        let Ok(core) = controller.CoreWebView2() else { return };
        let Ok(settings) = core.Settings() else { return };
        // Settings3 is WebView2 runtime 1.0.774.44+ (2020). Older runtimes just
        // keep the accelerators rather than losing the window.
        if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
        }
    });
}

#[cfg(not(windows))]
fn disable_browser_accelerators(_win: &tauri::WebviewWindow) {}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // WebKitGTK 2.42+ (shipped by rolling distros like Arch) defaults to a DMABUF
    // renderer that fails under many GPU/driver/Xwayland combos, leaving the Tauri
    // window blank/white or crashing on launch. Disabling it forces the stable GL
    // path. Set before any webview is created; only if the user hasn't overridden it.
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
        if std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE").is_none() {
            std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
        }
    }

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();
    // Single-instance is desktop-only (the plugin has no mobile target) and MUST
    // be the first plugin: a second launch (e.g. clicking a subraum:// link while
    // running) forwards its argv here; we surface the deep link to the
    // already-running window instead of opening a new one.
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if let Some(url) = argv.iter().find(|a| !channel::BETA && is_deeplink(a)) {
                let _ = app.emit("deeplink", url.clone());
            }
        }));
        builder = builder.plugin(tauri_plugin_dialog::init()); // Singularity is desktop-only
        // OS notification for a mention (Singularity). Its permissions are in
        // `capabilities/desktop.json`, which names the desktop platforms only.
        builder = builder.plugin(tauri_plugin_notification::init());
        #[cfg(feature = "beta")]
        {
            builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
        }
    }
    builder
        .plugin(tauri_plugin_deep_link::init())
        // Closing the MAIN window must end the app, full stop. The in-game
        // overlay is a second window; without this, Tauri's "exit when the last
        // window closes" default keeps the process (overlay, engine, audio,
        // control server) alive after the user hit X. Overlay-close stays
        // harmless: it only removes that one window.
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
                    // Funk ends first: its rig stops and transmit is cleared.
                    if let Some(state) = window.app_handle().try_state::<AppState>() {
                        funk::end_funk(&state);
                    }
                    window.app_handle().exit(0);
                }
            }
        })
        .manage(AppState {
            engine: Mutex::new(None),
            serverless: Mutex::new(None),
            funk: Mutex::new(None),
            voice_mark: Mutex::new(funk::VoiceMark::default()),
            audio_owner: tokio::sync::Mutex::new(()),
            control: Mutex::new(None),
        })
        .setup(|app| {
            let _ = APP_HANDLE.set(app.handle().clone());
            start_raw_input();
            // Kill WebView2's own key bindings on every window. The overlay is
            // created later from the webview, so also catch window-created —
            // otherwise F3 keeps working in the second window.
            for (_, win) in app.webview_windows() {
                disable_browser_accelerators(&win);
            }
            {
                use tauri::Listener;
                let handle = app.handle().clone();
                app.listen("tauri://window-created", move |_| {
                    for (_, win) in handle.webview_windows() {
                        disable_browser_accelerators(&win);
                    }
                });
            }
            // Local control API (Stream Deck / Companion): loopback WS + token.
            // Commands land here and are re-emitted as the SAME events the
            // Raw-Input hook and hotkeys use, so all gating (self-mute blocks
            // PTT, channel validation) stays in one place — the webview.
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel();
                    match control::ControlServer::start(out_tx).await {
                        Ok(srv) => {
                            if let Ok(dir) = handle.path().app_config_dir() {
                                if let Err(e) = control::write_discovery(&dir, srv.port, &srv.token) {
                                    eprintln!("control: discovery file failed: {e}");
                                }
                            }
                            if let Some(state) = handle.try_state::<AppState>() {
                                *state.control.lock().unwrap() = Some(srv);
                            }
                            while let Some(cmd) = out_rx.recv().await {
                                match cmd {
                                    control::CtlOut::Ptt(on) => publish_ptt(None, Some(on)),
                                    control::CtlOut::ChanCycle(d) => { let _ = handle.emit("chan-cycle", d); }
                                    control::CtlOut::Ctl(v) => { let _ = handle.emit("ctl", v); }
                                    control::CtlOut::Refresh => { let _ = handle.emit("ctl-refresh", ()); }
                                }
                            }
                        }
                        Err(e) => eprintln!("control: server failed to start: {e}"),
                    }
                });
            }
            // Singularity client manager: built on the blocking pool, never fatal.
            #[cfg(desktop)]
            singularity::install(app.handle());
            // Cold start: stash the launch URL for the webview to drain on mount
            // (Windows delivers deep links via argv).
            if let Some(url) = std::env::args().find(|a| !channel::BETA && is_deeplink(a)) {
                *pending_deeplink().lock().unwrap() = Some(url);
            }
            // Register both schemes at runtime (dev + portable runs; the NSIS/MSI
            // installer also registers them). In an MSIX/Store build the package
            // manifest declares the protocols, so skip the registry write.
            // on_open_url covers warm relaunch (macOS); a running instance is reached
            // via single-instance above. The beta leaves both schemes to the
            // released app beside it.
            #[cfg(any(windows, target_os = "linux"))]
            if !is_packaged() && !channel::BETA {
                use tauri_plugin_deep_link::DeepLinkExt;
                let _ = app.deep_link().register_all();
            }
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let handle = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    if let Some(url) = event.urls().first() {
                        let _ = handle.emit("deeplink", url.to_string());
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            connect,
            serverless_offer,
            serverless_accept_offer,
            serverless_accept_answer,
            toggle_transmit,
            set_transmit,
            send_chat,
            set_master_volume,
            set_peer_volume,
            list_audio_devices,
            rotate_key,
            reconnect_session,
            set_channel,
            remove_channel,
            set_dsp,
            set_radio_fx,
            control_state,
            set_monitor,
            set_low_bandwidth,
            set_input_device,
            set_output_device,
            disconnect,
            net_selfcheck,
            open_download,
            open_link,
            take_pending_deeplink,
            is_store_build,
            set_ptt_binding,
            start_ptt_capture,
            set_chan_binding,
            start_chan_capture,
            set_talk_keys,
            key_edge,
            keys_reset,
            start_talk_capture,
            cancel_talk_capture,
            set_talk_targets,
            has_global_hotkeys,
            set_ducking,
            set_duck_amount,
            set_earcon,
            set_earcon_volume,
            ptt_latch_cue,
            mention_cue,
            join_cue,
            singularity::sg_supported,
            singularity::sg_vault_status,
            singularity::sg_vault_create,
            singularity::sg_vault_unlock,
            singularity::sg_vault_change_passphrase,
            singularity::sg_vault_set_remember,
            singularity::sg_state,
            singularity::sg_prepare_join,
            singularity::sg_join,
            singularity::sg_cancel_join,
            singularity::sg_request,
            singularity::sg_leave,
            singularity::sg_remove_local,
            singularity::sg_accept_cert,
            singularity::sg_reconnect,
            singularity::sg_lock,
            singularity::sg_export,
            singularity::sg_import_pick,
            singularity::sg_import,
            singularity::sg_import_cancel,
            singularity::sg_voice_join,
            singularity::sg_voice_leave,
            singularity::sg_voice_set_state,
            singularity::sg_voice_set_trust,
            singularity::sg_voice_set_e2e_only,
            singularity::sg_voice_allow_standard,
            singularity::sg_voice_transmit_slot,
            singularity::sg_voice_commander,
            singularity::sg_whisper_block,
            singularity::sg_text_nonce,
            singularity::sg_text_send,
            singularity::sg_text_edit,
            singularity::sg_text_delete,
            singularity::sg_text_react,
            singularity::sg_text_reaction_remove,
            singularity::sg_text_history,
            singularity::sg_text_search,
            singularity::sg_gif_send,
            singularity::sg_file_pick,
            singularity::sg_file_take,
            singularity::sg_file_forget,
            singularity::sg_file_upload,
            singularity::sg_file_image,
            singularity::sg_file_save,
            singularity::sg_voice_current,
            update::beta_check,
            update::beta_install
        ])
        .run(tauri::generate_context!())
        .expect("error running tauri app");
}

/// Input guards at the IPC boundary. The webview is the only caller today, but a
/// Tauri command is reachable by anything running in it, so these are the
/// last check before untrusted strings reach the engine and the signaling wire.
#[cfg(test)]
mod ipc_validation_tests {
    use super::*;

    #[test]
    fn valid_name_bounds_and_control_chars() {
        assert!(valid_name("Commander"));
        assert!(!valid_name(""));
        assert!(!valid_name(&"x".repeat(65)));
        assert!(!valid_name("a\u{7}b"));
    }

    #[test]
    fn valid_code_accepts_base64_with_whitespace_and_rejects_junk() {
        assert!(valid_code("QUJD\nREVG=="));
        assert!(!valid_code(""));
        assert!(!valid_code("<script>"));
        assert!(!valid_code(&"A".repeat(MAX_CODE_LEN + 1)));
    }

    #[test]
    fn control_ptt_release_does_not_cut_a_held_key() {
        let mut s = PttSources::default();
        assert_eq!(s.update(Some(true), None), Some(true));
        assert_eq!(s.update(None, Some(true)), None); // already transmitting
        assert_eq!(s.update(None, Some(false)), None); // key still held
        assert_eq!(s.update(Some(false), None), Some(false));
    }

    #[test]
    fn control_ptt_alone_still_works() {
        let mut s = PttSources::default();
        assert_eq!(s.update(None, Some(true)), Some(true));
        assert_eq!(s.update(None, Some(false)), Some(false));
    }

    #[test]
    fn valid_id_accepts_the_ids_we_generate() {
        assert!(valid_id("squad-1a2b3c4d", 64));
        assert!(valid_id("a1b2c3d4", 64)); // crypto.randomUUID().slice(0,8)
        assert!(valid_id("Room_9", 64));
    }

    #[test]
    fn valid_id_rejects_empty_overlong_and_unsafe_charsets() {
        assert!(!valid_id("", 64), "empty");
        assert!(!valid_id(&"a".repeat(65), 64), "over the cap");
        assert!(valid_id(&"a".repeat(64), 64), "exactly at the cap is fine");

        // Anything that could change the meaning of a URL, a JSON document or a
        // rendered page downstream.
        for bad in ["room/../etc", "room?a=b", "room#frag", "a b", "a\nb", "<script>", "ro'om", "a\"b", "café", "room."] {
            assert!(!valid_id(bad, 64), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn valid_user_id_additionally_allows_a_dot() {
        // Deep links carry a Discord name as `uid`, which may contain a dot.
        assert!(valid_user_id("some.player", 64));
        assert!(valid_user_id("plain", 64));
        assert!(!valid_id("some.player", 64), "the stricter guard still says no");
        // but nothing beyond that
        assert!(!valid_user_id("", 64));
        assert!(!valid_user_id("a/b", 64));
        assert!(!valid_user_id(&"a".repeat(65), 64));
    }

    #[test]
    fn valid_hex_accepts_only_hex() {
        assert!(valid_hex("deadBEEF01", 64));
        assert!(!valid_hex("", 64));
        assert!(!valid_hex("xyz", 64));
        assert!(!valid_hex("dead beef", 64));
        assert!(!valid_hex(&"a".repeat(65), 64));
    }

    /// Volumes arrive as f32 straight from JS, where NaN and Infinity are one
    /// arithmetic slip away. An unclamped value reaches the mixer gain.
    #[test]
    fn clamp_vol_bounds_every_float_js_can_send() {
        assert_eq!(clamp_vol(1.0), 1.0);
        assert_eq!(clamp_vol(0.0), 0.0);
        assert_eq!(clamp_vol(2.0), 2.0);
        assert_eq!(clamp_vol(-5.0), 0.0);
        assert_eq!(clamp_vol(99.0), 2.0);
        assert_eq!(clamp_vol(f32::NAN), 1.0, "NaN falls back to unity gain");
        assert_eq!(clamp_vol(f32::INFINITY), 1.0);
        assert_eq!(clamp_vol(f32::NEG_INFINITY), 1.0);
    }
}

/// Modifier-chord helpers: platform-neutral pure functions that the Windows
/// Raw Input thread feeds. A wrong parse here means a binding like
/// "Ctrl+Shift+KeyT" either never fires or fires on the bare key.
#[cfg(test)]
mod chord_tests {
    use super::*;

    const ALL: Mods = Mods { shift: true, ctrl: true, alt: true, meta: true };

    #[test]
    fn mod_of_label_knows_both_sides_of_every_modifier() {
        assert_eq!(mod_of_label("ShiftLeft"), Some("Shift"));
        assert_eq!(mod_of_label("ShiftRight"), Some("Shift"));
        assert_eq!(mod_of_label("ControlLeft"), Some("Ctrl"));
        assert_eq!(mod_of_label("ControlRight"), Some("Ctrl"));
        assert_eq!(mod_of_label("Alt"), Some("Alt"));
        assert_eq!(mod_of_label("AltGr"), Some("Alt"));
        assert_eq!(mod_of_label("MetaLeft"), Some("Meta"));
        assert_eq!(mod_of_label("MetaRight"), Some("Meta"));
        for plain in ["F8", "KeyT", "Mouse:Left", "Pad:3", "Shift", "Ctrl", ""] {
            assert_eq!(mod_of_label(plain), None, "{plain:?} is not a modifier label");
        }
    }

    #[test]
    fn mods_ok_requires_every_required_modifier_and_tolerates_extras() {
        let none = Mods::default();
        let shift = Mods { shift: true, ..none };
        let ctrl_shift = Mods { ctrl: true, shift: true, ..none };
        // No requirement: always satisfied, whatever is held.
        assert!(mods_ok(none, none));
        assert!(mods_ok(none, ALL));
        // Exact match and extras.
        assert!(mods_ok(shift, shift));
        assert!(mods_ok(shift, ctrl_shift), "an extra held Ctrl must not block a Shift chord");
        assert!(mods_ok(ctrl_shift, ALL));
        // A missing required modifier fails, even with others held.
        assert!(!mods_ok(shift, none));
        assert!(!mods_ok(ctrl_shift, shift));
        assert!(!mods_ok(ALL, ctrl_shift));
    }

    #[test]
    fn parse_binding_splits_modifiers_from_the_base_key() {
        assert_eq!(parse_binding("F8"), (Mods::default(), "F8".to_string()));
        assert_eq!(parse_binding("Mouse:Left"), (Mods::default(), "Mouse:Left".to_string()));
        assert_eq!(parse_binding("Shift+KeyT"), (Mods { shift: true, ..Mods::default() }, "KeyT".to_string()));
        assert_eq!(
            parse_binding("Ctrl+Shift+Mouse:Left"),
            (Mods { ctrl: true, shift: true, ..Mods::default() }, "Mouse:Left".to_string())
        );
        // Order of the modifier tokens does not matter.
        assert_eq!(parse_binding("Meta+Alt+F1"), (Mods { alt: true, meta: true, ..Mods::default() }, "F1".to_string()));
        assert_eq!(parse_binding("Alt+Meta+F1"), parse_binding("Meta+Alt+F1"));
        // Every modifier at once.
        assert_eq!(parse_binding("Ctrl+Alt+Shift+Meta+KeyZ"), (ALL, "KeyZ".to_string()));
    }

    #[test]
    fn parse_binding_stops_at_the_first_non_modifier_token() {
        // "KeyA+Shift" is not a chord: the base key comes first, so the rest is the base.
        assert_eq!(parse_binding("KeyA+Shift"), (Mods::default(), "KeyA+Shift".to_string()));
        // A gamepad/mouse label containing '+' in a strange place is kept verbatim.
        assert_eq!(parse_binding("Pad:1+2"), (Mods::default(), "Pad:1+2".to_string()));
        // Unknown modifier spelling is not a modifier.
        assert_eq!(parse_binding("Control+KeyA"), (Mods::default(), "Control+KeyA".to_string()));
    }

    #[test]
    fn parse_binding_edge_cases_never_panic() {
        assert_eq!(parse_binding(""), (Mods::default(), String::new()));
        // Trailing '+' with no base key: modifiers parsed, empty base (never
        // matches a real key edge, so such a binding is inert).
        assert_eq!(parse_binding("Shift+"), (Mods { shift: true, ..Mods::default() }, String::new()));
        assert_eq!(parse_binding("+"), (Mods::default(), "+".to_string()));
        // A duplicated modifier is idempotent.
        assert_eq!(parse_binding("Shift+Shift+F2"), (Mods { shift: true, ..Mods::default() }, "F2".to_string()));
    }

    #[test]
    fn build_combo_uses_the_canonical_ctrl_alt_shift_meta_order() {
        assert_eq!(build_combo("F8", Mods::default()), "F8");
        assert_eq!(build_combo("KeyT", Mods { shift: true, ..Mods::default() }), "Shift+KeyT");
        assert_eq!(build_combo("KeyT", ALL), "Ctrl+Alt+Shift+Meta+KeyT");
        assert_eq!(
            build_combo("Mouse:Left", Mods { meta: true, ctrl: true, ..Mods::default() }),
            "Ctrl+Meta+Mouse:Left"
        );
    }

    #[test]
    fn build_combo_and_parse_binding_round_trip_for_every_modifier_set() {
        for bits in 0u8..16 {
            let m = Mods { ctrl: bits & 1 != 0, alt: bits & 2 != 0, shift: bits & 4 != 0, meta: bits & 8 != 0 };
            for base in ["F8", "KeyT", "Mouse:Left", "Mouse:WheelUp", "Pad:12"] {
                let combo = build_combo(base, m);
                assert_eq!(parse_binding(&combo), (m, base.to_string()), "round trip of {combo:?}");
            }
        }
    }

    #[test]
    fn a_saved_chord_label_reparses_to_the_same_chord() {
        // What `handle_raw` stores on capture is `build_combo(...)`; what it
        // later compares against is `parse_binding(...)` of that string. The
        // two must agree or a captured chord can never fire.
        let held = Mods { ctrl: true, shift: true, ..Mods::default() };
        let stored = build_combo("KeyR", held);
        let (req, base) = parse_binding(&stored);
        assert_eq!(base, "KeyR");
        assert!(mods_ok(req, held));
        assert!(!mods_ok(req, Mods { shift: true, ..Mods::default() }), "releasing Ctrl must stop the chord");
    }
}

/// Deep-link recognition on argv / single-instance forwarding.
#[cfg(test)]
mod deeplink_tests {
    use super::*;

    #[test]
    fn both_schemes_are_recognized_current_one_first() {
        assert_eq!(DEEPLINK_SCHEMES, ["subraum://", "squadlink://"]);
        assert!(is_deeplink("subraum://join?code=abc&pin=123456"));
        assert!(is_deeplink("squadlink://join?code=abc&pin=123456"));
        assert!(is_deeplink("subraum://"), "a bare scheme still counts as ours (webview rejects the payload)");
    }

    #[test]
    fn anything_else_on_argv_is_not_a_deep_link() {
        for arg in [
            "",
            "subraum",
            "subraum:",
            "subraum:/join",
            "https://subraum.cc/j/abc",
            "wss://subraum.cc/ws",
            "--flag",
            "C:\\Program Files\\subraum\\subraum.exe",
            " subraum://join", // leading space: not what a launcher hands us
            "xsubraum://join",
        ] {
            assert!(!is_deeplink(arg), "{arg:?} must not be treated as a deep link");
        }
    }

    #[test]
    fn scheme_match_is_case_sensitive() {
        // Launchers hand the scheme over as registered (lowercase). An
        // uppercase spelling is refused rather than normalized, consistent
        // with the WSS:// pinning fix on the engine side.
        assert!(!is_deeplink("SUBRAUM://join?code=abc"));
        assert!(!is_deeplink("Subraum://join?code=abc"));
        assert!(!is_deeplink("SQUADLINK://join?code=abc"));
    }

    #[test]
    fn pending_deeplink_is_drained_exactly_once() {
        // Only this test touches PENDING_DEEPLINK.
        assert_eq!(take_pending_deeplink(), None, "normal launch: nothing pending");
        *pending_deeplink().lock().unwrap() = Some("subraum://join?code=x".into());
        assert_eq!(take_pending_deeplink().as_deref(), Some("subraum://join?code=x"));
        assert_eq!(take_pending_deeplink(), None, "a second drain finds nothing");
    }
}

/// Global binding state behind the `set_*_binding` / `start_*_capture`
/// commands. Each test owns one set of statics (PTT vs channel) so the
/// parallel test runner cannot interleave them.
#[cfg(test)]
mod binding_state_tests {
    use super::*;

    #[test]
    fn binding_code_keeps_only_non_empty_bounded_codes() {
        assert_eq!(binding_code(None), None);
        assert_eq!(binding_code(Some(String::new())), None);
        assert_eq!(binding_code(Some("F8".into())).as_deref(), Some("F8"));
        assert_eq!(binding_code(Some("Ctrl+Shift+Mouse:Left".into())).as_deref(), Some("Ctrl+Shift+Mouse:Left"));
        assert_eq!(binding_code(Some("x".repeat(64))).map(|s| s.len()), Some(64), "64 bytes is still fine");
        assert_eq!(binding_code(Some("x".repeat(65))), None, "65 bytes is unbound, not truncated");
    }

    #[test]
    fn ptt_bindings_default_rebind_clear_and_capture_arming() {
        // Only this test touches PTT_BINDINGS / PTT_SLOT_DOWN / PTT_CAPTURE_SLOT.
        assert_eq!(*ptt_bindings().lock().unwrap(), [Some("F8".to_string()), None], "slot 0 defaults to F8");

        set_ptt_binding(1, Some("Mouse:Left".into()));
        assert_eq!(ptt_bindings().lock().unwrap()[1].as_deref(), Some("Mouse:Left"));

        // A stuck "held" flag is cleared when the slot is rebound.
        PTT_SLOT_DOWN[0].store(true, Ordering::SeqCst);
        set_ptt_binding(0, Some("KeyR".into()));
        assert!(!PTT_SLOT_DOWN[0].load(Ordering::SeqCst));
        assert_eq!(ptt_bindings().lock().unwrap()[0].as_deref(), Some("KeyR"));

        // Empty / overlong / None all unbind.
        set_ptt_binding(0, Some(String::new()));
        assert_eq!(ptt_bindings().lock().unwrap()[0], None);
        set_ptt_binding(1, Some("y".repeat(65)));
        assert_eq!(ptt_bindings().lock().unwrap()[1], None);
        set_ptt_binding(1, Some("F9".into()));
        set_ptt_binding(1, None);
        assert_eq!(ptt_bindings().lock().unwrap()[1], None);

        // Out-of-range slot: ignored, no panic, nothing changes.
        set_ptt_binding(2, Some("F10".into()));
        set_ptt_binding(usize::MAX, Some("F10".into()));
        assert_eq!(*ptt_bindings().lock().unwrap(), [None, None]);

        // Capture arming: valid slots arm, invalid ones leave the state alone.
        assert_eq!(PTT_CAPTURE_SLOT.load(Ordering::SeqCst), -1, "idle by default");
        start_ptt_capture(1);
        assert_eq!(PTT_CAPTURE_SLOT.load(Ordering::SeqCst), 1);
        start_ptt_capture(2);
        start_ptt_capture(usize::MAX);
        assert_eq!(PTT_CAPTURE_SLOT.load(Ordering::SeqCst), 1, "bad slot does not disturb an armed capture");
        start_ptt_capture(0);
        assert_eq!(PTT_CAPTURE_SLOT.load(Ordering::SeqCst), 0);
        PTT_CAPTURE_SLOT.store(-1, Ordering::SeqCst);
    }

    // The talk-key tests go through the pure helpers only (no TALK_* statics), so
    // they are safe to run in parallel with everything else.
    fn k(id: &str, code: &str) -> TalkKeyIn {
        TalkKeyIn { id: id.into(), code: code.into() }
    }
    const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };

    #[test]
    fn talk_id_shapes() {
        assert!(valid_talk_id("all"));
        assert!(valid_talk_id("c:alpha"));
        assert!(valid_talk_id("c:all"));
        for bad in ["", "alpha", "c:", "ALL", "c:\u{7}x"] {
            assert!(!valid_talk_id(bad), "{bad}");
        }
    }

    #[test]
    fn talk_ids_for_whisper_and_commander_are_valid() {
        assert!(valid_talk_id("cmd"));
        for n in 1..=8 {
            assert!(valid_talk_id(&format!("w:{n}")));
        }
        for bad in ["w:0", "w:9", "w:", "w:01", "w:1 ", "w:10", "W:1", "CMD", "cmd:1", "w:a"] {
            assert!(!valid_talk_id(bad), "{bad}");
        }
        // They pass the list cleaning like the mesh ids, first of a kind wins.
        let keys = clean_talk_keys(vec![
            TalkKeyIn { id: "w:3".into(), code: "KeyF".into() },
            TalkKeyIn { id: "cmd".into(), code: "KeyG".into() },
            TalkKeyIn { id: "w:9".into(), code: "KeyH".into() },
            TalkKeyIn { id: "w:3".into(), code: "KeyJ".into() },
        ]);
        assert_eq!(keys.iter().map(|k| (k.id.as_str(), k.code.as_str())).collect::<Vec<_>>(), vec![("w:3", "KeyF"), ("cmd", "KeyG")]);
    }

    #[test]
    fn talk_id_lengths() {
        assert!(!valid_talk_id(&format!("c:{}", "x".repeat(companion_core::MAX_CHANNEL_LEN + 1))));
        assert!(valid_talk_id(&format!("c:{}", "x".repeat(companion_core::MAX_CHANNEL_LEN))));
    }

    #[test]
    fn clean_drops_invalid_entries_and_caps_at_sixteen() {
        let mut v: Vec<TalkKeyIn> = (0..20).map(|i| k(&format!("c:ch{i}"), &format!("F{i}"))).collect();
        v.push(k("bogus", "F1"));
        v.push(k("all", ""));
        assert_eq!(clean_talk_keys(v).len(), 16);
        let v = vec![k("all", "F9"), k("bogus", "F1"), k("c:a", ""), k("c:b", &"x".repeat(65)), k("all", "F10")];
        let cleaned = clean_talk_keys(v);
        assert_eq!(cleaned.len(), 1);
        assert_eq!((cleaned[0].id.as_str(), cleaned[0].code.as_str()), ("all", "F9"), "first duplicate id wins");
    }

    #[test]
    fn edges_fire_on_change_only() {
        let mut keys = clean_talk_keys(vec![k("all", "F9"), k("c:alpha", "F5")]);
        assert_eq!(talk_edges(&mut keys, "F9", true, NONE), vec![("all".to_string(), true)]);
        assert_eq!(talk_edges(&mut keys, "F9", true, NONE), vec![], "auto-repeat");
        assert_eq!(talk_edges(&mut keys, "KeyX", true, NONE), vec![]);
        assert_eq!(talk_edges(&mut keys, "F9", false, NONE), vec![("all".to_string(), false)]);
    }

    #[test]
    fn two_keys_held_together_are_both_active() {
        let mut keys = clean_talk_keys(vec![k("all", "F9"), k("c:alpha", "F5")]);
        assert_eq!(talk_edges(&mut keys, "F9", true, NONE), vec![("all".to_string(), true)]);
        assert_eq!(talk_edges(&mut keys, "F5", true, NONE), vec![("c:alpha".to_string(), true)]);
        assert!(keys.iter().all(|k| k.active));
        assert_eq!(talk_edges(&mut keys, "F9", false, NONE), vec![("all".to_string(), false)]);
        assert!(keys[1].active, "the other key stays held");
    }

    #[test]
    fn chord_needs_its_modifier_and_drops_when_it_is_released() {
        let mut keys = clean_talk_keys(vec![k("c:alpha", "Ctrl+F5")]);
        let ctrl = Mods { ctrl: true, ..NONE };
        assert_eq!(talk_edges(&mut keys, "F5", true, NONE), vec![]);
        assert_eq!(talk_edges(&mut keys, "ControlLeft", true, ctrl), vec![("c:alpha".to_string(), true)]);
        assert_eq!(talk_edges(&mut keys, "ControlLeft", false, NONE), vec![("c:alpha".to_string(), false)]);
    }

    #[test]
    fn replacing_keys_releases_dropped_active_ids() {
        let mut keys = clean_talk_keys(vec![k("all", "F9"), k("c:alpha", "F5")]);
        talk_edges(&mut keys, "F9", true, NONE);
        talk_edges(&mut keys, "F5", true, NONE);
        // "all" removed, "c:alpha" moved to another key, both were active
        let gone = replace_talk_keys(&mut keys, clean_talk_keys(vec![k("c:alpha", "F6")]));
        assert_eq!(gone, vec!["all".to_string(), "c:alpha".to_string()]);
        assert!(!keys[0].active && !keys[0].base_down, "a re-coded key starts fresh");
        // unchanged binding keeps its held state
        let mut keys = clean_talk_keys(vec![k("all", "F9")]);
        talk_edges(&mut keys, "F9", true, NONE);
        assert!(replace_talk_keys(&mut keys, clean_talk_keys(vec![k("all", "F9"), k("c:b", "F4")])).is_empty());
        assert_eq!(talk_edges(&mut keys, "F9", false, NONE), vec![("all".to_string(), false)]);
    }

    #[test]
    fn release_all_clears_state_and_reports_only_active_ids() {
        let mut keys = clean_talk_keys(vec![k("all", "F9"), k("c:alpha", "Ctrl+F5")]);
        talk_edges(&mut keys, "F9", true, NONE);
        talk_edges(&mut keys, "F5", true, NONE); // base down, Ctrl missing: not active
        assert!(keys[1].base_down && !keys[1].active);
        assert_eq!(release_all_talk_keys(&mut keys), vec!["all".to_string()]);
        assert!(keys.iter().all(|k| !k.base_down && !k.active));
        assert_eq!(talk_edges(&mut keys, "F9", false, NONE), vec![], "key-up after release is no edge");
        assert_eq!(talk_edges(&mut keys, "F9", true, NONE), vec![("all".to_string(), true)]);
    }

    #[test]
    fn release_all_on_idle_keys_reports_nothing() {
        let mut keys = clean_talk_keys(vec![k("all", "F9"), k("c:alpha", "F5")]);
        assert_eq!(release_all_talk_keys(&mut keys), Vec::<String>::new());
        assert_eq!(release_all_talk_keys(&mut []), Vec::<String>::new());
    }

    #[test]
    fn talk_targets_fail_toward_silence() {
        let eight: Vec<String> = (0..8).map(|i| format!("ch{i}")).collect();
        assert_eq!(clean_talk_targets(eight.clone()), eight.clone());
        let mut nine = eight.clone();
        nine.push("ch8".into());
        assert_eq!(clean_talk_targets(nine), eight, "first eight kept");
        assert_eq!(
            clean_talk_targets(vec!["ok".into(), "a\u{7}b".into(), "fine".into()]),
            vec!["ok".to_string(), "fine".to_string()],
            "a control-char name is dropped, the others kept"
        );
        assert_eq!(clean_talk_targets(vec!["   ".into()]), Vec::<String>::new(), "blank after trim");
        assert_eq!(clean_talk_targets(vec!["  alpha ".into()]), vec!["alpha".to_string()]);
        assert_eq!(clean_talk_targets(vec![]), Vec::<String>::new());
    }

    #[test]
    fn only_plain_http_links_reach_the_opener() {
        for ok in ["https://subraum.cc/get", "http://example.org", "https://example.org/a?b=c&d=%20#frag", "https://[::1]:8443/x", "https://xn--mnchen-3ya.de/"] {
            assert!(link_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "https://",
            "http:///etc/passwd",
            "https:// example.org",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "subraum://join/x",
            "HTTPS://example.org",
            "-a https://example.org",
            " https://example.org",
            "https://example.org/a b",
            "https://example.org/\"x",
            "https://example.org/<x>",
            "https://example.org/\\x",
            "https://example.org/`id`",
            "https://example.org/a|b",
            "https://example.org/\n",
            "https://exämple.org/",
        ] {
            assert!(!link_ok(bad), "{bad:?}");
        }
        assert!(link_ok(&format!("https://example.org/{}", "a".repeat(1980))));
        assert!(!link_ok(&format!("https://example.org/{}", "a".repeat(1981))));
    }

    #[test]
    fn key_labels_from_the_webview_are_bounded_and_plain() {
        for ok in ["KeyT", "F8", "ShiftLeft", "Alt", "AltGr", "Digit1", "Escape", "NumpadEnter"] {
            assert!(key_label_ok(ok), "{ok}");
        }
        for bad in ["", "Shift+KeyT", "Mouse:Left", "Key T", "Käse", &"A".repeat(33)] {
            assert!(!key_label_ok(bad), "{bad}");
        }
    }

    #[test]
    fn an_armed_capture_consumes_only_presses() {
        assert!(capture_consumes(true));
        assert!(!capture_consumes(false), "a release must reach PTT / talk-key processing");
    }

    #[test]
    fn channel_bindings_track_the_any_bound_fast_path_flag() {
        // Only this test touches CHAN_BINDINGS / CHAN_SLOT_DOWN / CHAN_ANY_BOUND / CHAN_CAPTURE_SLOT.
        assert_eq!(*chan_bindings().lock().unwrap(), [None, None], "channel keys are unbound by default");
        refresh_chan_bound();
        assert!(!CHAN_ANY_BOUND.load(Ordering::Relaxed));

        set_chan_binding(1, Some("F7".into()));
        assert!(CHAN_ANY_BOUND.load(Ordering::Relaxed), "binding next-channel sets the flag");
        set_chan_binding(0, Some("F6".into()));
        assert!(CHAN_ANY_BOUND.load(Ordering::Relaxed));
        set_chan_binding(1, None);
        assert!(CHAN_ANY_BOUND.load(Ordering::Relaxed), "one key still bound");
        set_chan_binding(0, Some(String::new()));
        assert!(!CHAN_ANY_BOUND.load(Ordering::Relaxed), "last key unbound clears the flag");
        assert_eq!(*chan_bindings().lock().unwrap(), [None, None]);

        CHAN_SLOT_DOWN[1].store(true, Ordering::SeqCst);
        set_chan_binding(1, Some("F7".into()));
        assert!(!CHAN_SLOT_DOWN[1].load(Ordering::SeqCst), "rebind clears a stuck held flag");
        set_chan_binding(1, None);

        set_chan_binding(2, Some("F5".into()));
        assert_eq!(*chan_bindings().lock().unwrap(), [None, None], "slot 2 is ignored");
        assert!(!CHAN_ANY_BOUND.load(Ordering::Relaxed));

        assert_eq!(CHAN_CAPTURE_SLOT.load(Ordering::SeqCst), -1);
        start_chan_capture(0);
        assert_eq!(CHAN_CAPTURE_SLOT.load(Ordering::SeqCst), 0);
        start_chan_capture(7);
        assert_eq!(CHAN_CAPTURE_SLOT.load(Ordering::SeqCst), 0);
        CHAN_CAPTURE_SLOT.store(-1, Ordering::SeqCst);
    }

    #[test]
    fn publish_ptt_merges_keyboard_and_control_sources_into_one_global_state() {
        // Only this test touches PTT_SOURCES. APP_HANDLE is unset in tests, so
        // nothing is emitted; the merged state is what we check.
        let emitted = || PTT_SOURCES.lock().unwrap().emitted;
        assert!(!emitted());
        publish_ptt(Some(true), None);
        assert!(emitted(), "keyboard press transmits");
        publish_ptt(None, Some(true));
        assert!(emitted());
        publish_ptt(Some(false), None);
        assert!(emitted(), "keyboard release while the Stream Deck still holds keeps transmitting");
        publish_ptt(None, Some(false));
        assert!(!emitted(), "last source released stops transmitting");
        publish_ptt(None, None);
        assert!(!emitted(), "a no-op update changes nothing");
    }

    #[test]
    fn ptt_sources_only_report_edges() {
        let mut s = PttSources::default();
        assert_eq!(s.update(None, None), None, "nothing changed, nothing to emit");
        assert_eq!(s.update(Some(true), None), Some(true));
        assert_eq!(s.update(Some(true), None), None, "key auto-repeat is not a new edge");
        assert_eq!(s.update(Some(true), Some(true)), None);
        assert_eq!(s.update(Some(false), Some(false)), Some(false), "both released in one update is one edge");
        assert_eq!(s.update(Some(false), None), None);
    }
}

/// Pure normalizers behind the remaining IPC commands.
#[cfg(test)]
mod ipc_normalizer_tests {
    use super::*;
    use companion_core::audio::{DspConfig, RadioCfg};

    #[test]
    fn valid_channel_counts_chars_not_bytes_and_bans_control_chars() {
        assert!(valid_channel("Funk 1"));
        assert!(valid_channel(&"a".repeat(companion_core::MAX_CHANNEL_LEN)));
        assert!(!valid_channel(&"a".repeat(companion_core::MAX_CHANNEL_LEN + 1)));
        assert!(valid_channel(&"\u{e4}".repeat(companion_core::MAX_CHANNEL_LEN)), "32 umlauts are 32 chars");
        assert!(!valid_channel(""));
        assert!(!valid_channel("Funk\u{0}1"));
        assert!(!valid_channel("Funk\n1"));
    }

    #[test]
    fn clean_token_trims_and_requires_hex_up_to_128() {
        assert_eq!(clean_token(None), Ok(None));
        assert_eq!(clean_token(Some(String::new())), Ok(None));
        assert_eq!(clean_token(Some("   ".into())), Ok(None), "whitespace-only means no token");
        assert_eq!(clean_token(Some("  ab12  ".into())), Ok(Some("ab12".into())));
        assert_eq!(clean_token(Some("f".repeat(128))), Ok(Some("f".repeat(128))));
        assert!(clean_token(Some("f".repeat(129))).is_err());
        assert!(clean_token(Some("not-hex".into())).is_err());
        assert!(clean_token(Some("ab 12".into())).is_err(), "inner whitespace is not trimmed away");
    }

    #[test]
    fn clean_cert_requires_exactly_a_sha256_hex_digest() {
        assert_eq!(clean_cert(None), Ok(None));
        assert_eq!(clean_cert(Some("  ".into())), Ok(None));
        let d = "0123456789abcdef".repeat(4);
        assert_eq!(clean_cert(Some(format!(" {d} "))), Ok(Some(d.clone())));
        assert_eq!(clean_cert(Some(d.to_uppercase())), Ok(Some(d.to_uppercase())), "case is left to the pinning code");
        assert!(clean_cert(Some(d[..63].to_string())).is_err(), "63 chars");
        assert!(clean_cert(Some(format!("{d}0"))).is_err(), "65 chars");
        assert!(clean_cert(Some("g".repeat(64))).is_err(), "non-hex");
        assert!(clean_cert(Some(format!("{}:{}", &d[..31], &d[32..]))).is_err(), "colon-separated fingerprints are not accepted");
    }

    #[test]
    fn device_names_are_trimmed_and_bounded() {
        assert_eq!(clean_device(None), Ok(None));
        assert_eq!(clean_device(Some("".into())), Ok(None));
        assert_eq!(clean_device(Some("  Mic (USB)  ".into())), Ok(Some("Mic (USB)".into())));
        assert_eq!(clean_device(Some("m".repeat(256))), Ok(Some("m".repeat(256))));
        assert!(clean_device(Some("m".repeat(257))).is_err(), "connect refuses an absurd name");

        // The live switch has nobody to report an error to: it falls back to default.
        assert_eq!(live_device(None), None);
        assert_eq!(live_device(Some("   ".into())), None);
        assert_eq!(live_device(Some(" Speakers ".into())).as_deref(), Some("Speakers"));
        assert_eq!(live_device(Some("m".repeat(256))).map(|s| s.len()), Some(256));
        assert_eq!(live_device(Some("m".repeat(257))), None);
    }

    #[test]
    fn bounded_chat_drops_blank_lines_and_caps_at_max_chars() {
        assert_eq!(bounded_chat(""), None);
        assert_eq!(bounded_chat("   \n\t"), None);
        assert_eq!(bounded_chat("hi").as_deref(), Some("hi"));
        assert_eq!(bounded_chat("  hi  ").as_deref(), Some("  hi  "), "surrounding whitespace is kept, only blank-only is dropped");
        let long = "\u{e4}".repeat(MAX_CHAT_LEN + 1);
        let capped = bounded_chat(&long).unwrap();
        assert_eq!(capped.chars().count(), MAX_CHAT_LEN, "cap counts chars, so a multibyte text is not cut mid-codepoint");
        // Whitespace padding past the cap that would leave an empty message
        // after truncation still yields nothing.
        let padded = format!("{}x", " ".repeat(MAX_CHAT_LEN));
        assert_eq!(bounded_chat(&padded), None);
    }

    #[test]
    fn norm_f32_clamps_finite_values_and_defaults_the_rest() {
        assert_eq!(norm_f32(0.5, 0.0, 1.0, 0.3), 0.5);
        assert_eq!(norm_f32(-1.0, 0.0, 1.0, 0.3), 0.0);
        assert_eq!(norm_f32(7.0, 0.0, 1.0, 0.3), 1.0);
        assert_eq!(norm_f32(f32::NAN, 0.0, 1.0, 0.3), 0.3);
        assert_eq!(norm_f32(f32::INFINITY, 0.0, 1.0, 0.3), 0.3);
        assert_eq!(norm_f32(f32::NEG_INFINITY, 0.0, 1.0, 0.3), 0.3);
    }

    #[test]
    fn normalize_dsp_leaves_defaults_alone_and_repairs_bad_floats() {
        let d = DspConfig::default();
        let n = normalize_dsp(d);
        assert_eq!(
            (n.gate_threshold, n.comp_threshold, n.comp_ratio, n.comp_makeup, n.limiter_ceiling),
            (d.gate_threshold, d.comp_threshold, d.comp_ratio, d.comp_makeup, d.limiter_ceiling)
        );
        assert_eq!((n.gate, n.compressor, n.limiter), (d.gate, d.compressor, d.limiter));

        let bad = DspConfig {
            gate: false,
            gate_threshold: f32::NAN,
            compressor: false,
            comp_threshold: f32::INFINITY,
            comp_ratio: -3.0,
            comp_makeup: 100.0,
            limiter: true,
            limiter_ceiling: 0.0,
        };
        let n = normalize_dsp(bad);
        assert_eq!(n.gate_threshold, 0.015, "NaN -> default");
        assert_eq!(n.comp_threshold, 0.15, "inf -> default");
        assert_eq!(n.comp_ratio, 1.0, "clamped to the floor");
        assert_eq!(n.comp_makeup, 4.0, "clamped to the ceiling");
        assert_eq!(n.limiter_ceiling, 0.05, "clamped to the floor");
        assert!(!n.gate && !n.compressor && n.limiter, "switches pass through untouched");
    }

    #[test]
    fn normalize_radio_keeps_a_real_passband_for_any_input() {
        let d = RadioCfg::default();
        let n = normalize_radio(d);
        assert_eq!((n.low_cut, n.high_cut, n.saturation, n.destruction), (300.0, 3400.0, 0.35, 0.15));
        assert_eq!(n.enabled, d.enabled);

        let n = normalize_radio(RadioCfg { enabled: true, low_cut: f32::NAN, high_cut: f32::NAN, saturation: 5.0, destruction: -1.0 });
        assert_eq!((n.low_cut, n.high_cut, n.saturation, n.destruction), (300.0, 3400.0, 1.0, 0.0));
        assert!(n.enabled);

        // A user cannot invert the band: low is capped at 1 kHz, high floors at 1.2 kHz.
        for (lo, hi) in [(5000.0, 100.0), (1000.0, 1200.0), (f32::INFINITY, f32::NEG_INFINITY), (0.0, 1e9)] {
            let n = normalize_radio(RadioCfg { low_cut: lo, high_cut: hi, ..RadioCfg::default() });
            assert!(n.low_cut < n.high_cut, "({lo}, {hi}) -> ({}, {})", n.low_cut, n.high_cut);
            assert!((50.0..=1000.0).contains(&n.low_cut));
            assert!((1200.0..=12000.0).contains(&n.high_cut));
        }
    }

    #[test]
    fn control_state_is_capped_at_16_kib_serialized() {
        assert!(control_state_ok(&serde_json::json!({ "connected": true, "channel": "Funk 1" })));
        assert!(control_state_ok(&serde_json::Value::Null));
        // A JSON string serializes with two quotes: 16382 chars -> exactly 16384 bytes.
        let at_cap = serde_json::Value::String("x".repeat(MAX_CONTROL_STATE - 2));
        assert!(control_state_ok(&at_cap), "exactly at the cap is accepted");
        let over = serde_json::Value::String("x".repeat(MAX_CONTROL_STATE - 1));
        assert!(!control_state_ok(&over), "one byte over is dropped");
    }
}
