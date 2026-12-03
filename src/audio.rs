//! Tier 2 — Lumen Audio Engine (`Lumen.audio.*`).
//!
//! Backed directly by Sunrise's native audio capabilities:
//! 1. **Raw PCM Audio Streams** (`AudioClientHost::open_audio_stream` -> `AudioStreamRef`):
//!    - Play `.wav` files straight from a mod's sandboxed `ModArchive` (`Lumen.audio.play_wav`)
//!      with ZERO resource-pack setup required! Pure-Rust decoder supports 8/16/24/32-bit PCM
//!      and 32-bit IEEE float, auto-resampling into Sunrise's 8000–48000 Hz range and
//!      auto-downmixing stereo to mono when positioned in 3D.
//!    - Built-in **Procedural Audio Synthesizer** (`Lumen.audio.play_synth`) for horror & tech
//!      mods with zero external audio assets needed: `sine`, `square`, `saw`, `triangle`,
//!      `white_noise`, `pink_noise`, `static`, `drone`, `heartbeat`, `screech`, and `hum`
//!      (60 Hz fluorescent/machine hum), with frequency sweeps, looping, and 3D positioning.
//!    - Low-level **Custom PCM Streams** (`open_stream`, `push_pcm`, `set_stream_volume`,
//!      `set_stream_pos`, `stop_stream`).
//! 2. **Client-Local Sound Event Handles** (`ClientHost::play_local_sound` -> `SoundRef`):
//!    - Play vanilla or mod `sounds.json` events locally (UI or 3D positional, looping or
//!      delayed) with live handle control: `stop_sound`, `fade_sound`, `move_sound`,
//!      `set_sound_pitch`.
//! 3. **Global Sound Muffling / Tinnitus / Dread** (`ClientHost::muffle_sounds`):
//!    - Real OpenAL volume attenuation + 300 Hz low-pass filter fading over `ticks`, with
//!      per-sound-event `exempt` lists so horror whispers or alarms stay razor sharp.
//! 4. **Zero-Overhead Sound Interception & Distortion** (`Hooks::play_sound`):
//!    - Silence vanilla music (`mute_music`), mute any `SoundSource` category
//!      (`mute_category`), or add declarative `AudioRule`s matching sound IDs (exact or `*`
//!      wildcard) / categories to cancel, replace, pitch-shift, or volume-scale sounds directly
//!      on the client audio hook with zero script-VM overhead!

use std::collections::{HashMap, HashSet, VecDeque};
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use mod_api::{
    AudioStream, AudioStreamRef, AudioStreamState, ClientHost, PlaySoundEvent, SoundPlay,
    SoundRef, SoundSource, StreamPlacement, StreamSpec,
};

pub const AUDIO_STREAM_RATE_MIN: u32 = 8_000;
pub const AUDIO_STREAM_RATE_MAX: u32 = 48_000;
pub const MAX_STREAMS_PER_MOD: usize = 8;
pub const MAX_LOCAL_SOUNDS_PER_MOD: usize = 16;
pub const MAX_SYNTH_DURATION_MS: u32 = 30_000;
pub const MAX_RAW_PCM_PUSH_SAMPLES: usize = 48_000;
pub const MAX_MUFFLE_TICKS: u32 = 600;

use crate::vfs::ModArchive;

// ---------------------------------------------------------------------------
// SoundSource parsing
// ---------------------------------------------------------------------------

pub fn parse_sound_source(s: &str) -> SoundSource {
    match s.trim().to_ascii_lowercase().as_str() {
        "master" => SoundSource::Master,
        "music" => SoundSource::Music,
        "records" | "record" | "jukebox" => SoundSource::Records,
        "weather" => SoundSource::Weather,
        "blocks" | "block" => SoundSource::Blocks,
        "hostile" => SoundSource::Hostile,
        "neutral" => SoundSource::Neutral,
        "players" | "player" => SoundSource::Players,
        "ambient" => SoundSource::Ambient,
        "voice" => SoundSource::Voice,
        "ui" | "interface" => SoundSource::Ui,
        _ => SoundSource::Master,
    }
}

pub fn parse_sound_source_opt(s: &str) -> Option<SoundSource> {
    match s.trim().to_ascii_lowercase().as_str() {
        "master" => Some(SoundSource::Master),
        "music" => Some(SoundSource::Music),
        "records" | "record" | "jukebox" => Some(SoundSource::Records),
        "weather" => Some(SoundSource::Weather),
        "blocks" | "block" => Some(SoundSource::Blocks),
        "hostile" => Some(SoundSource::Hostile),
        "neutral" => Some(SoundSource::Neutral),
        "players" | "player" => Some(SoundSource::Players),
        "ambient" => Some(SoundSource::Ambient),
        "voice" => Some(SoundSource::Voice),
        "ui" | "interface" => Some(SoundSource::Ui),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Pure-Rust WAV Decoder (PCM 8/16/24/32 + IEEE Float 32)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct DecodedPcm {
    pub channels: u8,
    pub sample_rate: u32,
    pub samples: Vec<i16>,
}

/// Decode a RIFF/WAVE buffer into interleaved 16-bit signed PCM.
/// Automatically clamps/resamples into Sunrise's 8000..=48000 Hz range and
/// optionally downmixes to mono (required by OpenAL for 3D positioned streams).
pub fn decode_wav(bytes: &[u8], force_mono: bool) -> Result<DecodedPcm, String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid WAV header (expected RIFF/WAVE)".into());
    }

    let mut pos = 12usize;
    let mut audio_format: Option<u16> = None;
    let mut num_channels: u16 = 0;
    let mut sample_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;

        let end = pos.saturating_add(chunk_size).min(bytes.len());
        let payload = &bytes[pos..end];

        if chunk_id == b"fmt " && payload.len() >= 16 {
            audio_format = Some(u16::from_le_bytes([payload[0], payload[1]]));
            num_channels = u16::from_le_bytes([payload[2], payload[3]]);
            sample_rate =
                u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
            bits_per_sample = u16::from_le_bytes([payload[14], payload[15]]);
        } else if chunk_id == b"data" {
            data_slice = Some(payload);
        }

        // RIFF chunks are word-aligned (padded to even byte boundary)
        pos = end + (chunk_size & 1);
    }

    let fmt = audio_format.ok_or("WAV missing 'fmt ' chunk")?;
    let data = data_slice.ok_or("WAV missing 'data' chunk")?;
    if num_channels == 0 || sample_rate == 0 {
        return Err("WAV has zero channels or sample rate".into());
    }

    let mut raw: Vec<i16> = match (fmt, bits_per_sample) {
        // 8-bit unsigned PCM
        (1, 8) => data
            .iter()
            .map(|&b| ((b as i16 - 128) * 256).clamp(i16::MIN, i16::MAX))
            .collect(),
        // 16-bit signed PCM
        (1, 16) => data
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect(),
        // 24-bit signed PCM
        (1, 24) => data
            .chunks_exact(3)
            .map(|c| {
                let v = ((c[0] as i32) | ((c[1] as i32) << 8) | ((c[2] as i8 as i32) << 16)) >> 8;
                v.clamp(i16::MIN as i32, i16::MAX as i32) as i16
            })
            .collect(),
        // 32-bit signed PCM
        (1, 32) => data
            .chunks_exact(4)
            .map(|c| (i32::from_le_bytes([c[0], c[1], c[2], c[3]]) >> 16) as i16)
            .collect(),
        // 32-bit IEEE float
        (3, 32) => data
            .chunks_exact(4)
            .map(|c| {
                let f = f32::from_le_bytes([c[0], c[1], c[2], c[3]]).clamp(-1.0, 1.0);
                (f * 32767.0) as i16
            })
            .collect(),
        _ => {
            return Err(format!(
                "unsupported WAV format={} bits_per_sample={}",
                fmt, bits_per_sample
            ));
        }
    };

    // Normalize channel count to 1 or 2 (or force mono for 3D positional audio)
    let mut channels = num_channels as usize;
    if force_mono && channels > 1 {
        let mut mono = Vec::with_capacity(raw.len() / channels);
        for frame in raw.chunks_exact(channels) {
            let sum: i32 = frame.iter().map(|&s| s as i32).sum();
            mono.push((sum / channels as i32) as i16);
        }
        raw = mono;
        channels = 1;
    } else if channels > 2 {
        // Fold multi-channel WAV to stereo (L = even channels, R = odd channels)
        let mut stereo = Vec::with_capacity((raw.len() / channels) * 2);
        for frame in raw.chunks_exact(channels) {
            stereo.push(frame[0]);
            stereo.push(frame[1]);
        }
        raw = stereo;
        channels = 2;
    }

    // Clamp/resample into Sunrise's accepted 8000..=48000 Hz range if needed
    let target_rate = sample_rate.clamp(AUDIO_STREAM_RATE_MIN, AUDIO_STREAM_RATE_MAX);
    if target_rate != sample_rate {
        raw = resample_linear(&raw, channels, sample_rate, target_rate);
        sample_rate = target_rate;
    }

    Ok(DecodedPcm {
        channels: channels as u8,
        sample_rate,
        samples: raw,
    })
}

fn resample_linear(samples: &[i16], channels: usize, from_rate: u32, to_rate: u32) -> Vec<i16> {
    let in_frames = samples.len() / channels;
    if in_frames == 0 || from_rate == 0 || to_rate == 0 {
        return Vec::new();
    }
    let out_frames = ((in_frames as u64 * to_rate as u64) / from_rate as u64).max(1) as usize;
    let mut out = Vec::with_capacity(out_frames * channels);
    let ratio = from_rate as f64 / to_rate as f64;
    for i in 0..out_frames {
        let src_f = i as f64 * ratio;
        let idx0 = (src_f.floor() as usize).min(in_frames - 1);
        let idx1 = (idx0 + 1).min(in_frames - 1);
        let frac = (src_f - idx0 as f64) as f32;
        for ch in 0..channels {
            let a = samples[idx0 * channels + ch] as f32;
            let b = samples[idx1 * channels + ch] as f32;
            out.push((a + (b - a) * frac).clamp(i16::MIN as f32, i16::MAX as f32) as i16);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Procedural Horror & Tech Synthesizer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SynthKind {
    Sine,
    Square,
    Saw,
    Triangle,
    WhiteNoise,
    PinkNoise,
    Static,
    Drone,
    Heartbeat,
    Screech,
    Hum,
}

impl SynthKind {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sine" | "tone" => Some(Self::Sine),
            "square" | "beep" => Some(Self::Square),
            "saw" | "sawtooth" => Some(Self::Saw),
            "triangle" | "tri" => Some(Self::Triangle),
            "white" | "white_noise" | "noise" => Some(Self::WhiteNoise),
            "pink" | "pink_noise" => Some(Self::PinkNoise),
            "static" | "vhs" | "radio" | "glitch" => Some(Self::Static),
            "drone" | "horror_drone" | "sub" => Some(Self::Drone),
            "heartbeat" | "heart" | "pulse" => Some(Self::Heartbeat),
            "screech" | "shriek" | "jumpscare" => Some(Self::Screech),
            "hum" | "fluorescent" | "machine" | "turbine" => Some(Self::Hum),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SynthSpec {
    pub kind: SynthKind,
    pub frequency: f32,
    pub frequency_end: Option<f32>,
    pub duration_ms: u32,
    pub looping: bool,
    pub bpm: f32,
    pub sample_rate: u32,
    pub volume: f32,
    pub category: SoundSource,
    pub position: Option<[f64; 3]>,
    pub range: f32,
}

impl Default for SynthSpec {
    fn default() -> Self {
        Self {
            kind: SynthKind::Drone,
            frequency: 55.0,
            frequency_end: None,
            duration_ms: 2000,
            looping: false,
            bpm: 72.0,
            sample_rate: 22_050,
            volume: 0.7,
            category: SoundSource::Ambient,
            position: None,
            range: 24.0,
        }
    }
}

struct SynthState {
    spec: SynthSpec,
    frame_cursor: u64,
    total_frames: Option<u64>,
    phase1: f32,
    phase2: f32,
    phase3: f32,
    rng: u64,
    // Paul Kellet pink noise filter state
    b0: f32,
    b1: f32,
    b2: f32,
}

impl SynthState {
    fn new(spec: SynthSpec) -> Self {
        let rate = spec
            .sample_rate
            .clamp(AUDIO_STREAM_RATE_MIN, AUDIO_STREAM_RATE_MAX);
        let mut s = spec;
        s.sample_rate = rate;
        let total_frames = if s.looping {
            None
        } else {
            Some(((s.duration_ms.max(20) as u64) * (rate as u64)) / 1000)
        };
        Self {
            spec: s,
            frame_cursor: 0,
            total_frames,
            phase1: 0.0,
            phase2: 0.0,
            phase3: 0.0,
            rng: 0x9e37_79b9_7f4a_7c15,
            b0: 0.0,
            b1: 0.0,
            b2: 0.0,
        }
    }

    fn next_noise(&mut self) -> f32 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        let u = (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as u32;
        (u as f32 / ((1u32 << 24) as f32)) * 2.0 - 1.0
    }

    fn is_done(&self) -> bool {
        self.total_frames
            .is_some_and(|total| self.frame_cursor >= total)
    }

    /// Generate up to `max_frames` mono 16-bit PCM samples.
    fn generate(&mut self, max_frames: usize) -> Vec<i16> {
        let rem = match self.total_frames {
            Some(t) => t.saturating_sub(self.frame_cursor) as usize,
            None => max_frames,
        };
        let count = rem.min(max_frames);
        if count == 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(count);
        let sr = self.spec.sample_rate as f32;
        let f_start = self.spec.frequency.clamp(15.0, 12_000.0);
        let f_end = self
            .spec
            .frequency_end
            .unwrap_or(f_start)
            .clamp(15.0, 12_000.0);
        let total_f = self.total_frames.unwrap_or((sr * 4.0) as u64).max(1) as f32;

        for _ in 0..count {
            let t = self.frame_cursor as f32 / sr;
            let progress = (self.frame_cursor as f32 / total_f).clamp(0.0, 1.0);
            let freq = f_start + (f_end - f_start) * progress;

            // Smooth 15ms fade-in/out envelope for non-looping clips so there are never clicks
            let env = if let Some(total) = self.total_frames {
                let edge = ((sr * 0.015) as u64).max(1).min(total / 2);
                if self.frame_cursor < edge {
                    self.frame_cursor as f32 / edge as f32
                } else if self.frame_cursor > total.saturating_sub(edge) {
                    (total.saturating_sub(self.frame_cursor)) as f32 / edge as f32
                } else {
                    1.0
                }
            } else {
                1.0
            };

            let raw_sample: f32 = match self.spec.kind {
                SynthKind::Sine => {
                    self.phase1 = (self.phase1 + TAU * freq / sr) % TAU;
                    self.phase1.sin()
                }
                SynthKind::Square => {
                    self.phase1 = (self.phase1 + TAU * freq / sr) % TAU;
                    if self.phase1.sin() >= 0.0 { 0.65 } else { -0.65 }
                }
                SynthKind::Saw => {
                    self.phase1 = (self.phase1 + freq / sr) % 1.0;
                    (self.phase1 * 2.0 - 1.0) * 0.75
                }
                SynthKind::Triangle => {
                    self.phase1 = (self.phase1 + freq / sr) % 1.0;
                    let v = 4.0 * (self.phase1 - 0.5).abs() - 1.0;
                    v * 0.85
                }
                SynthKind::WhiteNoise => self.next_noise() * 0.6,
                SynthKind::PinkNoise => {
                    let w = self.next_noise();
                    self.b0 = 0.99765 * self.b0 + w * 0.0990460;
                    self.b1 = 0.96300 * self.b1 + w * 0.2965164;
                    self.b2 = 0.57000 * self.b2 + w * 1.0526913;
                    (self.b0 + self.b1 + self.b2 + w * 0.1848) * 0.18
                }
                SynthKind::Static => {
                    // VHS tape hiss + 60Hz hum + random crackle pops
                    let n = self.next_noise();
                    let pop = if n.abs() > 0.985 { n * 0.95 } else { 0.0 };
                    let hum = (TAU * 60.0 * t).sin() * 0.08;
                    (n * 0.28 + hum + pop).clamp(-1.0, 1.0)
                }
                SynthKind::Drone => {
                    // Three slightly detuned oscillators + slow horror LFO beating
                    let lfo = 0.65 + 0.35 * (TAU * 0.23 * t).sin();
                    self.phase1 = (self.phase1 + TAU * freq / sr) % TAU;
                    self.phase2 = (self.phase2 + TAU * (freq * 1.007) / sr) % TAU;
                    self.phase3 = (self.phase3 + TAU * (freq * 1.498) / sr) % TAU;
                    let sub = self.phase1.sin() * 0.50
                        + self.phase2.sin() * 0.35
                        + self.phase3.sin() * 0.15;
                    sub * lfo
                }
                SynthKind::Heartbeat => {
                    // Realistic lub-dub double thump at `bpm`
                    let period = 60.0 / self.spec.bpm.clamp(25.0, 220.0);
                    let beat_t = t % period;
                    let lub = if beat_t < 0.12 {
                        let e = (-beat_t * 28.0).exp();
                        (TAU * (58.0 - beat_t * 140.0).max(28.0) * beat_t).sin() * e
                    } else {
                        0.0
                    };
                    let dub_t = beat_t - 0.18;
                    let dub = if (0.0..0.11).contains(&dub_t) {
                        let e = (-dub_t * 34.0).exp();
                        (TAU * (48.0 - dub_t * 110.0).max(24.0) * dub_t).sin() * e * 0.72
                    } else {
                        0.0
                    };
                    (lub + dub).clamp(-1.0, 1.0)
                }
                SynthKind::Screech => {
                    // FM-modulated horror shriek + harsh soft clipping
                    let mod_sig = (TAU * (freq * 2.73) * t).sin() * 6.5;
                    self.phase1 = (self.phase1 + TAU * freq / sr) % TAU;
                    let fm = (self.phase1 + mod_sig).sin();
                    let grit = self.next_noise() * 0.22;
                    ((fm * 0.85 + grit) * 1.6).tanh()
                }
                SynthKind::Hum => {
                    // 60 Hz fluorescent / industrial machine hum with odd+even harmonics
                    let f = if f_start > 15.0 { freq } else { 60.0 };
                    self.phase1 = (self.phase1 + TAU * f / sr) % TAU;
                    let h1 = self.phase1.sin() * 0.55;
                    let h2 = (self.phase1 * 2.0).sin() * 0.28;
                    let h3 = (self.phase1 * 3.0).sin() * 0.12;
                    let buzz = self.next_noise() * 0.03;
                    h1 + h2 + h3 + buzz
                }
            };

            let sample = (raw_sample * env).clamp(-1.0, 1.0);
            out.push((sample * 32767.0) as i16);
            self.frame_cursor += 1;
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Sound Interception Rules (`Hooks::play_sound`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct AudioRule {
    pub id: String,
    pub mod_id: String,
    /// Exact sound ID or prefix wildcard (e.g. `"minecraft:music.*"` or `"*"`).
    pub match_sound: Option<String>,
    pub match_category: Option<SoundSource>,
    pub cancel: bool,
    pub replace_with: Option<String>,
    pub volume_mul: Option<f32>,
    pub pitch_mul: Option<f32>,
    pub volume_override: Option<f32>,
    pub pitch_override: Option<f32>,
}

fn matches_pattern(pattern: &str, value: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return value.starts_with(prefix);
    }
    if let Some(suffix) = pattern.strip_prefix('*') {
        return value.ends_with(suffix);
    }
    pattern == value
}

#[derive(Default)]
struct InterceptorState {
    muted_music_mods: HashSet<String>,
    muted_categories: HashMap<String, HashSet<SoundSource>>,
    rules: Vec<AudioRule>,
}

static INTERCEPTOR: LazyLock<Mutex<InterceptorState>> =
    LazyLock::new(|| Mutex::new(InterceptorState::default()));

pub fn set_mute_music(mod_id: &str, muted: bool) {
    if let Ok(mut st) = INTERCEPTOR.lock() {
        if muted {
            st.muted_music_mods.insert(mod_id.to_string());
        } else {
            st.muted_music_mods.remove(mod_id);
        }
    }
}

pub fn set_mute_category(mod_id: &str, category: SoundSource, muted: bool) {
    if let Ok(mut st) = INTERCEPTOR.lock() {
        let entry = st.muted_categories.entry(mod_id.to_string()).or_default();
        if muted {
            entry.insert(category);
        } else {
            entry.remove(&category);
        }
    }
}

pub fn add_rule(rule: AudioRule) {
    if let Ok(mut st) = INTERCEPTOR.lock() {
        st.rules
            .retain(|r| !(r.mod_id == rule.mod_id && r.id == rule.id));
        st.rules.push(rule);
    }
}

pub fn remove_rule(mod_id: &str, rule_id: &str) -> bool {
    if let Ok(mut st) = INTERCEPTOR.lock() {
        let before = st.rules.len();
        st.rules.retain(|r| !(r.mod_id == mod_id && r.id == rule_id));
        return st.rules.len() != before;
    }
    false
}

pub fn clear_mod_rules(mod_id: &str) {
    if let Ok(mut st) = INTERCEPTOR.lock() {
        st.muted_music_mods.remove(mod_id);
        st.muted_categories.remove(mod_id);
        st.rules.retain(|r| r.mod_id != mod_id);
    }
}

/// Apply active rules to a mutable `Option<SoundPlay>` (shared by `Hooks::play_sound` and tests).
pub fn apply_play_sound_rules(sound_opt: &mut Option<SoundPlay>) {
    let Ok(st) = INTERCEPTOR.lock() else {
        return;
    };
    if st.muted_music_mods.is_empty() && st.muted_categories.is_empty() && st.rules.is_empty() {
        return;
    }
    let Some(play) = sound_opt.as_mut() else {
        return;
    };

    if !st.muted_music_mods.is_empty() && play.source == SoundSource::Music {
        *sound_opt = None;
        return;
    }

    for cats in st.muted_categories.values() {
        if cats.contains(&play.source) {
            *sound_opt = None;
            return;
        }
    }

    for rule in &st.rules {
        if let Some(cat) = rule.match_category {
            if play.source != cat {
                continue;
            }
        }
        if let Some(pat) = &rule.match_sound {
            if !matches_pattern(pat, &play.identifier) {
                continue;
            }
        }
        if rule.cancel {
            *sound_opt = None;
            return;
        }
        if let Some(rep) = &rule.replace_with {
            play.identifier = rep.clone();
        }
        if let Some(v) = rule.volume_override {
            play.volume = v.max(0.0);
        } else if let Some(m) = rule.volume_mul {
            play.volume = (play.volume * m).max(0.0);
        }
        if let Some(p) = rule.pitch_override {
            play.pitch = p.max(0.01);
        } else if let Some(m) = rule.pitch_mul {
            play.pitch = (play.pitch * m).max(0.01);
        }
    }
}

/// Called directly from `Hooks::play_sound` on the client audio thread.
pub fn on_play_sound(event: &mut PlaySoundEvent<'_>) {
    apply_play_sound_rules(event.sound);
}

// ---------------------------------------------------------------------------
// Mod Archive Registry (for sandboxed `play_wav` lookups)
// ---------------------------------------------------------------------------

static MOD_ARCHIVES: LazyLock<Mutex<HashMap<String, Arc<ModArchive>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn register_mod_archive(mod_id: &str, archive: Arc<ModArchive>) {
    if let Ok(mut map) = MOD_ARCHIVES.lock() {
        map.insert(mod_id.to_string(), archive);
    }
}

pub fn clear_all_mod_state() {
    if let Ok(mut st) = INTERCEPTOR.lock() {
        st.muted_music_mods.clear();
        st.muted_categories.clear();
        st.rules.clear();
    }
    if let Ok(mut q) = COMMAND_QUEUE.lock() {
        q.push_back(AudioCommand::StopAllStreams);
    }
}

// ---------------------------------------------------------------------------
// Command Queue & Active Stream / Local Sound Manager
// ---------------------------------------------------------------------------

static NEXT_HANDLE_ID: AtomicU64 = AtomicU64::new(1);

fn alloc_handle_id() -> u64 {
    NEXT_HANDLE_ID.fetch_add(1, Ordering::Relaxed)
}

pub struct LocalSoundSpec {
    pub sound_id: String,
    pub source: SoundSource,
    pub volume: f32,
    pub pitch: f32,
    pub position: Option<[f64; 3]>,
    pub looping: bool,
    pub loop_delay: i32,
    pub delay_ticks: u32,
}

enum AudioCommand {
    OpenWav {
        handle_id: u64,
        mod_id: String,
        pcm: DecodedPcm,
        category: SoundSource,
        volume: f32,
        position: Option<[f64; 3]>,
        range: f32,
        looping: bool,
    },
    OpenSynth {
        handle_id: u64,
        mod_id: String,
        spec: SynthSpec,
    },
    OpenRawStream {
        handle_id: u64,
        mod_id: String,
        category: SoundSource,
        channels: u8,
        rate: u32,
        volume: f32,
        position: Option<[f64; 3]>,
        range: f32,
    },
    PushRawPcm {
        handle_id: u64,
        samples: Vec<i16>,
    },
    SetStreamVolume {
        handle_id: u64,
        volume: f32,
    },
    SetStreamPos {
        handle_id: u64,
        position: Option<[f64; 3]>,
    },
    StopStream {
        handle_id: u64,
    },
    StopModStreams {
        mod_id: String,
    },
    StopAllStreams,
    PlayLocal {
        handle_id: u64,
        mod_id: String,
        spec: LocalSoundSpec,
    },
    StopLocal {
        handle_id: u64,
    },
    FadeLocal {
        handle_id: u64,
        volume: f32,
        ticks: u32,
    },
    MoveLocal {
        handle_id: u64,
        position: [f64; 3],
    },
    SetLocalPitch {
        handle_id: u64,
        pitch: f32,
    },
    Muffle {
        amount: f32,
        lowpass: f32,
        ticks: u32,
        exempt: Vec<String>,
    },
}

enum StreamFeeder {
    PcmClip {
        samples: Vec<i16>,
        channels: usize,
        cursor: usize,
        looping: bool,
    },
    Synth(SynthState),
    Raw {
        pending: VecDeque<i16>,
        channels: usize,
    },
}

struct LumenPullStream(Arc<Mutex<StreamFeeder>>);

impl AudioStream for LumenPullStream {
    fn read(&mut self, pcm: &mut [i16]) -> usize {
        let Ok(mut feeder) = self.0.try_lock() else {
            // Avoid blocking the mixer worker; return brief silence on contention.
            return (pcm.len() / 2).clamp(1, 256);
        };
        match &mut *feeder {
            StreamFeeder::PcmClip {
                samples,
                channels,
                cursor,
                looping,
            } => {
                let ch = (*channels).max(1);
                let max_frames = pcm.len() / ch;
                if samples.is_empty() || max_frames == 0 {
                    return 0;
                }
                let mut written_frames = 0usize;
                while written_frames < max_frames {
                    if *cursor >= samples.len() {
                        if *looping {
                            *cursor = 0;
                        } else {
                            break;
                        }
                    }
                    let avail_frames = (samples.len() - *cursor) / ch;
                    if avail_frames == 0 {
                        if *looping {
                            *cursor = 0;
                            continue;
                        } else {
                            *cursor = samples.len();
                            break;
                        }
                    }
                    let take = (max_frames - written_frames).min(avail_frames);
                    let src = &samples[*cursor..*cursor + take * ch];
                    let dst = &mut pcm[written_frames * ch..(written_frames + take) * ch];
                    dst.copy_from_slice(src);
                    *cursor += take * ch;
                    written_frames += take;
                }
                written_frames
            }
            StreamFeeder::Synth(synth) => {
                if synth.is_done() || pcm.is_empty() {
                    return 0;
                }
                let generated = synth.generate(pcm.len());
                let n = generated.len().min(pcm.len());
                pcm[..n].copy_from_slice(&generated[..n]);
                n
            }
            StreamFeeder::Raw { pending, channels } => {
                let ch = (*channels).max(1);
                let max_frames = pcm.len() / ch;
                if max_frames == 0 {
                    return 0;
                }
                let avail_frames = pending.len() / ch;
                if avail_frames == 0 {
                    // Temporary silence while waiting for script to push more PCM.
                    return max_frames.min(256).max(1);
                }
                let take = max_frames.min(avail_frames);
                for sample in &mut pcm[..take * ch] {
                    *sample = pending.pop_front().unwrap_or(0);
                }
                take
            }
        }
    }
}

struct ActiveStream {
    mod_id: String,
    handle: AudioStreamRef,
    rate: u32,
    feeder: Arc<Mutex<StreamFeeder>>,
}

struct ActiveLocalSound {
    mod_id: String,
    handle: SoundRef,
}

static COMMAND_QUEUE: LazyLock<Mutex<VecDeque<AudioCommand>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
static ACTIVE_STREAMS: LazyLock<Mutex<HashMap<u64, ActiveStream>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static ACTIVE_LOCAL: LazyLock<Mutex<HashMap<u64, ActiveLocalSound>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn enqueue(cmd: AudioCommand) {
    if let Ok(mut q) = COMMAND_QUEUE.lock() {
        q.push_back(cmd);
    }
}

/// Play a `.wav` file directly from the calling mod's sandboxed `ModArchive`.
#[allow(clippy::too_many_arguments)]
pub fn play_wav(
    mod_id: &str,
    asset_path: &str,
    category: SoundSource,
    volume: f32,
    position: Option<[f64; 3]>,
    range: f32,
    looping: bool,
) -> Result<u64, String> {
    let clean = asset_path.trim().trim_start_matches("./").trim_start_matches('/');
    let bytes = {
        let map = MOD_ARCHIVES.lock().map_err(|e| e.to_string())?;
        let archive = map
            .get(mod_id)
            .ok_or_else(|| format!("mod archive not registered for '{}'", mod_id))?;
        archive
            .get(clean)
            .or_else(|| archive.get(&format!("assets/{}", clean)))
            .or_else(|| archive.get(&format!("assets/sounds/{}", clean)))
            .map(|b| b.to_vec())
            .ok_or_else(|| format!("WAV file '{}' not found in mod '{}'", clean, mod_id))?
    };

    let force_mono = position.is_some();
    let pcm = decode_wav(&bytes, force_mono)?;
    let handle_id = alloc_handle_id();
    enqueue(AudioCommand::OpenWav {
        handle_id,
        mod_id: mod_id.to_string(),
        pcm,
        category,
        volume: volume.clamp(0.0, 1.0),
        position,
        range: range.max(1.0),
        looping,
    });
    Ok(handle_id)
}

/// Start a procedural horror/tech synthesizer stream.
pub fn play_synth(mod_id: &str, mut spec: SynthSpec) -> u64 {
    spec.volume = if spec.volume.is_finite() {
        spec.volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    spec.duration_ms = spec.duration_ms.min(MAX_SYNTH_DURATION_MS);
    spec.range = if spec.range.is_finite() {
        spec.range.clamp(1.0, 128.0)
    } else {
        16.0
    };
    let handle_id = alloc_handle_id();
    enqueue(AudioCommand::OpenSynth {
        handle_id,
        mod_id: mod_id.to_string(),
        spec,
    });
    handle_id
}

/// Open a low-level raw PCM stream that scripts push `i16` samples into.
#[allow(clippy::too_many_arguments)]
pub fn open_raw_stream(
    mod_id: &str,
    category: SoundSource,
    channels: u8,
    rate: u32,
    volume: f32,
    position: Option<[f64; 3]>,
    range: f32,
    _prebuffer_ms: u32,
) -> u64 {
    let handle_id = alloc_handle_id();
    let ch = if position.is_some() {
        1
    } else {
        channels.clamp(1, 2)
    };
    enqueue(AudioCommand::OpenRawStream {
        handle_id,
        mod_id: mod_id.to_string(),
        category,
        channels: ch,
        rate: rate.clamp(AUDIO_STREAM_RATE_MIN, AUDIO_STREAM_RATE_MAX),
        volume: volume.clamp(0.0, 1.0),
        position,
        range: range.max(1.0),
    });
    handle_id
}

pub fn push_raw_pcm(handle_id: u64, mut samples: Vec<i16>) {
    if samples.len() > MAX_RAW_PCM_PUSH_SAMPLES {
        samples.truncate(MAX_RAW_PCM_PUSH_SAMPLES);
    }
    enqueue(AudioCommand::PushRawPcm { handle_id, samples });
}

pub fn set_stream_volume(handle_id: u64, volume: f32) {
    enqueue(AudioCommand::SetStreamVolume {
        handle_id,
        volume: volume.clamp(0.0, 1.0),
    });
}

pub fn set_stream_pos(handle_id: u64, position: Option<[f64; 3]>) {
    enqueue(AudioCommand::SetStreamPos {
        handle_id,
        position,
    });
}

pub fn stop_stream(handle_id: u64) {
    enqueue(AudioCommand::StopStream { handle_id });
}

pub fn stop_mod_streams(mod_id: &str) {
    enqueue(AudioCommand::StopModStreams {
        mod_id: mod_id.to_string(),
    });
}

pub fn play_local_sound(mod_id: &str, mut spec: LocalSoundSpec) -> u64 {
    spec.volume = if spec.volume.is_finite() {
        spec.volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    spec.pitch = if spec.pitch.is_finite() {
        spec.pitch.clamp(0.25, 4.0)
    } else {
        1.0
    };
    let handle_id = alloc_handle_id();
    enqueue(AudioCommand::PlayLocal {
        handle_id,
        mod_id: mod_id.to_string(),
        spec,
    });
    handle_id
}

pub fn stop_local_sound(handle_id: u64) {
    enqueue(AudioCommand::StopLocal { handle_id });
}

pub fn fade_local_sound(handle_id: u64, volume: f32, ticks: u32) {
    enqueue(AudioCommand::FadeLocal {
        handle_id,
        volume: volume.clamp(0.0, 1.0),
        ticks,
    });
}

pub fn move_local_sound(handle_id: u64, position: [f64; 3]) {
    enqueue(AudioCommand::MoveLocal {
        handle_id,
        position,
    });
}

pub fn set_local_sound_pitch(handle_id: u64, pitch: f32) {
    let safe_pitch = if pitch.is_finite() {
        pitch.clamp(0.25, 4.0)
    } else {
        1.0
    };
    enqueue(AudioCommand::SetLocalPitch {
        handle_id,
        pitch: safe_pitch,
    });
}

pub fn muffle_sounds(amount: f32, lowpass: f32, ticks: u32, exempt: Vec<String>) {
    let a = if amount.is_finite() {
        amount.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let lp = if lowpass.is_finite() {
        lowpass.clamp(0.0, 1.0)
    } else {
        0.0
    };
    enqueue(AudioCommand::Muffle {
        amount: a,
        lowpass: lp,
        ticks: ticks.min(MAX_MUFFLE_TICKS),
        exempt,
    });
}

/// Emergency stop all Lumen audio streams, local sounds, rules, and muffling (`/lumen panic`).
pub fn panic_stop_all() {
    clear_all_mod_state();
    enqueue(AudioCommand::StopAllStreams);
    unmuffle_sounds();
}

pub fn unmuffle_sounds() {
    enqueue(AudioCommand::Muffle {
        amount: 0.0,
        lowpass: 0.0,
        ticks: 0,
        exempt: Vec::new(),
    });
}

/// Drain pending audio commands and pump PCM chunks into active Sunrise `AudioStreamRef`s.
/// Called every client tick from `Hooks::client_tick_post`.
pub fn tick_client(host: &mut dyn ClientHost) {
    let cmds: Vec<AudioCommand> = COMMAND_QUEUE
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default();

    let Ok(mut streams) = ACTIVE_STREAMS.lock() else {
        return;
    };
    let Ok(mut locals) = ACTIVE_LOCAL.lock() else {
        return;
    };

    for cmd in cmds {
        match cmd {
            AudioCommand::OpenWav {
                handle_id,
                mod_id,
                pcm,
                category,
                volume,
                position,
                range,
                looping,
            } => {
                if streams.values().filter(|s| s.mod_id == mod_id).count() >= MAX_STREAMS_PER_MOD {
                    continue;
                }
                let placement = position
                    .map(StreamPlacement::At)
                    .unwrap_or(StreamPlacement::Flat);
                let spec = StreamSpec::new(category, pcm.channels, pcm.sample_rate)
                    .with_placement(placement)
                    .with_range(range.clamp(1.0, 128.0))
                    .with_volume(volume.clamp(0.0, 1.0));
                let feeder = Arc::new(Mutex::new(StreamFeeder::PcmClip {
                    samples: pcm.samples,
                    channels: pcm.channels as usize,
                    cursor: 0,
                    looping,
                }));
                if let Ok(handle) =
                    host.open_audio_stream(&spec, Box::new(LumenPullStream(Arc::clone(&feeder))))
                {
                    streams.insert(
                        handle_id,
                        ActiveStream {
                            mod_id,
                            handle,
                            rate: pcm.sample_rate,
                            feeder,
                        },
                    );
                }
            }
            AudioCommand::OpenSynth {
                handle_id,
                mod_id,
                spec,
            } => {
                if streams.values().filter(|s| s.mod_id == mod_id).count() >= MAX_STREAMS_PER_MOD {
                    continue;
                }
                let rate = spec
                    .sample_rate
                    .clamp(AUDIO_STREAM_RATE_MIN, AUDIO_STREAM_RATE_MAX);
                let placement = spec
                    .position
                    .map(StreamPlacement::At)
                    .unwrap_or(StreamPlacement::Flat);
                let stream_spec = StreamSpec::new(spec.category, 1, rate)
                    .with_placement(placement)
                    .with_range(spec.range.max(1.0))
                    .with_volume(spec.volume.clamp(0.0, 1.0));
                let feeder = Arc::new(Mutex::new(StreamFeeder::Synth(SynthState::new(spec))));
                if let Ok(handle) = host.open_audio_stream(
                    &stream_spec,
                    Box::new(LumenPullStream(Arc::clone(&feeder))),
                ) {
                    streams.insert(
                        handle_id,
                        ActiveStream {
                            mod_id,
                            handle,
                            rate,
                            feeder,
                        },
                    );
                }
            }
            AudioCommand::OpenRawStream {
                handle_id,
                mod_id,
                category,
                channels,
                rate,
                volume,
                position,
                range,
            } => {
                if streams.values().filter(|s| s.mod_id == mod_id).count() >= MAX_STREAMS_PER_MOD {
                    continue;
                }
                let placement = position
                    .map(StreamPlacement::At)
                    .unwrap_or(StreamPlacement::Flat);
                let spec = StreamSpec::new(category, channels, rate)
                    .with_placement(placement)
                    .with_range(range.clamp(1.0, 128.0))
                    .with_volume(volume.clamp(0.0, 1.0));
                let feeder = Arc::new(Mutex::new(StreamFeeder::Raw {
                    pending: VecDeque::new(),
                    channels: channels as usize,
                }));
                if let Ok(handle) =
                    host.open_audio_stream(&spec, Box::new(LumenPullStream(Arc::clone(&feeder))))
                {
                    streams.insert(
                        handle_id,
                        ActiveStream {
                            mod_id,
                            handle,
                            rate,
                            feeder,
                        },
                    );
                }
            }
            AudioCommand::PushRawPcm { handle_id, samples } => {
                if let Some(st) = streams.get(&handle_id) {
                    if let Ok(mut feeder) = st.feeder.lock() {
                        if let StreamFeeder::Raw { pending, .. } = &mut *feeder {
                            // Cap queued backlog at ~2 seconds to bound memory
                            let cap = (st.rate as usize) * 4;
                            if pending.len() + samples.len() <= cap {
                                pending.extend(samples);
                            }
                        }
                    }
                }
            }
            AudioCommand::SetStreamVolume { handle_id, volume } => {
                if let Some(st) = streams.get(&handle_id) {
                    let _ = st.handle.set_volume(volume);
                }
            }
            AudioCommand::SetStreamPos {
                handle_id,
                position,
            } => {
                if let Some(st) = streams.get(&handle_id) {
                    match position {
                        Some(pos) => {
                            let _ = st.handle.set_position(pos);
                        }
                        None => {
                            let _ = st.handle.set_flat();
                        }
                    }
                }
            }
            AudioCommand::StopStream { handle_id } => {
                if let Some(st) = streams.remove(&handle_id) {
                    st.handle.stop();
                }
            }
            AudioCommand::StopModStreams { mod_id } => {
                let to_stop: Vec<u64> = streams
                    .iter()
                    .filter(|(_, s)| s.mod_id == mod_id)
                    .map(|(&id, _)| id)
                    .collect();
                for id in to_stop {
                    if let Some(s) = streams.remove(&id) {
                        s.handle.stop();
                    }
                }
                let local_stop: Vec<u64> = locals
                    .iter()
                    .filter(|(_, s)| s.mod_id == mod_id)
                    .map(|(&id, _)| id)
                    .collect();
                for id in local_stop {
                    if let Some(s) = locals.remove(&id) {
                        let _ = s.handle.stop(host);
                    }
                }
            }
            AudioCommand::StopAllStreams => {
                for (_, s) in streams.drain() {
                    s.handle.stop();
                }
                for (_, s) in locals.drain() {
                    let _ = s.handle.stop(host);
                }
            }
            AudioCommand::PlayLocal {
                handle_id,
                mod_id,
                spec,
            } => {
                if locals.values().filter(|s| s.mod_id == mod_id).count()
                    >= MAX_LOCAL_SOUNDS_PER_MOD
                {
                    continue;
                }
                let mut play = match spec.position {
                    Some(pos) => SoundPlay::at(&spec.sound_id, spec.source, pos),
                    None => {
                        let mut p = SoundPlay::ui(&spec.sound_id);
                        p.source = spec.source;
                        p
                    }
                };
                play = play.with_volume(spec.volume).with_pitch(spec.pitch);
                if spec.looping {
                    play = play.looping(spec.loop_delay.max(0));
                }
                if let Some(handle) = host.play_local_sound(&play, spec.delay_ticks.min(1200)) {
                    locals.insert(handle_id, ActiveLocalSound { mod_id, handle });
                }
            }
            AudioCommand::StopLocal { handle_id } => {
                if let Some(s) = locals.remove(&handle_id) {
                    let _ = s.handle.stop(host);
                }
            }
            AudioCommand::FadeLocal {
                handle_id,
                volume,
                ticks,
            } => {
                if let Some(s) = locals.get(&handle_id) {
                    let _ = s.handle.fade(host, volume, ticks);
                }
            }
            AudioCommand::MoveLocal {
                handle_id,
                position,
            } => {
                if let Some(s) = locals.get(&handle_id) {
                    let _ = s.handle.move_to(host, position);
                }
            }
            AudioCommand::SetLocalPitch { handle_id, pitch } => {
                if let Some(s) = locals.get(&handle_id) {
                    let _ = s.handle.set_pitch(host, pitch);
                }
            }
            AudioCommand::Muffle {
                amount,
                lowpass,
                ticks,
                exempt,
            } => {
                let refs: Vec<&str> = exempt.iter().take(64).map(String::as_str).collect();
                let _ = host.muffle_sounds(amount, lowpass, ticks, &refs);
            }
        }
    }

    // Reap streams that Sunrise's pull worker has finished or stopped.
    let finished: Vec<u64> = streams
        .iter()
        .filter(|(_, st)| st.handle.state() == AudioStreamState::Stopped)
        .map(|(&id, _)| id)
        .collect();
    for id in finished {
        if let Some(st) = streams.remove(&id) {
            st.handle.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_wav_16bit(channels: u16, sample_rate: u32, samples: &[i16]) -> Vec<u8> {
        let data_bytes = (samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_bytes as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&(sample_rate * channels as u32 * 2).to_le_bytes());
        out.extend_from_slice(&(channels * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        for &s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn decodes_wav_downmixes_stereo_for_3d_and_resamples_out_of_range() {
        // Stereo 96 kHz WAV (above Sunrise's 48 kHz cap)
        let samples = vec![10_000i16, 20_000, -10_000, -20_000, 4_000, 8_000, 0, 0];
        let wav = build_wav_16bit(2, 96_000, &samples);

        let decoded_flat = decode_wav(&wav, false).expect("decode flat stereo");
        assert_eq!(decoded_flat.channels, 2);
        assert_eq!(decoded_flat.sample_rate, 48_000);
        assert!(!decoded_flat.samples.is_empty());

        let decoded_3d = decode_wav(&wav, true).expect("decode 3d mono");
        assert_eq!(decoded_3d.channels, 1);
        assert_eq!(decoded_3d.sample_rate, 48_000);
        // First mono sample should be average of (10000, 20000) = 15000
        assert_eq!(decoded_3d.samples[0], 15_000);
    }

    #[test]
    fn procedural_horror_and_tech_synths_generate_audible_pcm() {
        for kind in [
            SynthKind::Sine,
            SynthKind::Square,
            SynthKind::Saw,
            SynthKind::Triangle,
            SynthKind::WhiteNoise,
            SynthKind::PinkNoise,
            SynthKind::Static,
            SynthKind::Drone,
            SynthKind::Heartbeat,
            SynthKind::Screech,
            SynthKind::Hum,
        ] {
            let mut st = SynthState::new(SynthSpec {
                kind,
                frequency: 65.0,
                frequency_end: Some(180.0),
                duration_ms: 400,
                looping: false,
                bpm: 90.0,
                sample_rate: 22_050,
                volume: 0.8,
                ..Default::default()
            });
            let pcm = st.generate(4096);
            assert!(!pcm.is_empty(), "synth {:?} produced empty pcm", kind);
            let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            assert!(peak > 500, "synth {:?} was nearly silent (peak={})", kind, peak);
        }
    }

    #[test]
    fn play_sound_interceptor_mutes_music_distorts_and_replaces_sounds() {
        let mod_id = "test_horror_audio";
        clear_mod_rules(mod_id);

        // 1. Mute vanilla music
        set_mute_music(mod_id, true);
        let mut music = Some(SoundPlay::at("minecraft:music.game", SoundSource::Music, [0.0; 3]));
        apply_play_sound_rules(&mut music);
        assert!(music.is_none(), "music should be silenced");

        // 2. Wildcard rule: pitch-shift and replace sheep sounds with eerie cave ambience
        add_rule(AudioRule {
            id: "corrupt_sheep".into(),
            mod_id: mod_id.into(),
            match_sound: Some("minecraft:entity.sheep.*".into()),
            match_category: None,
            cancel: false,
            replace_with: Some("minecraft:ambient.cave".into()),
            volume_mul: Some(1.5),
            pitch_mul: Some(0.5),
            volume_override: None,
            pitch_override: None,
        });
        let mut sheep = Some(
            SoundPlay::at("minecraft:entity.sheep.ambient", SoundSource::Neutral, [1.0, 64.0, 1.0])
                .with_volume(1.0)
                .with_pitch(1.0),
        );
        apply_play_sound_rules(&mut sheep);
        let out = sheep.expect("sheep sound should be replaced, not cancelled");
        assert_eq!(out.identifier, "minecraft:ambient.cave");
        assert!((out.volume - 1.5).abs() < 1e-4);
        assert!((out.pitch - 0.5).abs() < 1e-4);

        // 3. Clearing mod rules restores vanilla audio cleanly
        clear_mod_rules(mod_id);
        let mut music2 = Some(SoundPlay::at("minecraft:music.game", SoundSource::Music, [0.0; 3]));
        apply_play_sound_rules(&mut music2);
        assert!(music2.is_some());
    }
}
