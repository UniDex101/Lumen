//! Tier 2 — Carpet-Style Fake Players with Deep Horror & Script Control (`Lumen.fake_player.*`).
//!
//! Backed directly by Sunrise's real native fake player engine:
//! - `ServerHost::fake_player(level, uuid, name)` — real connectionless `ServerPlayer`
//! - `PlayerRef::simulate_move(host, PlayerInput)` — authentic `LocalPlayer.aiStep` physics
//!   (gravity, wall collision, jumping, sneaking, sprinting!)
//! - `PlayerRef::perform_action(host, PlayerAction)` — real `UseOn`, `UseItem`, `InteractOn`,
//!   `Attack`, and `BreakBlock` through the server's packet action path!
//! - `PlayerRef::disconnect` / `PlayerRef::remove_fake` — authentic leave broadcast OR silent vanish
//! - Real 3D line-of-sight detection (`is_player_looking_at` using `eye_position`, `view_vector`,
//!   and `LevelRef::clip`) for Weeping Angel / Broken Script / Null / Herobrine encounters!

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use mod_api::{
    BlockHit, BlockUpdateFlags, ClipBlock, ClipFluid, EntityRef, GameMode, Hand, Identifier,
    ItemStack, ParticleOptions, PlayerAction, PlayerInput, PlayerRef, ServerHost, Text,
};

use crate::atmosphere::{build_styled_text, RichTextSpec};

static NEXT_FAKE_ID: AtomicU64 = AtomicU64::new(1);

/// Deterministic offline-style v3 UUID derived from a fake player's username so skin/profile
/// identity stays consistent across respawns unless overridden.
pub fn offline_uuid_for_name(name: &str) -> u128 {
    // FNV-1a 128-bit over "OfflinePlayer:<name>" with RFC 4122 v3 version/variant bits
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for b in b"OfflinePlayer:".iter().chain(name.as_bytes()) {
        hash ^= *b as u128;
        hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    // Set version 3 and RFC4122 variant
    (hash & !(0xF << 76) & !(0x3 << 62)) | (0x3 << 76) | (0x2 << 62)
}

pub fn parse_game_mode(s: &str) -> GameMode {
    match s.trim().to_ascii_lowercase().as_str() {
        "creative" | "1" => GameMode::Creative,
        "adventure" | "2" => GameMode::Adventure,
        "spectator" | "3" => GameMode::Spectator,
        _ => GameMode::Survival,
    }
}

pub fn parse_hand(s: &str) -> Hand {
    match s.trim().to_ascii_lowercase().as_str() {
        "off" | "offhand" | "off_hand" => Hand::Off,
        _ => Hand::Main,
    }
}

pub fn parse_face_vec(s: &str) -> [i32; 3] {
    match s.trim().to_ascii_lowercase().as_str() {
        "down" | "bottom" => [0, -1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        _ => [0, 1, 0], // up / top
    }
}

/// High-level autonomous behavior modes executed natively in Rust every tick.
#[derive(Debug, Clone, PartialEq)]
pub enum FakeBehavior {
    /// Manual Carpet-style key control (`set_input`).
    Manual,
    /// Walk smoothly toward `[x, y, z]` using real `simulate_move` physics, auto-jumping 1-block obstacles.
    WalkTo {
        target: [f64; 3],
        sprint: bool,
        jump_obstacles: bool,
        stop_dist: f64,
    },
    /// Follow a player within `min_dist..max_dist`.
    Follow {
        target_player: Option<String>,
        min_dist: f64,
        max_dist: f64,
        sprint: bool,
    },
    /// Stalk a player from afar (`preferred_dist`), always staring directly at them.
    Stalk {
        target_player: Option<String>,
        preferred_dist: f64,
        sprint: bool,
    },
    /// Weeping Angel / Broken Script Null mode: advances ONLY when no player is looking at them;
    /// freezes dead still (or vanishes!) the moment they are spotted!
    FreezeOnSight {
        target_player: Option<String>,
        sprint: bool,
        fov_cos: f64,
        vanish_on_sight: bool,
    },
    /// Stares at the player until looked at, then sprints away (or vanishes after `vanish_ticks`).
    FleeOnSight {
        target_player: Option<String>,
        fov_cos: f64,
        vanish_ticks: Option<u32>,
        spotted_ticks: u32,
    },
    /// Relentlessly sprints after target player and attacks with `PlayerAction::Attack`!
    Chase {
        target_player: Option<String>,
        attack_reach: f64,
        attack_cooldown_ticks: u32,
        cooldown_left: u32,
    },
    /// Mimics target player's look/crouch from a distance (or friendly rapid crouch-spam bait!).
    Mimic {
        target_player: Option<String>,
        crouch_spam: bool,
    },
}

#[derive(Debug, Clone)]
pub struct FakePlayerSpawnOpts {
    pub mod_id: String,
    pub name: String,
    pub uuid: Option<u128>,
    pub dim: String,
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub gamemode: GameMode,
    pub health: Option<f32>,
    pub announce_join: bool,
    pub show_in_tab: bool,
}

#[derive(Debug, Clone)]
pub struct FakePlayerSnapshot {
    pub id: u64,
    pub name: String,
    pub uuid: u128,
    pub dim: String,
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub health: f32,
    pub on_ground: bool,
    pub sprinting: bool,
    pub sneaking: bool,
    pub is_watched: bool,
    pub behavior_name: String,
}

struct FakePlayerEntry {
    id: u64,
    mod_id: String,
    name: String,
    uuid: u128,
    dim: String,
    handle: PlayerRef,
    pos: [f64; 3],
    velocity: [f64; 3],
    yaw: f32,
    pitch: f32,
    on_ground: bool,
    sprinting: bool,
    sneaking: bool,
    is_watched: bool,
    show_in_tab: bool,
    tick_counter: u64,
    manual_input: PlayerInput,
    behavior: FakeBehavior,
}

impl FakePlayerEntry {
    fn behavior_name(&self) -> &'static str {
        match self.behavior {
            FakeBehavior::Manual => "manual",
            FakeBehavior::WalkTo { .. } => "walk_to",
            FakeBehavior::Follow { .. } => "follow",
            FakeBehavior::Stalk { .. } => "stalk",
            FakeBehavior::FreezeOnSight { .. } => "freeze_on_sight",
            FakeBehavior::FleeOnSight { .. } => "flee_on_sight",
            FakeBehavior::Chase { .. } => "chase",
            FakeBehavior::Mimic { .. } => "mimic",
        }
    }

    fn snapshot(&self, health: f32) -> FakePlayerSnapshot {
        FakePlayerSnapshot {
            id: self.id,
            name: self.name.clone(),
            uuid: self.uuid,
            dim: self.dim.clone(),
            pos: self.pos,
            yaw: self.yaw,
            pitch: self.pitch,
            health,
            on_ground: self.on_ground,
            sprinting: self.sprinting,
            sneaking: self.sneaking,
            is_watched: self.is_watched,
            behavior_name: self.behavior_name().to_string(),
        }
    }
}

static FAKE_PLAYERS: LazyLock<Mutex<HashMap<u64, FakePlayerEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// ---------------------------------------------------------------------------
// 3D Geometry & Line-of-Sight Helpers
// ---------------------------------------------------------------------------

/// Compute Minecraft `(yaw, pitch)` in degrees looking from `from` toward `to`.
pub fn look_angles(from: [f64; 3], to: [f64; 3]) -> (f32, f32) {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let dz = to[2] - from[2];
    let horiz = (dx * dx + dz * dz).sqrt().max(1e-6);
    let yaw = ((-dx).atan2(dz).to_degrees()) as f32;
    let pitch = (-(dy.atan2(horiz)).to_degrees()) as f32;
    (yaw, pitch.clamp(-90.0, 90.0))
}

#[derive(Debug, Clone, Copy)]
pub struct SightCheckResult {
    pub looking: bool,
    pub occluded: bool,
    pub dot: f64,
    pub distance: f64,
}

/// Real 3D line-of-sight check: computes the angle between `observer`'s view vector and
/// `target_pos` AND raycasts via `level.clip` to verify no solid block obscures vision!
pub fn check_entity_looking_at(
    host: &dyn ServerHost,
    dim: &str,
    observer: EntityRef,
    target_pos: [f64; 3],
    max_distance: f64,
    fov_cos: f64,
    require_unoccluded: bool,
) -> Option<SightCheckResult> {
    let eye = observer.eye_position(host)?;
    let view = observer.view_vector(host)?;
    let dx = target_pos[0] - eye[0];
    let dy = target_pos[1] - eye[1];
    let dz = target_pos[2] - eye[2];
    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
    if dist < 1e-4 {
        return Some(SightCheckResult {
            looking: true,
            occluded: false,
            dot: 1.0,
            distance: 0.0,
        });
    }
    let dir = [dx / dist, dy / dist, dz / dist];
    let dot = dir[0] * view[0] + dir[1] * view[1] + dir[2] * view[2];
    let mut occluded = false;
    if require_unoccluded && dist <= max_distance && dot >= fov_cos {
        if let Some(level) = host.level(dim) {
            if let Ok(mod_api::ClipOutcome::Hit(hit)) = level.clip(
                host,
                eye,
                target_pos,
                ClipBlock::Outline,
                ClipFluid::None,
                mod_api::CollisionContext::Empty,
            ) {
                if !hit.miss {
                    let hdx = hit.location[0] - eye[0];
                    let hdy = hit.location[1] - eye[1];
                    let hdz = hit.location[2] - eye[2];
                    let hit_dist = (hdx * hdx + hdy * hdy + hdz * hdz).sqrt();
                    if hit_dist + 0.5 < dist {
                        occluded = true;
                    }
                }
            }
        }
    }
    let looking = dist <= max_distance && dot >= fov_cos && (!require_unoccluded || !occluded);
    Some(SightCheckResult {
        looking,
        occluded,
        dot,
        distance: dist,
    })
}

fn find_real_player(host: &dyn ServerHost, name_filter: Option<&str>) -> Option<(PlayerRef, EntityRef, [f64; 3])> {
    let players = host.players().server_players();
    for p in players {
        if p.is_fake(host).unwrap_or(false) {
            continue;
        }
        if let Some(target) = name_filter {
            let pname = p.name(host).unwrap_or_default();
            if !pname.eq_ignore_ascii_case(target) {
                continue;
            }
        }
        let ent = p.entity();
        if let Some(pos) = ent.position(host) {
            return Some((p, ent, pos));
        }
    }
    None
}

fn sync_tab_list_for_fakes(host: &mut dyn ServerHost) {
    let tab_names: Vec<String> = FAKE_PLAYERS
        .lock()
        .map(|m| {
            m.values()
                .filter(|f| f.show_in_tab)
                .map(|f| f.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let header = Text::literal("");
    let footer = if tab_names.is_empty() {
        Text::literal("")
    } else {
        build_styled_text(&RichTextSpec {
            text: format!("Connected: {}", tab_names.join(", ")),
            color: Some("gray".into()),
            ..Default::default()
        })
    };
    for p in host.players().server_players() {
        if !p.is_fake(host).unwrap_or(false) {
            let _ = p.tab_list(host, &header, &footer);
        }
    }
}

// ---------------------------------------------------------------------------
// Public Script Operations (`Lumen.fake_player.*`)
// ---------------------------------------------------------------------------

pub const MAX_FAKE_PLAYERS_PER_MOD: usize = 16;
pub const MAX_FAKE_PLAYERS_GLOBAL: usize = 32;

pub fn spawn(host: &mut dyn ServerHost, opts: FakePlayerSpawnOpts) -> Result<u64, String> {
    if let Ok(map) = FAKE_PLAYERS.lock() {
        if map.len() >= MAX_FAKE_PLAYERS_GLOBAL {
            return Err(format!(
                "global fake player cap ({}) reached",
                MAX_FAKE_PLAYERS_GLOBAL
            ));
        }
        let mod_count = map.values().filter(|f| f.mod_id == opts.mod_id).count();
        if mod_count >= MAX_FAKE_PLAYERS_PER_MOD {
            return Err(format!(
                "mod '{}' reached fake player cap ({})",
                opts.mod_id, MAX_FAKE_PLAYERS_PER_MOD
            ));
        }
    }
    if !opts.pos.iter().all(|v| v.is_finite()) || !opts.yaw.is_finite() || !opts.pitch.is_finite() {
        return Err("fake player spawn coordinates/rotation must be finite".into());
    }
    let level = host
        .level(&opts.dim)
        .ok_or_else(|| format!("dimension '{}' not loaded", opts.dim))?;
    let uuid = opts.uuid.unwrap_or_else(|| offline_uuid_for_name(&opts.name));
    let player = host
        .fake_player(level, uuid, &opts.name)
        .ok_or_else(|| format!("Sunrise refused to spawn fake player '{}'", opts.name))?;

    let ent = player.entity();
    let _ = ent.teleport_to(host, opts.pos, Some([opts.yaw, opts.pitch]));
    let _ = player.set_game_mode(host, opts.gamemode);
    if let Some(hp) = opts.health {
        if let Some(liv) = host.living(ent) {
            let _ = liv.set_health(host, hp.max(0.5));
        }
    }

    if opts.announce_join {
        let msg = build_styled_text(&RichTextSpec {
            text: format!("{} joined the game", opts.name),
            color: Some("yellow".into()),
            ..Default::default()
        });
        let _ = host.messages().broadcast(msg);
    }

    let id = NEXT_FAKE_ID.fetch_add(1, Ordering::Relaxed);
    let mut input = PlayerInput::default();
    input.yaw = opts.yaw;
    input.pitch = opts.pitch;

    let entry = FakePlayerEntry {
        id,
        mod_id: opts.mod_id,
        name: opts.name,
        uuid,
        dim: opts.dim,
        handle: player,
        pos: opts.pos,
        velocity: [0.0; 3],
        yaw: opts.yaw,
        pitch: opts.pitch,
        on_ground: true,
        sprinting: false,
        sneaking: false,
        is_watched: false,
        show_in_tab: opts.show_in_tab,
        tick_counter: 0,
        manual_input: input,
        behavior: FakeBehavior::Manual,
    };

    if let Ok(mut map) = FAKE_PLAYERS.lock() {
        map.insert(id, entry);
    }
    if opts.show_in_tab {
        sync_tab_list_for_fakes(host);
    }
    Ok(id)
}

pub fn despawn(
    host: &mut dyn ServerHost,
    id: u64,
    announce_leave: bool,
    reason: Option<&str>,
    poof_particles: bool,
) -> bool {
    let entry = FAKE_PLAYERS.lock().ok().and_then(|mut m| m.remove(&id));
    let Some(entry) = entry else {
        return false;
    };

    if poof_particles {
        if let Some(level) = host.level(&entry.dim) {
            if let Some(pk) = crate::atmosphere::get_particle_key("minecraft:large_smoke") {
                let _ = level.send_particles(
                    host,
                    &ParticleOptions::simple(pk),
                    None,
                    [entry.pos[0], entry.pos[1] + 1.0, entry.pos[2]],
                    [0.35, 0.7, 0.35],
                    0.02,
                    24,
                );
            }
        }
    }

    if announce_leave {
        let _ = entry
            .handle
            .disconnect(host, Text::literal(reason.unwrap_or("Disconnected")));
    } else {
        let _ = entry.handle.remove_fake(host);
    }

    if entry.show_in_tab {
        sync_tab_list_for_fakes(host);
    }
    true
}

pub fn despawn_all(host: &mut dyn ServerHost) {
    let ids: Vec<u64> = FAKE_PLAYERS
        .lock()
        .map(|m| m.keys().copied().collect())
        .unwrap_or_default();
    for id in ids {
        despawn(host, id, false, None, false);
    }
}

pub fn set_input(
    id: u64,
    forward: Option<f32>,
    strafe: Option<f32>,
    jump: Option<bool>,
    sneak: Option<bool>,
    sprint: Option<bool>,
    yaw: Option<f32>,
    pitch: Option<f32>,
) -> bool {
    let Ok(mut map) = FAKE_PLAYERS.lock() else {
        return false;
    };
    let Some(fp) = map.get_mut(&id) else {
        return false;
    };
    if let Some(v) = forward {
        fp.manual_input.forward = v.clamp(-1.0, 1.0);
    }
    if let Some(v) = strafe {
        fp.manual_input.strafe = v.clamp(-1.0, 1.0);
    }
    if let Some(v) = jump {
        fp.manual_input.jump = v;
    }
    if let Some(v) = sneak {
        fp.manual_input.sneak = v;
        fp.sneaking = v;
    }
    if let Some(v) = sprint {
        fp.manual_input.sprint = v;
    }
    if let Some(v) = yaw {
        fp.manual_input.yaw = v;
        fp.yaw = v;
    }
    if let Some(v) = pitch {
        fp.manual_input.pitch = v.clamp(-90.0, 90.0);
        fp.pitch = fp.manual_input.pitch;
    }
    fp.behavior = FakeBehavior::Manual;
    true
}

pub fn set_behavior(id: u64, behavior: FakeBehavior) -> bool {
    let Ok(mut map) = FAKE_PLAYERS.lock() else {
        return false;
    };
    let Some(fp) = map.get_mut(&id) else {
        return false;
    };
    fp.behavior = behavior;
    true
}

pub fn teleport(
    host: &mut dyn ServerHost,
    id: u64,
    pos: [f64; 3],
    yaw: Option<f32>,
    pitch: Option<f32>,
) -> bool {
    let handle = {
        let Ok(mut map) = FAKE_PLAYERS.lock() else {
            return false;
        };
        let Some(fp) = map.get_mut(&id) else {
            return false;
        };
        fp.pos = pos;
        fp.velocity = [0.0; 3];
        if let Some(y) = yaw {
            fp.yaw = y;
            fp.manual_input.yaw = y;
        }
        if let Some(p) = pitch {
            fp.pitch = p.clamp(-90.0, 90.0);
            fp.manual_input.pitch = fp.pitch;
        }
        (fp.handle, fp.yaw, fp.pitch)
    };
    handle
        .0
        .entity()
        .teleport_to(host, pos, Some([handle.1, handle.2]))
}

pub fn look_at(host: &mut dyn ServerHost, id: u64, target: [f64; 3]) -> bool {
    let info = {
        let Ok(mut map) = FAKE_PLAYERS.lock() else {
            return false;
        };
        let Some(fp) = map.get_mut(&id) else {
            return false;
        };
        let eye = [fp.pos[0], fp.pos[1] + 1.62, fp.pos[2]];
        let (yaw, pitch) = look_angles(eye, target);
        fp.yaw = yaw;
        fp.pitch = pitch;
        fp.manual_input.yaw = yaw;
        fp.manual_input.pitch = pitch;
        (fp.handle, yaw, pitch)
    };
    info.0.entity().set_rotation(host, info.1, info.2)
}

pub fn swing(host: &mut dyn ServerHost, id: u64, hand: Hand) -> bool {
    let handle = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| fp.handle));
    let Some(p) = handle else { return false };
    host.living(p.entity())
        .is_some_and(|l| l.swing(host, hand, true))
}

pub fn chat(host: &mut dyn ServerHost, id: u64, message: &str, style: Option<RichTextSpec>) -> bool {
    let name = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| fp.name.clone()));
    let Some(name) = name else { return false };
    let line = if let Some(mut spec) = style {
        spec.text = format!("<{}> {}", name, message);
        build_styled_text(&spec)
    } else {
        Text::literal(format!("<{}> {}", name, message))
    };
    host.messages().broadcast(line).is_ok()
}

pub fn give_item(host: &mut dyn ServerHost, id: u64, item_id: &str, count: u32) -> bool {
    let handle = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| fp.handle));
    let Some(p) = handle else { return false };
    let Ok(ident) = Identifier::parse(item_id) else {
        return false;
    };
    let Some(key) = host.item_key(&ident) else {
        return false;
    };
    let Some(stack) = ItemStack::new(key, count.clamp(1, 64)) else {
        return false;
    };
    p.give_stack(host, stack).is_ok()
}

pub fn attack_target(
    host: &mut dyn ServerHost,
    id: u64,
    entity_id: Option<u32>,
    player_name: Option<&str>,
) -> bool {
    let handle = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| fp.handle));
    let Some(p) = handle else { return false };
    let target: Option<EntityRef> = if let Some(eid) = entity_id {
        host.entity(eid)
    } else {
        find_real_player(host, player_name).map(|(_, e, _)| e)
    };
    let Some(target) = target else { return false };
    if let Some(l) = host.living(p.entity()) {
        let _ = l.swing(host, Hand::Main, true);
    }
    p.perform_action(host, PlayerAction::Attack { target }).is_ok()
}

pub fn use_item(host: &mut dyn ServerHost, id: u64, hand: Hand) -> bool {
    let handle = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| fp.handle));
    let Some(p) = handle else { return false };
    if let Some(l) = host.living(p.entity()) {
        let _ = l.swing(host, hand, true);
    }
    p.perform_action(host, PlayerAction::UseItem { hand }).is_ok()
}

pub fn use_on(
    host: &mut dyn ServerHost,
    id: u64,
    pos: [i32; 3],
    face: [i32; 3],
    hand: Hand,
) -> bool {
    let handle = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| fp.handle));
    let Some(p) = handle else { return false };
    let hit = BlockHit::new(
        [
            pos[0] as f64 + 0.5 + face[0] as f64 * 0.5,
            pos[1] as f64 + 0.5 + face[1] as f64 * 0.5,
            pos[2] as f64 + 0.5 + face[2] as f64 * 0.5,
        ],
        face,
        false,
    );
    if let Some(l) = host.living(p.entity()) {
        let _ = l.swing(host, hand, true);
    }
    p.perform_action(host, PlayerAction::UseOn { hand, pos, hit })
        .is_ok()
}

pub fn break_block(host: &mut dyn ServerHost, id: u64, pos: [i32; 3]) -> bool {
    let handle = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| fp.handle));
    let Some(p) = handle else { return false };
    if let Some(l) = host.living(p.entity()) {
        let _ = l.swing(host, Hand::Main, true);
    }
    p.perform_action(host, PlayerAction::BreakBlock { pos })
        .is_ok()
}

pub fn place_block(host: &mut dyn ServerHost, id: u64, pos: [i32; 3], block_state: &str) -> bool {
    let info = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| (fp.handle, fp.dim.clone())));
    let Some((p, dim)) = info else { return false };
    let Some(state) = host.block_state_id(block_state) else {
        return false;
    };
    let Some(level) = host.level(&dim) else {
        return false;
    };
    if let Some(l) = host.living(p.entity()) {
        let _ = l.swing(host, Hand::Main, true);
    }
    let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
    level.set_block(host, pos, state, flags).unwrap_or(false)
}

pub fn set_health(host: &mut dyn ServerHost, id: u64, health: f32) -> bool {
    let handle = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| fp.handle));
    let Some(p) = handle else { return false };
    host.living(p.entity())
        .is_some_and(|l| l.set_health(host, health.max(0.0)))
}

pub fn set_gamemode(host: &mut dyn ServerHost, id: u64, mode: GameMode) -> bool {
    let handle = FAKE_PLAYERS
        .lock()
        .ok()
        .and_then(|m| m.get(&id).map(|fp| fp.handle));
    let Some(p) = handle else { return false };
    p.set_game_mode(host, mode)
}

pub fn get_snapshot(host: Option<&dyn ServerHost>, id: u64) -> Option<FakePlayerSnapshot> {
    let map = FAKE_PLAYERS.lock().ok()?;
    let fp = map.get(&id)?;
    let hp = host
        .and_then(|h| h.living(fp.handle.entity()).and_then(|l| l.health(h)))
        .unwrap_or(20.0);
    Some(fp.snapshot(hp))
}

pub fn list_snapshots(host: Option<&dyn ServerHost>) -> Vec<FakePlayerSnapshot> {
    let Ok(map) = FAKE_PLAYERS.lock() else {
        return Vec::new();
    };
    map.values()
        .map(|fp| {
            let hp = host
                .and_then(|h| h.living(fp.handle.entity()).and_then(|l| l.health(h)))
                .unwrap_or(20.0);
            fp.snapshot(hp)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Server Tick Driver — Simulates Carpet Physics & Horror Autopilot Behaviors
// ---------------------------------------------------------------------------

pub fn tick_server(host: &mut dyn ServerHost) {
    let ids: Vec<u64> = FAKE_PLAYERS
        .lock()
        .map(|m| m.keys().copied().collect())
        .unwrap_or_default();
    if ids.is_empty() {
        return;
    }

    let mut to_vanish: Vec<u64> = Vec::new();

    for id in ids {
        // Snapshot current entry state
        let (handle, dim, mut pos, velocity, mut yaw, mut pitch, mut behavior, manual_input, tick_n) = {
            let Ok(mut map) = FAKE_PLAYERS.lock() else {
                continue;
            };
            let Some(fp) = map.get_mut(&id) else {
                continue;
            };
            fp.tick_counter = fp.tick_counter.wrapping_add(1);
            (
                fp.handle,
                fp.dim.clone(),
                fp.pos,
                fp.velocity,
                fp.yaw,
                fp.pitch,
                fp.behavior.clone(),
                fp.manual_input,
                fp.tick_counter,
            )
        };

        // Sync live position from server if valid
        if let Some(live_pos) = handle.entity().position(host) {
            pos = live_pos;
        }
        let fp_eye = [pos[0], pos[1] + 1.62, pos[2]];

        // Check if any real player is currently looking at this fake player!
        let mut watched = false;
        for p in host.players().server_players() {
            if p.is_fake(host).unwrap_or(false) {
                continue;
            }
            if let Some(res) =
                check_entity_looking_at(host, &dim, p.entity(), fp_eye, 64.0, 0.78, true)
            {
                if res.looking {
                    watched = true;
                    break;
                }
            }
        }

        // Compute tick input + actions from behavior
        let mut input = PlayerInput::default();
        input.velocity = Some(velocity);
        let mut do_attack: Option<EntityRef> = None;
        let mut should_vanish = false;

        match &mut behavior {
            FakeBehavior::Manual => {
                input = manual_input;
                input.velocity = Some(velocity);
            }
            FakeBehavior::WalkTo {
                target,
                sprint,
                jump_obstacles,
                stop_dist,
            } => {
                let dx = target[0] - pos[0];
                let dz = target[2] - pos[2];
                let dist = (dx * dx + dz * dz).sqrt();
                let (tyaw, tpitch) = look_angles(fp_eye, [target[0], target[1] + 1.0, target[2]]);
                yaw = tyaw;
                pitch = tpitch;
                input.yaw = yaw;
                input.pitch = pitch;
                if dist > *stop_dist {
                    input.forward = 1.0;
                    input.sprint = *sprint;
                    if *jump_obstacles {
                        input.jump = (tick_n % 6) == 0 && (velocity[0].abs() + velocity[2].abs() < 0.05);
                    }
                } else {
                    behavior = FakeBehavior::Manual;
                }
            }
            FakeBehavior::Follow {
                target_player,
                min_dist,
                max_dist,
                sprint,
            } => {
                if let Some((_, _, ppos)) = find_real_player(host, target_player.as_deref()) {
                    let dx = ppos[0] - pos[0];
                    let dz = ppos[2] - pos[2];
                    let dist = (dx * dx + dz * dz).sqrt();
                    let (tyaw, tpitch) = look_angles(fp_eye, [ppos[0], ppos[1] + 1.62, ppos[2]]);
                    yaw = tyaw;
                    pitch = tpitch;
                    input.yaw = yaw;
                    input.pitch = pitch;
                    if dist > *max_dist {
                        input.forward = 1.0;
                        input.sprint = *sprint;
                    } else if dist > *min_dist {
                        input.forward = 0.75;
                    }
                }
            }
            FakeBehavior::Stalk {
                target_player,
                preferred_dist,
                sprint,
            } => {
                if let Some((_, _, ppos)) = find_real_player(host, target_player.as_deref()) {
                    let dx = ppos[0] - pos[0];
                    let dz = ppos[2] - pos[2];
                    let dist = (dx * dx + dz * dz).sqrt();
                    let (tyaw, tpitch) = look_angles(fp_eye, [ppos[0], ppos[1] + 1.62, ppos[2]]);
                    yaw = tyaw;
                    pitch = tpitch;
                    input.yaw = yaw;
                    input.pitch = pitch;
                    if dist > *preferred_dist + 4.0 {
                        input.forward = 1.0;
                        input.sprint = *sprint;
                    } else if dist < (*preferred_dist - 4.0).max(4.0) {
                        input.forward = -0.8;
                        input.sneak = true;
                    }
                }
            }
            FakeBehavior::FreezeOnSight {
                target_player,
                sprint,
                fov_cos,
                vanish_on_sight,
            } => {
                if let Some((_, pent, ppos)) = find_real_player(host, target_player.as_deref()) {
                    let spotted = check_entity_looking_at(host, &dim, pent, fp_eye, 64.0, *fov_cos, true)
                        .is_some_and(|r| r.looking);
                    watched = watched || spotted;
                    let (tyaw, tpitch) = look_angles(fp_eye, [ppos[0], ppos[1] + 1.62, ppos[2]]);
                    yaw = tyaw;
                    pitch = tpitch;
                    input.yaw = yaw;
                    input.pitch = pitch;
                    if spotted {
                        if *vanish_on_sight {
                            should_vanish = true;
                        }
                        // Dead frozen while watched!
                        input.forward = 0.0;
                        input.sprint = false;
                    } else {
                        let dx = ppos[0] - pos[0];
                        let dz = ppos[2] - pos[2];
                        if (dx * dx + dz * dz).sqrt() > 2.2 {
                            input.forward = 1.0;
                            input.sprint = *sprint;
                        }
                    }
                }
            }
            FakeBehavior::FleeOnSight {
                target_player,
                fov_cos,
                vanish_ticks,
                spotted_ticks,
            } => {
                if let Some((_, pent, ppos)) = find_real_player(host, target_player.as_deref()) {
                    let spotted = check_entity_looking_at(host, &dim, pent, fp_eye, 64.0, *fov_cos, true)
                        .is_some_and(|r| r.looking);
                    if spotted || *spotted_ticks > 0 {
                        *spotted_ticks += 1;
                        // Turn 180 degrees away and sprint!
                        let (tyaw, _) = look_angles(fp_eye, [ppos[0], ppos[1] + 1.62, ppos[2]]);
                        yaw = (tyaw + 180.0) % 360.0;
                        pitch = 0.0;
                        input.yaw = yaw;
                        input.pitch = pitch;
                        input.forward = 1.0;
                        input.sprint = true;
                        if vanish_ticks.is_some_and(|vt| *spotted_ticks >= vt) {
                            should_vanish = true;
                        }
                    } else {
                        let (tyaw, tpitch) = look_angles(fp_eye, [ppos[0], ppos[1] + 1.62, ppos[2]]);
                        yaw = tyaw;
                        pitch = tpitch;
                        input.yaw = yaw;
                        input.pitch = pitch;
                    }
                }
            }
            FakeBehavior::Chase {
                target_player,
                attack_reach,
                attack_cooldown_ticks,
                cooldown_left,
            } => {
                *cooldown_left = cooldown_left.saturating_sub(1);
                if let Some((_, pent, ppos)) = find_real_player(host, target_player.as_deref()) {
                    let dx = ppos[0] - pos[0];
                    let dy = ppos[1] - pos[1];
                    let dz = ppos[2] - pos[2];
                    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                    let (tyaw, tpitch) = look_angles(fp_eye, [ppos[0], ppos[1] + 1.62, ppos[2]]);
                    yaw = tyaw;
                    pitch = tpitch;
                    input.yaw = yaw;
                    input.pitch = pitch;
                    if dist > 1.6 {
                        input.forward = 1.0;
                        input.sprint = true;
                    }
                    if dist <= *attack_reach && *cooldown_left == 0 {
                        do_attack = Some(pent);
                        *cooldown_left = (*attack_cooldown_ticks).max(4);
                    }
                }
            }
            FakeBehavior::Mimic {
                target_player,
                crouch_spam,
            } => {
                if let Some((_, _, ppos)) = find_real_player(host, target_player.as_deref()) {
                    let (tyaw, tpitch) = look_angles(fp_eye, [ppos[0], ppos[1] + 1.62, ppos[2]]);
                    yaw = tyaw;
                    pitch = tpitch;
                    input.yaw = yaw;
                    input.pitch = pitch;
                    if *crouch_spam {
                        input.sneak = (tick_n / 4) % 2 == 0;
                    }
                }
            }
        }

        if should_vanish {
            to_vanish.push(id);
            continue;
        }

        // Run Sunrise's real vanilla client movement physics!
        let mut new_pos = pos;
        let mut new_vel = velocity;
        let mut new_on_ground = true;
        let mut new_sprinting = input.sprint;

        if let Some(sim) = handle.simulate_move(host, input) {
            new_pos = sim.position;
            new_vel = sim.velocity;
            new_on_ground = sim.on_ground;
            new_sprinting = sim.sprinting;

            // If we hit a wall while walking autonomously, try jumping next tick!
            if sim.horizontal_collision && sim.on_ground && !matches!(behavior, FakeBehavior::Manual)
            {
                let mut jump_in = input;
                jump_in.jump = true;
                if let Some(sim2) = handle.simulate_move(host, jump_in) {
                    new_pos = sim2.position;
                    new_vel = sim2.velocity;
                    new_on_ground = sim2.on_ground;
                }
            }
            let _ = handle.entity().teleport_to(host, new_pos, Some([yaw, pitch]));
            let _ = handle.entity().set_sprinting(host, new_sprinting);
        } else {
            let _ = handle.entity().set_rotation(host, yaw, pitch);
        }

        if let Some(target) = do_attack {
            if let Some(l) = host.living(handle.entity()) {
                let _ = l.swing(host, Hand::Main, true);
            }
            let _ = handle.perform_action(host, PlayerAction::Attack { target });
        }

        if let Ok(mut map) = FAKE_PLAYERS.lock() {
            if let Some(fp) = map.get_mut(&id) {
                fp.pos = new_pos;
                fp.velocity = new_vel;
                fp.yaw = yaw;
                fp.pitch = pitch;
                fp.on_ground = new_on_ground;
                fp.sprinting = new_sprinting;
                fp.sneaking = input.sneak;
                fp.is_watched = watched;
                fp.behavior = behavior;
            }
        }
    }

    for id in to_vanish {
        despawn(host, id, false, None, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_is_deterministic_and_distinct() {
        let a = offline_uuid_for_name("Null");
        let b = offline_uuid_for_name("Null");
        let c = offline_uuid_for_name("Herobrine");
        assert_eq!(a, b);
        assert_ne!(a, c);
        // RFC4122 version 3 nibble check
        assert_eq!((a >> 76) & 0xF, 3);
    }

    #[test]
    fn look_angles_point_accurately_cardinal() {
        // Looking due South (+Z): Minecraft yaw = 0, pitch = 0
        let (yaw_s, pitch_s) = look_angles([0.0, 64.0, 0.0], [0.0, 64.0, 10.0]);
        assert!(yaw_s.abs() < 1e-3);
        assert!(pitch_s.abs() < 1e-3);

        // Looking straight up (+Y): pitch = -90
        let (_, pitch_up) = look_angles([0.0, 64.0, 0.0], [0.0, 74.0, 0.0]);
        assert!((pitch_up + 90.0).abs() < 1.0);
    }
}
