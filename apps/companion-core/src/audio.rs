//! Native audio: cpal capture/playback + linear resampling around 48 kHz Opus.
//! Device thread owns the cpal streams (kept off the async runtime). Encode/
//! decode/mix run on plain std threads (audiopus stays out of tokio).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use audiopus::coder::{Decoder, Encoder};
use audiopus::{Application, Channels, SampleRate};
use bytes::Bytes;
use nnnoiseless::DenoiseState;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

pub const OPUS_SR: u32 = 48000;
pub const FRAME: usize = 960; // 20 ms mono @ 48 kHz

pub type Buf = Arc<Mutex<VecDeque<i16>>>;
pub type MixMap = Arc<Mutex<HashMap<String, VecDeque<i16>>>>;

/// Output gains: one master + per-peer (user_id → factor). 1.0 = unchanged.
/// Applied live in the mixer; both clamp to 0.0..2.0 (0 = mute, 2 = +6 dB).
#[derive(Default)]
pub struct Gains {
    master: Mutex<Option<f32>>, // None ⇒ 1.0
    peers: Mutex<HashMap<String, f32>>,
}
impl Gains {
    pub fn new() -> Self {
        Gains { master: Mutex::new(Some(1.0)), peers: Mutex::new(HashMap::new()) }
    }
    pub fn set_master(&self, v: f32) {
        *self.master.lock().unwrap() = Some(v.clamp(0.0, 2.0));
    }
    pub fn set_peer(&self, peer: &str, v: f32) {
        self.peers.lock().unwrap().insert(peer.to_string(), v.clamp(0.0, 2.0));
    }
    fn master_v(&self) -> f32 {
        self.master.lock().unwrap().unwrap_or(1.0)
    }
    fn peer_v(&self, peer: &str) -> f32 {
        *self.peers.lock().unwrap().get(peer).unwrap_or(&1.0)
    }
}

/// Mix key for the local "Funk-Klick" earcon. Not a real peer → `peer_v` returns
/// the 1.0 default, so the click bypasses per-peer gain and just rides the master
/// bus and tanh limiter like any other source.
pub const EARCON_KEY: &str = "__earcon__";

/// Mix key of the cues (mention, somebody joined): a source of its own, so a
/// cue never cuts a pending click and a click never cuts the cue.
pub const CUE_KEY: &str = "__cue__";

/// A short "radio click" played LOCALLY through the subraum output device at the
/// start of an incoming transmission, so the listener can tell subraum voice
/// apart from game/other audio. Toggleable; off = `click()` is a no-op.
pub struct Earcon {
    mix: MixMap,
    enabled: Arc<AtomicBool>,
    /// Playback gain for the click, as f32 bits (0.0 mute … 1.0 default … 2.0 +6 dB).
    volume: Arc<AtomicU32>,
    samples: Vec<i16>,
    latch_on: Vec<i16>,
    latch_off: Vec<i16>,
}
impl Earcon {
    pub fn new(mix: MixMap, enabled: Arc<AtomicBool>) -> Self {
        Earcon {
            mix,
            enabled,
            volume: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            samples: render_click(),
            latch_on: render_latch(true),
            latch_off: render_latch(false),
        }
    }
    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
    }
    /// Set the click playback volume (0.0 mute … 1.0 normal … 2.0 +6 dB). Live.
    pub fn set_volume(&self, v: f32) {
        let v = if v.is_finite() { v.clamp(0.0, 2.0) } else { 1.0 };
        self.volume.store(v.to_bits(), Ordering::SeqCst);
    }
    /// Queue one click into the mixer (no-op when disabled or muted). Cheap +
    /// non-blocking; safe to call from the async engine loop on a peer's PTT-onset.
    pub fn click(&self) {
        if !self.enabled.load(Ordering::SeqCst) {
            return;
        }
        let vol = f32::from_bits(self.volume.load(Ordering::SeqCst));
        if vol <= 0.0 {
            return; // muted click
        }
        let mut m = self.mix.lock().unwrap();
        let b = m.entry(EARCON_KEY.to_string()).or_default();
        b.clear(); // drop any un-played click so rapid PTT toggling can't pile up
        if (vol - 1.0).abs() < f32::EPSILON {
            b.extend(self.samples.iter().copied());
        } else {
            b.extend(self.samples.iter().map(|&s| (s as f32 * vol).clamp(-32768.0, 32767.0) as i16));
        }
    }

    /// Local confirmation tone for latched ("hands-free") push-to-talk: a rising
    /// two-tone when the latch engages, falling when it releases. This is direct
    /// UI feedback rather than an incoming-transmission cue, so it ignores the
    /// earcon on/off toggle and only honours the click volume.
    pub fn latch_cue(&self, on: bool) {
        let vol = f32::from_bits(self.volume.load(Ordering::SeqCst));
        if vol <= 0.0 {
            return; // muted
        }
        let src = if on { &self.latch_on } else { &self.latch_off };
        let mut m = self.mix.lock().unwrap();
        let b = m.entry(EARCON_KEY.to_string()).or_default();
        b.clear();
        if (vol - 1.0).abs() < f32::EPSILON {
            b.extend(src.iter().copied());
        } else {
            b.extend(src.iter().map(|&s| (s as f32 * vol).clamp(-32768.0, 32767.0) as i16));
        }
    }

    /// The mention cue, mixed into the running session's output like any
    /// other source: nothing is opened, closed or interrupted. `volume` is
    /// the caller's (0.0 mute … 2.0); the click's own volume and its on/off
    /// toggle do not apply, the cue has its own switch in the UI.
    pub fn mention_cue(&self, volume: f32) {
        let samples = mention_cue_samples(volume);
        if samples.is_empty() {
            return;
        }
        let mut m = self.mix.lock().unwrap();
        let b = m.entry(CUE_KEY.to_string()).or_default();
        b.clear(); // a second mention replaces an unplayed cue, it does not queue
        b.extend(samples);
    }

    /// Somebody joined my voice channel. Mixed in like the mention cue, but it
    /// gives way: while any cue is still playing, this one is dropped.
    pub fn join_cue(&self) {
        let mut m = self.mix.lock().unwrap();
        let b = m.entry(CUE_KEY.to_string()).or_default();
        if b.is_empty() {
            b.extend(render_join());
        }
    }
}

/// Render the mention cue: two soft bell notes (a fifth apart, the second
/// ringing out), about 0.3 s at 48 kHz mono i16. Unlike the click and the
/// latch tones, so it is not taken for someone keying up.
fn render_mention() -> Vec<i16> {
    render_bells(&[(0.0, 880.0, 0.11, 0.035), (0.10, 1318.5, 0.20, 0.060)], 0.25)
}

/// Render the join cue: two low soft notes rising by a fourth, about 0.25 s.
/// Lower and quieter than the mention cue: it plays while people talk.
fn render_join() -> Vec<i16> {
    render_bells(&[(0.0, 392.0, 0.10, 0.040), (0.09, 523.25, 0.16, 0.050)], 0.18)
}

/// Bell notes `(start s, frequency Hz, length s, decay s)` at `amp` (0..1),
/// 48 kHz mono i16.
fn render_bells(notes: &[(f32, f32, f32, f32)], amp: f32) -> Vec<i16> {
    let sr = OPUS_SR as f32;
    let mut out: Vec<i16> = Vec::new();
    for &(start_s, freq, len_s, tau_s) in notes {
        let start = (start_s * sr) as usize;
        let n = (len_s * sr) as usize;
        if out.len() < start + n {
            out.resize(start + n, 0);
        }
        for k in 0..n {
            let t = k as f32 / sr;
            // 5 ms attack, exponential decay, and a fade over the last 10 ms so
            // the note ends at zero.
            let tail = ((len_s - t) / 0.010).clamp(0.0, 1.0);
            let env = (1.0 - (-t / 0.005).exp()) * (-t / tau_s).exp() * tail;
            let v = (2.0 * std::f32::consts::PI * freq * t).sin() * env * amp;
            let mixed = out[start + k] as f32 + v * 32767.0;
            out[start + k] = mixed.clamp(-32768.0, 32767.0) as i16;
        }
    }
    out
}

/// The mention cue at `volume` (0.0 … 2.0, anything else is unity), 48 kHz
/// mono. Empty when muted.
pub fn mention_cue_samples(volume: f32) -> Vec<i16> {
    let vol = if volume.is_finite() { volume.clamp(0.0, 2.0) } else { 1.0 };
    if vol <= 0.0 {
        return Vec::new();
    }
    render_mention().into_iter().map(|s| (s as f32 * vol).clamp(-32768.0, 32767.0) as i16).collect()
}

/// 48 kHz mono samples as the playback ring of a device running at `rate`.
fn at_device_rate(samples: &[i16], rate: u32) -> VecDeque<i16> {
    if rate == OPUS_SR {
        return samples.iter().copied().collect();
    }
    let f: Vec<f32> = samples.iter().map(|&s| s as f32 / 32768.0).collect();
    let mut o: Vec<f32> = Vec::new();
    Resampler::new(OPUS_SR, rate).process(&f, &mut o);
    o.into_iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect()
}

/// Longest time `play_cue` keeps the output device open.
const CUE_MAX: std::time::Duration = std::time::Duration::from_secs(2);

/// Plays the mention cue when NO session runs: opens the output device only
/// (never the microphone), plays the samples, and closes it again. Blocks for
/// the length of the cue (about 0.4 s, at most `CUE_MAX`): call it from a
/// blocking thread. `output` is the user's chosen device (`None` = the
/// system default), found the way a session finds it.
///
/// With a session running do NOT call this: use `Earcon::mention_cue`, which
/// mixes the cue into the stream that is already open.
pub fn play_cue(output: Option<&str>, volume: f32) -> Result<()> {
    let samples = mention_cue_samples(volume);
    if samples.is_empty() {
        return Ok(());
    }
    let host = cpal::default_host();
    let want = output.map(str::to_string).or_else(|| std::env::var("OUT_DEVICE").ok());
    let picked = choose(&host, false, want.as_deref())?;
    let ring = at_device_rate(&samples, picked.rate);
    let length = std::time::Duration::from_millis(ring.len() as u64 * 1000 / picked.rate.max(1) as u64);
    let play: Buf = Arc::new(Mutex::new(ring));
    let stream = build_output(&picked, play.clone())?;
    stream.play().map_err(|e| anyhow!("Output-Stream startet nicht: {e}"))?;
    // Wait until the ring is drained (plus what the device still holds), but
    // never longer than CUE_MAX: a device that takes nothing must not keep
    // this thread and the device.
    let deadline = std::time::Instant::now() + (length + std::time::Duration::from_millis(300)).min(CUE_MAX);
    while std::time::Instant::now() < deadline && !play.lock().unwrap().is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::thread::sleep(std::time::Duration::from_millis(120));
    drop(stream);
    Ok(())
}

/// Render the click once: two short decaying ticks ("k-chk", ~28 ms total) at
/// 48 kHz mono i16 — the familiar push-to-talk key sound.
fn render_click() -> Vec<i16> {
    let sr = OPUS_SR as f32;
    let mut out: Vec<i16> = Vec::new();
    // (gap-before-tick ms, frequency Hz, amplitude 0..1, decay time-constant ms)
    for (start_ms, freq, amp, tau_ms) in [(0.0f32, 1800.0f32, 0.28f32, 1.5f32), (18.0, 1300.0, 0.20, 2.0)] {
        let gap = (start_ms / 1000.0 * sr) as usize;
        while out.len() < gap {
            out.push(0);
        }
        let n = (tau_ms * 5.0 / 1000.0 * sr) as usize; // ~5 time-constants of decay
        for i in 0..n {
            let t = i as f32 / sr;
            let env = (-t / (tau_ms / 1000.0)).exp();
            let s = (2.0 * std::f32::consts::PI * freq * t).sin() * env * amp;
            out.push((s.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    }
    out
}

/// Render the latch cue once: two 45 ms tones, rising for "latch on" and falling
/// for "latch off", at 48 kHz mono i16. Deliberately unlike `render_click()` so a
/// latch is never mistaken for someone keying up.
fn render_latch(on: bool) -> Vec<i16> {
    let sr = OPUS_SR as f32;
    let tones = if on { [740.0f32, 1175.0f32] } else { [1175.0f32, 740.0f32] };
    let mut out: Vec<i16> = Vec::new();
    for (i, freq) in tones.into_iter().enumerate() {
        let start = (i as f32 * 0.055 * sr) as usize;
        while out.len() < start {
            out.push(0);
        }
        let n = (0.045 * sr) as usize;
        for k in 0..n {
            let t = k as f32 / sr;
            // 4 ms attack, 20 ms decay — no edge click at either end.
            let env = (1.0 - (-t / 0.004).exp()) * (-t / 0.020).exp();
            let s = (2.0 * std::f32::consts::PI * freq * t).sin() * env * 0.30;
            out.push((s.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    }
    out
}

/// List input + output device names for the settings UI.
pub fn list_devices() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let ins = host
        .input_devices()
        .map(|it| it.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    let outs = host
        .output_devices()
        .map(|it| it.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    (ins, outs)
}

/// Streaming linear resampler (mono f32), phase preserved across calls.
pub struct Resampler {
    step: f64,
    t: f64,
    prev: f32,
    have_prev: bool,
}
impl Resampler {
    pub fn new(src: u32, dst: u32) -> Self {
        Self { step: src as f64 / dst as f64, t: 0.0, prev: 0.0, have_prev: false }
    }
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for &cur in input {
            if !self.have_prev {
                self.prev = cur;
                self.have_prev = true;
                continue;
            }
            while self.t < 1.0 {
                out.push(self.prev + (cur - self.prev) * self.t as f32);
                self.t += self.step;
            }
            self.t -= 1.0;
            self.prev = cur;
        }
    }
}

struct Picked {
    device: cpal::Device,
    config: StreamConfig,
    fmt: SampleFormat,
    channels: u16,
    rate: u32,
}

fn choose(host: &cpal::Host, input: bool, want: Option<&str>) -> Result<Picked> {
    let kind = if input { "Input" } else { "Output" };
    let devs: Vec<cpal::Device> =
        if input { host.input_devices()?.collect() } else { host.output_devices()?.collect() };
    let device = if let Some(w) = want.filter(|s| !s.is_empty()) {
        devs.iter()
            .find(|d| d.name().map(|n| n.contains(w)).unwrap_or(false))
            .cloned()
            .ok_or_else(|| anyhow!("{kind}-Device '{w}' nicht gefunden"))?
    } else if input {
        host.default_input_device().ok_or_else(|| anyhow!("kein Default-Input"))?
    } else {
        host.default_output_device().ok_or_else(|| anyhow!("kein Default-Output"))?
    };
    let s = if input { device.default_input_config()? } else { device.default_output_config()? };
    Ok(Picked {
        config: s.config(),
        fmt: s.sample_format(),
        channels: s.channels(),
        rate: s.sample_rate().0,
        device,
    })
}

fn build_input(p: &Picked, cap: Buf) -> Result<cpal::Stream> {
    let ch = p.channels as usize;
    let err = |e| eprintln!("input stream error: {e}");
    // Hard bound on un-encoded capture audio (~2 s @48 kHz). Normally the
    // encode loop drains this in real time and the deque stays tiny; the bound
    // is the safety net for a wedged encoder thread — and for audio devices
    // that deliver faster than wall-clock (the ALSA `null` device used by the
    // Docker e2e rig produces silence at unbounded speed; without this cap it
    // OOM-killed the whole process in under a minute). Dropping the OLDEST
    // samples keeps capture live rather than replaying a stale backlog.
    const CAP_MAX: usize = 96_000;
    fn cap_push(b: &mut VecDeque<i16>, s: i16) {
        if b.len() >= CAP_MAX {
            b.pop_front();
        }
        b.push_back(s);
    }
    Ok(match p.fmt {
        SampleFormat::F32 => p.device.build_input_stream(
            &p.config,
            move |data: &[f32], _: &_| {
                let mut b = cap.lock().unwrap();
                for fr in data.chunks(ch) {
                    let s: f32 = fr.iter().copied().sum::<f32>() / ch as f32;
                    cap_push(&mut b, (s.clamp(-1.0, 1.0) * 32767.0) as i16);
                }
            },
            err,
            None,
        )?,
        SampleFormat::I16 => p.device.build_input_stream(
            &p.config,
            move |data: &[i16], _: &_| {
                let mut b = cap.lock().unwrap();
                for fr in data.chunks(ch) {
                    let s: i32 = fr.iter().map(|&x| x as i32).sum::<i32>() / ch as i32;
                    cap_push(&mut b, s as i16);
                }
            },
            err,
            None,
        )?,
        other => return Err(anyhow!("Input-Format {other:?} nicht unterstützt")),
    })
}

fn build_output(p: &Picked, play: Buf) -> Result<cpal::Stream> {
    let ch = p.channels as usize;
    let err = |e| eprintln!("output stream error: {e}");
    Ok(match p.fmt {
        SampleFormat::F32 => p.device.build_output_stream(
            &p.config,
            move |data: &mut [f32], _: &_| {
                let mut b = play.lock().unwrap();
                for fr in data.chunks_mut(ch) {
                    let v = b.pop_front().unwrap_or(0) as f32 / 32768.0;
                    for o in fr.iter_mut() {
                        *o = v;
                    }
                }
            },
            err,
            None,
        )?,
        SampleFormat::I16 => p.device.build_output_stream(
            &p.config,
            move |data: &mut [i16], _: &_| {
                let mut b = play.lock().unwrap();
                for fr in data.chunks_mut(ch) {
                    let v = b.pop_front().unwrap_or(0);
                    for o in fr.iter_mut() {
                        *o = v;
                    }
                }
            },
            err,
            None,
        )?,
        other => return Err(anyhow!("Output-Format {other:?} nicht unterstützt")),
    })
}

/// Live device-switch request to the device thread. `None` = system default.
pub enum DevCmd {
    SetInput(Option<String>),
    SetOutput(Option<String>),
}

/// Device thread: pick devices, build + play streams, report rates, then park
/// (cpal streams must outlive the program and stay off the async runtime).
///
/// Stays alive and watches `dev_rx` so the input/output device can be switched
/// LIVE (without a reconnect): on a request it drops the affected stream, re-
/// opens the new device, and publishes its sample rate via `in_rate`/`out_rate`
/// so the encode/mixer resamplers retune. A new device's rate can differ (e.g.
/// 48k vs 192k), which is why the rates are shared atomics, not constructor args.
///
/// `_in_s` / `_out_s` ARE the running streams: cpal stops capture/playback the
/// moment a `Stream` is dropped, so assigning a freshly opened one on a device
/// switch is exactly how the old device is released and the new one kept alive.
/// They are never read back; holding the value IS the effect.
#[allow(clippy::too_many_arguments)]
pub fn run_devices(
    cap: Buf,
    play: Buf,
    rate_tx: std::sync::mpsc::Sender<Result<(u32, u32), String>>,
    in_name: Option<String>,
    out_name: Option<String>,
    stop: Arc<AtomicBool>,
    in_rate: Arc<AtomicU32>,
    out_rate: Arc<AtomicU32>,
    dev_rx: std::sync::mpsc::Receiver<DevCmd>,
) {
    let host = cpal::default_host();
    let in_want = in_name.or_else(|| std::env::var("IN_DEVICE").ok());
    let out_want = out_name.or_else(|| std::env::var("OUT_DEVICE").ok());
    // Open and start both streams BEFORE reporting back: a panic after the
    // report would leave setup_audio believing it has a working rig with no
    // mic or speaker behind it. Any failure is handed to the caller instead.
    let opened = (|| -> Result<(Picked, Picked, cpal::Stream, cpal::Stream)> {
        let inp = choose(&host, true, in_want.as_deref())?;
        let outp = choose(&host, false, out_want.as_deref())?;
        let in_s = build_input(&inp, cap.clone())?;
        let out_s = build_output(&outp, play.clone())?;
        in_s.play().map_err(|e| anyhow!("Input-Stream startet nicht: {e}"))?;
        out_s.play().map_err(|e| anyhow!("Output-Stream startet nicht: {e}"))?;
        Ok((inp, outp, in_s, out_s))
    })();
    let (inp, outp, in_s, out_s) = match opened {
        Ok(v) => v,
        Err(e) => {
            let _ = rate_tx.send(Err(e.to_string()));
            return;
        }
    };
    eprintln!(
        "Input : {} @ {}Hz | Output: {} @ {}Hz",
        inp.device.name().unwrap_or_default(),
        inp.rate,
        outp.device.name().unwrap_or_default(),
        outp.rate
    );
    in_rate.store(inp.rate, Ordering::SeqCst);
    out_rate.store(outp.rate, Ordering::SeqCst);
    let _ = rate_tx.send(Ok((inp.rate, outp.rate))); // unblocks setup_audio once devices run
    // Hold the streams alive until shutdown; dropping them stops capture/playback.
    // Never read, only replaced on a device switch — the binding exists for its Drop.
    let mut _in_s = Some(in_s);
    let mut _out_s = Some(out_s);

    while !stop.load(Ordering::SeqCst) {
        while let Ok(cmd) = dev_rx.try_recv() {
            match cmd {
                // Build + start the NEW stream before dropping the old one: if the
                // new device fails (unsupported format, unplugged, …) the current
                // device keeps running instead of going permanently silent.
                DevCmd::SetInput(name) => {
                    let want = name.or_else(|| std::env::var("IN_DEVICE").ok());
                    match choose(&host, true, want.as_deref()) {
                        Ok(p) => match build_input(&p, cap.clone()) {
                            Ok(s) if s.play().is_ok() => {
                                in_rate.store(p.rate, Ordering::SeqCst);
                                _in_s = Some(s); // replaces (drops) the old stream now that the new one runs
                            }
                            Ok(_) => eprintln!("input switch: new device won't start; keeping current"),
                            Err(e) => eprintln!("input rebuild failed: {e}; keeping current"),
                        },
                        Err(e) => eprintln!("input switch failed: {e}; keeping current"),
                    }
                }
                DevCmd::SetOutput(name) => {
                    let want = name.or_else(|| std::env::var("OUT_DEVICE").ok());
                    match choose(&host, false, want.as_deref()) {
                        Ok(p) => match build_output(&p, play.clone()) {
                            Ok(s) if s.play().is_ok() => {
                                out_rate.store(p.rate, Ordering::SeqCst);
                                _out_s = Some(s); // replaces (drops) the old stream now that the new one runs
                            }
                            Ok(_) => eprintln!("output switch: new device won't start; keeping current"),
                            Err(e) => eprintln!("output rebuild failed: {e}; keeping current"),
                        },
                        Err(e) => eprintln!("output switch failed: {e}; keeping current"),
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Configurable capture-path DSP chain. All three stages are toggleable and live
/// (read each frame). Thresholds/ceiling are linear (0..1, i.e. fraction of full
/// scale). Defaults are on; the limiter prevents the makeup-gain clipping that
/// caused occasional crackle.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct DspConfig {
    pub gate: bool,
    pub gate_threshold: f32, // below this the noise gate closes (~0.015 ≈ -36 dB)
    pub compressor: bool,
    pub comp_threshold: f32, // knee start (~0.15 ≈ -16 dB)
    pub comp_ratio: f32,     // >= 1
    pub comp_makeup: f32,    // post-gain
    pub limiter: bool,
    pub limiter_ceiling: f32, // hard peak ceiling (~0.97)
}
impl Default for DspConfig {
    fn default() -> Self {
        DspConfig {
            gate: true,
            gate_threshold: 0.015,
            compressor: true,
            comp_threshold: 0.15,
            comp_ratio: 3.0,
            comp_makeup: 1.4,
            limiter: true,
            limiter_ceiling: 0.97,
        }
    }
}

/// Per-stream DSP state (noise gate → compressor → limiter), mono −1..1.
struct Dsp {
    gate_env: f32,
    gate_gain: f32,
    comp_env: f32,
    lim_gain: f32,
    atk: f32,
    rel: f32,
    gate_open: f32,
    gate_close: f32,
    lim_rel: f32,
}
impl Dsp {
    fn new() -> Self {
        let sr = OPUS_SR as f32;
        Dsp {
            gate_env: 0.0,
            gate_gain: 1.0,
            comp_env: 0.0,
            lim_gain: 1.0,
            atk: (-1.0f32 / (0.005 * sr)).exp(),        // comp ~5 ms attack
            rel: (-1.0f32 / (0.080 * sr)).exp(),        // comp ~80 ms release
            gate_open: (-1.0f32 / (0.002 * sr)).exp(),  // gate opens fast (2 ms)
            gate_close: (-1.0f32 / (0.150 * sr)).exp(), // gate closes slow (150 ms)
            lim_rel: (-1.0f32 / (0.050 * sr)).exp(),    // limiter release 50 ms
        }
    }
    fn process(&mut self, x: f32, c: &DspConfig) -> f32 {
        let mut s = x;
        if c.gate {
            let a = s.abs();
            self.gate_env = if a > self.gate_env {
                a
            } else {
                self.rel * self.gate_env + (1.0 - self.rel) * a
            };
            let target = if self.gate_env >= c.gate_threshold { 1.0 } else { 0.0 };
            let coef = if target > self.gate_gain { self.gate_open } else { self.gate_close };
            self.gate_gain = coef * self.gate_gain + (1.0 - coef) * target;
            s *= self.gate_gain;
        }
        if c.compressor {
            let a = s.abs();
            let coef = if a > self.comp_env { self.atk } else { self.rel };
            self.comp_env = coef * self.comp_env + (1.0 - coef) * a;
            let gain = if self.comp_env > c.comp_threshold {
                (c.comp_threshold + (self.comp_env - c.comp_threshold) / c.comp_ratio.max(1.0))
                    / self.comp_env.max(1e-6)
            } else {
                1.0
            };
            s = s * gain * c.comp_makeup;
        }
        if c.limiter {
            let ceil = c.limiter_ceiling.clamp(0.05, 1.0);
            let peak = s.abs();
            let target = if peak > ceil { ceil / peak } else { 1.0 };
            if target < self.lim_gain {
                self.lim_gain = target; // instant attack: never let a peak through
            } else {
                self.lim_gain = self.lim_rel * self.lim_gain + (1.0 - self.lim_rel); // release →1
            }
            s *= self.lim_gain;
        }
        s.clamp(-1.0, 1.0) // final safety net
    }
}

/// Radio-effect config ("Funk-Effekt"): band-limit + light saturation +
/// optional degradation, applied to the RECEIVE mix bus in `mixer_loop` — every
/// incoming voice, after per-peer gains, before master volume.
///
/// Receive-side on purpose: it is each listener's own immersion choice, it
/// never touches what the mesh carries (no protocol change, encode-once
/// untouched), and a destruction stage in the send path would fight RNNoise and
/// the Opus encoder while being baked into what everyone else hears. What you
/// SEND stays clean. Everything on the local mix bus is colored, though — that
/// includes the earcon click and the mic self-test loopback ("self"), which
/// doubles as an effect preview without needing a second person.
///
/// Cutoffs are Hz at the 48 kHz mixer rate; `saturation`/`destruction` are
/// 0..1. Defaults approximate a narrow-band FM voice channel (300–3400 Hz).
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct RadioCfg {
    pub enabled: bool,
    /// High-pass cutoff — "FX Tiefen abschneiden".
    pub low_cut: f32,
    /// Low-pass cutoff — "FX Höhen abschneiden".
    pub high_cut: f32,
    /// Drive into a tanh waveshaper, 0 = clean.
    pub saturation: f32,
    /// Bitcrush: sample-hold decimation + amplitude quantization, 0 = off.
    pub destruction: f32,
}
impl Default for RadioCfg {
    fn default() -> Self {
        RadioCfg { enabled: false, low_cut: 300.0, high_cut: 3400.0, saturation: 0.35, destruction: 0.15 }
    }
}

/// RBJ-cookbook biquad (Q = 0.707), coefficients recomputed only when the
/// cutoff moves. Direct form 1; state is tiny, one instance per filter.
struct Biquad {
    b0: f32, b1: f32, b2: f32, a1: f32, a2: f32,
    x1: f32, x2: f32, y1: f32, y2: f32,
    /// Cutoff the coefficients were computed for (0 = never).
    tuned_for: f32,
    highpass: bool,
}
impl Biquad {
    fn new(highpass: bool) -> Self {
        Biquad { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0, tuned_for: 0.0, highpass }
    }
    fn tune(&mut self, cutoff: f32) {
        if cutoff == self.tuned_for {
            return;
        }
        self.tuned_for = cutoff;
        let w = 2.0 * std::f32::consts::PI * cutoff / OPUS_SR as f32;
        let (sw, cw) = (w.sin(), w.cos());
        let q = std::f32::consts::FRAC_1_SQRT_2; // Butterworth Q = 0.707
        let alpha = sw / (2.0 * q);
        let a0 = 1.0 + alpha;
        if self.highpass {
            self.b0 = (1.0 + cw) / 2.0 / a0;
            self.b1 = -(1.0 + cw) / a0;
            self.b2 = self.b0;
        } else {
            self.b0 = (1.0 - cw) / 2.0 / a0;
            self.b1 = (1.0 - cw) / a0;
            self.b2 = self.b0;
        }
        self.a1 = -2.0 * cw / a0;
        self.a2 = (1.0 - alpha) / a0;
    }
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Per-bus radio-effect state. Mono −1..1 at the 48 kHz mixer rate.
pub struct RadioFx {
    hp: Biquad,
    lp: Biquad,
    /// Bitcrush sample-hold: the value being repeated and the repeat phase.
    held: f32,
    hold_phase: f32,
}
impl Default for RadioFx {
    fn default() -> Self {
        Self::new()
    }
}
impl RadioFx {
    pub fn new() -> Self {
        RadioFx { hp: Biquad::new(true), lp: Biquad::new(false), held: 0.0, hold_phase: 0.0 }
    }

    /// Process one sample. Chain: HPF → LPF → saturation → destruction.
    /// Saturation is drive→tanh with makeup, so turning it up changes texture
    /// more than loudness. Destruction decimates (repeat every Nth sample) and
    /// quantizes amplitude — the "cheap handset" grit.
    pub fn process(&mut self, x: f32, c: &RadioCfg) -> f32 {
        if !c.enabled {
            return x;
        }
        self.hp.tune(c.low_cut);
        self.lp.tune(c.high_cut);
        let mut s = self.lp.process(self.hp.process(x));
        if c.saturation > 0.0 {
            let drive = 1.0 + c.saturation * 9.0; // 0..1 → 1..10
            // Makeup normalized at a −6 dB reference: a typical voice level maps
            // back onto itself, so the slider changes texture, not loudness.
            // (Unit-gain-at-full-scale makeup turned −9 dB voice into a nearly
            // full-scale square — a 2.7× loudness jump.)
            const REF: f32 = 0.5;
            s = (s * drive).tanh() * (REF / (REF * drive).tanh());
        }
        if c.destruction > 0.0 {
            // Decimation: hold each sample for 1..=12 ticks (48 kHz → down to 4 kHz).
            let factor = 1.0 + c.destruction * 11.0;
            self.hold_phase += 1.0;
            if self.hold_phase >= factor {
                self.hold_phase -= factor;
                self.held = s;
            }
            s = self.held;
            // Quantization: 16 → ~5 bit equivalent.
            let bits = 16.0 - c.destruction * 11.0;
            let steps = 2f32.powf(bits - 1.0);
            s = (s * steps).round() / steps;
        }
        s.clamp(-1.0, 1.0)
    }
}

/// `None` = not transmitting. `Some(prefix)` = transmit; every encoded
/// frame is sent as `prefix ‖ opus`. Read once per 20 ms frame.
pub type TxPrefix = Arc<Mutex<Option<Bytes>>>;

/// Capture → resample(in→48k) → RNNoise noise-suppression (10ms blocks) →
/// compressor → 20ms frame → (if transmitting) Opus encode → WebRTC writer task.
///
/// RNNoise removes background noise (fan, keyboard, hum). It is NOT echo
/// cancellation — without a headset, speaker echo still leaks; full APM-AEC
/// (libwebrtc) doesn't build on Windows-MSVC, so headset stays recommended.
#[allow(clippy::too_many_arguments)]
pub fn encode_loop(
    cap: Buf,
    in_rate: Arc<AtomicU32>, // live capture rate (changes on a device switch)
    tx: TxPrefix,
    opus_tx: UnboundedSender<Bytes>,
    dsp_cfg: Arc<Mutex<DspConfig>>,
    mix: MixMap,
    monitor: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    bitrate: Arc<AtomicU32>, // 0 = Opus auto; else target bits/s (low-bw mode)
    dtx: Arc<AtomicBool>,    // app-level DTX: don't send silent frames
) {
    const NS: usize = DenoiseState::FRAME_SIZE; // 480 = 10ms @ 48k
    let mut enc = Encoder::new(SampleRate::Hz48000, Channels::Mono, Application::Voip)
        .expect("opus encoder");
    let mut last_br = u32::MAX;
    let mut cur_rate = in_rate.load(Ordering::SeqCst);
    let mut up = Resampler::new(cur_rate, OPUS_SR);
    let mut den = DenoiseState::new();
    let mut dsp = Dsp::new();
    let mut buf48: Vec<f32> = Vec::new(); // post-resample, −1..1
    let mut den_in = [0f32; NS];
    let mut den_out = [0f32; NS];
    let mut clean: Vec<f32> = Vec::new(); // post-denoise, −1..1
    let mut frame = [0i16; FRAME];
    let mut encoded = [0u8; 4000];
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        // Capture device switched → its rate may differ; retune the resampler.
        let r = in_rate.load(Ordering::SeqCst);
        if r != cur_rate {
            cur_rate = r;
            up = Resampler::new(cur_rate, OPUS_SR);
        }
        let chunk: Vec<f32> = {
            let mut b = cap.lock().unwrap();
            if b.is_empty() {
                Vec::new()
            } else {
                b.drain(..).map(|s| s as f32 / 32768.0).collect()
            }
        };
        if chunk.is_empty() {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        up.process(&chunk, &mut buf48);
        // Denoise in 10ms blocks. RNNoise works in i16-scaled f32.
        while buf48.len() >= NS {
            for (i, s) in buf48.drain(..NS).enumerate() {
                den_in[i] = s * 32768.0;
            }
            den.process_frame(&mut den_out, &den_in);
            for s in den_out.iter() {
                clean.push((s / 32768.0).clamp(-1.0, 1.0));
            }
        }
        while clean.len() >= FRAME {
            let cfg = *dsp_cfg.lock().unwrap(); // snapshot once per 20 ms frame
            for (i, s) in clean.drain(..FRAME).enumerate() {
                frame[i] = (dsp.process(s, &cfg) * 32767.0) as i16;
            }
            // Mic self-check: route the processed mic to local playback as "self".
            if monitor.load(Ordering::SeqCst) {
                let mut m = mix.lock().unwrap();
                let b = m.entry("self".to_string()).or_default();
                for s in frame.iter() {
                    b.push_back(*s);
                }
                while b.len() > 9600 {
                    b.pop_front(); // ~200ms cap
                }
            }
            // Mic self-check is a LOCAL loopback only: while monitoring, never
            // encode/send to peers (otherwise the room hears the test).
            // Snapshot the prefix once per frame; it travels with that frame.
            let prefix = tx.lock().unwrap().clone();
            if let (Some(prefix), false) = (prefix, monitor.load(Ordering::SeqCst)) {
                // Live bitrate (low-bandwidth mode).
                let br = bitrate.load(Ordering::SeqCst);
                if br != last_br {
                    let _ = enc.set_bitrate(if br == 0 {
                        audiopus::Bitrate::Auto
                    } else {
                        audiopus::Bitrate::BitsPerSecond(br as i32)
                    });
                    last_br = br;
                }
                // App-level DTX: skip near-silent frames → no packets during silence.
                let silent = frame.iter().all(|&s| (s as i32).abs() < 250);
                if !(dtx.load(Ordering::SeqCst) && silent) {
                    if let Ok(n) = enc.encode(&frame[..], &mut encoded[..]) {
                        let mut out = Vec::with_capacity(prefix.len() + n);
                        out.extend_from_slice(&prefix);
                        out.extend_from_slice(&encoded[..n]);
                        let _ = opus_tx.send(Bytes::from(out));
                    }
                }
            }
        }
    }
}

/// A peer silent for this long is forgotten by the decoder and the mixer.
/// Both maps are keyed by peer id; without this, every member who ever
/// spoke stays in the per-frame mixer scan for the rest of the session.
const DECODER_IDLE: Duration = Duration::from_secs(30);

/// Decode incoming Opus frames (per peer) → push i16 @48k into the mix map.
/// An empty payload is a lost frame and is concealed (see
/// `decode_loop_with_idle`).
pub fn decode_loop(rx: UnboundedReceiver<(String, Bytes)>, mix: MixMap) {
    decode_loop_with_idle(rx, mix, DECODER_IDLE)
}

pub fn decode_loop_with_idle(mut rx: UnboundedReceiver<(String, Bytes)>, mix: MixMap, idle: Duration) {
    let mut decoders: HashMap<String, (Decoder, Instant)> = HashMap::new();
    let mut out = [0i16; FRAME];
    let mut last_gc = Instant::now();
    while let Some((peer, payload)) = rx.blocking_recv() {
        let now = Instant::now();
        // A zero-length payload marks a lost frame: conceal one frame from the
        // peer's decoder state. With no decoder yet there is nothing to
        // extrapolate from, so it is ignored (and creates no state).
        let decoded = if payload.is_empty() {
            decoders.get_mut(&peer).map(|(dec, seen)| {
                *seen = now;
                dec.decode(None::<&[u8]>, &mut out[..], false)
            })
        } else {
            let (dec, seen) = decoders.entry(peer.clone()).or_insert_with(|| {
                (Decoder::new(SampleRate::Hz48000, Channels::Mono).expect("opus decoder"), now)
            });
            *seen = now;
            Some(dec.decode(Some(&payload[..]), &mut out[..], false))
        };
        if let Some(Ok(n)) = decoded {
            let mut m = mix.lock().unwrap();
            let b = m.entry(peer).or_default();
            for s in &out[..n] {
                b.push_back(*s);
            }
            while b.len() > 19200 {
                b.pop_front(); // cap ~400ms jitter
            }
        }
        // GC on a coarse cadence: forget peers silent past `idle`.
        if now.duration_since(last_gc) >= idle / 2 {
            last_gc = now;
            let stale: Vec<String> = decoders
                .iter()
                .filter(|(_, (_, seen))| now.duration_since(*seen) >= idle)
                .map(|(k, _)| k.clone())
                .collect();
            if !stale.is_empty() {
                let mut m = mix.lock().unwrap();
                for k in &stale {
                    decoders.remove(k);
                    m.remove(k);
                }
            }
        }
    }
}

/// Demand-driven mixer: keeps the playback ring topped up to ~60ms of audio,
/// then sleeps briefly. A fixed 20ms sleep is ~31ms on Windows (timer
/// granularity) → the ring drains → underrun crackle; producing on demand
/// decouples from sleep precision. Sum is soft-limited (tanh) so several
/// simultaneous speakers can't hard-clip.
pub fn mixer_loop(
    mix: MixMap,
    play: Buf,
    out_rate: Arc<AtomicU32>,
    gains: Arc<Gains>,
    radio: Arc<Mutex<RadioCfg>>,
    stop: Arc<AtomicBool>,
) {
    let mut cur_rate = out_rate.load(Ordering::SeqCst);
    let mut down = Resampler::new(OPUS_SR, cur_rate);
    let mut fx = RadioFx::new();
    let mut target = cur_rate as usize * 60 / 1000; // ~60ms buffered (absorbs OS jitter)
    let mut cap = cur_rate as usize / 2; // hard cap ~0.5s
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        // Output device switched → its rate may differ; retune the resampler.
        let r = out_rate.load(Ordering::SeqCst);
        if r != cur_rate {
            cur_rate = r;
            down = Resampler::new(OPUS_SR, cur_rate);
            target = cur_rate as usize * 60 / 1000;
            cap = cur_rate as usize / 2;
        }
        // Refill the playback ring up to `target`.
        loop {
            if play.lock().unwrap().len() >= target {
                break;
            }
            let mut mixed = [0i32; FRAME];
            {
                let mut m = mix.lock().unwrap();
                for (peer, b) in m.iter_mut() {
                    // Partial frame contributes what it has (rest = silence).
                    let n = b.len().min(FRAME);
                    if n > 0 {
                        let g = gains.peer_v(peer);
                        for x in mixed.iter_mut().take(n) {
                            *x += (b.pop_front().unwrap() as f32 * g) as i32;
                        }
                    }
                }
            }
            let master = gains.master_v();
            let rc = *radio.lock().unwrap();
            // Radio effect on the summed voice bus, BEFORE master volume and the
            // tanh guard: saturating the sum gives the intermodulation a shared
            // radio channel would, and the master fader stays a clean fader.
            // tanh ≈ linear for quiet signals, smoothly saturates near ±1 → no
            // hard-clip clicks when multiple peers speak at once.
            let f: Vec<f32> = mixed
                .iter()
                .map(|&v| (fx.process(v as f32 / 32768.0, &rc) * master).tanh())
                .collect();
            let mut o: Vec<f32> = Vec::new();
            down.process(&f, &mut o);
            {
                let mut p = play.lock().unwrap();
                for v in o {
                    p.push_back((v * 32767.0) as i16);
                }
                while p.len() > cap {
                    p.pop_front();
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod radio_fx_tests {
    use super::*;

    /// RMS of a pure sine pushed through the effect, transient skipped.
    fn rms_through(fx: &mut RadioFx, c: &RadioCfg, freq: f32) -> f32 {
        let sr = OPUS_SR as f32;
        let n = OPUS_SR as usize; // 1 s
        let mut acc = 0.0f64;
        let mut counted = 0usize;
        for i in 0..n {
            let x = (2.0 * std::f32::consts::PI * freq * i as f32 / sr).sin() * 0.5;
            let y = fx.process(x, c);
            if i >= n / 4 {
                acc += (y as f64) * (y as f64);
                counted += 1;
            }
        }
        (acc / counted as f64).sqrt() as f32
    }

    fn band_only() -> RadioCfg {
        RadioCfg { enabled: true, saturation: 0.0, destruction: 0.0, ..RadioCfg::default() }
    }

    #[test]
    fn disabled_is_a_bit_exact_passthrough() {
        let mut fx = RadioFx::new();
        let c = RadioCfg { enabled: false, ..RadioCfg::default() };
        for i in 0..1000 {
            let x = ((i * 7919) % 2001) as f32 / 1000.0 - 1.0;
            assert_eq!(fx.process(x, &c), x);
        }
    }

    /// The band edges must actually cut: 300–3400 Hz passband, a rumble below
    /// and a hiss above both land well under the in-band level.
    #[test]
    fn bandpass_shapes_the_spectrum() {
        let c = band_only();
        let inband = rms_through(&mut RadioFx::new(), &c, 1000.0);
        let rumble = rms_through(&mut RadioFx::new(), &c, 60.0);
        let hiss = rms_through(&mut RadioFx::new(), &c, 12000.0);
        assert!(inband > 0.3, "1 kHz must pass, rms={inband}");
        assert!(rumble < inband * 0.25, "60 Hz must be cut: {rumble} vs {inband}");
        assert!(hiss < inband * 0.25, "12 kHz must be cut: {hiss} vs {inband}");
    }

    /// Tighter cutoffs must bite harder — the sliders have to do something.
    #[test]
    fn cutoffs_respond_to_the_sliders() {
        let wide = band_only();
        let narrow = RadioCfg { low_cut: 600.0, high_cut: 1800.0, ..band_only() };
        let lo_wide = rms_through(&mut RadioFx::new(), &wide, 300.0);
        let lo_narrow = rms_through(&mut RadioFx::new(), &narrow, 300.0);
        assert!(lo_narrow < lo_wide * 0.6, "raising low_cut must cut 300 Hz harder");
        let hi_wide = rms_through(&mut RadioFx::new(), &wide, 3000.0);
        let hi_narrow = rms_through(&mut RadioFx::new(), &narrow, 3000.0);
        assert!(hi_narrow < hi_wide * 0.6, "lowering high_cut must cut 3 kHz harder");
    }

    /// Saturation reshapes without a level jump (makeup) and never exceeds ±1.
    #[test]
    fn saturation_is_bounded_and_level_stable() {
        let clean = band_only();
        let hot = RadioCfg { saturation: 1.0, ..band_only() };
        let r_clean = rms_through(&mut RadioFx::new(), &clean, 1000.0);
        let r_hot = rms_through(&mut RadioFx::new(), &hot, 1000.0);
        assert!(r_hot <= 1.0 && r_hot > r_clean * 0.5 && r_hot < r_clean * 2.0,
            "saturation must not double or halve the level: {r_clean} -> {r_hot}");

        let mut fx = RadioFx::new();
        for i in 0..4800 {
            let x = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / OPUS_SR as f32).sin();
            let y = fx.process(x, &hot);
            assert!((-1.0..=1.0).contains(&y));
        }
    }

    /// Full destruction still yields signal (not silence, not NaN) — it is a
    /// texture, not a mute.
    #[test]
    fn destruction_degrades_but_never_kills() {
        let c = RadioCfg { destruction: 1.0, ..band_only() };
        let r = rms_through(&mut RadioFx::new(), &c, 1000.0);
        assert!(r.is_finite() && r > 0.05, "destroyed signal must survive, rms={r}");
    }

    /// Retuning mid-stream (slider drag) must not blow up the filter state.
    #[test]
    fn live_retune_stays_finite() {
        let mut fx = RadioFx::new();
        let mut c = band_only();
        for i in 0..(OPUS_SR as usize) {
            if i % 4800 == 0 {
                c.low_cut = 100.0 + (i / 4800) as f32 * 80.0;
                c.high_cut = 8000.0 - (i / 4800) as f32 * 500.0;
            }
            let x = (2.0 * std::f32::consts::PI * 700.0 * i as f32 / OPUS_SR as f32).sin();
            let y = fx.process(x, &c);
            assert!(y.is_finite());
        }
    }
}

#[cfg(test)]
mod decode_gc_tests {
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;

    fn opus_silence() -> Bytes {
        let enc = Encoder::new(SampleRate::Hz48000, Channels::Mono, Application::Voip).unwrap();
        let pcm = [0i16; FRAME];
        let mut out = [0u8; 400];
        let n = enc.encode(&pcm, &mut out).unwrap();
        Bytes::copy_from_slice(&out[..n])
    }

    /// Decoders and mix queues are keyed by peer id and were never removed, so
    /// a long session with churn scanned every past member each 20 ms frame.
    /// A peer silent past the idle budget is forgotten.
    #[test]
    fn idle_peer_is_dropped_from_the_mix_map() {
        let (tx, rx) = unbounded_channel::<(String, Bytes)>();
        let mix: MixMap = Arc::new(Mutex::new(HashMap::new()));
        let m2 = mix.clone();
        let t = std::thread::spawn(move || decode_loop_with_idle(rx, m2, Duration::from_millis(50)));

        tx.send(("gone".into(), opus_silence())).unwrap();
        std::thread::sleep(Duration::from_millis(120));
        tx.send(("here".into(), opus_silence())).unwrap();
        std::thread::sleep(Duration::from_millis(50));

        let keys: Vec<String> = mix.lock().unwrap().keys().cloned().collect();
        drop(tx);
        t.join().unwrap();
        assert!(keys.iter().any(|k| k == "here"), "live peer missing: {keys:?}");
        assert!(!keys.iter().any(|k| k == "gone"), "idle peer kept: {keys:?}");
    }

    /// Decoded PCM lands under the sender's id, one 20 ms frame per packet, and
    /// the per-peer jitter queue never grows past ~400 ms however fast packets
    /// arrive.
    #[test]
    fn decoded_frames_land_in_the_mix_map_and_stay_capped() {
        let (tx, rx) = unbounded_channel::<(String, Bytes)>();
        let mix: MixMap = Arc::new(Mutex::new(HashMap::new()));
        let m2 = mix.clone();
        let t = std::thread::spawn(move || decode_loop(rx, m2));

        tx.send(("p".into(), opus_silence())).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(mix.lock().unwrap().get("p").map(|b| b.len()), Some(FRAME));

        for _ in 0..40 {
            tx.send(("p".into(), opus_silence())).unwrap();
        }
        std::thread::sleep(Duration::from_millis(100));
        let len = mix.lock().unwrap().get("p").map(|b| b.len()).unwrap();
        assert!(len <= 19200, "jitter queue grew past the cap: {len}");
        assert!(len > FRAME, "queue should hold more than one frame: {len}");

        // Garbage that is not Opus is ignored, not a panic.
        tx.send(("p".into(), Bytes::from_static(b"\xff\xff\xff"))).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        drop(tx);
        t.join().unwrap();
    }

    /// A zero-length payload is the "lost frame" marker: a peer with a live
    /// decoder gets one frame of Opus packet-loss concealment.
    #[test]
    fn an_empty_payload_conceals_one_frame_for_a_known_peer() {
        let (tx, rx) = unbounded_channel::<(String, Bytes)>();
        let mix: MixMap = Arc::new(Mutex::new(HashMap::new()));
        let m2 = mix.clone();
        let t = std::thread::spawn(move || decode_loop(rx, m2));

        tx.send(("p".into(), opus_silence())).unwrap();
        tx.send(("p".into(), Bytes::new())).unwrap();
        drop(tx);
        t.join().unwrap();
        assert_eq!(mix.lock().unwrap().get("p").map(|b| b.len()), Some(2 * FRAME));
    }

    /// Concealment needs a decoder state to extrapolate from: a lost-frame
    /// marker for a peer never heard creates nothing.
    #[test]
    fn an_empty_payload_for_an_unknown_peer_is_ignored() {
        let (tx, rx) = unbounded_channel::<(String, Bytes)>();
        let mix: MixMap = Arc::new(Mutex::new(HashMap::new()));
        let m2 = mix.clone();
        let t = std::thread::spawn(move || decode_loop(rx, m2));

        tx.send(("q".into(), Bytes::new())).unwrap();
        drop(tx);
        t.join().unwrap();
        assert!(!mix.lock().unwrap().contains_key("q"));
    }
}

#[cfg(test)]
mod gains_and_earcon_tests {
    use super::*;

    fn mix() -> MixMap {
        Arc::new(Mutex::new(HashMap::new()))
    }
    fn queued(mix: &MixMap) -> Vec<i16> {
        mix.lock().unwrap().get(EARCON_KEY).map(|b| b.iter().copied().collect()).unwrap_or_default()
    }

    #[test]
    fn gains_default_to_unity_and_clamp_to_the_documented_range() {
        let g = Gains::new();
        assert_eq!(g.master_v(), 1.0);
        assert_eq!(g.peer_v("nobody"), 1.0);
        g.set_master(5.0);
        assert_eq!(g.master_v(), 2.0);
        g.set_master(-1.0);
        assert_eq!(g.master_v(), 0.0);
        g.set_peer("p", 3.0);
        assert_eq!(g.peer_v("p"), 2.0);
        g.set_peer("p", 0.5);
        assert_eq!(g.peer_v("p"), 0.5);
        assert_eq!(g.peer_v("other"), 1.0);
        // The derived Default (master None) also means unity.
        assert_eq!(Gains::default().master_v(), 1.0);
    }

    #[test]
    fn rendered_cues_are_short_bounded_and_audible() {
        let click = render_click();
        // Two ticks within ~28 ms at 48 kHz.
        assert!(click.len() > 48000 * 20 / 1000 && click.len() < 48000 * 40 / 1000, "len {}", click.len());
        assert!(click.iter().any(|&s| s.abs() > 1000), "click is silent");
        let on = render_latch(true);
        let off = render_latch(false);
        assert_eq!(on.len(), off.len());
        assert!(on.len() > 48000 * 90 / 1000 && on.len() < 48000 * 110 / 1000, "len {}", on.len());
        assert_ne!(on, off, "rising and falling cues must differ");
        assert!(on.iter().any(|&s| s.abs() > 1000));
    }

    #[test]
    fn click_queues_the_rendered_click_once() {
        let m = mix();
        let e = Earcon::new(m.clone(), Arc::new(AtomicBool::new(true)));
        e.click();
        assert_eq!(queued(&m), render_click());
        // A second click replaces the pending one instead of piling up.
        e.click();
        assert_eq!(queued(&m).len(), render_click().len());
    }

    #[test]
    fn click_is_a_noop_when_disabled_or_muted() {
        let m = mix();
        let flag = Arc::new(AtomicBool::new(false));
        let e = Earcon::new(m.clone(), flag.clone());
        e.click();
        assert!(queued(&m).is_empty());
        e.set_enabled(true);
        assert!(flag.load(Ordering::SeqCst));
        e.set_volume(0.0);
        e.click();
        assert!(queued(&m).is_empty());
        e.set_volume(1.0);
        e.click();
        assert!(!queued(&m).is_empty());
    }

    #[test]
    fn click_volume_scales_the_samples_and_rejects_nan() {
        let m = mix();
        let e = Earcon::new(m.clone(), Arc::new(AtomicBool::new(true)));
        let full = render_click().iter().map(|s| s.abs() as i32).max().unwrap();
        e.set_volume(0.5);
        e.click();
        let half = queued(&m).iter().map(|s| s.abs() as i32).max().unwrap();
        assert!((half - full / 2).abs() <= 1, "half {half} vs full {full}");
        // Over-range clamps to +6 dB and never wraps i16.
        e.set_volume(9.0);
        e.click();
        let loud = queued(&m);
        assert!(loud.iter().all(|&s| s > -32768));
        assert!(loud.iter().map(|s| s.abs() as i32).max().unwrap() > full);
        // NaN falls back to unity.
        e.set_volume(f32::NAN);
        e.click();
        assert_eq!(queued(&m), render_click());
    }

    #[test]
    fn the_mention_cue_is_a_source_of_its_own() {
        let m = mix();
        let e = Earcon::new(m.clone(), Arc::new(AtomicBool::new(false))); // click OFF: the cue has its own switch
        e.set_volume(0.0); // and its own volume
        e.click();
        e.mention_cue(1.0);
        let cue: Vec<i16> = m.lock().unwrap().get(CUE_KEY).map(|b| b.iter().copied().collect()).unwrap_or_default();
        assert_eq!(cue, render_mention());
        assert!(queued(&m).is_empty(), "the click's buffer is not touched");
        // A pending click survives a cue, and a second cue replaces the first.
        e.set_enabled(true);
        e.set_volume(1.0);
        e.click();
        e.mention_cue(0.5);
        assert_eq!(queued(&m), render_click());
        assert_eq!(m.lock().unwrap().get(CUE_KEY).map(|b| b.len()), Some(render_mention().len()));
        // Muted: nothing is queued and nothing is replaced.
        e.mention_cue(0.0);
        assert_eq!(m.lock().unwrap().get(CUE_KEY).map(|b| b.len()), Some(render_mention().len()));
    }

    #[test]
    fn the_join_cue_gives_way_to_a_cue_that_still_plays() {
        let m = mix();
        let e = Earcon::new(m.clone(), Arc::new(AtomicBool::new(false)));
        let cue = || m.lock().unwrap().get(CUE_KEY).map(|b| b.iter().copied().collect::<Vec<i16>>()).unwrap_or_default();
        e.join_cue();
        assert_eq!(cue(), render_join());
        e.join_cue();
        assert_eq!(cue().len(), render_join().len(), "a second join does not queue");
        e.mention_cue(1.0);
        assert_eq!(cue(), render_mention(), "a mention replaces it");
        e.join_cue();
        assert_eq!(cue(), render_mention(), "and is not cut by a join");
        assert!(queued(&m).is_empty(), "the click's buffer is not touched");
    }

    #[test]
    fn the_join_cue_is_short_and_quieter_than_the_mention_cue() {
        let peak = |v: &[i16]| v.iter().map(|s| s.abs() as i32).max().unwrap_or(0);
        let cue = render_join();
        assert!(cue.len() > 48000 * 150 / 1000 && cue.len() < 48000 * 350 / 1000, "len {}", cue.len());
        assert!(peak(&cue) > 1000 && peak(&cue) < peak(&render_mention()));
        assert!(cue.last().unwrap().abs() < 50 && cue[0].abs() < 50, "no click at either end");
    }

    #[test]
    fn the_mention_cue_is_short_audible_and_ends_at_zero() {
        let cue = render_mention();
        assert!(cue.len() > 48000 * 250 / 1000 && cue.len() < 48000 * 400 / 1000, "len {}", cue.len());
        assert!(cue.iter().any(|&s| s.abs() > 1000));
        assert!(cue.iter().all(|&s| s.abs() < 12000), "well below full scale");
        assert!(cue.last().unwrap().abs() < 50 && cue[0].abs() < 50, "no click at either end");
        assert_ne!(cue, render_latch(true));
        // Volume: scaled, clamped, muted, and NaN is unity.
        let peak = |v: &[i16]| v.iter().map(|s| s.abs() as i32).max().unwrap_or(0);
        assert!((peak(&mention_cue_samples(0.5)) - peak(&cue) / 2).abs() <= 1);
        assert!(peak(&mention_cue_samples(9.0)) <= 32767 && peak(&mention_cue_samples(9.0)) > peak(&cue));
        assert!(mention_cue_samples(0.0).is_empty() && mention_cue_samples(-1.0).is_empty());
        assert_eq!(mention_cue_samples(f32::NAN), cue);
    }

    #[test]
    fn a_cue_is_resampled_to_the_device_rate() {
        let cue = render_mention();
        assert_eq!(at_device_rate(&cue, OPUS_SR), cue.iter().copied().collect::<VecDeque<i16>>());
        for rate in [44_100u32, 96_000, 16_000] {
            let ring = at_device_rate(&cue, rate);
            let want = cue.len() as f64 * rate as f64 / OPUS_SR as f64;
            assert!((ring.len() as f64 - want).abs() <= 2.0, "rate {rate}: {} vs {want}", ring.len());
            assert!(ring.iter().any(|&s| s.abs() > 1000));
        }
    }

    #[test]
    fn latch_cue_ignores_the_enable_toggle_but_honours_volume() {
        let m = mix();
        let e = Earcon::new(m.clone(), Arc::new(AtomicBool::new(false))); // earcon OFF
        e.latch_cue(true);
        assert_eq!(queued(&m), render_latch(true));
        e.latch_cue(false);
        assert_eq!(queued(&m), render_latch(false));
        e.set_volume(0.0);
        e.latch_cue(true);
        assert_eq!(queued(&m), render_latch(false), "muted cue must not replace the queue");
    }
}

#[cfg(test)]
mod resampler_and_dsp_tests {
    use super::*;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / OPUS_SR as f32).sin() * amp).collect()
    }

    #[test]
    fn resampler_identity_ratio_keeps_the_signal() {
        let mut r = Resampler::new(48000, 48000);
        let input: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let mut out = Vec::new();
        r.process(&input, &mut out);
        // The first sample primes `prev`; everything after is reproduced.
        assert_eq!(out.len(), 99);
        for (i, v) in out.iter().enumerate() {
            assert!((v - i as f32).abs() < 1e-4, "sample {i} = {v}");
        }
    }

    #[test]
    fn resampler_scales_sample_count_by_the_rate_ratio() {
        let input = vec![0.5f32; 4801];
        let mut down = Resampler::new(96000, 48000);
        let mut out = Vec::new();
        down.process(&input, &mut out);
        assert!((out.len() as i64 - 2400).abs() <= 2, "96k→48k: {}", out.len());
        assert!(out.iter().all(|&v| (v - 0.5).abs() < 1e-6));

        let mut up = Resampler::new(24000, 48000);
        let mut out = Vec::new();
        up.process(&input, &mut out);
        assert!((out.len() as i64 - 9600).abs() <= 2, "24k→48k: {}", out.len());
    }

    #[test]
    fn resampler_phase_is_continuous_across_calls() {
        let input = sine(440.0, 0.8, 4800);
        let mut whole = Vec::new();
        Resampler::new(44100, 48000).process(&input, &mut whole);
        let mut chunked = Vec::new();
        let mut r = Resampler::new(44100, 48000);
        for c in input.chunks(97) {
            r.process(c, &mut chunked);
        }
        assert_eq!(whole.len(), chunked.len());
        for (a, b) in whole.iter().zip(&chunked) {
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn dsp_defaults_are_all_on_with_sane_values() {
        let c = DspConfig::default();
        assert!(c.gate && c.compressor && c.limiter);
        assert!(c.gate_threshold > 0.0 && c.gate_threshold < c.comp_threshold);
        assert!(c.comp_ratio >= 1.0 && c.comp_makeup >= 1.0);
        assert!(c.limiter_ceiling > 0.5 && c.limiter_ceiling <= 1.0);
        let json = serde_json::to_string(&c).unwrap();
        let back: DspConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.comp_ratio, c.comp_ratio);
    }

    #[test]
    fn disabled_chain_is_a_clamped_passthrough() {
        let c = DspConfig { gate: false, compressor: false, limiter: false, ..DspConfig::default() };
        let mut d = Dsp::new();
        assert_eq!(d.process(0.25, &c), 0.25);
        assert_eq!(d.process(-0.5, &c), -0.5);
        assert_eq!(d.process(3.0, &c), 1.0);
        assert_eq!(d.process(-3.0, &c), -1.0);
    }

    #[test]
    fn gate_closes_on_noise_below_threshold_and_opens_for_speech() {
        let c = DspConfig { compressor: false, limiter: false, ..DspConfig::default() };
        let mut d = Dsp::new();
        // Quiet hiss well under the threshold: after the slow close the gate mutes it.
        let hiss = sine(1000.0, 0.005, 48000);
        let mut tail_peak = 0.0f32;
        for (i, &x) in hiss.iter().enumerate() {
            let y = d.process(x, &c);
            if i > 40000 {
                tail_peak = tail_peak.max(y.abs());
            }
        }
        assert!(tail_peak < 0.0005, "gate left noise through: {tail_peak}");
        // Speech-level signal reopens it within a few ms.
        let voice = sine(300.0, 0.2, 4800);
        let mut peak = 0.0f32;
        for (i, &x) in voice.iter().enumerate() {
            let y = d.process(x, &c);
            if i > 2400 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak > 0.15, "gate did not open for speech: {peak}");
    }

    #[test]
    fn compressor_squashes_loud_input_and_leaves_quiet_input_alone() {
        let c = DspConfig { gate: false, limiter: false, comp_makeup: 1.0, ..DspConfig::default() };
        // Loud: well above the knee → gain < 1.
        let mut d = Dsp::new();
        let mut peak = 0.0f32;
        for (i, &x) in sine(500.0, 0.9, 24000).iter().enumerate() {
            let y = d.process(x, &c);
            if i > 12000 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak < 0.7, "loud signal not compressed: {peak}");
        // Quiet: under the knee → unity.
        let mut d = Dsp::new();
        let mut peak = 0.0f32;
        for (i, &x) in sine(500.0, 0.05, 24000).iter().enumerate() {
            let y = d.process(x, &c);
            if i > 12000 {
                peak = peak.max(y.abs());
            }
        }
        assert!((peak - 0.05).abs() < 0.002, "quiet signal altered: {peak}");
    }

    #[test]
    fn limiter_never_lets_a_peak_past_the_ceiling() {
        let c = DspConfig { gate: false, compressor: false, limiter_ceiling: 0.6, ..DspConfig::default() };
        let mut d = Dsp::new();
        for &x in &sine(200.0, 1.0, 9600) {
            let y = d.process(x, &c);
            assert!(y.abs() <= 0.6 + 1e-5, "peak escaped: {y}");
        }
        // Ceiling is clamped into 0.05..1.0 so a bogus config cannot mute or disable it.
        let silly = DspConfig { gate: false, compressor: false, limiter_ceiling: 7.0, ..DspConfig::default() };
        let mut d = Dsp::new();
        assert!(d.process(0.9, &silly) <= 1.0);
    }

    #[test]
    fn default_chain_keeps_speech_audible_and_bounded() {
        let c = DspConfig::default();
        let mut d = Dsp::new();
        let mut peak = 0.0f32;
        for (i, &x) in sine(250.0, 0.3, 48000).iter().enumerate() {
            let y = d.process(x, &c);
            assert!(y.is_finite() && y.abs() <= 1.0);
            if i > 24000 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak > 0.2 && peak <= c.limiter_ceiling + 1e-5, "speech level off: {peak}");
    }

    #[test]
    fn biquad_tune_is_idempotent_and_shapes_dc_as_expected() {
        let mut hp = Biquad::new(true);
        hp.tune(300.0);
        let before = (hp.b0, hp.b1, hp.b2, hp.a1, hp.a2);
        hp.tune(300.0);
        assert_eq!(before, (hp.b0, hp.b1, hp.b2, hp.a1, hp.a2));
        hp.tune(600.0);
        assert_ne!(before, (hp.b0, hp.b1, hp.b2, hp.a1, hp.a2));

        // DC through a high-pass dies; through a low-pass it survives.
        let mut hp = Biquad::new(true);
        hp.tune(300.0);
        let mut lp = Biquad::new(false);
        lp.tune(3400.0);
        let (mut y_hp, mut y_lp) = (0.0, 0.0);
        for _ in 0..48000 {
            y_hp = hp.process(1.0);
            y_lp = lp.process(1.0);
        }
        assert!(y_hp.abs() < 1e-3, "high-pass passed DC: {y_hp}");
        assert!((y_lp - 1.0).abs() < 1e-3, "low-pass altered DC: {y_lp}");
    }

    #[test]
    fn radio_cfg_defaults_describe_a_narrow_band_voice_channel() {
        let c = RadioCfg::default();
        assert!(!c.enabled);
        assert!(c.low_cut < c.high_cut);
        assert!((0.0..=1.0).contains(&c.saturation) && (0.0..=1.0).contains(&c.destruction));
        let json = serde_json::to_string(&c).unwrap();
        let back: RadioCfg = serde_json::from_str(&json).unwrap();
        assert_eq!(back.high_cut, c.high_cut);
    }
}

#[cfg(test)]
mod loop_tests {
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;

    fn flag(v: bool) -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(v))
    }

    fn tx_on(prefix: &'static [u8]) -> TxPrefix {
        Arc::new(Mutex::new(Some(Bytes::from_static(prefix))))
    }

    /// The mixer tops the playback ring up to ~60 ms and applies per-peer and
    /// master gain on the way; a muted master yields pure silence.
    #[test]
    fn mixer_fills_the_ring_and_applies_gains() {
        let mix: MixMap = Arc::new(Mutex::new(HashMap::new()));
        let play: Buf = Arc::new(Mutex::new(VecDeque::new()));
        let gains = Arc::new(Gains::new());
        let radio = Arc::new(Mutex::new(RadioCfg::default()));
        let stop = flag(false);
        let out_rate = Arc::new(AtomicU32::new(OPUS_SR));
        mix.lock().unwrap().insert("p".into(), std::iter::repeat_n(8000i16, 48000).collect());
        gains.set_peer("p", 0.5);

        let (m2, p2, g2, r2, s2) = (mix.clone(), play.clone(), gains.clone(), radio.clone(), stop.clone());
        let t = std::thread::spawn(move || mixer_loop(m2, p2, out_rate, g2, r2, s2));
        std::thread::sleep(Duration::from_millis(150));
        let samples: Vec<i16> = play.lock().unwrap().iter().copied().collect();
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();

        let target = OPUS_SR as usize * 60 / 1000;
        assert!(samples.len() >= target && samples.len() <= target + FRAME * 2, "ring len {}", samples.len());
        // 8000 * 0.5 gain = 4000 → tanh(4000/32768) * 32767 ≈ 3980.
        let expect = ((4000.0f32 / 32768.0).tanh() * 32767.0) as i16;
        let got = samples[samples.len() / 2];
        assert!((got as i32 - expect as i32).abs() <= 2, "got {got}, expected ≈{expect}");
    }

    #[test]
    fn mixer_with_master_muted_outputs_silence() {
        let mix: MixMap = Arc::new(Mutex::new(HashMap::new()));
        let play: Buf = Arc::new(Mutex::new(VecDeque::new()));
        let gains = Arc::new(Gains::new());
        gains.set_master(0.0);
        let radio = Arc::new(Mutex::new(RadioCfg::default()));
        let stop = flag(false);
        mix.lock().unwrap().insert("p".into(), std::iter::repeat_n(20000i16, 48000).collect());

        let (m2, p2, g2, r2, s2) = (mix.clone(), play.clone(), gains.clone(), radio.clone(), stop.clone());
        let t = std::thread::spawn(move || mixer_loop(m2, p2, Arc::new(AtomicU32::new(OPUS_SR)), g2, r2, s2));
        std::thread::sleep(Duration::from_millis(100));
        let silent = play.lock().unwrap().iter().all(|&s| s == 0);
        let n = play.lock().unwrap().len();
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        assert!(n > 0 && silent, "muted master still produced audio");
    }

    /// The mixer must honour a live output-rate change: at 24 kHz the ring
    /// target halves and the 48 kHz mix is downsampled into it.
    #[test]
    fn mixer_retunes_to_a_new_output_rate() {
        let mix: MixMap = Arc::new(Mutex::new(HashMap::new()));
        let play: Buf = Arc::new(Mutex::new(VecDeque::new()));
        let stop = flag(false);
        let out_rate = Arc::new(AtomicU32::new(24000));
        mix.lock().unwrap().insert("p".into(), std::iter::repeat_n(1000i16, 48000).collect());
        let (m2, p2, s2, o2) = (mix.clone(), play.clone(), stop.clone(), out_rate.clone());
        let t = std::thread::spawn(move || {
            mixer_loop(m2, p2, o2, Arc::new(Gains::new()), Arc::new(Mutex::new(RadioCfg::default())), s2)
        });
        std::thread::sleep(Duration::from_millis(100));
        let n = play.lock().unwrap().len();
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        let target = 24000 * 60 / 1000;
        assert!(n >= target && n < target + FRAME, "24 kHz ring len {n}");
    }

    fn loud_tone(n: usize) -> VecDeque<i16> {
        (0..n)
            .map(|i| ((2.0 * std::f32::consts::PI * 440.0 * i as f32 / OPUS_SR as f32).sin() * 12000.0) as i16)
            .collect()
    }

    fn drain_count(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Bytes>) -> usize {
        let mut n = 0;
        while rx.try_recv().is_ok() {
            n += 1;
        }
        n
    }

    /// One encoder thread, three regimes: transmitting yields Opus frames;
    /// monitoring routes the mic to the local "self" queue and sends nothing;
    /// DTX drops silent frames.
    #[test]
    fn encode_loop_sends_only_while_transmitting_and_not_monitoring() {
        let cap: Buf = Arc::new(Mutex::new(VecDeque::new()));
        let in_rate = Arc::new(AtomicU32::new(OPUS_SR));
        let transmit = tx_on(b"");
        let (opus_tx, mut opus_rx) = unbounded_channel::<Bytes>();
        let dsp = Arc::new(Mutex::new(DspConfig { gate: false, ..DspConfig::default() }));
        let mix: MixMap = Arc::new(Mutex::new(HashMap::new()));
        let monitor = flag(false);
        let stop = flag(false);
        let bitrate = Arc::new(AtomicU32::new(0));
        let dtx = flag(false);
        let (c2, r2, t2, d2, m2, mo2, s2, b2, x2) = (
            cap.clone(), in_rate.clone(), transmit.clone(), dsp.clone(), mix.clone(),
            monitor.clone(), stop.clone(), bitrate.clone(), dtx.clone(),
        );
        let t = std::thread::spawn(move || encode_loop(c2, r2, t2, opus_tx, d2, m2, mo2, s2, b2, x2));

        // 1 s of tone while transmitting → ~50 frames (RNNoise eats a little lag).
        cap.lock().unwrap().extend(loud_tone(48000));
        std::thread::sleep(Duration::from_millis(400));
        let sent = drain_count(&mut opus_rx);
        assert!(sent >= 40, "expected ~50 Opus frames, got {sent}");
        assert!(!mix.lock().unwrap().contains_key("self"), "self-monitor leaked without monitor");

        // Monitoring: nothing leaves, the mic shows up locally as "self".
        monitor.store(true, Ordering::SeqCst);
        cap.lock().unwrap().extend(loud_tone(48000));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(drain_count(&mut opus_rx), 0, "frames sent while monitoring");
        let self_len = mix.lock().unwrap().get("self").map(|b| b.len()).unwrap_or(0);
        assert!(self_len > 0 && self_len <= 9600, "self queue {self_len}");
        monitor.store(false, Ordering::SeqCst);

        // Flush the tone's tail out of the denoiser/compressor state with DTX
        // still off (those frames are sent and discarded here) …
        cap.lock().unwrap().extend(std::iter::repeat_n(0i16, 24000));
        std::thread::sleep(Duration::from_millis(300));
        drain_count(&mut opus_rx);
        // … then DTX on + silence in → no packets. Then a tone → packets again.
        dtx.store(true, Ordering::SeqCst);
        bitrate.store(14_000, Ordering::SeqCst);
        cap.lock().unwrap().extend(std::iter::repeat_n(0i16, 48000));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(drain_count(&mut opus_rx), 0, "silent frames sent despite DTX");
        cap.lock().unwrap().extend(loud_tone(48000));
        std::thread::sleep(Duration::from_millis(400));
        assert!(drain_count(&mut opus_rx) >= 40, "tone not sent in low-bandwidth mode");

        // Not transmitting: input is consumed but nothing is encoded.
        *transmit.lock().unwrap() = None;
        cap.lock().unwrap().extend(loud_tone(48000));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(drain_count(&mut opus_rx), 0);
        assert!(cap.lock().unwrap().is_empty(), "capture buffer not drained while idle");

        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
    }

    /// The prefix in force when a frame is encoded travels with that frame.
    #[test]
    fn encode_loop_prepends_the_prefix_snapshotted_per_frame() {
        let cap: Buf = Arc::new(Mutex::new(VecDeque::new()));
        let in_rate = Arc::new(AtomicU32::new(OPUS_SR));
        let transmit = tx_on(b"\x01");
        let (opus_tx, mut opus_rx) = unbounded_channel::<Bytes>();
        let stop = flag(false);
        let (c2, r2, t2, s2) = (cap.clone(), in_rate.clone(), transmit.clone(), stop.clone());
        let t = std::thread::spawn(move || {
            encode_loop(
                c2, r2, t2, opus_tx,
                Arc::new(Mutex::new(DspConfig { gate: false, ..DspConfig::default() })),
                Arc::new(Mutex::new(HashMap::new())), flag(false), s2,
                Arc::new(AtomicU32::new(0)), flag(false),
            )
        });
        let mut frames: Vec<Bytes> = Vec::new();
        fn collect(rx: &mut UnboundedReceiver<Bytes>, frames: &mut Vec<Bytes>) {
            while let Ok(f) = rx.try_recv() {
                frames.push(f);
            }
        }

        cap.lock().unwrap().extend(loud_tone(24000));
        std::thread::sleep(Duration::from_millis(400));
        collect(&mut opus_rx, &mut frames);
        let first_phase = frames.len();
        assert!(first_phase >= 15, "expected ~25 frames, got {first_phase}");

        *transmit.lock().unwrap() = Some(Bytes::from_static(b"\x04abcd"));
        cap.lock().unwrap().extend(loud_tone(24000));
        std::thread::sleep(Duration::from_millis(400));
        collect(&mut opus_rx, &mut frames);
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        collect(&mut opus_rx, &mut frames);

        let mut seen_new = false;
        for f in &frames {
            if f.starts_with(b"\x04abcd") {
                assert!(f.len() > 5, "prefix-only frame");
                seen_new = true;
            } else {
                assert!(f.starts_with(b"\x01"), "frame without a known prefix: {:?}", &f[..f.len().min(6)]);
                assert!(f.len() > 1, "prefix-only frame");
                assert!(!seen_new, "old-prefix frame after the switch");
            }
        }
        assert!(seen_new, "no frame carried the new prefix");
    }

    /// A device switch publishes a new capture rate; the encoder must retune
    /// its resampler so 20 ms of input still becomes one 20 ms frame.
    #[test]
    fn encode_loop_follows_a_live_capture_rate_change() {
        let cap: Buf = Arc::new(Mutex::new(VecDeque::new()));
        let in_rate = Arc::new(AtomicU32::new(OPUS_SR));
        let (opus_tx, mut opus_rx) = unbounded_channel::<Bytes>();
        let stop = flag(false);
        let (c2, r2, s2) = (cap.clone(), in_rate.clone(), stop.clone());
        let t = std::thread::spawn(move || {
            encode_loop(
                c2, r2, tx_on(b""), opus_tx,
                Arc::new(Mutex::new(DspConfig { gate: false, ..DspConfig::default() })),
                Arc::new(Mutex::new(HashMap::new())), flag(false), s2,
                Arc::new(AtomicU32::new(0)), flag(false),
            )
        });
        // Switch to a 96 kHz device: 2 s of 96 kHz samples is still 1 s of audio.
        in_rate.store(96000, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
        cap.lock().unwrap().extend(loud_tone(96000));
        std::thread::sleep(Duration::from_millis(500));
        let n = drain_count(&mut opus_rx);
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        assert!((40..=52).contains(&n), "96 kHz input should yield ~50 frames, got {n}");
    }
}
