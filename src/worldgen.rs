//! Tier 3 Worldgen: Ores (including dynamic multi-layer `#stone` tag ores!), Custom Biomes,
//! Biome Regions, Biome Modifiers, Custom Dimensions + Stateless Rust ChunkGenerator Presets,
//! and Runtime Schematic Placement.
//!
//! - Datapack files (`worldgen/configured_feature`, `worldgen/placed_feature`, `worldgen/biome`)
//!   are emitted automatically into `datapacks/Lumen_Data/` by `datapack::compile_data_pack`.
//! - Sunrise code-level registrations (`declare_biome_modifier`, `declare_biome_region`,
//!   `register_chunk_generator`, `register_dimension`) run inside `Hooks::register`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex};

use mod_api::{
    BiomeColourChange, BiomeModifier, BiomeModifierOperation, BiomeModifierSpawner, BiomePoint,
    BiomeRegion, BiomeSourceKind, BlockKey, BlockUpdateFlags, ChunkAccess, ChunkGenerator,
    DimensionSettings, Registrar, ServerHost, VanillaStages,
};
use serde_json::{json, Map as JsonMap, Value as JsonValue};

const NOISE_GENERATOR: &str = "minecraft:noise";

use crate::datapack;
use crate::id;
use crate::registry::{self, BlockSpec, BlockTextureLayer};

// ============================================================================
// Declarations
// ============================================================================

#[derive(Debug, Clone)]
pub struct OreDecl {
    /// Feature & primary ore ID, e.g. `"lumen:my_mod/cooc_ore"`.
    pub id: String,
    /// Display name prefix (used when auto-generating multi-layer ore variants).
    pub display_name: String,
    /// Explicit ore block ID (used when NOT using `overlay_texture` auto-variants).
    pub block: Option<String>,
    /// Optional explicit deepslate ore block ID.
    pub deepslate_block: Option<String>,
    /// Overlay texture for automatic multi-layer ore variants (works with any resource pack!).
    pub overlay_texture: Option<String>,
    /// Optional 24-bit RGB tint for the ore overlay layer.
    pub overlay_tint: Option<u32>,
    /// Block tag whose members receive this ore (e.g. `"#minecraft:base_stone_overworld"` or `"#stone"`).
    pub target_tag: String,
    /// Explicit extra target host blocks in addition to `target_tag`.
    pub extra_targets: Vec<String>,
    /// Max blocks per vein (`size`).
    pub vein_size: u32,
    /// Veins per chunk (`count`).
    pub veins_per_chunk: u32,
    pub min_y: i32,
    pub max_y: i32,
    /// `"uniform"` or `"triangle"` / `"trapezoid"`.
    pub distribution: String,
    /// Biomes or biome tags where the ore generates (default `["#minecraft:is_overworld"]`).
    pub biomes: Vec<String>,
    /// Hardness / resistance / requires_tool for auto-generated multi-layer ore blocks.
    pub hardness: f32,
    pub resistance: f32,
    pub requires_tool: bool,
    /// Optional item dropped by every generated ore variant (via `datapack::set_block_drop`).
    pub drop_item: Option<String>,
    /// Expanded `(host_block_id, ore_block_id)` pairs populated by `finalize_tag_ores()`.
    pub resolved_targets: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct BiomeDecl {
    pub id: String,
    pub temperature: f32,
    pub downfall: f32,
    pub has_precipitation: bool,
    pub sky_color: u32,
    pub fog_color: u32,
    pub water_color: u32,
    pub water_fog_color: u32,
    pub grass_color: Option<u32>,
    pub foliage_color: Option<u32>,
    pub ambient_particle: Option<(String, f64)>,
    pub ambient_sound: Option<String>,
    pub mood_sound: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BiomeRegionDecl {
    pub id: String,
    pub dimension: String,
    pub weight: u32,
    pub points: Vec<BiomePoint>,
}

#[derive(Debug, Clone)]
pub struct BiomeModifierDecl {
    pub id: String,
    pub modifier: BiomeModifier,
}

#[derive(Debug, Clone)]
pub struct DimensionDecl {
    pub id: String,
    /// Preset name: `"noise"`, `"void"`, `"flat"`, `"backrooms"`, `"islands"`, or a custom generator id.
    pub preset: String,
    pub settings: DimensionSettings,
    /// Custom block IDs for built-in generators (`floor_block`, `wall_block`, `ceiling_block`, `light_block`).
    pub floor_block: String,
    pub wall_block: String,
    pub ceiling_block: String,
    pub light_block: String,
    pub floor_y: i32,
    pub room_height: i32,
}

#[derive(Default)]
struct WorldgenRegistry {
    ores: BTreeMap<String, OreDecl>,
    biomes: BTreeMap<String, BiomeDecl>,
    regions: BTreeMap<String, BiomeRegionDecl>,
    modifiers: BTreeMap<String, BiomeModifierDecl>,
    dimensions: BTreeMap<String, DimensionDecl>,
    /// Frozen copy read by stateless `ChunkGenerator` workers by dimension id.
    dim_params: HashMap<String, DimensionDecl>,
}

static WORLDGEN: LazyLock<Mutex<WorldgenRegistry>> =
    LazyLock::new(|| Mutex::new(WorldgenRegistry::default()));

fn split_id(id_str: &str) -> (&str, &str) {
    id_str.split_once(':').unwrap_or(("lumen", id_str))
}

/// Sanitize a target block id like `"lumen:other_mod/red_stone"` into a safe path suffix
/// like `"lumen_other_mod_red_stone"`.
fn sanitize_suffix(id_str: &str) -> String {
    id_str
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn add_ore(decl: OreDecl) -> Result<(), String> {
    id::validate_owned_resource_location(&decl.id)?;
    WORLDGEN
        .lock()
        .map_err(|e| e.to_string())?
        .ores
        .insert(decl.id.clone(), decl);
    Ok(())
}

pub fn add_biome(decl: BiomeDecl) -> Result<(), String> {
    id::validate_owned_resource_location(&decl.id)?;
    WORLDGEN
        .lock()
        .map_err(|e| e.to_string())?
        .biomes
        .insert(decl.id.clone(), decl);
    Ok(())
}

pub fn add_biome_region(decl: BiomeRegionDecl) -> Result<(), String> {
    id::validate_owned_resource_location(&decl.id)?;
    let region = BiomeRegion::new(decl.dimension.clone(), decl.weight, decl.points.clone());
    region
        .check()
        .map_err(|e| format!("invalid biome_region '{}': {:?}", decl.id, e))?;
    WORLDGEN
        .lock()
        .map_err(|e| e.to_string())?
        .regions
        .insert(decl.id.clone(), decl);
    Ok(())
}

pub fn add_biome_modifier(decl: BiomeModifierDecl) -> Result<(), String> {
    id::validate_owned_resource_location(&decl.id)?;
    WORLDGEN
        .lock()
        .map_err(|e| e.to_string())?
        .modifiers
        .insert(decl.id.clone(), decl);
    Ok(())
}

pub fn add_mob_spawn(
    id_str: String,
    biomes: Vec<String>,
    entity: String,
    weight: u32,
    min_count: u32,
    max_count: u32,
) -> Result<(), String> {
    add_biome_modifier(BiomeModifierDecl {
        id: id_str,
        modifier: BiomeModifier {
            biomes,
            operation: BiomeModifierOperation::AddSpawns {
                spawners: vec![BiomeModifierSpawner {
                    entity,
                    weight,
                    min_count: min_count.max(1),
                    max_count: max_count.max(min_count.max(1)),
                }],
            },
        },
    })
}

pub fn remove_mob_spawn(
    id_str: String,
    biomes: Vec<String>,
    entity_types: Vec<String>,
) -> Result<(), String> {
    add_biome_modifier(BiomeModifierDecl {
        id: id_str,
        modifier: BiomeModifier {
            biomes,
            operation: BiomeModifierOperation::RemoveSpawns { entity_types },
        },
    })
}

pub fn modify_biome_colors(
    id_str: String,
    biomes: Vec<String>,
    sky_color: Option<u32>,
    fog_color: Option<u32>,
    water_color: Option<u32>,
    water_fog_color: Option<u32>,
    grass_color: Option<u32>,
    foliage_color: Option<u32>,
) -> Result<(), String> {
    add_biome_modifier(BiomeModifierDecl {
        id: id_str,
        modifier: BiomeModifier {
            biomes,
            operation: BiomeModifierOperation::ModifyBiome {
                temperature: None,
                downfall: None,
                has_precipitation: None,
                temperature_modifier: None,
                sky_color: sky_color.map(|c| c & 0xFFFFFF),
                fog_color: fog_color.map(|c| c & 0xFFFFFF),
                water_color: water_color.map(|c| c & 0xFFFFFF),
                water_fog_color: water_fog_color.map(|c| c & 0xFFFFFF),
                foliage_color: foliage_color
                    .map(|rgb| BiomeColourChange::Set { rgb: rgb & 0xFFFFFF }),
                dry_foliage_color: None,
                grass_color: grass_color.map(|rgb| BiomeColourChange::Set { rgb: rgb & 0xFFFFFF }),
                ambient_particles: None,
                ambient_loop: None,
                ambient_additions: None,
                ambient_mood: None,
                background_music: None,
                music_volume: None,
            },
        },
    })
}

pub fn register_dimension(mut decl: DimensionDecl) -> Result<(), String> {
    id::validate_owned_resource_location(&decl.id)?;
    let preset_lower = decl.preset.to_ascii_lowercase();
    match preset_lower.as_str() {
        "void" => {
            decl.settings.generator = "lumen:void".into();
            decl.settings.biome_source = BiomeSourceKind::Fixed;
        }
        "flat" => {
            decl.settings.generator = "lumen:flat".into();
            decl.settings.biome_source = BiomeSourceKind::Fixed;
        }
        "backrooms" | "liminal" => {
            decl.settings.generator = "lumen:backrooms".into();
            decl.settings.biome_source = BiomeSourceKind::Fixed;
        }
        "islands" | "floating_islands" => {
            decl.settings.generator = "lumen:islands".into();
            decl.settings.biome_source = BiomeSourceKind::Fixed;
        }
        "noise" | "" => {
            if decl.settings.generator.is_empty() {
                decl.settings.generator = NOISE_GENERATOR.into();
            }
        }
        other => {
            if other.contains(':') {
                decl.settings.generator = other.to_string();
            } else {
                decl.settings.generator = format!("lumen:{}", other);
            }
        }
    }

    let mut reg = WORLDGEN.lock().map_err(|e| e.to_string())?;
    reg.dim_params.insert(decl.id.clone(), decl.clone());
    reg.dimensions.insert(decl.id.clone(), decl);
    Ok(())
}

/// Resolve every `OreDecl` after all mods have loaded their blocks and tags!
///
/// If an ore specifies `overlay_texture` + `target_tag` (e.g. `"#stone"` or
/// `"#minecraft:base_stone_overworld"`), this automatically discovers EVERY matching host
/// block — including vanilla stones AND custom `#stone`-tagged blocks registered by OTHER
/// Lumen mods (such as Mod B's `#ff0000` red stone!) — and auto-registers a multi-layer
/// cutout ore variant block for each one, inheriting the host block's base texture & tint!
pub fn finalize_tag_ores() {
    let mut ores_snapshot: Vec<OreDecl> = WORLDGEN
        .lock()
        .map(|g| g.ores.values().cloned().collect())
        .unwrap_or_default();

    for ore in &mut ores_snapshot {
        let mut pairs: Vec<(String, String)> = Vec::new();

        if let Some(overlay_raw) = &ore.overlay_texture {
            let mut host_blocks = datapack::get_blocks_in_tag(&ore.target_tag);
            for extra in &ore.extra_targets {
                if !host_blocks.contains(extra) {
                    host_blocks.push(extra.clone());
                }
            }
            if host_blocks.is_empty() {
                host_blocks.push("minecraft:stone".into());
            } else if let Some(stone_pos) = host_blocks.iter().position(|b| b == "minecraft:stone") {
                if stone_pos != 0 {
                    let s = host_blocks.remove(stone_pos);
                    host_blocks.insert(0, s);
                }
            }

            let overlay_ref = registry::normalize_block_texture_ref(overlay_raw, &ore.id);

            for (idx, host_id) in host_blocks.iter().enumerate() {
                let variant_id = if idx == 0 {
                    ore.id.clone()
                } else {
                    format!("{}_on_{}", ore.id, sanitize_suffix(host_id))
                };

                // Build base layer(s) by inspecting the host block if it's a Lumen block,
                // or pointing directly at the vanilla texture so ANY user resource pack applies!
                let mut layers: Vec<BlockTextureLayer> = Vec::new();
                if let Some(host_spec) = registry::get_block(host_id) {
                    if !host_spec.layers.is_empty() {
                        layers.extend(host_spec.layers.clone());
                    } else {
                        layers.push(BlockTextureLayer {
                            texture: registry::normalize_block_texture_ref(host_id, host_id),
                            tint: host_spec.tint,
                            tint_source: host_spec.tint_source.clone(),
                        });
                    }
                } else {
                    layers.push(BlockTextureLayer {
                        texture: registry::normalize_block_texture_ref(host_id, host_id),
                        tint: None,
                        tint_source: None,
                    });
                }

                layers.push(BlockTextureLayer {
                    texture: overlay_ref.clone(),
                    tint: ore.overlay_tint,
                    tint_source: None,
                });

                let pretty_host = host_id
                    .split([':', '/'])
                    .next_back()
                    .unwrap_or(host_id)
                    .replace('_', " ");
                let variant_display = if idx == 0 {
                    ore.display_name.clone()
                } else {
                    format!("{} ({})", ore.display_name, pretty_host)
                };

                let _ = registry::queue_block(BlockSpec {
                    id: variant_id.clone(),
                    template: "minecraft:stone".into(),
                    hardness: Some(ore.hardness),
                    resistance: Some(ore.resistance),
                    display_name: variant_display,
                    light: None,
                    requires_tool: Some(ore.requires_tool),
                    occludes: Some(true),
                    replaceable: None,
                    sounds: Some("minecraft:stone".into()),
                    connects_to: None,
                    thickness: None,
                    with_item: true,
                    layers,
                    render_type: Some("minecraft:cutout".into()),
                    tint: None,
                    tint_source: None,
                });

                if let Some(drop_item) = &ore.drop_item {
                    let _ = datapack::set_block_drop(datapack::BlockDropDecl {
                        block_id: variant_id.clone(),
                        item_id: drop_item.clone(),
                        min: 1,
                        max: 1,
                    });
                }

                pairs.push((host_id.clone(), variant_id));
            }
        } else if let Some(ore_block) = &ore.block {
            let mut host_blocks = datapack::get_blocks_in_tag(&ore.target_tag);
            for extra in &ore.extra_targets {
                if !host_blocks.contains(extra) {
                    host_blocks.push(extra.clone());
                }
            }
            if host_blocks.is_empty() {
                host_blocks.push("minecraft:stone".into());
            } else if let Some(stone_pos) = host_blocks.iter().position(|b| b == "minecraft:stone") {
                if stone_pos != 0 {
                    let s = host_blocks.remove(stone_pos);
                    host_blocks.insert(0, s);
                }
            }
            for host_id in host_blocks {
                let chosen = if host_id.contains("deepslate") || host_id.contains("tuff") {
                    ore.deepslate_block.as_ref().unwrap_or(ore_block).clone()
                } else {
                    ore_block.clone()
                };
                pairs.push((host_id, chosen));
            }
        }

        ore.resolved_targets = pairs;
    }

    if let Ok(mut reg) = WORLDGEN.lock() {
        for ore in ores_snapshot {
            reg.ores.insert(ore.id.clone(), ore);
        }
    }
}

/// Emit configured_feature, placed_feature, and custom biome JSON files into `datapacks/Lumen_Data/`.
pub fn emit_datapack_files(files: &mut BTreeMap<String, Vec<u8>>) {
    let Ok(reg) = WORLDGEN.lock() else { return };

    for ore in reg.ores.values() {
        if ore.resolved_targets.is_empty() {
            continue;
        }
        let (ns, path) = split_id(&ore.id);
        let targets_json: Vec<JsonValue> = ore
            .resolved_targets
            .iter()
            .map(|(host_block, ore_block)| {
                json!({
                    "target": {
                        "predicate_type": "minecraft:block_match",
                        "block": host_block
                    },
                    "state": {
                        "Name": ore_block
                    }
                })
            })
            .collect();

        let configured = json!({
            "type": "minecraft:ore",
            "config": {
                "size": ore.vein_size.clamp(1, 64),
                "discard_chance_on_air_exposure": 0.0,
                "targets": targets_json
            }
        });
        files.insert(
            format!("data/{}/worldgen/configured_feature/{}.json", ns, path),
            serde_json::to_vec_pretty(&configured).unwrap(),
        );

        let height_type = if ore.distribution.eq_ignore_ascii_case("triangle")
            || ore.distribution.eq_ignore_ascii_case("trapezoid")
        {
            "minecraft:trapezoid"
        } else {
            "minecraft:uniform"
        };

        let placed = json!({
            "feature": ore.id,
            "placement": [
                { "type": "minecraft:count", "count": ore.veins_per_chunk.clamp(1, 256) },
                { "type": "minecraft:in_square" },
                {
                    "type": "minecraft:height_range",
                    "height": {
                        "type": height_type,
                        "min_inclusive": { "absolute": ore.min_y },
                        "max_inclusive": { "absolute": ore.max_y.max(ore.min_y + 1) }
                    }
                },
                { "type": "minecraft:biome" }
            ]
        });
        files.insert(
            format!("data/{}/worldgen/placed_feature/{}.json", ns, path),
            serde_json::to_vec_pretty(&placed).unwrap(),
        );
    }

    for biome in reg.biomes.values() {
        let (ns, path) = split_id(&biome.id);
        let mut effects = JsonMap::new();
        effects.insert("sky_color".into(), json!(biome.sky_color & 0xFFFFFF));
        effects.insert("fog_color".into(), json!(biome.fog_color & 0xFFFFFF));
        effects.insert("water_color".into(), json!(biome.water_color & 0xFFFFFF));
        effects.insert(
            "water_fog_color".into(),
            json!(biome.water_fog_color & 0xFFFFFF),
        );
        if let Some(g) = biome.grass_color {
            effects.insert("grass_color".into(), json!(g & 0xFFFFFF));
        }
        if let Some(f) = biome.foliage_color {
            effects.insert("foliage_color".into(), json!(f & 0xFFFFFF));
        }
        if let Some((ref particle, prob)) = biome.ambient_particle {
            effects.insert(
                "particle".into(),
                json!({
                    "options": { "type": particle },
                    "probability": prob.clamp(0.0, 1.0)
                }),
            );
        }
        if let Some(ref amb) = biome.ambient_sound {
            effects.insert("ambient_sound".into(), json!(amb));
        }
        if let Some(ref mood) = biome.mood_sound {
            effects.insert(
                "mood_sound".into(),
                json!({
                    "sound": mood,
                    "tick_delay": 6000,
                    "block_search_extent": 8,
                    "offset": 2.0
                }),
            );
        }

        let biome_json = json!({
            "has_precipitation": biome.has_precipitation,
            "temperature": biome.temperature,
            "downfall": biome.downfall,
            "effects": effects,
            "spawners": {},
            "spawn_costs": {},
            "carvers": [],
            "features": []
        });
        files.insert(
            format!("data/{}/worldgen/biome/{}.json", ns, path),
            serde_json::to_vec_pretty(&biome_json).unwrap(),
        );
    }
}

/// Pre-resolved `BlockKey` table populated once during `Hooks::register` for lock-free
/// worker-thread terrain generation inside `ChunkGenerator::build_terrain`.
static RESOLVED_KEYS: LazyLock<Mutex<HashMap<String, BlockKey>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Register Sunrise biome modifiers, biome regions, built-in chunk generators, and custom dimensions.
pub fn register_all(reg: &mut dyn Registrar) {
    // 0. Pre-resolve all BlockKeys used by built-in chunk generators and registered dimensions.
    {
        let mut keys = RESOLVED_KEYS.lock().unwrap_or_else(|e| e.into_inner());
        for default_id in [
            "minecraft:stone",
            "minecraft:bedrock",
            "minecraft:polished_deepslate",
            "minecraft:white_concrete",
            "minecraft:yellow_wool",
            "minecraft:stripped_birch_wood",
            "minecraft:smooth_stone",
            "minecraft:ochre_froglight",
            "minecraft:glowstone",
            "minecraft:grass_block",
            "minecraft:sandstone",
            "minecraft:birch_planks",
        ] {
            keys.entry(default_id.to_string())
                .or_insert_with(|| reg.block_key(default_id));
        }
        if let Ok(guard) = WORLDGEN.lock() {
            for d in guard.dimensions.values() {
                for b in [&d.floor_block, &d.wall_block, &d.ceiling_block, &d.light_block] {
                    keys.entry(b.clone()).or_insert_with(|| reg.block_key(b));
                }
            }
        }
    }

    // 1. Built-in stateless Rust chunk generators usable by any Lua/TS dimension!
    let _ = reg.register_chunk_generator("void", VoidChunkGenerator);
    let _ = reg.register_chunk_generator("flat", FlatChunkGenerator);
    let _ = reg.register_chunk_generator("backrooms", BackroomsChunkGenerator);
    let _ = reg.register_chunk_generator("islands", IslandsChunkGenerator);

    let Ok(guard) = WORLDGEN.lock() else { return };

    // 2. Register biome modifiers for every declared ore.
    for ore in guard.ores.values() {
        if ore.resolved_targets.is_empty() {
            continue;
        }
        let (ns, path) = split_id(&ore.id);
        let mod_id = format!("{}:ore_{}", ns, path.replace('/', "_"));
        let biomes = if ore.biomes.is_empty() {
            vec!["#minecraft:is_overworld".to_string()]
        } else {
            ore.biomes.clone()
        };
        let _ = reg.declare_biome_modifier(
            &mod_id,
            BiomeModifier {
                biomes,
                operation: BiomeModifierOperation::AddFeatures {
                    features: vec![ore.id.clone()],
                    step: "underground_ores".into(),
                },
            },
        );
    }

    // 3. Explicit biome modifiers (mob spawns, color overrides, feature add/remove).
    for bm in guard.modifiers.values() {
        let (ns, path) = split_id(&bm.id);
        let bm_id = format!("{}:{}", ns, path.replace('/', "_"));
        let _ = reg.declare_biome_modifier(&bm_id, bm.modifier.clone());
    }

    // 4. Biome regions (inject custom biomes into Overworld / Nether).
    for r in guard.regions.values() {
        let (ns, path) = split_id(&r.id);
        let r_id = format!("{}:{}", ns, path.replace('/', "_"));
        let _ = reg.declare_biome_region(
            &r_id,
            BiomeRegion::new(r.dimension.clone(), r.weight, r.points.clone()),
        );
    }

    // 5. Custom dimensions.
    for d in guard.dimensions.values() {
        let (ns, path) = split_id(&d.id);
        let d_id = format!("{}:{}", ns, path.replace('/', "_"));
        let _ = reg.register_dimension(&d_id, d.settings.clone());
    }
}

// ============================================================================
// Stateless Built-In Chunk Generators (`lumen:void`, `lumen:flat`, `lumen:backrooms`, `lumen:islands`)
// ============================================================================

fn lookup_dim_params(level_id: &str) -> Option<DimensionDecl> {
    WORLDGEN
        .lock()
        .ok()
        .and_then(|g| g.dim_params.get(level_id).cloned())
}

fn resolve_block(chunk: &dyn ChunkAccess, primary: &str, fallback: &str) -> Option<mod_api::BlockState> {
    let key = RESOLVED_KEYS.lock().ok().and_then(|keys| {
        keys.get(primary)
            .copied()
            .or_else(|| keys.get(fallback).copied())
    })?;
    Some(chunk.state(key))
}

fn hash2(seed: i64, x: i32, z: i32) -> u64 {
    let mut h = (seed as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ ((x as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        ^ ((z as i64 as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

/// `lumen:void`: empty void with a small 5×5 spawn platform at chunk (0, 0).
struct VoidChunkGenerator;

impl ChunkGenerator for VoidChunkGenerator {
    fn build_terrain(&self, chunk: &mut dyn ChunkAccess) {
        let pos = chunk.pos();
        if pos.x != 0 || pos.z != 0 {
            return;
        }
        let params = lookup_dim_params(chunk.level());
        let floor_id = params
            .as_ref()
            .map(|p| p.floor_block.as_str())
            .unwrap_or("minecraft:polished_deepslate");
        let y = params.as_ref().map(|p| p.floor_y).unwrap_or(64);
        let Some(state) = resolve_block(chunk, floor_id, "minecraft:stone") else {
            return;
        };
        for dx in 0..5 {
            for dz in 0..5 {
                let _ = chunk.set_block([dx, y, dz], state);
            }
        }
    }

    fn vanilla_stages(&self) -> VanillaStages {
        VanillaStages::default()
    }
}

/// `lumen:flat`: infinite flat floor at `floor_y` over bedrock (great for liminal plains or test worlds).
struct FlatChunkGenerator;

impl ChunkGenerator for FlatChunkGenerator {
    fn build_terrain(&self, chunk: &mut dyn ChunkAccess) {
        let params = lookup_dim_params(chunk.level());
        let floor_id = params
            .as_ref()
            .map(|p| p.floor_block.as_str())
            .unwrap_or("minecraft:white_concrete");
        let floor_y = params.as_ref().map(|p| p.floor_y).unwrap_or(64);
        let min_y = chunk.min_y();
        let Some(floor_state) = resolve_block(chunk, floor_id, "minecraft:stone") else {
            return;
        };
        let bedrock = resolve_block(chunk, "minecraft:bedrock", "minecraft:stone");
        let bx = chunk.pos().x * 16;
        let bz = chunk.pos().z * 16;

        for dx in 0..16 {
            for dz in 0..16 {
                let wx = bx + dx;
                let wz = bz + dz;
                if let Some(br) = bedrock {
                    let _ = chunk.set_block([wx, min_y, wz], br);
                }
                let _ = chunk.set_block([wx, floor_y, wz], floor_state);
            }
        }
    }
}

/// `lumen:backrooms`: deterministic procedural endless fluorescent-lit hallway maze!
struct BackroomsChunkGenerator;

impl ChunkGenerator for BackroomsChunkGenerator {
    fn build_terrain(&self, chunk: &mut dyn ChunkAccess) {
        let params = lookup_dim_params(chunk.level());
        let floor_id = params
            .as_ref()
            .map(|p| p.floor_block.as_str())
            .unwrap_or("minecraft:yellow_wool");
        let wall_id = params
            .as_ref()
            .map(|p| p.wall_block.as_str())
            .unwrap_or("minecraft:stripped_birch_wood");
        let ceil_id = params
            .as_ref()
            .map(|p| p.ceiling_block.as_str())
            .unwrap_or("minecraft:smooth_stone");
        let light_id = params
            .as_ref()
            .map(|p| p.light_block.as_str())
            .unwrap_or("minecraft:ochre_froglight");
        let floor_y = params.as_ref().map(|p| p.floor_y).unwrap_or(64);
        let room_h = params.as_ref().map(|p| p.room_height).unwrap_or(4).clamp(3, 12);

        let Some(floor_st) = resolve_block(chunk, floor_id, "minecraft:sandstone") else {
            return;
        };
        let Some(wall_st) = resolve_block(chunk, wall_id, "minecraft:birch_planks") else {
            return;
        };
        let Some(ceil_st) = resolve_block(chunk, ceil_id, "minecraft:stone") else {
            return;
        };
        let light_st = resolve_block(chunk, light_id, "minecraft:glowstone").unwrap_or(ceil_st);

        let bx = chunk.pos().x * 16;
        let bz = chunk.pos().z * 16;
        let seed = chunk.seed();
        let ceil_y = floor_y + room_h + 1;

        for dx in 0..16 {
            for dz in 0..16 {
                let wx = bx + dx;
                let wz = bz + dz;

                // Floor and ceiling
                let _ = chunk.set_block([wx, floor_y, wz], floor_st);
                let is_light = (wx.rem_euclid(6) == 3 || wx.rem_euclid(6) == 4)
                    && wz.rem_euclid(6) == 3;
                let _ = chunk.set_block([wx, ceil_y, wz], if is_light { light_st } else { ceil_st });

                // 8x8 macro-cell maze walls with open doorways so the player is never trapped
                let cx = wx.div_euclid(8);
                let cz = wz.div_euclid(8);
                let lx = wx.rem_euclid(8);
                let lz = wz.rem_euclid(8);

                let cell_hash = hash2(seed, cx, cz);
                let wall_x = lx == 0 && (cell_hash & 1) == 0 && !(3..=4).contains(&lz);
                let wall_z = lz == 0 && (cell_hash & 2) == 0 && !(3..=4).contains(&lx);
                let pillar = lx == 4 && lz == 4 && (cell_hash & 12) == 0;

                if wall_x || wall_z || pillar {
                    for dy in 1..=room_h {
                        let _ = chunk.set_block([wx, floor_y + dy, wz], wall_st);
                    }
                }
            }
        }
    }
}

/// `lumen:islands`: deterministic floating islands over a deep void.
struct IslandsChunkGenerator;

impl ChunkGenerator for IslandsChunkGenerator {
    fn build_terrain(&self, chunk: &mut dyn ChunkAccess) {
        let params = lookup_dim_params(chunk.level());
        let top_id = params
            .as_ref()
            .map(|p| p.floor_block.as_str())
            .unwrap_or("minecraft:grass_block");
        let stone_id = params
            .as_ref()
            .map(|p| p.wall_block.as_str())
            .unwrap_or("minecraft:stone");
        let base_y = params.as_ref().map(|p| p.floor_y).unwrap_or(72);

        let Some(top_st) = resolve_block(chunk, top_id, "minecraft:stone") else {
            return;
        };
        let stone_st = resolve_block(chunk, stone_id, "minecraft:stone").unwrap_or(top_st);

        let cx = chunk.pos().x;
        let cz = chunk.pos().z;
        let seed = chunk.seed();
        // ~35% of chunks (plus origin chunk 0,0) get a floating island
        let h = hash2(seed, cx, cz);
        if (cx != 0 || cz != 0) && (h % 10) >= 4 {
            return;
        }
        let radius = 4 + ((h >> 8) % 4) as i32; // 4..=7
        let y_off = (((h >> 16) % 21) as i32) - 10;
        let cy = base_y + y_off;
        let bx = cx * 16;
        let bz = cz * 16;

        for dx in 0..16 {
            for dz in 0..16 {
                let rx = dx - 8;
                let rz = dz - 8;
                let dist_sq = rx * rx + rz * rz;
                if dist_sq <= radius * radius {
                    let depth = (((radius * radius - dist_sq) as f32).sqrt() * 0.9) as i32;
                    let wx = bx + dx;
                    let wz = bz + dz;
                    let _ = chunk.set_block([wx, cy, wz], top_st);
                    for d in 1..=depth.max(1) {
                        let _ = chunk.set_block([wx, cy - d, wz], stone_st);
                    }
                }
            }
        }
    }
}

// ============================================================================
// Runtime Schematic Placement (`Lumen.worldgen.place_schematic`)
// ============================================================================

/// Place a layered ASCII schematic into a live world via `ServerHost`.
/// `layers` is `[y][z]` strings where each character indexes into `palette` (`' '` or `'.'` = skip).
pub fn place_schematic(
    host: &mut dyn ServerHost,
    dim: &str,
    origin: [i32; 3],
    palette: &HashMap<char, String>,
    layers: &[Vec<String>],
) -> Result<u32, String> {
    let Some(level) = host.level(dim) else {
        return Err(format!("unknown dimension '{}'", dim));
    };

    // Pre-resolve every palette character once.
    let mut resolved: HashMap<char, mod_api::BlockState> = HashMap::new();
    for (&ch, block_str) in palette {
        let Some(st) = host.block_state_id(block_str) else {
            return Err(format!("unknown block state '{}' in schematic palette", block_str));
        };
        resolved.insert(ch, st);
    }

    let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
    let mut placed = 0u32;
    const MAX_SCHEMATIC_BLOCKS: u32 = 65_536;

    for (dy, rows) in layers.iter().enumerate() {
        for (dz, row) in rows.iter().enumerate() {
            for (dx, ch) in row.chars().enumerate() {
                if ch == ' ' || ch == '.' {
                    continue;
                }
                let Some(&state) = resolved.get(&ch) else {
                    continue;
                };
                if placed >= MAX_SCHEMATIC_BLOCKS {
                    return Err("schematic exceeds 65,536 block placement cap".into());
                }
                let pos = [origin[0] + dx as i32, origin[1] + dy as i32, origin[2] + dz as i32];
                if level.set_block(host, pos, state, flags).is_ok() {
                    placed += 1;
                }
            }
        }
    }
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_layer_tag_ore_expands_onto_cross_mod_red_stone_and_emits_worldgen_json() {
        // Mod B registers a custom #ff0000 red stone block tagged `#lumen:test_stones`
        registry::queue_block(BlockSpec {
            id: "lumen:mod_b/red_stone".into(),
            template: "minecraft:stone".into(),
            hardness: Some(1.5),
            resistance: Some(6.0),
            display_name: "Red Stone".into(),
            light: None,
            requires_tool: Some(true),
            occludes: Some(true),
            replaceable: None,
            sounds: Some("stone".into()),
            connects_to: None,
            thickness: None,
            with_item: true,
            layers: vec![BlockTextureLayer {
                texture: "minecraft:block/stone".into(),
                tint: Some(0xFF0000),
                tint_source: None,
            }],
            render_type: None,
            tint: None,
            tint_source: None,
        })
        .unwrap();
        datapack::add_tag(
            datapack::TagKind::Block,
            "lumen:test_stones",
            "minecraft:stone",
        )
        .unwrap();
        datapack::add_tag(
            datapack::TagKind::Block,
            "lumen:test_stones",
            "lumen:mod_b/red_stone",
        )
        .unwrap();

        // Mod A registers `cooc_ore` with an overlay texture targeting `#lumen:test_stones`
        add_ore(OreDecl {
            id: "lumen:mod_a/cooc_ore".into(),
            display_name: "Cooc Ore".into(),
            block: None,
            deepslate_block: None,
            overlay_texture: Some("lumen:block/mod_a/cooc_ore".into()),
            overlay_tint: Some(0x00FFAA),
            target_tag: "#lumen:test_stones".into(),
            extra_targets: vec![],
            vein_size: 8,
            veins_per_chunk: 10,
            min_y: -32,
            max_y: 64,
            distribution: "triangle".into(),
            biomes: vec!["#minecraft:is_overworld".into()],
            hardness: 3.0,
            resistance: 3.0,
            requires_tool: true,
            drop_item: Some("minecraft:diamond".into()),
            resolved_targets: vec![],
        })
        .unwrap();

        finalize_tag_ores();

        // Both the primary ore (on minecraft:stone) AND the cross-mod red_stone variant exist!
        let primary = registry::get_block("lumen:mod_a/cooc_ore").expect("primary ore block");
        assert_eq!(primary.layers.len(), 2);
        assert_eq!(primary.layers[0].texture, "minecraft:block/stone");
        assert_eq!(primary.layers[1].texture, "lumen:block/mod_a/cooc_ore");
        assert_eq!(primary.layers[1].tint, Some(0x00FFAA));

        let on_red = registry::get_block("lumen:mod_a/cooc_ore_on_lumen_mod_b_red_stone")
            .expect("cross-mod red_stone ore variant");
        assert_eq!(on_red.layers.len(), 2);
        assert_eq!(on_red.layers[0].texture, "minecraft:block/stone");
        assert_eq!(on_red.layers[0].tint, Some(0xFF0000)); // Inherited Mod B's #ff0000 tint!
        assert_eq!(on_red.layers[1].texture, "lumen:block/mod_a/cooc_ore");
        assert_eq!(on_red.layers[1].tint, Some(0x00FFAA));

        // Emitted configured_feature & placed_feature JSONs are valid!
        let mut files = BTreeMap::new();
        emit_datapack_files(&mut files);
        let cfg_bytes = files
            .get("data/lumen/worldgen/configured_feature/mod_a/cooc_ore.json")
            .expect("configured_feature");
        let cfg: JsonValue = serde_json::from_slice(cfg_bytes).unwrap();
        assert_eq!(cfg["type"], "minecraft:ore");
        assert_eq!(cfg["config"]["targets"].as_array().unwrap().len(), 2);

        let placed_bytes = files
            .get("data/lumen/worldgen/placed_feature/mod_a/cooc_ore.json")
            .expect("placed_feature");
        let placed: JsonValue = serde_json::from_slice(placed_bytes).unwrap();
        assert_eq!(placed["feature"], "lumen:mod_a/cooc_ore");
        assert_eq!(placed["placement"][2]["height"]["type"], "minecraft:trapezoid");
    }

    #[test]
    fn custom_biome_and_dimension_declarations_validate_and_emit() {
        add_biome(BiomeDecl {
            id: "lumen:test_wg/liminal_wastes".into(),
            temperature: 0.4,
            downfall: 0.0,
            has_precipitation: false,
            sky_color: 0x111111,
            fog_color: 0x0A0A0A,
            water_color: 0x222233,
            water_fog_color: 0x050510,
            grass_color: Some(0x3A4A3A),
            foliage_color: None,
            ambient_particle: Some(("minecraft:ash".into(), 0.02)),
            ambient_sound: Some("minecraft:ambient.cave".into()),
            mood_sound: None,
        })
        .unwrap();

        add_biome_region(BiomeRegionDecl {
            id: "lumen:test_wg/liminal_region".into(),
            dimension: "minecraft:overworld".into(),
            weight: 3,
            points: vec![BiomePoint {
                biome: "lumen:test_wg/liminal_wastes".into(),
                temperature: (-0.5, 0.5),
                humidity: (-0.5, 0.5),
                continentalness: (0.2, 0.8),
                erosion: (-0.5, 0.5),
                depth: (0.0, 0.0),
                weirdness: (-1.0, 1.0),
                offset: 0.0,
            }],
        })
        .unwrap();

        register_dimension(DimensionDecl {
            id: "lumen:test_wg/backrooms".into(),
            preset: "backrooms".into(),
            settings: DimensionSettings {
                has_skylight: false,
                has_ceiling: true,
                ambient_light: 0.15,
                skybox: "none".into(),
                day_cycle: "none".into(),
                ..Default::default()
            },
            floor_block: "minecraft:yellow_wool".into(),
            wall_block: "minecraft:stripped_birch_wood".into(),
            ceiling_block: "minecraft:smooth_stone".into(),
            light_block: "minecraft:ochre_froglight".into(),
            floor_y: 64,
            room_height: 4,
        })
        .unwrap();

        let mut files = BTreeMap::new();
        emit_datapack_files(&mut files);
        let biome_bytes = files
            .get("data/lumen/worldgen/biome/test_wg/liminal_wastes.json")
            .expect("biome json");
        let biome_json: JsonValue = serde_json::from_slice(biome_bytes).unwrap();
        assert_eq!(biome_json["effects"]["fog_color"], 0x0A0A0A);
        assert_eq!(biome_json["effects"]["particle"]["options"]["type"], "minecraft:ash");
    }
}
