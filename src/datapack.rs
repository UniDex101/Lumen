//! Data pack compiler & declarative vanilla recipes, tags, and block loot tables.
//!
//! Collects:
//! - Mod-bundled `data/` trees from every Lua & TypeScript mod in `game/Lumen/`
//! - Declarative shaped crafting, shapeless crafting, and smelting recipes (`Lumen.recipes.*`)
//! - Block, item, and fluid tags (`Lumen.tags.*`) — essential for cable `connects_to` & ore-dict
//! - Custom block drop loot tables (`Lumen.loot.set_block_drop`)
//!
//! Compiles everything into a standard vanilla datapack at:
//! - `<instance_dir>/datapacks/Lumen_Data/`
//! - Any existing `<instance_dir>/saves/<world>/datapacks/Lumen_Data/` folders so worlds pick
//!   up Lumen recipes, tags, and loot automatically on load or `/reload`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde_json::{json, Map as JsonMap, Value as JsonValue};

use crate::assets::ModAssetInput;
use crate::id;

const MANAGED_MARKER: &str = ".lumen_data_managed";

#[derive(Debug, Clone)]
pub struct ShapedRecipeDecl {
    pub id: String,
    pub pattern: Vec<String>,
    pub key: BTreeMap<String, String>, // single char -> item id or "#tag"
    pub result: String,
    pub count: u32,
}

#[derive(Debug, Clone)]
pub struct ShapelessRecipeDecl {
    pub id: String,
    pub ingredients: Vec<String>, // item id or "#tag"
    pub result: String,
    pub count: u32,
}

#[derive(Debug, Clone)]
pub struct SmeltingRecipeDecl {
    pub id: String,
    pub ingredient: String,
    pub result: String,
    pub experience: f32,
    pub cooking_time: u32,
}

#[derive(Debug, Clone)]
pub struct BlockDropDecl {
    pub block_id: String,
    pub item_id: String,
    pub min: u32,
    pub max: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TagKind {
    Block,
    Item,
    Fluid,
}

impl TagKind {
    fn folder(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Item => "item",
            Self::Fluid => "fluid",
        }
    }
}

#[derive(Default)]
struct DataRegistry {
    shaped: BTreeMap<String, ShapedRecipeDecl>,
    shapeless: BTreeMap<String, ShapelessRecipeDecl>,
    smelting: BTreeMap<String, SmeltingRecipeDecl>,
    tags: BTreeMap<(TagKind, String), BTreeSet<String>>,
    block_drops: BTreeMap<String, BlockDropDecl>,
}

static DATA_REG: LazyLock<Mutex<DataRegistry>> =
    LazyLock::new(|| Mutex::new(DataRegistry::default()));

pub fn add_shaped(decl: ShapedRecipeDecl) -> Result<(), String> {
    id::validate_resource_location(&decl.id)?;
    if decl.pattern.is_empty() || decl.pattern.len() > 3 {
        return Err("shaped recipe pattern must have 1..=3 rows".into());
    }
    DATA_REG
        .lock()
        .map_err(|e| e.to_string())?
        .shaped
        .insert(decl.id.clone(), decl);
    Ok(())
}

pub fn add_shapeless(decl: ShapelessRecipeDecl) -> Result<(), String> {
    id::validate_resource_location(&decl.id)?;
    if decl.ingredients.is_empty() || decl.ingredients.len() > 9 {
        return Err("shapeless recipe must have 1..=9 ingredients".into());
    }
    DATA_REG
        .lock()
        .map_err(|e| e.to_string())?
        .shapeless
        .insert(decl.id.clone(), decl);
    Ok(())
}

pub fn add_smelting(decl: SmeltingRecipeDecl) -> Result<(), String> {
    id::validate_resource_location(&decl.id)?;
    DATA_REG
        .lock()
        .map_err(|e| e.to_string())?
        .smelting
        .insert(decl.id.clone(), decl);
    Ok(())
}

pub fn add_tag(kind: TagKind, tag_id: &str, entry_id: &str) -> Result<(), String> {
    let clean_tag = tag_id.strip_prefix('#').unwrap_or(tag_id);
    id::validate_resource_location(clean_tag)?;
    let clean_entry = entry_id.strip_prefix('#').unwrap_or(entry_id);
    id::validate_resource_location(clean_entry)?;
    DATA_REG
        .lock()
        .map_err(|e| e.to_string())?
        .tags
        .entry((kind, clean_tag.to_string()))
        .or_default()
        .insert(entry_id.to_string());
    Ok(())
}

/// Resolve all known block IDs belonging to `tag_id` (e.g. `"#minecraft:base_stone_overworld"`,
/// `"#stone"`, `"#lumen:stone"`, `"#c:stones"`), merging built-in vanilla stone defaults with
/// every custom block registered via `Lumen.tags.add_block` across all loaded Lumen mods.
pub fn get_blocks_in_tag(tag_id: &str) -> Vec<String> {
    let raw = tag_id.trim().strip_prefix('#').unwrap_or(tag_id.trim());
    let canonical = match raw {
        "stone" | "stones" => "minecraft:base_stone_overworld",
        other => other,
    };

    let mut out: Vec<String> = Vec::new();
    let mut push_unique = |id: &str| {
        if !out.iter().any(|existing| existing == id) {
            out.push(id.to_string());
        }
    };

    // Built-in vanilla stone tag defaults so resource-pack-compatible ores work out of the box.
    match canonical {
        "minecraft:base_stone_overworld" | "lumen:stone" | "c:stones" => {
            for b in [
                "minecraft:stone",
                "minecraft:granite",
                "minecraft:diorite",
                "minecraft:andesite",
                "minecraft:tuff",
                "minecraft:deepslate",
            ] {
                push_unique(b);
            }
        }
        "minecraft:stone_ore_replaceables" => {
            for b in [
                "minecraft:stone",
                "minecraft:granite",
                "minecraft:diorite",
                "minecraft:andesite",
            ] {
                push_unique(b);
            }
        }
        "minecraft:deepslate_ore_replaceables" => {
            for b in ["minecraft:deepslate", "minecraft:tuff"] {
                push_unique(b);
            }
        }
        "minecraft:base_stone_nether" => {
            for b in [
                "minecraft:netherrack",
                "minecraft:basalt",
                "minecraft:blackstone",
            ] {
                push_unique(b);
            }
        }
        _ => {}
    }

    // Merge every Lumen-registered block in the requested tag (and common aliases for `"stone"`).
    if let Ok(reg) = DATA_REG.lock() {
        let mut keys_to_check = vec![canonical.to_string()];
        if raw == "stone" || raw == "stones" || canonical == "minecraft:base_stone_overworld" {
            for alias in ["lumen:stone", "c:stones", "minecraft:stone_ore_replaceables"] {
                if !keys_to_check.iter().any(|k| k == alias) {
                    keys_to_check.push(alias.to_string());
                }
            }
        }
        for key in keys_to_check {
            if let Some(entries) = reg.tags.get(&(TagKind::Block, key)) {
                for entry in entries {
                    if !entry.starts_with('#') {
                        push_unique(entry);
                    }
                }
            }
        }
    }

    out
}

pub fn set_block_drop(decl: BlockDropDecl) -> Result<(), String> {
    id::validate_resource_location(&decl.block_id)?;
    id::validate_resource_location(&decl.item_id)?;
    DATA_REG
        .lock()
        .map_err(|e| e.to_string())?
        .block_drops
        .insert(decl.block_id.clone(), decl);
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct DataCompileReport {
    pub pack_dirs: Vec<PathBuf>,
    pub files_written: usize,
}

fn split_id(id_str: &str) -> (&str, &str) {
    id_str.split_once(':').unwrap_or(("lumen", id_str))
}

fn validate_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.contains('\\')
        || rel.contains('\0')
        || rel.split('/').any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Err(format!("unsafe data path rejected: '{}'", rel));
    }
    Ok(())
}

fn write_datapack_to(pack_dir: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let marker = pack_dir.join(MANAGED_MARKER);
    if pack_dir.exists() {
        if marker.exists() {
            let data_dir = pack_dir.join("data");
            if data_dir.exists() {
                let _ = fs::remove_dir_all(&data_dir);
            }
        }
    } else {
        fs::create_dir_all(pack_dir).map_err(|e| format!("create datapack dir: {}", e))?;
    }
    fs::write(&marker, b"managed by Lumen\n").map_err(|e| e.to_string())?;

    for (rel, bytes) in files {
        validate_rel_path(rel)?;
        let full = pack_dir.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&full, bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Compile mod `data/` trees + declarative recipes, tags, and loot tables into
/// `<instance_dir>/datapacks/Lumen_Data/` and any existing world `saves/*/datapacks/Lumen_Data/`.
pub fn compile_data_pack(
    instance_dir: &Path,
    mods: &[ModAssetInput],
) -> Result<DataCompileReport, String> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut merged_tags: BTreeMap<(String, String, String), BTreeSet<String>> = BTreeMap::new();

    // 1. Copy mod-bundled `data/<ns>/...` files (merging tag JSONs across mods).
    for m in mods {
        for (raw, bytes) in &m.archive.files {
            let clean = raw.trim_start_matches("./");
            if !clean.starts_with("data/") || validate_rel_path(clean).is_err() {
                continue;
            }
            // Merge `data/<ns>/tags/<kind>/<path>.json`
            let parts: Vec<&str> = clean.split('/').collect();
            if parts.len() >= 5 && parts[0] == "data" && parts[2] == "tags" {
                let ns = parts[1].to_string();
                let kind = parts[3].to_string();
                let tag_path = parts[4..].join("/");
                if let Ok(JsonValue::Object(obj)) = serde_json::from_slice::<JsonValue>(bytes) {
                    if let Some(vals) = obj.get("values").and_then(|v| v.as_array()) {
                        let set = merged_tags.entry((ns, kind, tag_path)).or_default();
                        for v in vals {
                            if let Some(s) = v.as_str() {
                                set.insert(s.to_string());
                            }
                        }
                        continue;
                    }
                }
            }
            files.insert(clean.to_string(), bytes.clone());
        }
    }

    // 2. Emit declarative recipes, tags, and block loot tables.
    if let Ok(reg) = DATA_REG.lock() {
        for r in reg.shaped.values() {
            let (ns, path) = split_id(&r.id);
            let mut key_obj = JsonMap::new();
            for (k, v) in &r.key {
                key_obj.insert(k.clone(), JsonValue::String(v.clone()));
            }
            let recipe_json = json!({
                "type": "minecraft:crafting_shaped",
                "pattern": r.pattern,
                "key": key_obj,
                "result": {
                    "id": r.result,
                    "count": r.count.max(1)
                }
            });
            files.insert(
                format!("data/{}/recipe/{}.json", ns, path),
                serde_json::to_vec_pretty(&recipe_json).unwrap(),
            );
        }

        for r in reg.shapeless.values() {
            let (ns, path) = split_id(&r.id);
            let recipe_json = json!({
                "type": "minecraft:crafting_shapeless",
                "ingredients": r.ingredients,
                "result": {
                    "id": r.result,
                    "count": r.count.max(1)
                }
            });
            files.insert(
                format!("data/{}/recipe/{}.json", ns, path),
                serde_json::to_vec_pretty(&recipe_json).unwrap(),
            );
        }

        for r in reg.smelting.values() {
            let (ns, path) = split_id(&r.id);
            let recipe_json = json!({
                "type": "minecraft:smelting",
                "ingredient": r.ingredient,
                "result": {
                    "id": r.result
                },
                "experience": r.experience,
                "cookingtime": r.cooking_time.max(1)
            });
            files.insert(
                format!("data/{}/recipe/{}.json", ns, path),
                serde_json::to_vec_pretty(&recipe_json).unwrap(),
            );
        }

        for ((kind, tag_id), entries) in &reg.tags {
            let (ns, path) = split_id(tag_id);
            let set = merged_tags
                .entry((
                    ns.to_string(),
                    kind.folder().to_string(),
                    format!("{}.json", path),
                ))
                .or_default();
            for e in entries {
                set.insert(e.clone());
            }
        }

        for d in reg.block_drops.values() {
            let (ns, path) = split_id(&d.block_id);
            let rolls = if d.min == d.max {
                json!(d.min.max(1))
            } else {
                json!({ "type": "minecraft:uniform", "min": d.min, "max": d.max })
            };
            let loot = json!({
                "type": "minecraft:block",
                "pools": [{
                    "rolls": rolls,
                    "entries": [{
                        "type": "minecraft:item",
                        "name": d.item_id
                    }],
                    "conditions": [{
                        "condition": "minecraft:survives_explosion"
                    }]
                }]
            });
            files.insert(
                format!("data/{}/loot_table/blocks/{}.json", ns, path),
                serde_json::to_vec_pretty(&loot).unwrap(),
            );
        }
    }

    // 3. Emit merged tag files.
    for ((ns, kind, tag_file), entries) in merged_tags {
        let vals: Vec<String> = entries.into_iter().collect();
        let tag_json = json!({
            "replace": false,
            "values": vals
        });
        files.insert(
            format!("data/{}/tags/{}/{}", ns, kind, tag_file),
            serde_json::to_vec_pretty(&tag_json).unwrap(),
        );
    }

    // 3b. Emit Tier 3 worldgen datapack files (configured_feature, placed_feature, custom biomes).
    crate::worldgen::emit_datapack_files(&mut files);

    // 4. Write pack.mcmeta
    let mcmeta = json!({
        "pack": {
            "pack_format": 71,
            "min_format": [48, 0],
            "max_format": [999, 0],
            "supported_formats": [48, 999],
            "description": "Auto-generated recipes, tags & loot for Lumen mods"
        }
    });
    files.insert(
        "pack.mcmeta".to_string(),
        serde_json::to_vec_pretty(&mcmeta).unwrap(),
    );

    // 5. Write to `<instance_dir>/datapacks/Lumen_Data/` and mirror into existing saves.
    let mut pack_dirs = Vec::new();
    let root_pack = instance_dir.join("datapacks").join("Lumen_Data");
    write_datapack_to(&root_pack, &files)?;
    pack_dirs.push(root_pack);

    let saves_dir = instance_dir.join("saves");
    if saves_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&saves_dir) {
            for entry in entries.flatten() {
                let world_dir = entry.path();
                if world_dir.is_dir() && world_dir.join("level.dat").exists() {
                    let world_pack = world_dir.join("datapacks").join("Lumen_Data");
                    if write_datapack_to(&world_pack, &files).is_ok() {
                        pack_dirs.push(world_pack);
                    }
                }
            }
        }
    }

    Ok(DataCompileReport {
        pack_dirs,
        files_written: files.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_shaped_smelting_tags_and_loot_into_datapack() {
        let tmp = std::env::temp_dir().join(format!("lumen_data_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let mut key = BTreeMap::new();
        key.insert("I".into(), "minecraft:iron_ingot".into());
        key.insert("R".into(), "minecraft:redstone".into());
        add_shaped(ShapedRecipeDecl {
            id: "lumen:test/cable_recipe".into(),
            pattern: vec!["III".into(), "RRR".into(), "III".into()],
            key,
            result: "lumen:power_demo/cable".into(),
            count: 6,
        })
        .unwrap();

        add_smelting(SmeltingRecipeDecl {
            id: "lumen:test/steel_smelt".into(),
            ingredient: "minecraft:iron_ingot".into(),
            result: "minecraft:iron_block".into(),
            experience: 0.7,
            cooking_time: 200,
        })
        .unwrap();

        add_tag(TagKind::Block, "lumen:power_connectable", "lumen:power_demo/generator").unwrap();
        add_tag(TagKind::Block, "lumen:power_connectable", "lumen:power_demo/crusher").unwrap();

        set_block_drop(BlockDropDecl {
            block_id: "lumen:power_demo/crusher".into(),
            item_id: "lumen:power_demo/crusher".into(),
            min: 1,
            max: 1,
        })
        .unwrap();

        let report = compile_data_pack(&tmp, &[]).unwrap();
        let dir = &report.pack_dirs[0];
        assert!(dir.join("pack.mcmeta").exists());
        assert!(dir.join("data/lumen/recipe/test/cable_recipe.json").exists());
        assert!(dir.join("data/lumen/recipe/test/steel_smelt.json").exists());
        assert!(dir.join("data/lumen/tags/block/power_connectable.json").exists());
        assert!(dir.join("data/lumen/loot_table/blocks/power_demo/crusher.json").exists());

        let tag_json: JsonValue = serde_json::from_str(
            &fs::read_to_string(dir.join("data/lumen/tags/block/power_connectable.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(tag_json["values"].as_array().unwrap().len(), 2);

        let _ = fs::remove_dir_all(&tmp);
    }
}
