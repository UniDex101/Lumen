//! Shared Tier 3 (Worldgen, Dimensions, Networking & Security) operation dispatcher
//! plus shared multi-layer `BlockSpec` JSON parsing for 100% Luau & TypeScript parity.

use std::collections::{BTreeMap, HashMap};

use mod_api::{BiomePoint, DimensionSettings};
use serde_json::{json, Value as JsonValue};

use crate::api::try_with_host;
use crate::consent;
use crate::datapack;
use crate::energy::DEFAULT_DIM;
use crate::net;
use crate::registry::{self, BlockSpec, BlockTextureLayer};
use crate::worldgen::{self, BiomeDecl, BiomeRegionDecl, DimensionDecl, OreDecl};

pub fn parse_rgb_value(v: Option<&JsonValue>) -> Option<u32> {
    let val = v?;
    if let Some(u) = val.as_u64() {
        return Some((u as u32) & 0x00FF_FFFF);
    }
    if let Some(i) = val.as_i64() {
        return Some((i as u32) & 0x00FF_FFFF);
    }
    if let Some(s) = val.as_str() {
        return registry::parse_hex_rgb(s);
    }
    None
}

fn parse_str_list(v: Option<&JsonValue>) -> Vec<String> {
    match v {
        Some(JsonValue::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        Some(JsonValue::String(s)) => vec![s.clone()],
        _ => Vec::new(),
    }
}

fn parse_interval(v: Option<&JsonValue>, default: (f32, f32)) -> (f32, f32) {
    match v {
        Some(JsonValue::Array(arr)) if arr.len() >= 2 => {
            let a = arr[0].as_f64().unwrap_or(default.0 as f64) as f32;
            let b = arr[1].as_f64().unwrap_or(default.1 as f64) as f32;
            (a.clamp(-2.0, 2.0), b.clamp(-2.0, 2.0))
        }
        Some(JsonValue::Number(n)) => {
            let x = (n.as_f64().unwrap_or(0.0) as f32).clamp(-2.0, 2.0);
            (x, x)
        }
        _ => default,
    }
}

/// Shared `register_block` spec parser used by both Luau and TypeScript so multi-layer
/// textures (`layers`, `base_texture` + `overlay_texture`), `tint`, `tint_source`,
/// `render_type`, and optional inline `tags` work identically in both languages.
pub fn register_block_from_json(args: &JsonValue) -> Result<(), String> {
    let id = args
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or("register_block missing 'id'")?
        .to_string();
    let display_name = args
        .get("display_name")
        .or_else(|| args.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or(&id)
        .to_string();
    let template = args
        .get("template")
        .and_then(|v| v.as_str())
        .unwrap_or("minecraft:stone")
        .to_string();

    let mut layers: Vec<BlockTextureLayer> = Vec::new();
    if let Some(arr) = args.get("layers").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                layers.push(BlockTextureLayer {
                    texture: registry::normalize_block_texture_ref(s, &id),
                    tint: None,
                    tint_source: None,
                });
            } else if let Some(obj) = item.as_object() {
                let tex = obj
                    .get("texture")
                    .and_then(|v| v.as_str())
                    .ok_or("block layer missing 'texture'")?;
                layers.push(BlockTextureLayer {
                    texture: registry::normalize_block_texture_ref(tex, &id),
                    tint: parse_rgb_value(obj.get("tint")),
                    tint_source: obj
                        .get("tint_source")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                });
            }
        }
    } else if let Some(base) = args.get("base_texture").and_then(|v| v.as_str()) {
        layers.push(BlockTextureLayer {
            texture: registry::normalize_block_texture_ref(base, &id),
            tint: parse_rgb_value(args.get("base_tint")),
            tint_source: args
                .get("base_tint_source")
                .and_then(|v| v.as_str())
                .map(str::to_string),
        });
        if let Some(overlay) = args.get("overlay_texture").and_then(|v| v.as_str()) {
            layers.push(BlockTextureLayer {
                texture: registry::normalize_block_texture_ref(overlay, &id),
                tint: parse_rgb_value(args.get("overlay_tint").or_else(|| args.get("tint"))),
                tint_source: args
                    .get("overlay_tint_source")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            });
        }
    } else if let Some(tex) = args.get("texture").and_then(|v| v.as_str()) {
        layers.push(BlockTextureLayer {
            texture: registry::normalize_block_texture_ref(tex, &id),
            tint: parse_rgb_value(args.get("tint")),
            tint_source: args
                .get("tint_source")
                .and_then(|v| v.as_str())
                .map(str::to_string),
        });
    }

    let render_type = args
        .get("render_type")
        .and_then(|v| v.as_str())
        .map(registry::normalize_render_type);

    let tint = if layers.is_empty() {
        parse_rgb_value(args.get("tint"))
    } else {
        None
    };
    let tint_source = if layers.is_empty() {
        args.get("tint_source")
            .and_then(|v| v.as_str())
            .map(str::to_string)
    } else {
        None
    };

    // Optional inline `tags: ["#stone", "#minecraft:mineable/pickaxe"]` shorthand
    for tag in parse_str_list(args.get("tags")) {
        let _ = datapack::add_tag(datapack::TagKind::Block, &tag, &id);
    }

    registry::queue_block(BlockSpec {
        id,
        template,
        hardness: args
            .get("hardness")
            .and_then(|v| v.as_f64())
            .map(|f| f as f32),
        resistance: args
            .get("resistance")
            .and_then(|v| v.as_f64())
            .map(|f| f as f32),
        display_name,
        light: args.get("light").and_then(|v| v.as_u64()).map(|u| u as u8),
        requires_tool: args.get("requires_tool").and_then(|v| v.as_bool()),
        occludes: args.get("occludes").and_then(|v| v.as_bool()),
        replaceable: args.get("replaceable").and_then(|v| v.as_bool()),
        sounds: args
            .get("sounds")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        connects_to: args
            .get("connects_to")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        thickness: args
            .get("thickness")
            .and_then(|v| v.as_f64())
            .map(|f| f as f32),
        with_item: args.get("item").and_then(|v| v.as_bool()).unwrap_or(true),
        layers,
        render_type,
        tint,
        tint_source,
    })
}

/// Dispatch any Tier 3 operation (`worldgen.*`, `net.*`, `security.*`).
/// Returns `None` if `op` is not a Tier 3 op.
pub fn handle_tier3_op(
    mod_id: &str,
    op: &str,
    args: &JsonValue,
) -> Option<Result<JsonValue, String>> {
    match op {
        // =====================================================================
        // 1. Worldgen (Ores, Tag-Driven Multi-Layer Ores, Biomes, Dimensions, Schematics)
        // =====================================================================
        "worldgen.add_ore" => Some((|| {
            let id = args
                .get("id")
                .or_else(|| args.get("block"))
                .and_then(|v| v.as_str())
                .ok_or("worldgen.add_ore missing 'id'")?
                .to_string();
            let display_name = args
                .get("display_name")
                .or_else(|| args.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .to_string();
            let block = args
                .get("block")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let deepslate_block = args
                .get("deepslate_block")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let overlay_texture = args
                .get("overlay_texture")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let overlay_tint =
                parse_rgb_value(args.get("overlay_tint").or_else(|| args.get("tint")));
            if block.is_none() && overlay_texture.is_none() {
                return Err(
                    "worldgen.add_ore requires either 'block' or 'overlay_texture'".into(),
                );
            }
            let target_tag = args
                .get("target_tag")
                .or_else(|| args.get("tag"))
                .and_then(|v| v.as_str())
                .unwrap_or("#minecraft:base_stone_overworld")
                .to_string();
            let extra_targets = parse_str_list(args.get("targets"));
            let biomes = {
                let list = parse_str_list(args.get("biomes"));
                if list.is_empty() {
                    vec!["#minecraft:is_overworld".to_string()]
                } else {
                    list
                }
            };
            worldgen::add_ore(OreDecl {
                id,
                display_name,
                block,
                deepslate_block,
                overlay_texture,
                overlay_tint,
                target_tag,
                extra_targets,
                vein_size: args
                    .get("vein_size")
                    .or_else(|| args.get("size"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(8) as u32,
                veins_per_chunk: args
                    .get("veins_per_chunk")
                    .or_else(|| args.get("count"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(8) as u32,
                min_y: args.get("min_y").and_then(|v| v.as_i64()).unwrap_or(-64) as i32,
                max_y: args.get("max_y").and_then(|v| v.as_i64()).unwrap_or(64) as i32,
                distribution: args
                    .get("distribution")
                    .and_then(|v| v.as_str())
                    .unwrap_or("uniform")
                    .to_string(),
                biomes,
                hardness: args
                    .get("hardness")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(3.0) as f32,
                resistance: args
                    .get("resistance")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(3.0) as f32,
                requires_tool: args
                    .get("requires_tool")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                drop_item: args
                    .get("drop_item")
                    .or_else(|| args.get("drop"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                resolved_targets: Vec::new(),
            })?;
            Ok(JsonValue::Null)
        })()),

        "worldgen.add_biome" => Some((|| {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("worldgen.add_biome missing 'id'")?
                .to_string();
            let ambient_particle = args.get("ambient_particle").and_then(|v| {
                let p = v.get("particle").or_else(|| v.get("type")).and_then(|x| x.as_str())?;
                let prob = v.get("probability").and_then(|x| x.as_f64()).unwrap_or(0.01);
                Some((p.to_string(), prob))
            });
            worldgen::add_biome(BiomeDecl {
                id: id.clone(),
                temperature: args
                    .get("temperature")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.5) as f32,
                downfall: args
                    .get("downfall")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.5) as f32,
                has_precipitation: args
                    .get("has_precipitation")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                sky_color: parse_rgb_value(args.get("sky_color")).unwrap_or(0x78A7FF),
                fog_color: parse_rgb_value(args.get("fog_color")).unwrap_or(0xC0D8FF),
                water_color: parse_rgb_value(args.get("water_color")).unwrap_or(0x3F76E4),
                water_fog_color: parse_rgb_value(args.get("water_fog_color")).unwrap_or(0x050533),
                grass_color: parse_rgb_value(args.get("grass_color")),
                foliage_color: parse_rgb_value(args.get("foliage_color")),
                ambient_particle,
                ambient_sound: args
                    .get("ambient_sound")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                mood_sound: args
                    .get("mood_sound")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            })?;

            // Optional inline `region = { dimension?, weight?, temperature?, humidity?, ... }`
            if let Some(reg_obj) = args.get("region").and_then(|v| v.as_object()) {
                let dim = reg_obj
                    .get("dimension")
                    .and_then(|v| v.as_str())
                    .unwrap_or("minecraft:overworld")
                    .to_string();
                let weight = reg_obj
                    .get("weight")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2)
                    .clamp(1, 1000) as u32;
                let pt = BiomePoint {
                    biome: id.clone(),
                    temperature: parse_interval(reg_obj.get("temperature"), (-0.5, 0.5)),
                    humidity: parse_interval(reg_obj.get("humidity"), (-0.5, 0.5)),
                    continentalness: parse_interval(reg_obj.get("continentalness"), (0.0, 1.0)),
                    erosion: parse_interval(reg_obj.get("erosion"), (-1.0, 1.0)),
                    depth: parse_interval(reg_obj.get("depth"), (0.0, 0.0)),
                    weirdness: parse_interval(reg_obj.get("weirdness"), (-2.0, 2.0)),
                    offset: reg_obj
                        .get("offset")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0) as f32,
                };
                worldgen::add_biome_region(BiomeRegionDecl {
                    id: format!("{}_region", id),
                    dimension: dim,
                    weight,
                    points: vec![pt],
                })?;
            }
            Ok(JsonValue::Null)
        })()),

        "worldgen.add_biome_region" => Some((|| {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("worldgen.add_biome_region missing 'id'")?
                .to_string();
            let dimension = args
                .get("dimension")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:overworld")
                .to_string();
            let weight = args
                .get("weight")
                .and_then(|v| v.as_u64())
                .unwrap_or(2)
                .clamp(1, 1000) as u32;
            let mut points = Vec::new();
            if let Some(arr) = args.get("points").and_then(|v| v.as_array()) {
                for p in arr {
                    let biome = p
                        .get("biome")
                        .and_then(|v| v.as_str())
                        .ok_or("biome_region point missing 'biome'")?
                        .to_string();
                    points.push(BiomePoint {
                        biome,
                        temperature: parse_interval(p.get("temperature"), (-0.5, 0.5)),
                        humidity: parse_interval(p.get("humidity"), (-0.5, 0.5)),
                        continentalness: parse_interval(p.get("continentalness"), (0.0, 1.0)),
                        erosion: parse_interval(p.get("erosion"), (-1.0, 1.0)),
                        depth: parse_interval(p.get("depth"), (0.0, 0.0)),
                        weirdness: parse_interval(p.get("weirdness"), (-2.0, 2.0)),
                        offset: p
                            .get("offset")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0)
                            .clamp(0.0, 1.0) as f32,
                    });
                }
            }
            worldgen::add_biome_region(BiomeRegionDecl {
                id,
                dimension,
                weight,
                points,
            })?;
            Ok(JsonValue::Null)
        })()),

        "worldgen.add_mob_spawn" => Some((|| {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("worldgen.add_mob_spawn missing 'id'")?
                .to_string();
            let entity = args
                .get("entity")
                .and_then(|v| v.as_str())
                .ok_or("worldgen.add_mob_spawn missing 'entity'")?
                .to_string();
            let biomes = {
                let list = parse_str_list(args.get("biomes"));
                if list.is_empty() {
                    vec!["#minecraft:is_overworld".to_string()]
                } else {
                    list
                }
            };
            let weight = args.get("weight").and_then(|v| v.as_u64()).unwrap_or(10) as u32;
            let min_count = args.get("min_count").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
            let max_count = args.get("max_count").and_then(|v| v.as_u64()).unwrap_or(2) as u32;
            worldgen::add_mob_spawn(id, biomes, entity, weight, min_count, max_count)?;
            Ok(JsonValue::Null)
        })()),

        "worldgen.remove_mob_spawn" => Some((|| {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("worldgen.remove_mob_spawn missing 'id'")?
                .to_string();
            let biomes = parse_str_list(args.get("biomes"));
            let entities = parse_str_list(args.get("entities").or_else(|| args.get("entity")));
            worldgen::remove_mob_spawn(id, biomes, entities)?;
            Ok(JsonValue::Null)
        })()),

        "worldgen.modify_biome" => Some((|| {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("worldgen.modify_biome missing 'id'")?
                .to_string();
            let biomes = parse_str_list(args.get("biomes"));
            worldgen::modify_biome_colors(
                id,
                biomes,
                parse_rgb_value(args.get("sky_color")),
                parse_rgb_value(args.get("fog_color")),
                parse_rgb_value(args.get("water_color")),
                parse_rgb_value(args.get("water_fog_color")),
                parse_rgb_value(args.get("grass_color")),
                parse_rgb_value(args.get("foliage_color")),
            )?;
            Ok(JsonValue::Null)
        })()),

        "worldgen.register_dimension" => Some((|| {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("worldgen.register_dimension missing 'id'")?
                .to_string();
            let preset = args
                .get("preset")
                .or_else(|| args.get("generator"))
                .and_then(|v| v.as_str())
                .unwrap_or("void")
                .to_string();

            let mut settings = DimensionSettings::default();
            if let Some(v) = args.get("min_y").and_then(|v| v.as_i64()) {
                settings.min_y = ((v as i32) / 16) * 16;
            }
            if let Some(v) = args.get("height").and_then(|v| v.as_i64()) {
                settings.height = (((v as i32).max(16)) / 16) * 16;
                settings.logical_height = settings.height;
            }
            if let Some(v) = args.get("has_skylight").and_then(|v| v.as_bool()) {
                settings.has_skylight = v;
            }
            if let Some(v) = args.get("has_ceiling").and_then(|v| v.as_bool()) {
                settings.has_ceiling = v;
            }
            if let Some(v) = args.get("has_fixed_time").and_then(|v| v.as_bool()) {
                settings.has_fixed_time = v;
            }
            if let Some(v) = args.get("ambient_light").and_then(|v| v.as_f64()) {
                settings.ambient_light = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(v) = args.get("biome").and_then(|v| v.as_str()) {
                settings.biome = v.to_string();
            }
            if let Some(v) = args.get("noise_settings").and_then(|v| v.as_str()) {
                settings.noise_settings = v.to_string();
            }
            if let Some(v) = args.get("skybox").and_then(|v| v.as_str()) {
                settings.skybox = v.to_string();
            }
            if let Some(v) = args.get("day_cycle").and_then(|v| v.as_str()) {
                settings.day_cycle = v.to_string();
            }
            if let Some(v) = args.get("sky_color").and_then(|v| v.as_str()) {
                settings.sky_color = Some(v.to_string());
            }
            if let Some(v) = args.get("fog_color").and_then(|v| v.as_str()) {
                settings.fog_color = Some(v.to_string());
            }
            if let Some(v) = args.get("sea_level").and_then(|v| v.as_i64()) {
                settings.sea_level = Some(v as i32);
            }
            if let Some(v) = args.get("coordinate_scale").and_then(|v| v.as_f64()) {
                settings.coordinate_scale = v.clamp(0.0001, 30_000_000.0);
            }

            let floor_block = args
                .get("floor_block")
                .and_then(|v| v.as_str())
                .unwrap_or(if preset.eq_ignore_ascii_case("backrooms") {
                    "minecraft:yellow_wool"
                } else {
                    "minecraft:polished_deepslate"
                })
                .to_string();
            let wall_block = args
                .get("wall_block")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:stripped_birch_wood")
                .to_string();
            let ceiling_block = args
                .get("ceiling_block")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:smooth_stone")
                .to_string();
            let light_block = args
                .get("light_block")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:ochre_froglight")
                .to_string();
            let floor_y = args.get("floor_y").and_then(|v| v.as_i64()).unwrap_or(64) as i32;
            let room_height = args
                .get("room_height")
                .and_then(|v| v.as_i64())
                .unwrap_or(4) as i32;

            worldgen::register_dimension(DimensionDecl {
                id,
                preset,
                settings,
                floor_block,
                wall_block,
                ceiling_block,
                light_block,
                floor_y,
                room_height,
            })?;
            Ok(JsonValue::Null)
        })()),

        "worldgen.place_schematic" => Some((|| {
            let x = args.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let y = args.get("y").and_then(|v| v.as_i64()).unwrap_or(64) as i32;
            let z = args.get("z").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let dim = args
                .get("dim")
                .or_else(|| args.get("dimension"))
                .and_then(|v| v.as_str())
                .unwrap_or(DEFAULT_DIM);
            let mut palette = HashMap::new();
            if let Some(obj) = args.get("palette").and_then(|v| v.as_object()) {
                for (k, v) in obj {
                    if let (Some(ch), Some(block_str)) = (k.chars().next(), v.as_str()) {
                        palette.insert(ch, block_str.to_string());
                    }
                }
            }
            let mut layers: Vec<Vec<String>> = Vec::new();
            if let Some(arr) = args.get("layers").and_then(|v| v.as_array()) {
                for layer in arr {
                    if let Some(rows) = layer.as_array() {
                        layers.push(
                            rows.iter()
                                .filter_map(|r| r.as_str().map(str::to_string))
                                .collect(),
                        );
                    }
                }
            }
            let placed = try_with_host(|host| {
                worldgen::place_schematic(host, dim, [x, y, z], &palette, &layers)
            })
            .ok_or_else(|| "worldgen.place_schematic requires an active server host".to_string())??;
            Ok(json!(placed))
        })()),

        // =====================================================================
        // 2. Client <-> Server Custom Networking (`Lumen.net.*`)
        // =====================================================================
        "net.send_to_client" => Some((|| {
            let player = args.get("player").and_then(|v| v.as_str());
            let channel = args
                .get("channel")
                .and_then(|v| v.as_str())
                .ok_or("net.send_to_client missing 'channel'")?;
            let payload = args.get("payload").cloned().unwrap_or(JsonValue::Null);
            let count = try_with_host(|host| {
                net::send_to_client(host, player, mod_id, channel, payload.clone())
            })
            .unwrap_or(Ok(0))?;
            Ok(json!(count))
        })()),

        "net.send_to_server" => Some((|| {
            let channel = args
                .get("channel")
                .and_then(|v| v.as_str())
                .ok_or("net.send_to_server missing 'channel'")?;
            let payload = args.get("payload").cloned().unwrap_or(JsonValue::Null);
            net::queue_send_to_server(mod_id, channel, payload)?;
            Ok(json!(true))
        })()),

        // =====================================================================
        // 3. Mod Fingerprinting & Server Consent (`Lumen.security.*`)
        // =====================================================================
        "security.fingerprint" => Some((|| {
            let target = args
                .get("mod_id")
                .and_then(|v| v.as_str())
                .unwrap_or(mod_id);
            match consent::get_local_fingerprint(target) {
                Some(rec) => Ok(json!(rec.sha256)),
                None => Ok(JsonValue::Null),
            }
        })()),

        "security.list_fingerprints" => Some((|| {
            let list: Vec<JsonValue> = consent::list_local_fingerprints()
                .into_iter()
                .map(|r| {
                    json!({
                        "mod_id": r.mod_id,
                        "sha256": r.sha256,
                        "file_count": r.file_count,
                        "total_bytes": r.total_bytes,
                    })
                })
                .collect();
            Ok(JsonValue::Array(list))
        })()),

        "security.server_status" => Some((|| {
            let server_id = args
                .get("server_id")
                .and_then(|v| v.as_str())
                .ok_or("security.server_status missing 'server_id'")?;
            let status = consent::server_status(server_id)
                .map(|d| d.as_str())
                .unwrap_or("unknown");
            Ok(json!(status))
        })()),

        "security.stage_server_bundle" => Some((|| {
            let server_id = args
                .get("server_id")
                .and_then(|v| v.as_str())
                .ok_or("security.stage_server_bundle missing 'server_id'")?;
            let mut mods = BTreeMap::new();
            if let Some(obj) = args.get("mods").and_then(|v| v.as_object()) {
                for (k, v) in obj {
                    if let Some(fp) = v.as_str() {
                        mods.insert(k.clone(), fp.to_string());
                    }
                }
            }
            let (dec, bundle_sha) = consent::stage_server_bundle(server_id, mods);
            Ok(json!({ "decision": dec.as_str(), "bundle_sha256": bundle_sha }))
        })()),

        _ => None,
    }
}
