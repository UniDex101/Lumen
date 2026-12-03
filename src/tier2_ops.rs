//! Unified Tier 2 Horror / ARG / Dweller & Carpet Fake Player operation dispatcher.
//!
//! Tier 2 host operations backed cleanly by Sunrise's Mod SDK (Luau-only in-game runtime).
//! so every Tier 2 method behaves identically across both languages.

use mod_api::{
    ActiveEffect, ClipBlock, ClipFluid, EntityRef, ExplosionInteraction, ExplosionSettings,
    Identifier, ItemStack, ParticleOptions, PlayerRef, RemovalReason, ServerHost, Text,
};
use serde_json::{json, Value as JsonValue};

use crate::atmosphere::{
    self, BossBarUpdate, FogOverride, HudOverlay, HudOverlayKind, RichTextSpec, ShakeInstance,
};
use crate::custom_entity::{
    self, CustomEntitySpec, EntityAiMode, EntityCubeSpec, ModelPartRole,
};
use crate::energy::DEFAULT_DIM;
use crate::fake_player::{self, FakeBehavior, FakePlayerSpawnOpts};

fn find_player_by_name(host: &dyn ServerHost, name: Option<&str>) -> Option<PlayerRef> {
    let players = host.players().server_players();
    match name {
        Some(n) if !n.is_empty() => players
            .into_iter()
            .find(|p| p.name(host).is_some_and(|pn| pn.eq_ignore_ascii_case(n))),
        _ => players
            .into_iter()
            .find(|p| !p.is_fake(host).unwrap_or(false))
            .or_else(|| host.players().server_players().into_iter().next()),
    }
}

fn parse_rich_text(v: &JsonValue) -> RichTextSpec {
    RichTextSpec {
        text: v
            .get("text")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        color: v.get("color").and_then(|x| x.as_str()).map(str::to_string),
        bold: v.get("bold").and_then(|x| x.as_bool()),
        italic: v.get("italic").and_then(|x| x.as_bool()),
        underlined: v.get("underlined").and_then(|x| x.as_bool()),
        strikethrough: v.get("strikethrough").and_then(|x| x.as_bool()),
        obfuscated: v.get("obfuscated").and_then(|x| x.as_bool()),
    }
}

fn parse_hex_or_u32(v: Option<&JsonValue>, default: u32) -> u32 {
    match v {
        Some(JsonValue::Number(n)) => n.as_u64().map(|u| u as u32).unwrap_or(default),
        Some(JsonValue::String(s)) => {
            let clean = s.trim().trim_start_matches('#').trim_start_matches("0x");
            u32::from_str_radix(clean, 16).unwrap_or(default)
        }
        _ => default,
    }
}

fn vec3_f32(v: Option<&JsonValue>, default: [f32; 3]) -> [f32; 3] {
    let Some(arr) = v.and_then(|x| x.as_array()) else {
        return default;
    };
    if arr.len() < 3 {
        return default;
    }
    [
        arr[0].as_f64().unwrap_or(default[0] as f64) as f32,
        arr[1].as_f64().unwrap_or(default[1] as f64) as f32,
        arr[2].as_f64().unwrap_or(default[2] as f64) as f32,
    ]
}

fn with_host<R>(f: impl FnOnce(&mut dyn ServerHost) -> Result<R, String>) -> Result<R, String> {
    crate::api::try_with_host(f)
        .ok_or_else(|| "no active Sunrise ServerHost context".to_string())?
}

fn snapshot_to_json(s: &fake_player::FakePlayerSnapshot) -> JsonValue {
    json!({
        "id": s.id,
        "name": s.name,
        "uuid": format!("{:032x}", s.uuid),
        "dim": s.dim,
        "x": s.pos[0],
        "y": s.pos[1],
        "z": s.pos[2],
        "yaw": s.yaw,
        "pitch": s.pitch,
        "health": s.health,
        "on_ground": s.on_ground,
        "sprinting": s.sprinting,
        "sneaking": s.sneaking,
        "is_watched": s.is_watched,
        "behavior": s.behavior_name,
    })
}

/// Handle a Tier 2 operation. Returns `Some(Result)` if `op` is a Tier 2 op, or `None` if unknown.
pub fn handle_tier2_op(mod_id: &str, op: &str, args: &JsonValue) -> Option<Result<JsonValue, String>> {
    match op {
        // =====================================================================
        // Carpet-Style Fake Players (`Lumen.fake_player.*`)
        // =====================================================================
        "fake_player.spawn" => Some(with_host(|host| {
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or("fake_player.spawn missing 'name'")?
                .to_string();
            let dim = args
                .get("dim")
                .or_else(|| args.get("dimension"))
                .and_then(|v| v.as_str())
                .unwrap_or(DEFAULT_DIM)
                .to_string();
            let pos = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let yaw = args.get("yaw").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let pitch = args.get("pitch").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let uuid = args
                .get("uuid")
                .and_then(|v| v.as_str())
                .and_then(|s| u128::from_str_radix(&s.replace('-', ""), 16).ok());
            let gamemode = args
                .get("gamemode")
                .and_then(|v| v.as_str())
                .map(fake_player::parse_game_mode)
                .unwrap_or(mod_api::GameMode::Survival);
            let health = args.get("health").and_then(|v| v.as_f64()).map(|f| f as f32);
            let announce_join = args
                .get("announce_join")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let show_in_tab = args
                .get("show_in_tab")
                .or_else(|| args.get("tab_list"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true);

            let id = fake_player::spawn(
                host,
                FakePlayerSpawnOpts {
                    mod_id: mod_id.to_string(),
                    name,
                    uuid,
                    dim,
                    pos,
                    yaw,
                    pitch,
                    gamemode,
                    health,
                    announce_join,
                    show_in_tab,
                },
            )?;
            Ok(json!(id))
        })),

        "fake_player.despawn" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let opts = args.get("opts").unwrap_or(args);
            let announce_leave = opts
                .get("announce_leave")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reason = opts.get("reason").and_then(|v| v.as_str());
            let poof = opts.get("poof").and_then(|v| v.as_bool()).unwrap_or(false);
            Ok(json!(fake_player::despawn(host, id, announce_leave, reason, poof)))
        })),

        "fake_player.set_input" => Some((|| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let input = args.get("input").unwrap_or(args);
            let ok = fake_player::set_input(
                id,
                input.get("forward").and_then(|v| v.as_f64()).map(|f| f as f32),
                input.get("strafe").and_then(|v| v.as_f64()).map(|f| f as f32),
                input.get("jump").and_then(|v| v.as_bool()),
                input.get("sneak").and_then(|v| v.as_bool()),
                input.get("sprint").and_then(|v| v.as_bool()),
                input.get("yaw").and_then(|v| v.as_f64()).map(|f| f as f32),
                input.get("pitch").and_then(|v| v.as_f64()).map(|f| f as f32),
            );
            Ok(json!(ok))
        })()),

        "fake_player.set_behavior" => Some((|| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let mode = args
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("manual")
                .to_ascii_lowercase();
            let opts = args.get("opts").unwrap_or(args);
            let target_player = opts
                .get("target")
                .or_else(|| opts.get("player"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let beh = match mode.as_str() {
                "walk_to" | "walk" => FakeBehavior::WalkTo {
                    target: [
                        opts.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                        opts.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                        opts.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
                    ],
                    sprint: opts.get("sprint").and_then(|v| v.as_bool()).unwrap_or(false),
                    jump_obstacles: opts
                        .get("jump_obstacles")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    stop_dist: opts.get("stop_dist").and_then(|v| v.as_f64()).unwrap_or(1.2),
                },
                "follow" => FakeBehavior::Follow {
                    target_player,
                    min_dist: opts.get("min_dist").and_then(|v| v.as_f64()).unwrap_or(3.0),
                    max_dist: opts.get("max_dist").and_then(|v| v.as_f64()).unwrap_or(8.0),
                    sprint: opts.get("sprint").and_then(|v| v.as_bool()).unwrap_or(true),
                },
                "stalk" => FakeBehavior::Stalk {
                    target_player,
                    preferred_dist: opts
                        .get("preferred_dist")
                        .or_else(|| opts.get("distance"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(20.0),
                    sprint: opts.get("sprint").and_then(|v| v.as_bool()).unwrap_or(false),
                },
                "freeze_on_sight" | "weeping_angel" | "null" => FakeBehavior::FreezeOnSight {
                    target_player,
                    sprint: opts.get("sprint").and_then(|v| v.as_bool()).unwrap_or(true),
                    fov_cos: opts.get("fov_cos").and_then(|v| v.as_f64()).unwrap_or(0.75),
                    vanish_on_sight: opts
                        .get("vanish_on_sight")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                },
                "flee_on_sight" | "flee" => FakeBehavior::FleeOnSight {
                    target_player,
                    fov_cos: opts.get("fov_cos").and_then(|v| v.as_f64()).unwrap_or(0.75),
                    vanish_ticks: opts
                        .get("vanish_ticks")
                        .and_then(|v| v.as_u64())
                        .map(|u| u as u32),
                    spotted_ticks: 0,
                },
                "chase" | "hunt" => FakeBehavior::Chase {
                    target_player,
                    attack_reach: opts.get("attack_reach").and_then(|v| v.as_f64()).unwrap_or(3.0),
                    attack_cooldown_ticks: opts
                        .get("attack_cooldown")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(15) as u32,
                    cooldown_left: 0,
                },
                "mimic" => FakeBehavior::Mimic {
                    target_player,
                    crouch_spam: opts
                        .get("crouch_spam")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                },
                _ => FakeBehavior::Manual,
            };
            Ok(json!(fake_player::set_behavior(id, beh)))
        })()),

        "fake_player.teleport" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let pos = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let yaw = args.get("yaw").and_then(|v| v.as_f64()).map(|f| f as f32);
            let pitch = args.get("pitch").and_then(|v| v.as_f64()).map(|f| f as f32);
            Ok(json!(fake_player::teleport(host, id, pos, yaw, pitch)))
        })),

        "fake_player.look_at" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let pos = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            Ok(json!(fake_player::look_at(host, id, pos)))
        })),

        "fake_player.swing" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let hand = args
                .get("hand")
                .and_then(|v| v.as_str())
                .map(fake_player::parse_hand)
                .unwrap_or(mod_api::Hand::Main);
            Ok(json!(fake_player::swing(host, id, hand)))
        })),

        "fake_player.chat" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let msg = args.get("message").and_then(|v| v.as_str()).unwrap_or("");
            let style = args.get("style").filter(|v| v.is_object()).map(parse_rich_text);
            Ok(json!(fake_player::chat(host, id, msg, style)))
        })),

        "fake_player.give_item" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let item = args.get("item").and_then(|v| v.as_str()).ok_or("missing item")?;
            let count = args.get("count").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
            Ok(json!(fake_player::give_item(host, id, item, count)))
        })),

        "fake_player.attack" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let entity_id = args.get("entity_id").and_then(|v| v.as_u64()).map(|u| u as u32);
            let player = args.get("player").and_then(|v| v.as_str());
            Ok(json!(fake_player::attack_target(host, id, entity_id, player)))
        })),

        "fake_player.use_item" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let hand = args
                .get("hand")
                .and_then(|v| v.as_str())
                .map(fake_player::parse_hand)
                .unwrap_or(mod_api::Hand::Main);
            Ok(json!(fake_player::use_item(host, id, hand)))
        })),

        "fake_player.use_on" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let pos = [
                args.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                args.get("y").and_then(|v| v.as_i64()).unwrap_or(64) as i32,
                args.get("z").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            ];
            let face = args
                .get("face")
                .and_then(|v| v.as_str())
                .map(fake_player::parse_face_vec)
                .unwrap_or([0, 1, 0]);
            let hand = args
                .get("hand")
                .and_then(|v| v.as_str())
                .map(fake_player::parse_hand)
                .unwrap_or(mod_api::Hand::Main);
            Ok(json!(fake_player::use_on(host, id, pos, face, hand)))
        })),

        "fake_player.break_block" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let pos = [
                args.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                args.get("y").and_then(|v| v.as_i64()).unwrap_or(64) as i32,
                args.get("z").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            ];
            Ok(json!(fake_player::break_block(host, id, pos)))
        })),

        "fake_player.place_block" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let pos = [
                args.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                args.get("y").and_then(|v| v.as_i64()).unwrap_or(64) as i32,
                args.get("z").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            ];
            let block = args
                .get("block")
                .and_then(|v| v.as_str())
                .ok_or("missing block")?;
            Ok(json!(fake_player::place_block(host, id, pos, block)))
        })),

        "fake_player.set_health" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let health = args.get("health").and_then(|v| v.as_f64()).unwrap_or(20.0) as f32;
            Ok(json!(fake_player::set_health(host, id, health)))
        })),

        "fake_player.set_gamemode" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let mode = args
                .get("mode")
                .and_then(|v| v.as_str())
                .map(fake_player::parse_game_mode)
                .unwrap_or(mod_api::GameMode::Survival);
            Ok(json!(fake_player::set_gamemode(host, id, mode)))
        })),

        "fake_player.get" => Some((|| {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")?;
            let snap = crate::api::try_with_host(|h| fake_player::get_snapshot(Some(h), id))
                .unwrap_or_else(|| fake_player::get_snapshot(None, id));
            Ok(snap.map(|s| snapshot_to_json(&s)).unwrap_or(JsonValue::Null))
        })()),

        "fake_player.list" => Some((|| {
            let list = crate::api::try_with_host(|h| fake_player::list_snapshots(Some(h)))
                .unwrap_or_else(|| fake_player::list_snapshots(None));
            Ok(JsonValue::Array(list.iter().map(snapshot_to_json).collect()))
        })()),

        // =====================================================================
        // Atmosphere, Fog, Camera Shake, HUD Overlays & Boss Bars
        // =====================================================================
        "atmosphere.set_fog" => Some((|| {
            let rgb = match (
                args.get("r").and_then(|v| v.as_f64()),
                args.get("g").and_then(|v| v.as_f64()),
                args.get("b").and_then(|v| v.as_f64()),
            ) {
                (Some(r), Some(g), Some(b)) => Some([r as f32, g as f32, b as f32]),
                _ => None,
            };
            atmosphere::set_fog(
                mod_id,
                FogOverride {
                    rgb,
                    start: args.get("start").and_then(|v| v.as_f64()).map(|f| f as f32),
                    end: args.get("end").and_then(|v| v.as_f64()).map(|f| f as f32),
                    sky_end: args.get("sky_end").and_then(|v| v.as_f64()).map(|f| f as f32),
                    cloud_end: args
                        .get("cloud_end")
                        .and_then(|v| v.as_f64())
                        .map(|f| f as f32),
                    fog_type: args.get("fog_type").and_then(|v| v.as_str()).map(str::to_string),
                },
            );
            Ok(JsonValue::Null)
        })()),

        "atmosphere.reset_fog" => Some({
            atmosphere::reset_fog(mod_id);
            Ok(JsonValue::Null)
        }),

        "camera.shake" => Some((|| {
            let intensity = args.get("intensity").and_then(|v| v.as_f64()).unwrap_or(2.0) as f32;
            let duration = args.get("duration").and_then(|v| v.as_u64()).unwrap_or(20).max(1) as u32;
            let opts = args.get("opts").unwrap_or(args);
            atmosphere::trigger_shake(ShakeInstance {
                mod_id: mod_id.to_string(),
                intensity: intensity.clamp(0.0, 45.0),
                remaining_ticks: duration,
                total_ticks: duration,
                pitch_scale: opts.get("pitch").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                yaw_scale: opts.get("yaw").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                roll_scale: opts.get("roll").and_then(|v| v.as_f64()).unwrap_or(1.4) as f32,
                offset_scale: opts.get("offset").and_then(|v| v.as_f64()).unwrap_or(0.05) as f32,
                frequency: opts.get("frequency").and_then(|v| v.as_f64()).unwrap_or(2.5) as f32,
            });
            Ok(JsonValue::Null)
        })()),

        "camera.stop_shake" => Some({
            atmosphere::stop_shake(mod_id);
            Ok(JsonValue::Null)
        }),

        "hud.hide_layer" => Some((|| {
            let layer = args
                .get("layer")
                .and_then(|v| v.as_str())
                .ok_or("hud.hide_layer missing layer")?;
            let hidden = args.get("hidden").and_then(|v| v.as_bool()).unwrap_or(true);
            atmosphere::set_hide_layer(mod_id, layer, hidden);
            Ok(JsonValue::Null)
        })()),

        "hud.set_overlay" => Some((|| {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("hud.set_overlay missing id")?
                .to_string();
            let spec = args.get("spec").unwrap_or(args);
            let kind_str = spec
                .get("kind")
                .or_else(|| spec.get("type"))
                .and_then(|v| v.as_str())
                .unwrap_or("rect")
                .to_ascii_lowercase();
            let z_order = spec.get("z_order").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let mut ttl_ticks = spec.get("ttl_ticks").and_then(|v| v.as_u64()).map(|u| u as u32);
            let normalized = spec
                .get("normalized")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            let kind = match kind_str.as_str() {
                "gradient" => HudOverlayKind::Gradient {
                    x: spec.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    y: spec.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    w: spec.get("w").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32,
                    h: spec.get("h").and_then(|v| v.as_f64()).unwrap_or(20.0) as f32,
                    top_color: parse_hex_or_u32(spec.get("top_color"), 0xCC00_0000),
                    bottom_color: parse_hex_or_u32(spec.get("bottom_color"), 0x0000_0000),
                    normalized,
                },
                "text" => HudOverlayKind::Text {
                    text: spec.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    x: spec.get("x").and_then(|v| v.as_f64()).unwrap_or(8.0) as f32,
                    y: spec.get("y").and_then(|v| v.as_f64()).unwrap_or(8.0) as f32,
                    color: parse_hex_or_u32(spec.get("color"), 0xFFFF_FFFF),
                    scale: spec.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                    shadow: spec.get("shadow").and_then(|v| v.as_bool()).unwrap_or(true),
                    centered: spec.get("centered").and_then(|v| v.as_bool()).unwrap_or(false),
                    normalized,
                },
                "sprite" => HudOverlayKind::Sprite {
                    sprite: spec
                        .get("sprite")
                        .and_then(|v| v.as_str())
                        .ok_or("sprite overlay missing sprite")?
                        .to_string(),
                    x: spec.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    y: spec.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    w: spec.get("w").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                    h: spec.get("h").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                    src: [
                        spec.get("src_x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                        spec.get("src_y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                        spec.get("src_w").and_then(|v| v.as_f64()).unwrap_or(256.0) as f32,
                        spec.get("src_h").and_then(|v| v.as_f64()).unwrap_or(256.0) as f32,
                    ],
                    tint: spec.get("tint").map(|v| parse_hex_or_u32(Some(v), 0xFFFF_FFFF)),
                    normalized: spec.get("normalized").and_then(|v| v.as_bool()).unwrap_or(true),
                },
                "vignette" => HudOverlayKind::Vignette {
                    rgb: parse_hex_or_u32(spec.get("color"), 0x0000_0000),
                    thickness: spec.get("thickness").and_then(|v| v.as_f64()).unwrap_or(0.22) as f32,
                    alpha: spec.get("alpha").and_then(|v| v.as_f64()).unwrap_or(0.8) as f32,
                },
                "scanlines" | "vhs" => HudOverlayKind::Scanlines {
                    spacing: spec.get("spacing").and_then(|v| v.as_f64()).unwrap_or(3.0) as f32,
                    alpha: spec.get("alpha").and_then(|v| v.as_f64()).unwrap_or(0.28) as f32,
                    rgb: parse_hex_or_u32(spec.get("color"), 0x0000_0000),
                    jitter: spec.get("jitter").and_then(|v| v.as_bool()).unwrap_or(true),
                },
                "glitch" | "static" => HudOverlayKind::Glitch {
                    intensity: spec.get("intensity").and_then(|v| v.as_f64()).unwrap_or(0.6) as f32,
                    bars: spec.get("bars").and_then(|v| v.as_u64()).unwrap_or(14) as usize,
                    rgb: spec.get("color").map(|v| parse_hex_or_u32(Some(v), 0x00FF_FFFF)),
                },
                "flash" => {
                    let dur = spec
                        .get("duration_ticks")
                        .or_else(|| spec.get("ttl_ticks"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(12)
                        .max(1) as u32;
                    ttl_ticks = Some(dur);
                    HudOverlayKind::Flash {
                        rgb: parse_hex_or_u32(spec.get("color"), 0x00FF_FFFF),
                        max_alpha: spec.get("alpha").and_then(|v| v.as_f64()).unwrap_or(0.95) as f32,
                        total_ticks: dur,
                    }
                }
                _ => HudOverlayKind::Rect {
                    x: spec.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    y: spec.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    w: spec.get("w").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32,
                    h: spec.get("h").and_then(|v| v.as_f64()).unwrap_or(20.0) as f32,
                    color: parse_hex_or_u32(spec.get("color"), 0x8800_0000),
                    normalized,
                },
            };

            atmosphere::set_overlay(HudOverlay {
                mod_id: mod_id.to_string(),
                id,
                z_order,
                ttl_ticks,
                kind,
            });
            Ok(JsonValue::Null)
        })()),

        "hud.remove_overlay" => Some((|| {
            let id = args.get("id").and_then(|v| v.as_str()).ok_or("missing id")?;
            Ok(json!(atmosphere::remove_overlay(mod_id, id)))
        })()),

        "hud.clear" => Some({
            atmosphere::clear_mod_hud(mod_id);
            Ok(JsonValue::Null)
        }),

        "boss_bar.create" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_str()).ok_or("missing id")?;
            let title = args.get("title").and_then(|v| v.as_str()).unwrap_or(id);
            let opts = args.get("opts").unwrap_or(args);
            let upd = BossBarUpdate {
                title: Some(title.to_string()),
                value: opts.get("value").and_then(|v| v.as_i64()).map(|i| i as i32),
                max: opts.get("max").and_then(|v| v.as_i64()).map(|i| i as i32),
                color: opts.get("color").and_then(|v| v.as_str()).map(atmosphere::parse_boss_color),
                overlay: opts
                    .get("overlay")
                    .and_then(|v| v.as_str())
                    .map(atmosphere::parse_boss_overlay),
                darken_screen: opts.get("darken_screen").and_then(|v| v.as_bool()),
                play_music: opts.get("play_music").and_then(|v| v.as_bool()),
                create_world_fog: opts.get("create_world_fog").and_then(|v| v.as_bool()),
                visible: opts.get("visible").and_then(|v| v.as_bool()),
            };
            let add_all = opts.get("add_all").and_then(|v| v.as_bool()).unwrap_or(true);
            Ok(json!(atmosphere::create_or_update_boss_bar(host, id, title, &upd, add_all)?))
        })),

        "boss_bar.update" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_str()).ok_or("missing id")?;
            let opts = args.get("opts").unwrap_or(args);
            let upd = BossBarUpdate {
                title: opts.get("title").and_then(|v| v.as_str()).map(str::to_string),
                value: opts.get("value").and_then(|v| v.as_i64()).map(|i| i as i32),
                max: opts.get("max").and_then(|v| v.as_i64()).map(|i| i as i32),
                color: opts.get("color").and_then(|v| v.as_str()).map(atmosphere::parse_boss_color),
                overlay: opts
                    .get("overlay")
                    .and_then(|v| v.as_str())
                    .map(atmosphere::parse_boss_overlay),
                darken_screen: opts.get("darken_screen").and_then(|v| v.as_bool()),
                play_music: opts.get("play_music").and_then(|v| v.as_bool()),
                create_world_fog: opts.get("create_world_fog").and_then(|v| v.as_bool()),
                visible: opts.get("visible").and_then(|v| v.as_bool()),
            };
            Ok(json!(atmosphere::update_boss_bar(host, id, &upd)))
        })),

        "boss_bar.add_player" | "boss_bar.remove_player" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_str()).ok_or("missing id")?;
            let player_name = args.get("player").and_then(|v| v.as_str());
            let target = player_name.and_then(|n| find_player_by_name(host, Some(n)));
            let add = op == "boss_bar.add_player";
            Ok(json!(atmosphere::boss_bar_set_player(host, id, target, add)))
        })),

        "boss_bar.remove" => Some(with_host(|host| {
            let id = args.get("id").and_then(|v| v.as_str()).ok_or("missing id")?;
            Ok(json!(atmosphere::remove_boss_bar(host, id)))
        })),

        // =====================================================================
        // Custom Entities / Dwellers (`Lumen.registry.register_entity`)
        // =====================================================================
        "registry.register_entity" => Some((|| {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("register_entity missing 'id'")?
                .to_string();
            let display_name = args
                .get("display_name")
                .or_else(|| args.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .to_string();
            let preset = args
                .get("preset")
                .and_then(|v| v.as_str())
                .unwrap_or("humanoid");
            let texture = args
                .get("texture")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:block/black_concrete");
            let tint = parse_hex_or_u32(args.get("tint"), 0xFFFF_FFFF);
            let eye_tint = args
                .get("eye_color")
                .map(|v| parse_hex_or_u32(Some(v), 0xFF22_22));

            let mut cubes = Vec::new();
            if let Some(arr) = args.get("cubes").and_then(|v| v.as_array()) {
                for c in arr {
                    cubes.push(EntityCubeSpec {
                        from: vec3_f32(c.get("from"), [-4.0, 0.0, -4.0]),
                        to: vec3_f32(c.get("to"), [4.0, 16.0, 4.0]),
                        pivot: vec3_f32(c.get("pivot"), [0.0, 0.0, 0.0]),
                        texture: c
                            .get("texture")
                            .and_then(|v| v.as_str())
                            .unwrap_or(texture)
                            .to_string(),
                        tint: parse_hex_or_u32(c.get("tint"), tint),
                        role: c
                            .get("part")
                            .or_else(|| c.get("role"))
                            .and_then(|v| v.as_str())
                            .map(ModelPartRole::from_str)
                            .unwrap_or(ModelPartRole::Body),
                        emissive: c.get("emissive").and_then(|v| v.as_bool()).unwrap_or(false),
                    });
                }
            } else if preset.eq_ignore_ascii_case("tall_dweller")
                || preset.eq_ignore_ascii_case("dweller")
            {
                cubes = custom_entity::preset_tall_dweller_cubes(
                    texture,
                    tint,
                    eye_tint.unwrap_or(0xFF11_11),
                );
            } else {
                cubes = custom_entity::preset_humanoid_cubes(texture, tint, eye_tint);
            }

            let default_height = if preset.eq_ignore_ascii_case("tall_dweller")
                || preset.eq_ignore_ascii_case("dweller")
            {
                2.9
            } else {
                1.95
            };

            custom_entity::queue_entity(CustomEntitySpec {
                id,
                display_name,
                width: args.get("width").and_then(|v| v.as_f64()).unwrap_or(0.65),
                height: args
                    .get("height")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(default_height),
                pickable: args.get("pickable").and_then(|v| v.as_bool()).unwrap_or(true),
                summonable: args
                    .get("summonable")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                save: args.get("save").and_then(|v| v.as_bool()).unwrap_or(true),
                tracking_chunks: args
                    .get("tracking_chunks")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(8) as i32,
                scale: args.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                cubes,
                ai: args
                    .get("ai")
                    .or_else(|| args.get("behavior"))
                    .and_then(|v| v.as_str())
                    .map(EntityAiMode::from_str)
                    .unwrap_or_default(),
                speed: args.get("speed").and_then(|v| v.as_f64()).unwrap_or(0.25),
                attack_damage: args
                    .get("damage")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(6.0) as f32,
            })?;
            Ok(JsonValue::Null)
        })()),

        // =====================================================================
        // Rich Chat & Custom Commands
        // =====================================================================
        "chat.send_styled" => Some(with_host(|host| {
            let spec = parse_rich_text(args);
            let txt = atmosphere::build_styled_text(&spec);
            let target = args.get("player").and_then(|v| v.as_str());
            if let Some(name) = target {
                if let Some(p) = find_player_by_name(host, Some(name)) {
                    let _ = p.tell(host, txt);
                    return Ok(json!(true));
                }
                return Ok(json!(false));
            }
            Ok(json!(host.messages().broadcast(txt).is_ok()))
        })),

        "chat.broadcast_styled" => Some(with_host(|host| {
            let parts: Vec<RichTextSpec> = args
                .get("parts")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().map(parse_rich_text).collect())
                .unwrap_or_default();
            let txt = atmosphere::build_compound_text(&parts);
            let target = args.get("player").and_then(|v| v.as_str());
            if let Some(name) = target {
                if let Some(p) = find_player_by_name(host, Some(name)) {
                    let _ = p.tell(host, txt);
                    return Ok(json!(true));
                }
                return Ok(json!(false));
            }
            Ok(json!(host.messages().broadcast(txt).is_ok()))
        })),

        "commands.register_name" => Some((|| {
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or("commands.register missing name")?;
            let clean = crate::commands::register_command_name(name)?;
            Ok(json!(clean))
        })()),

        // =====================================================================
        // World Particles, Time, Weather, Lightning, Explosions & Raycast
        // =====================================================================
        "world.spawn_particles" => Some(with_host(|host| {
            let particle = args
                .get("particle")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:smoke");
            let dim = args.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let at = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let opts = args.get("opts").unwrap_or(args);
            let spread = [
                opts.get("dx").and_then(|v| v.as_f64()).unwrap_or(0.3),
                opts.get("dy").and_then(|v| v.as_f64()).unwrap_or(0.3),
                opts.get("dz").and_then(|v| v.as_f64()).unwrap_or(0.3),
            ];
            let speed = opts.get("speed").and_then(|v| v.as_f64()).unwrap_or(0.02);
            let count = opts
                .get("count")
                .and_then(|v| v.as_i64())
                .unwrap_or(10)
                .clamp(1, 256) as i32;
            let Some(pk) = crate::atmosphere::get_particle_key(particle) else {
                return Ok(json!(false));
            };
            let mut po = ParticleOptions::simple(pk);
            if let Some(scale) = opts.get("scale").and_then(|v| v.as_f64()) {
                po.scale = scale as f32;
            }
            if let (Some(r), Some(g), Some(b)) = (
                opts.get("r").and_then(|v| v.as_f64()),
                opts.get("g").and_then(|v| v.as_f64()),
                opts.get("b").and_then(|v| v.as_f64()),
            ) {
                po.color = [r as f32, g as f32, b as f32, 1.0];
            }
            let Some(level) = host.level(dim) else {
                return Ok(json!(false));
            };
            Ok(json!(level.send_particles(host, &po, None, at, spread, speed, count)))
        })),

        "world.set_time" => Some(with_host(|host| {
            let time = args.get("time").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
            let dim = args.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let Some(level) = host.level(dim) else {
                return Ok(json!(false));
            };
            Ok(json!(level.set_clock_time(host, time)))
        })),

        "world.set_weather" => Some(with_host(|host| {
            let mode = args
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("clear")
                .to_ascii_lowercase();
            let dur = args.get("duration").and_then(|v| v.as_i64()).unwrap_or(6000).max(1) as i32;
            let dim = args.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let Some(level) = host.level(dim) else {
                return Ok(json!(false));
            };
            let ok = match mode.as_str() {
                "rain" => level.set_weather(host, 0, dur, true, false),
                "thunder" | "storm" => level.set_weather(host, 0, dur, true, true),
                _ => level.set_weather(host, dur, 0, false, false),
            };
            Ok(json!(ok))
        })),

        "world.set_weather_levels" => Some(with_host(|host| {
            let rain = args.get("rain").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let thunder = args.get("thunder").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let dim = args.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let Some(level) = host.level(dim) else {
                return Ok(json!(false));
            };
            Ok(json!(level.set_weather_levels(host, rain, thunder)))
        })),

        "world.strike_lightning" => Some(with_host(|host| {
            if !crate::api::try_consume_lightning_quota(mod_id) {
                return Ok(json!(false));
            }
            let at = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            if !at.iter().all(|v| v.is_finite()) {
                return Ok(json!(false));
            }
            let visual_only = args
                .get("visual_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let dim = args.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let Some(level) = host.level(dim) else {
                return Ok(json!(false));
            };
            Ok(json!(level.strike_lightning(host, at, visual_only)))
        })),

        "world.explode" => Some(with_host(|host| {
            let at = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            if !at.iter().all(|v| v.is_finite()) {
                return Ok(json!(false));
            }
            let raw_radius = args.get("radius").and_then(|v| v.as_f64()).unwrap_or(3.0);
            let radius = if raw_radius.is_finite() {
                (raw_radius as f32).clamp(0.0, 16.0)
            } else {
                0.0
            };
            let opts = args.get("opts").unwrap_or(args);
            let fire = opts.get("fire").and_then(|v| v.as_bool()).unwrap_or(false);
            let interaction = match opts
                .get("interaction")
                .and_then(|v| v.as_str())
                .unwrap_or("block")
                .to_ascii_lowercase()
                .as_str()
            {
                "none" => ExplosionInteraction::None,
                "mob" => ExplosionInteraction::Mob,
                "tnt" => ExplosionInteraction::Tnt,
                "trigger" => ExplosionInteraction::Trigger,
                _ => ExplosionInteraction::Block,
            };
            let dim = opts.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let Some(level) = host.level(dim) else {
                return Ok(json!(false));
            };
            Ok(json!(level
                .explode(host, None, at, radius, fire, interaction, ExplosionSettings::default())
                .is_ok()))
        })),

        "world.raycast" => Some(with_host(|host| {
            let from = [
                args.get("x1").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y1").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z1").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let to = [
                args.get("x2").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y2").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z2").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let dim = args.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let Some(level) = host.level(dim) else {
                return Ok(JsonValue::Null);
            };
            match level.clip(
                host,
                from,
                to,
                ClipBlock::Outline,
                ClipFluid::None,
                mod_api::CollisionContext::Empty,
            ) {
                Ok(mod_api::ClipOutcome::Hit(hit)) => Ok(json!({
                    "hit": !hit.miss,
                    "x": hit.location[0],
                    "y": hit.location[1],
                    "z": hit.location[2],
                    "bx": hit.block[0],
                    "by": hit.block[1],
                    "bz": hit.block[2],
                })),
                Ok(mod_api::ClipOutcome::Miss) => Ok(json!({
                    "hit": false,
                    "x": to[0],
                    "y": to[1],
                    "z": to[2],
                    "bx": to[0].floor() as i32,
                    "by": to[1].floor() as i32,
                    "bz": to[2].floor() as i32,
                })),
                Ok(_) | Err(_) => Ok(JsonValue::Null),
            }
        })),

        // =====================================================================
        // Entity Manipulation & Line-of-Sight (`Lumen.entity.*`)
        // =====================================================================
        "entity.find_nearby" => Some(with_host(|host| {
            let cx = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let cy = args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0);
            let cz = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let r = args.get("radius").and_then(|v| v.as_f64()).unwrap_or(16.0).max(0.5);
            let dim = args.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let kind_filter = args.get("kind").and_then(|v| v.as_str());
            let Some(level) = host.level(dim) else {
                return Ok(json!([]));
            };
            let mut list = Vec::new();
            let _ = level.visit_entities_in(
                host,
                [cx - r, cy - r, cz - r],
                [cx + r, cy + r, cz + r],
                &mut |e| {
                    list.push(e);
                    std::ops::ControlFlow::Continue(())
                },
            );
            let mut out = Vec::new();
            for e in list {
                let kind = e
                    .kind(host)
                    .and_then(|k| k.id(host))
                    .map(|n| n.as_str().to_string())
                    .unwrap_or_else(|| "unknown".into());
                if let Some(kf) = kind_filter {
                    if kind != kf {
                        continue;
                    }
                }
                let pos = e.position(host).unwrap_or([cx, cy, cz]);
                let dist = ((pos[0] - cx).powi(2) + (pos[1] - cy).powi(2) + (pos[2] - cz).powi(2))
                    .sqrt();
                if dist <= r {
                    out.push(json!({
                        "id": e.id(),
                        "kind": kind,
                        "x": pos[0],
                        "y": pos[1],
                        "z": pos[2],
                        "distance": dist,
                    }));
                }
            }
            Ok(JsonValue::Array(out))
        })),

        "entity.teleport" => Some(with_host(|host| {
            let eid = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")? as u32;
            let Some(e) = host.entity(eid) else {
                return Ok(json!(false));
            };
            let pos = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let rot = match (
                args.get("yaw").and_then(|v| v.as_f64()),
                args.get("pitch").and_then(|v| v.as_f64()),
            ) {
                (Some(y), Some(p)) => Some([y as f32, p as f32]),
                _ => None,
            };
            Ok(json!(e.teleport_to(host, pos, rot)))
        })),

        "entity.set_velocity" => Some(with_host(|host| {
            let eid = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")? as u32;
            let Some(e) = host.entity(eid) else {
                return Ok(json!(false));
            };
            let vel = [
                args.get("vx").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("vy").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("vz").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let ok = e.set_delta_movement(host, vel).is_ok();
            if ok {
                let _ = e.sync_velocity(host);
            }
            Ok(json!(ok))
        })),

        "entity.set_rotation" => Some(with_host(|host| {
            let eid = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")? as u32;
            let Some(e) = host.entity(eid) else {
                return Ok(json!(false));
            };
            let yaw = args.get("yaw").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let pitch = args.get("pitch").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            Ok(json!(e.set_rotation(host, yaw, pitch)))
        })),

        "entity.hurt" => Some(with_host(|host| {
            let eid = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")? as u32;
            let Some(e) = host.entity(eid) else {
                return Ok(json!(false));
            };
            let amount = args.get("amount").and_then(|v| v.as_f64()).unwrap_or(2.0) as f32;
            let dmg = args
                .get("damage_type")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:generic");
            Ok(json!(e.hurt(host, dmg, amount, None, None).unwrap_or(false)))
        })),

        "entity.get_health" => Some(with_host(|host| {
            let eid = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")? as u32;
            let hp = host
                .entity(eid)
                .and_then(|e| host.living(e))
                .and_then(|l| l.health(host));
            Ok(hp.map(|h| json!(h)).unwrap_or(JsonValue::Null))
        })),

        "entity.set_health" => Some(with_host(|host| {
            let eid = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")? as u32;
            let hp = args.get("health").and_then(|v| v.as_f64()).unwrap_or(20.0) as f32;
            let ok = host
                .entity(eid)
                .and_then(|e| host.living(e))
                .is_some_and(|l| l.set_health(host, hp.max(0.0)));
            Ok(json!(ok))
        })),

        "entity.add_effect" => Some(with_host(|host| {
            let eid = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")? as u32;
            let effect_id = args
                .get("effect")
                .and_then(|v| v.as_str())
                .ok_or("missing effect")?;
            let duration = args.get("duration").and_then(|v| v.as_i64()).unwrap_or(200) as i32;
            let amp = args.get("amplifier").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let visible = args.get("visible").and_then(|v| v.as_bool()).unwrap_or(true);
            let Some(ek) = host.effect_key(effect_id) else {
                return Ok(json!(false));
            };
            let eff = ActiveEffect::new(ek, duration, amp, false, visible, true);
            let ok = host
                .entity(eid)
                .and_then(|e| host.living(e))
                .is_some_and(|l| l.add_effect(host, &eff));
            Ok(json!(ok))
        })),

        "entity.set_name" => Some(with_host(|host| {
            let eid = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")? as u32;
            let Some(e) = host.entity(eid) else {
                return Ok(json!(false));
            };
            let name = args.get("name").and_then(|v| v.as_str());
            let visible = args.get("visible").and_then(|v| v.as_bool()).unwrap_or(true);
            let ok = e
                .set_custom_name(host, name.map(Text::literal))
                .unwrap_or(false);
            let _ = e.set_custom_name_visible(host, visible);
            Ok(json!(ok))
        })),

        "entity.remove" => Some(with_host(|host| {
            let eid = args.get("id").and_then(|v| v.as_u64()).ok_or("missing id")? as u32;
            let Some(e) = host.entity(eid) else {
                return Ok(json!(false));
            };
            Ok(json!(e.remove(host, RemovalReason::Discarded)))
        })),

        "entity.is_looking_at" => Some(with_host(|host| {
            let observer: EntityRef = if let Some(eid) = args.get("id").and_then(|v| v.as_u64()) {
                host.entity(eid as u32).ok_or("entity not found")?
            } else {
                let pname = args.get("player").and_then(|v| v.as_str());
                find_player_by_name(host, pname)
                    .ok_or("player not found")?
                    .entity()
            };
            let target = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let max_dist = args.get("max_distance").and_then(|v| v.as_f64()).unwrap_or(64.0);
            let fov_cos = args.get("fov_cos").and_then(|v| v.as_f64()).unwrap_or(0.8);
            let check_occ = args
                .get("check_occlusion")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let dim = args.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let Some(res) = fake_player::check_entity_looking_at(
                host, dim, observer, target, max_dist, fov_cos, check_occ,
            ) else {
                return Ok(JsonValue::Null);
            };
            Ok(json!({
                "looking": res.looking,
                "occluded": res.occluded,
                "dot": res.dot,
                "distance": res.distance,
            }))
        })),

        // =====================================================================
        // Player Manipulation (`Lumen.player.*` extensions)
        // =====================================================================
        "player.get_health" => Some(with_host(|host| {
            let p = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()));
            Ok(p.and_then(|pl| host.living(pl.entity()).and_then(|l| l.health(host)))
                .map(|h| json!(h))
                .unwrap_or(JsonValue::Null))
        })),

        "player.set_health" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(json!(false));
            };
            let hp = args.get("health").and_then(|v| v.as_f64()).unwrap_or(20.0) as f32;
            Ok(json!(host
                .living(p.entity())
                .is_some_and(|l| l.set_health(host, hp.max(0.0)))))
        })),

        "player.hurt" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(json!(false));
            };
            let amount = args.get("amount").and_then(|v| v.as_f64()).unwrap_or(2.0) as f32;
            let dmg = args
                .get("damage_type")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:generic");
            Ok(json!(p.entity().hurt(host, dmg, amount, None, None).unwrap_or(false)))
        })),

        "player.teleport" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(json!(false));
            };
            let pos = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let rot = match (
                args.get("yaw").and_then(|v| v.as_f64()),
                args.get("pitch").and_then(|v| v.as_f64()),
            ) {
                (Some(y), Some(p)) => Some([y as f32, p as f32]),
                _ => None,
            };
            if let Some(dim) = args.get("dim").and_then(|v| v.as_str()) {
                Ok(json!(p.entity().teleport_to_level(host, dim, pos, rot)))
            } else {
                Ok(json!(p.entity().teleport_to(host, pos, rot)))
            }
        })),

        "player.add_effect" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(json!(false));
            };
            let effect_id = args
                .get("effect")
                .and_then(|v| v.as_str())
                .ok_or("missing effect")?;
            let duration = args.get("duration").and_then(|v| v.as_i64()).unwrap_or(200) as i32;
            let amp = args.get("amplifier").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let visible = args.get("visible").and_then(|v| v.as_bool()).unwrap_or(true);
            let Some(ek) = host.effect_key(effect_id) else {
                return Ok(json!(false));
            };
            let eff = ActiveEffect::new(ek, duration, amp, false, visible, true);
            Ok(json!(host
                .living(p.entity())
                .is_some_and(|l| l.add_effect(host, &eff))))
        })),

        "player.give_item" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(json!(false));
            };
            let item = args.get("item").and_then(|v| v.as_str()).ok_or("missing item")?;
            let count = args.get("count").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
            let Ok(ident) = Identifier::parse(item) else {
                return Ok(json!(false));
            };
            let Some(key) = host.item_key(&ident) else {
                return Ok(json!(false));
            };
            let Some(stack) = ItemStack::new(key, count.clamp(1, 64)) else {
                return Ok(json!(false));
            };
            Ok(json!(p.give_stack(host, stack).is_ok()))
        })),

        "player.get_inventory" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(json!([]));
            };
            let list: Vec<JsonValue> = p
                .with_inventory(host, |inv| {
                    inv.iter()
                        .map(|(slot, st)| {
                            let item = st
                                .item()
                                .id(host)
                                .unwrap_or("minecraft:air")
                                .to_string();
                            json!({
                                "slot": slot,
                                "item": item,
                                "count": st.count(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(JsonValue::Array(list))
        })),

        "player.kick" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(json!(false));
            };
            let reason = args
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("Disconnected");
            Ok(json!(p.disconnect(host, Text::literal(reason)).unwrap_or(false)))
        })),

        "player.action_bar" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(json!(false));
            };
            let msg = args.get("message").and_then(|v| v.as_str()).unwrap_or("");
            let txt = if let Some(style) = args.get("style").filter(|v| v.is_object()) {
                let mut spec = parse_rich_text(style);
                spec.text = msg.to_string();
                atmosphere::build_styled_text(&spec)
            } else {
                Text::literal(msg)
            };
            Ok(json!(p.action_bar(host, txt).unwrap_or(false)))
        })),

        "player.tab_list" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(json!(false));
            };
            let header = Text::literal(args.get("header").and_then(|v| v.as_str()).unwrap_or(""));
            let footer = Text::literal(args.get("footer").and_then(|v| v.as_str()).unwrap_or(""));
            Ok(json!(p.tab_list(host, &header, &footer).unwrap_or(false)))
        })),

        "player.is_looking_at" => Some(with_host(|host| {
            let Some(p) = find_player_by_name(host, args.get("name").and_then(|v| v.as_str()))
            else {
                return Ok(JsonValue::Null);
            };
            let target = [
                args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                args.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0),
                args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0),
            ];
            let max_dist = args.get("max_distance").and_then(|v| v.as_f64()).unwrap_or(64.0);
            let fov_cos = args.get("fov_cos").and_then(|v| v.as_f64()).unwrap_or(0.8);
            let check_occ = args
                .get("check_occlusion")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let dim = args.get("dim").and_then(|v| v.as_str()).unwrap_or(DEFAULT_DIM);
            let Some(res) = fake_player::check_entity_looking_at(
                host,
                dim,
                p.entity(),
                target,
                max_dist,
                fov_cos,
                check_occ,
            ) else {
                return Ok(JsonValue::Null);
            };
            Ok(json!({
                "looking": res.looking,
                "occluded": res.occluded,
                "dot": res.dot,
                "distance": res.distance,
            }))
        })),

        _ => None,
    }
}
