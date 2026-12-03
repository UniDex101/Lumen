//! Tier 2 — Atmosphere, Fog, Camera Shake, HUD/Jumpscare Overlays, Boss Bars & Rich Text.
//!
//! Wires directly into Sunrise's native client & server hooks:
//! - `Hooks::compute_fog_color` + `Hooks::render_fog` (`Lumen.atmosphere.set_fog` / `reset_fog`)
//! - `Hooks::camera_shake` (`Lumen.camera.shake` / `stop_shake`)
//! - `Hooks::gui_layer_pre` + `Hooks::gui_layer_post` (`Lumen.hud.*` — rects, gradients,
//!   text, sprites/jumpscares, horror vignette, VHS scanlines, glitch static bars, screen
//!   flashes, and hiding vanilla HUD layers like `minecraft:hotbar` or `minecraft:crosshair`)
//! - `BossBarsServerHost` (`Lumen.boss_bar.*` — colored/notched bars with darken-screen & world fog)
//! - Rich styled `Text` construction (colors, hex `#RRGGBB`, bold, italic, underlined,
//!   strikethrough, and `obfuscated` `§k` glitch text).

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use mod_api::client::fog::{FogData, FogType};
use mod_api::text::TextStyle;
use mod_api::{
    BossBarColor, BossBarOverlay, BossBarRef, ComputeFogColorEvent, DrawContext,
    GuiLayerPostEvent, GuiLayerPreEvent, ParticleKey, PlayerRef, Registrar, RenderFogEvent,
    RenderViewTransformEvent, ServerHost, Text,
};

// ---------------------------------------------------------------------------
// Pre-resolved Common Particle Keys (`Registrar::particle_key`)
// ---------------------------------------------------------------------------

const COMMON_PARTICLES: &[&str] = &[
    "minecraft:smoke",
    "minecraft:large_smoke",
    "minecraft:campfire_cosy_smoke",
    "minecraft:campfire_signal_smoke",
    "minecraft:portal",
    "minecraft:reverse_portal",
    "minecraft:soul",
    "minecraft:soul_fire_flame",
    "minecraft:flame",
    "minecraft:small_flame",
    "minecraft:ash",
    "minecraft:white_ash",
    "minecraft:crimson_spore",
    "minecraft:warped_spore",
    "minecraft:squid_ink",
    "minecraft:glow_squid_ink",
    "minecraft:sculk_soul",
    "minecraft:sculk_charge_pop",
    "minecraft:poof",
    "minecraft:crit",
    "minecraft:enchanted_hit",
    "minecraft:angry_villager",
    "minecraft:dust",
    "minecraft:end_rod",
    "minecraft:witch",
    "minecraft:explosion",
    "minecraft:explosion_emitter",
    "minecraft:sonic_boom",
    "minecraft:mycelium",
    "minecraft:electric_spark",
    "minecraft:heart",
    "minecraft:damage_indicator",
    "minecraft:rain",
    "minecraft:snowflake",
    "minecraft:lava",
    "minecraft:dripping_lava",
    "minecraft:dripping_water",
];

static PARTICLE_KEYS: LazyLock<Mutex<HashMap<String, ParticleKey>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn register_common_particles(reg: &mut dyn Registrar) {
    if let Ok(mut map) = PARTICLE_KEYS.lock() {
        for &id in COMMON_PARTICLES {
            let key = reg.particle_key(id);
            map.insert(id.to_string(), key);
            if let Some(short) = id.strip_prefix("minecraft:") {
                map.insert(short.to_string(), key);
            }
        }
    }
}

pub fn get_particle_key(id: &str) -> Option<ParticleKey> {
    let clean = id.trim().to_ascii_lowercase();
    PARTICLE_KEYS.lock().ok()?.get(&clean).copied()
}

// ---------------------------------------------------------------------------
// Rich Text Builder (colors, bold, italic, underlined, strikethrough, obfuscated)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct RichTextSpec {
    pub text: String,
    pub color: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underlined: Option<bool>,
    pub strikethrough: Option<bool>,
    pub obfuscated: Option<bool>,
}

pub fn build_styled_text(spec: &RichTextSpec) -> Text {
    let mut style = TextStyle::default();
    style.color = spec.color.clone();
    style.bold = spec.bold;
    style.italic = spec.italic;
    style.underlined = spec.underlined;
    style.strikethrough = spec.strikethrough;
    style.obfuscated = spec.obfuscated;
    Text::literal(&spec.text).with_style(style)
}

pub fn build_compound_text(parts: &[RichTextSpec]) -> Text {
    let mut iter = parts.iter();
    let Some(first) = iter.next() else {
        return Text::literal("");
    };
    let mut root = build_styled_text(first);
    for p in iter {
        root = root.append(build_styled_text(p));
    }
    root
}

// ---------------------------------------------------------------------------
// Fog Override (`Hooks::compute_fog_color` + `Hooks::render_fog`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct FogOverride {
    pub rgb: Option<[f32; 3]>,
    pub start: Option<f32>,
    pub end: Option<f32>,
    pub sky_end: Option<f32>,
    pub cloud_end: Option<f32>,
    /// Optional filter: `"atmospheric"`, `"water"`, `"lava"`, `"powder_snow"`, or `None` for atmospheric.
    pub fog_type: Option<String>,
}

impl FogOverride {
    fn matches_type(&self, ft: FogType) -> bool {
        match self.fog_type.as_deref().map(str::to_ascii_lowercase).as_deref() {
            None | Some("atmospheric") | Some("air") => ft == FogType::Atmospheric,
            Some("all") | Some("*") => true,
            Some("water") => ft == FogType::Water,
            Some("lava") => ft == FogType::Lava,
            Some("powder_snow") | Some("snow") => ft == FogType::PowderSnow,
            _ => ft == FogType::Atmospheric,
        }
    }
}

static FOG_BY_MOD: LazyLock<Mutex<HashMap<String, FogOverride>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn set_fog(mod_id: &str, fog: FogOverride) {
    if let Ok(mut map) = FOG_BY_MOD.lock() {
        map.insert(mod_id.to_string(), fog);
    }
}

pub fn reset_fog(mod_id: &str) {
    if let Ok(mut map) = FOG_BY_MOD.lock() {
        map.remove(mod_id);
    }
}

pub fn apply_fog_color(fog_type: FogType, rgb: &mut [f32; 3]) {
    let Ok(map) = FOG_BY_MOD.lock() else { return };
    for fog in map.values() {
        if fog.matches_type(fog_type) {
            if let Some([r, g, b]) = fog.rgb {
                if r.is_finite() && g.is_finite() && b.is_finite() {
                    rgb[0] = r.clamp(0.0, 1.0);
                    rgb[1] = g.clamp(0.0, 1.0);
                    rgb[2] = b.clamp(0.0, 1.0);
                }
            }
        }
    }
}

pub fn apply_render_fog(fog_type: FogType, data: &mut FogData) {
    let Ok(map) = FOG_BY_MOD.lock() else { return };
    for fog in map.values() {
        if !fog.matches_type(fog_type) {
            continue;
        }
        if let Some([r, g, b]) = fog.rgb {
            if r.is_finite() && g.is_finite() && b.is_finite() {
                data.color[0] = r.clamp(0.0, 1.0);
                data.color[1] = g.clamp(0.0, 1.0);
                data.color[2] = b.clamp(0.0, 1.0);
            }
        }
        if let Some(s) = fog.start {
            if s.is_finite() {
                let s = s.clamp(0.0, 1024.0);
                data.environmental_start = s;
                data.render_distance_start = s;
            }
        }
        if let Some(e) = fog.end {
            if e.is_finite() {
                let min_end = data.environmental_start + 0.5;
                let clamped = e.clamp(min_end, 1024.0);
                data.environmental_end = clamped;
                data.render_distance_end = clamped.max(data.render_distance_start + 0.5);
            }
        }
        if let Some(se) = fog.sky_end {
            if se.is_finite() && se >= 0.0 {
                data.sky_end = se.clamp(0.0, 1024.0);
            }
        }
        if let Some(ce) = fog.cloud_end {
            if ce.is_finite() && ce >= 0.0 {
                data.cloud_end = ce.clamp(0.0, 1024.0);
            }
        }
    }
}

pub fn on_compute_fog_color(event: &mut ComputeFogColorEvent<'_>) {
    apply_fog_color(event.fog_type, event.rgb);
}

pub fn on_render_fog(event: &mut RenderFogEvent<'_>) {
    apply_render_fog(event.fog_type, event.fog);
}

// ---------------------------------------------------------------------------
// Camera Shake (`Hooks::camera_shake`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ShakeInstance {
    pub mod_id: String,
    pub intensity: f32,
    pub remaining_ticks: u32,
    pub total_ticks: u32,
    pub pitch_scale: f32,
    pub yaw_scale: f32,
    pub roll_scale: f32,
    pub offset_scale: f32,
    pub frequency: f32,
}

#[derive(Default)]
struct ShakeState {
    shakes: Vec<ShakeInstance>,
    clock_ticks: u64,
}

static SHAKE_STATE: LazyLock<Mutex<ShakeState>> =
    LazyLock::new(|| Mutex::new(ShakeState::default()));

pub const MAX_HUD_OVERLAYS_PER_MOD: usize = 32;
pub const MAX_SHAKE_INTENSITY: f32 = 2.0;
pub const MAX_SHAKE_TICKS: u32 = 200;
pub const MAX_SHAKES_PER_MOD: usize = 8;

pub fn trigger_shake(mut inst: ShakeInstance) {
    if !inst.intensity.is_finite() || !inst.frequency.is_finite() {
        return;
    }
    inst.intensity = inst.intensity.clamp(0.0, MAX_SHAKE_INTENSITY);
    inst.remaining_ticks = inst.remaining_ticks.min(MAX_SHAKE_TICKS);
    inst.total_ticks = inst.total_ticks.min(MAX_SHAKE_TICKS);
    inst.frequency = inst.frequency.clamp(0.1, 20.0);
    if !inst.pitch_scale.is_finite() {
        inst.pitch_scale = 0.0;
    }
    if !inst.yaw_scale.is_finite() {
        inst.yaw_scale = 0.0;
    }
    if !inst.roll_scale.is_finite() {
        inst.roll_scale = 0.0;
    }
    if !inst.offset_scale.is_finite() {
        inst.offset_scale = 0.0;
    }
    inst.pitch_scale = inst.pitch_scale.clamp(-10.0, 10.0);
    inst.yaw_scale = inst.yaw_scale.clamp(-10.0, 10.0);
    inst.roll_scale = inst.roll_scale.clamp(-10.0, 10.0);
    inst.offset_scale = inst.offset_scale.clamp(-1.0, 1.0);
    if let Ok(mut st) = SHAKE_STATE.lock() {
        let count = st.shakes.iter().filter(|s| s.mod_id == inst.mod_id).count();
        if count < MAX_SHAKES_PER_MOD {
            st.shakes.push(inst);
        }
    }
}

pub fn stop_shake(mod_id: &str) {
    if let Ok(mut st) = SHAKE_STATE.lock() {
        st.shakes.retain(|s| s.mod_id != mod_id);
    }
}

pub fn tick_client() {
    if let Ok(mut st) = SHAKE_STATE.lock() {
        st.clock_ticks = st.clock_ticks.wrapping_add(1);
        for s in &mut st.shakes {
            s.remaining_ticks = s.remaining_ticks.saturating_sub(1);
        }
        st.shakes.retain(|s| s.remaining_ticks > 0);
    }
    if let Ok(mut hud) = HUD_STATE.lock() {
        hud.frame_ticks = hud.frame_ticks.wrapping_add(1);
        for ov in hud.overlays.values_mut() {
            if let Some(ttl) = &mut ov.ttl_ticks {
                *ttl = ttl.saturating_sub(1);
            }
        }
        hud.overlays.retain(|_, ov| ov.ttl_ticks != Some(0));
    }
}

pub fn on_camera_shake(event: &mut RenderViewTransformEvent<'_, '_>) {
    let Ok(st) = SHAKE_STATE.lock() else { return };
    if st.shakes.is_empty() {
        return;
    }
    let t = st.clock_ticks as f32 + event.partial;
    let mut pitch = 0.0f32;
    let mut yaw = 0.0f32;
    let mut roll = 0.0f32;
    let mut ox = 0.0f32;
    let mut oy = 0.0f32;
    for s in &st.shakes {
        let frac = if s.total_ticks > 0 {
            (s.remaining_ticks as f32 / s.total_ticks as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let amp = s.intensity * frac * frac; // quadratic trauma falloff feels great!
        let f = s.frequency.max(0.5);
        pitch += (t * f * 1.73).sin() * amp * s.pitch_scale;
        yaw += (t * f * 2.19 + 1.3).cos() * amp * s.yaw_scale;
        roll += (t * f * 1.37 + 2.6).sin() * amp * s.roll_scale;
        ox += (t * f * 2.91).sin() * amp * s.offset_scale;
        oy += (t * f * 3.17 + 0.7).cos() * amp * s.offset_scale;
    }
    if ox.abs() > 1e-5 || oy.abs() > 1e-5 {
        let _ = event.transform.translate(ox, oy, 0.0);
    }
    if roll.abs() > 1e-5 {
        let _ = event.transform.rotate_z(roll.to_radians());
    }
    if pitch.abs() > 1e-5 {
        let _ = event.transform.rotate_x(pitch.to_radians());
    }
    if yaw.abs() > 1e-5 {
        let _ = event.transform.rotate_y(yaw.to_radians());
    }
}

// ---------------------------------------------------------------------------
// HUD / Jumpscare / VHS / Glitch Overlays & Vanilla Layer Hiding
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum HudOverlayKind {
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: u32,
        normalized: bool,
    },
    Gradient {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        top_color: u32,
        bottom_color: u32,
        normalized: bool,
    },
    Text {
        text: String,
        x: f32,
        y: f32,
        color: u32,
        scale: f32,
        shadow: bool,
        centered: bool,
        normalized: bool,
    },
    Sprite {
        sprite: String,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        src: [f32; 4],
        tint: Option<u32>,
        normalized: bool,
    },
    Vignette {
        rgb: u32,
        thickness: f32,
        alpha: f32,
    },
    Scanlines {
        spacing: f32,
        alpha: f32,
        rgb: u32,
        jitter: bool,
    },
    Glitch {
        intensity: f32,
        bars: usize,
        rgb: Option<u32>,
    },
    Flash {
        rgb: u32,
        max_alpha: f32,
        total_ticks: u32,
    },
}

#[derive(Debug, Clone)]
pub struct HudOverlay {
    pub mod_id: String,
    pub id: String,
    pub z_order: i32,
    pub ttl_ticks: Option<u32>,
    pub kind: HudOverlayKind,
}

#[derive(Default)]
struct HudState {
    hidden_layers: HashMap<String, HashSet<String>>, // mod_id -> set of vanilla layer ids
    overlays: HashMap<(String, String), HudOverlay>, // (mod_id, id) -> overlay
    frame_ticks: u64,
}

static HUD_STATE: LazyLock<Mutex<HudState>> = LazyLock::new(|| Mutex::new(HudState::default()));

pub fn set_hide_layer(mod_id: &str, layer_id: &str, hidden: bool) {
    if let Ok(mut st) = HUD_STATE.lock() {
        let set = st.hidden_layers.entry(mod_id.to_string()).or_default();
        if hidden {
            set.insert(layer_id.to_string());
        } else {
            set.remove(layer_id);
        }
    }
}

pub fn set_overlay(overlay: HudOverlay) {
    if let Ok(mut st) = HUD_STATE.lock() {
        let key = (overlay.mod_id.clone(), overlay.id.clone());
        if !st.overlays.contains_key(&key) {
            let mod_count = st
                .overlays
                .keys()
                .filter(|(m, _)| m == &overlay.mod_id)
                .count();
            if mod_count >= MAX_HUD_OVERLAYS_PER_MOD {
                return;
            }
        }
        st.overlays.insert(key, overlay);
    }
}

pub fn remove_overlay(mod_id: &str, id: &str) -> bool {
    if let Ok(mut st) = HUD_STATE.lock() {
        return st.overlays.remove(&(mod_id.to_string(), id.to_string())).is_some();
    }
    false
}

pub fn clear_mod_hud(mod_id: &str) {
    if let Ok(mut st) = HUD_STATE.lock() {
        st.hidden_layers.remove(mod_id);
        st.overlays.retain(|(m, _), _| m != mod_id);
    }
}

pub fn clear_all_client_state() {
    if let Ok(mut m) = FOG_BY_MOD.lock() {
        m.clear();
    }
    if let Ok(mut s) = SHAKE_STATE.lock() {
        s.shakes.clear();
    }
    if let Ok(mut h) = HUD_STATE.lock() {
        h.hidden_layers.clear();
        h.overlays.clear();
    }
}

pub fn is_layer_hidden(layer: &str) -> bool {
    let Ok(st) = HUD_STATE.lock() else {
        return false;
    };
    let short = layer.strip_prefix("minecraft:").unwrap_or(layer);
    for set in st.hidden_layers.values() {
        if set.contains(layer) || set.contains(short) || set.contains("*") {
            return true;
        }
    }
    false
}

pub fn on_gui_layer_pre(event: &mut GuiLayerPreEvent<'_>) -> bool {
    if is_layer_hidden(event.layer) {
        event.cancelled = true;
        return true;
    }
    false
}

fn draw_overlay(draw: &mut dyn DrawContext, ov: &HudOverlay, tick: u64) {
    let [sw, sh] = draw.size();
    if sw <= 0.0 || sh <= 0.0 {
        return;
    }
    match &ov.kind {
        HudOverlayKind::Rect {
            x,
            y,
            w,
            h,
            color,
            normalized,
        } => {
            let rect = if *normalized {
                [*x * sw, *y * sh, *w * sw, *h * sh]
            } else {
                [*x, *y, *w, *h]
            };
            draw.fill(rect, *color);
        }
        HudOverlayKind::Gradient {
            x,
            y,
            w,
            h,
            top_color,
            bottom_color,
            normalized,
        } => {
            let rect = if *normalized {
                [*x * sw, *y * sh, *w * sw, *h * sh]
            } else {
                [*x, *y, *w, *h]
            };
            draw.fill_gradient(rect, *top_color, *bottom_color);
        }
        HudOverlayKind::Text {
            text,
            x,
            y,
            color,
            scale,
            shadow,
            centered,
            normalized,
        } => {
            let mut px = if *normalized { *x * sw } else { *x };
            let py = if *normalized { *y * sh } else { *y };
            let s = scale.max(0.25);
            if *centered {
                let w = draw.text_width(text) * s;
                px -= w * 0.5;
            }
            if (s - 1.0).abs() < 0.01 {
                draw.text(text, [px, py], *color, *shadow);
            } else {
                draw.text_scaled(text, [px, py], s, *color, *shadow);
            }
        }
        HudOverlayKind::Sprite {
            sprite,
            x,
            y,
            w,
            h,
            src,
            tint,
            normalized,
        } => {
            let dst = if *normalized {
                [*x * sw, *y * sh, *w * sw, *h * sh]
            } else {
                [*x, *y, *w, *h]
            };
            let _ = draw.sprite(sprite, *src, dst, *tint);
        }
        HudOverlayKind::Vignette {
            rgb,
            thickness,
            alpha,
        } => {
            let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
            let solid = (a << 24) | (*rgb & 0x00FF_FFFF);
            let clear = *rgb & 0x00FF_FFFF;
            let band_h = (sh * thickness.clamp(0.05, 0.5)).max(8.0);
            let band_w = (sw * thickness.clamp(0.05, 0.5)).max(8.0);
            // Top & bottom gradients
            draw.fill_gradient([0.0, 0.0, sw, band_h], solid, clear);
            draw.fill_gradient([0.0, sh - band_h, sw, band_h], clear, solid);
            // Side edge strips (stepped alpha for smooth border)
            let steps = 4;
            for i in 0..steps {
                let frac = 1.0 - (i as f32 / steps as f32);
                let step_a = ((a as f32 * frac * 0.65) as u32) << 24;
                let col = step_a | (*rgb & 0x00FF_FFFF);
                let step_w = band_w / steps as f32;
                draw.fill([i as f32 * step_w, 0.0, step_w, sh], col);
                draw.fill([sw - (i + 1) as f32 * step_w, 0.0, step_w, sh], col);
            }
        }
        HudOverlayKind::Scanlines {
            spacing,
            alpha,
            rgb,
            jitter,
        } => {
            let step = spacing.clamp(2.0, 24.0);
            let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
            let col = (a << 24) | (*rgb & 0x00FF_FFFF);
            let offset = if *jitter { (tick % 3) as f32 } else { 0.0 };
            let mut y = offset;
            while y < sh {
                draw.fill([0.0, y, sw, 1.0], col);
                y += step;
            }
        }
        HudOverlayKind::Glitch {
            intensity,
            bars,
            rgb,
        } => {
            let mut seed = tick.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x517c_c1b7_2722_0a95;
            let mut next_u32 = || -> u32 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 32) as u32
            };
            let count = (*bars).min(48);
            let intens = intensity.clamp(0.05, 1.0);
            for _ in 0..count {
                let rx = (next_u32() as f32 / u32::MAX as f32) * sw;
                let ry = (next_u32() as f32 / u32::MAX as f32) * sh;
                let rw = ((next_u32() as f32 / u32::MAX as f32) * sw * 0.55 * intens).max(6.0);
                let rh = ((next_u32() as f32 / u32::MAX as f32) * 14.0 * intens).max(1.5);
                let c = rgb.unwrap_or_else(|| match next_u32() % 4 {
                    0 => 0x00FF_FFFF,
                    1 => 0x0011_1111,
                    2 => 0x00FF_0033,
                    _ => 0x0000_FFEE,
                });
                let a = ((0.25 + (next_u32() as f32 / u32::MAX as f32) * 0.65 * intens) * 255.0)
                    .min(255.0) as u32;
                draw.fill([rx, ry, rw, rh], (a << 24) | (c & 0x00FF_FFFF));
            }
        }
        HudOverlayKind::Flash {
            rgb,
            max_alpha,
            total_ticks,
        } => {
            let rem = ov.ttl_ticks.unwrap_or(*total_ticks);
            let frac = if *total_ticks > 0 {
                (rem as f32 / *total_ticks as f32).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let a = (max_alpha.clamp(0.0, 1.0) * frac * 255.0) as u32;
            draw.fill([0.0, 0.0, sw, sh], (a << 24) | (*rgb & 0x00FF_FFFF));
        }
    }
}

/// Draw all active HUD overlays once per frame right after the top HUD layer (`minecraft:chat` / `minecraft:crosshair`).
pub fn on_gui_layer_post(event: &mut GuiLayerPostEvent<'_>) {
    // Draw once per frame after the chat layer (above hotbar/crosshair/boss_overlay/titles).
    if event.layer != "minecraft:chat" {
        return;
    }
    let (mut list, tick) = match HUD_STATE.lock() {
        Ok(st) => {
            if st.overlays.is_empty() {
                return;
            }
            (st.overlays.values().cloned().collect::<Vec<_>>(), st.frame_ticks)
        }
        Err(_) => return,
    };
    list.sort_by_key(|o| o.z_order);
    for ov in &list {
        draw_overlay(event.draw, ov, tick);
    }
}

// ---------------------------------------------------------------------------
// Server Boss Bars (`Lumen.boss_bar.*` -> `BossBarsServerHost`)
// ---------------------------------------------------------------------------

pub fn parse_boss_color(s: &str) -> BossBarColor {
    match s.trim().to_ascii_lowercase().as_str() {
        "pink" => BossBarColor::Pink,
        "blue" => BossBarColor::Blue,
        "red" => BossBarColor::Red,
        "green" => BossBarColor::Green,
        "yellow" => BossBarColor::Yellow,
        "purple" => BossBarColor::Purple,
        "white" => BossBarColor::White,
        _ => BossBarColor::Red,
    }
}

pub fn parse_boss_overlay(s: &str) -> BossBarOverlay {
    match s.trim().to_ascii_lowercase().as_str() {
        "progress" | "solid" => BossBarOverlay::Progress,
        "notched_6" | "6" => BossBarOverlay::Notched6,
        "notched_10" | "10" => BossBarOverlay::Notched10,
        "notched_12" | "12" => BossBarOverlay::Notched12,
        "notched_20" | "20" => BossBarOverlay::Notched20,
        _ => BossBarOverlay::Progress,
    }
}

#[derive(Debug, Clone, Default)]
pub struct BossBarUpdate {
    pub title: Option<String>,
    pub value: Option<i32>,
    pub max: Option<i32>,
    pub color: Option<BossBarColor>,
    pub overlay: Option<BossBarOverlay>,
    pub darken_screen: Option<bool>,
    pub play_music: Option<bool>,
    pub create_world_fog: Option<bool>,
    pub visible: Option<bool>,
}

pub fn create_or_update_boss_bar(
    host: &mut dyn ServerHost,
    id: &str,
    title: &str,
    upd: &BossBarUpdate,
    add_all_players: bool,
) -> Result<bool, String> {
    let bar: BossBarRef = if let Some(existing) = host.boss_bar(id) {
        existing
    } else {
        match host.create_boss_bar(id, Text::literal(title)) {
            Ok(Some(b)) => b,
            Ok(None) => return Ok(false),
            Err(e) => return Err(format!("boss_bar create error: {:?}", e)),
        }
    };
    apply_boss_bar_update(host, bar, upd);
    if add_all_players {
        for p in host.players().server_players() {
            let _ = bar.add_player(host, p);
        }
    }
    Ok(true)
}

pub fn update_boss_bar(host: &mut dyn ServerHost, id: &str, upd: &BossBarUpdate) -> bool {
    let Some(bar) = host.boss_bar(id) else {
        return false;
    };
    apply_boss_bar_update(host, bar, upd);
    true
}

fn apply_boss_bar_update(host: &mut dyn ServerHost, bar: BossBarRef, upd: &BossBarUpdate) {
    if let Some(t) = &upd.title {
        let _ = bar.set_name(host, Text::literal(t));
    }
    if let Some(m) = upd.max {
        let _ = bar.set_max(host, m.max(1));
    }
    if let Some(v) = upd.value {
        let _ = bar.set_value(host, v.max(0));
    }
    if let Some(c) = upd.color {
        let _ = bar.set_color(host, c);
    }
    if let Some(o) = upd.overlay {
        let _ = bar.set_overlay(host, o);
    }
    if let Some(d) = upd.darken_screen {
        let _ = bar.set_darken_screen(host, d);
    }
    if let Some(m) = upd.play_music {
        let _ = bar.set_play_boss_music(host, m);
    }
    if let Some(f) = upd.create_world_fog {
        let _ = bar.set_create_world_fog(host, f);
    }
    if let Some(v) = upd.visible {
        let _ = bar.set_visible(host, v);
    }
}

pub fn boss_bar_set_player(
    host: &mut dyn ServerHost,
    id: &str,
    player: Option<PlayerRef>,
    add: bool,
) -> bool {
    let Some(bar) = host.boss_bar(id) else {
        return false;
    };
    match player {
        Some(p) => {
            if add {
                bar.add_player(host, p)
            } else {
                bar.remove_player(host, p)
            }
        }
        None => {
            let mut ok = false;
            for p in host.players().server_players() {
                if add {
                    ok |= bar.add_player(host, p);
                } else {
                    ok |= bar.remove_player(host, p);
                }
            }
            ok
        }
    }
}

pub fn remove_boss_bar(host: &mut dyn ServerHost, id: &str) -> bool {
    host.boss_bar(id).is_some_and(|b| b.remove(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_overrides_apply_color_and_clamp_distances() {
        let mod_id = "test_horror_fog";
        set_fog(
            mod_id,
            FogOverride {
                rgb: Some([0.4, 0.0, 0.02]),
                start: Some(2.0),
                end: Some(14.0),
                sky_end: Some(12.0),
                cloud_end: Some(10.0),
                fog_type: None,
            },
        );
        let mut rgb = [0.7, 0.8, 1.0];
        apply_fog_color(FogType::Atmospheric, &mut rgb);
        assert!((rgb[0] - 0.4).abs() < 1e-5);
        assert!((rgb[1] - 0.0).abs() < 1e-5);

        let mut fog = FogData {
            color: [0.7, 0.8, 1.0, 1.0],
            environmental_start: 10.0,
            environmental_end: 96.0,
            render_distance_start: 80.0,
            render_distance_end: 128.0,
            sky_end: 128.0,
            cloud_end: 128.0,
        };
        apply_render_fog(FogType::Atmospheric, &mut fog);
        assert!((fog.environmental_start - 2.0).abs() < 1e-5);
        assert!((fog.environmental_end - 14.0).abs() < 1e-5);
        assert!((fog.sky_end - 12.0).abs() < 1e-5);
        reset_fog(mod_id);
    }

    #[test]
    fn hud_layer_hiding_and_ttl_expiry_work() {
        let mod_id = "test_hud_mod";
        set_hide_layer(mod_id, "minecraft:hotbar", true);
        assert!(is_layer_hidden("minecraft:hotbar"));
        assert!(!is_layer_hidden("minecraft:crosshair"));

        set_overlay(HudOverlay {
            mod_id: mod_id.into(),
            id: "flash1".into(),
            z_order: 10,
            ttl_ticks: Some(2),
            kind: HudOverlayKind::Flash {
                rgb: 0xFFFFFF,
                max_alpha: 0.9,
                total_ticks: 2,
            },
        });
        tick_client();
        assert!(HUD_STATE
            .lock()
            .unwrap()
            .overlays
            .contains_key(&(mod_id.into(), "flash1".into())));
        tick_client();
        assert!(!HUD_STATE
            .lock()
            .unwrap()
            .overlays
            .contains_key(&(mod_id.into(), "flash1".into())));

        clear_mod_hud(mod_id);
        assert!(!is_layer_hidden("minecraft:hotbar"));
    }

    #[test]
    fn styled_text_builds_obfuscated_and_colored_components() {
        let txt = build_compound_text(&[
            RichTextSpec {
                text: "NULL: ".into(),
                color: Some("dark_red".into()),
                bold: Some(true),
                ..Default::default()
            },
            RichTextSpec {
                text: "DO NOT LOOK BACK".into(),
                color: Some("#FF0044".into()),
                obfuscated: Some(true),
                ..Default::default()
            },
        ]);
        assert!(txt.validate_depth().is_ok());
    }
}
