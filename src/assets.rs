//! Automatic asset & texture compiler for `game/resourcepacks/Lumen_Mods/`.
//!
//! Scans every loaded Lua and TypeScript mod archive/folder in `game/Lumen/`,
//! merges their assets (`textures`, `models`, `blockstates`, `items`, `sounds`,
//! `lang`, `neoforge/animations`, `optifine/cem`, etc.) into a single 1:1 vanilla
//! compatible resource pack at `<instance_dir>/resourcepacks/Lumen_Mods/`, and
//! auto-generates missing blockstates, block/item models, 26.3 item definitions,
//! and `en_us.json` display names (falling back to `lumen:block/err` so no block
//! or item is ever invisible).

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Map as JsonMap, Value as JsonValue};

use crate::registry::{BlockSpec, ItemSpec};
use crate::vfs::ModArchive;

/// (so `cargo sunrise-mod build`'s staging copy never fails on `include_bytes!`).
const ERR_PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x10, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0xf3, 0xff,
    0x61, 0x00, 0x00, 0x00, 0x01, 0x73, 0x52, 0x47, 0x42, 0x00, 0xae, 0xce, 0x1c, 0xe9, 0x00, 0x00,
    0x00, 0x66, 0x49, 0x44, 0x41, 0x54, 0x38, 0x8d, 0xdd, 0x92, 0xb9, 0x11, 0x80, 0x30, 0x0c, 0x04,
    0x57, 0x0c, 0xbd, 0xa8, 0x2d, 0x4a, 0xa3, 0x2d, 0x75, 0x41, 0xea, 0x48, 0x04, 0x3c, 0x91, 0x7d,
    0x0a, 0x08, 0x3c, 0xc3, 0x45, 0x1a, 0x3d, 0xa7, 0x60, 0xcf, 0x80, 0x44, 0x28, 0xf5, 0x98, 0x15,
    0xc0, 0xdd, 0xbb, 0xc3, 0x88, 0xb8, 0x8a, 0x6d, 0x70, 0xbd, 0xdf, 0x06, 0x00, 0xad, 0x35, 0xf9,
    0x89, 0xa3, 0xdf, 0x5e, 0xf4, 0x55, 0xad, 0x1f, 0x18, 0xd8, 0x67, 0x8c, 0xd5, 0x82, 0x61, 0xda,
    0x00, 0x34, 0x67, 0x8a, 0x9c, 0xbc, 0x39, 0x18, 0x71, 0x7e, 0x34, 0xca, 0xc9, 0x7c, 0x0a, 0xf3,
    0x0d, 0x2c, 0x49, 0xc9, 0xb1, 0xc2, 0x78, 0x02, 0x69, 0xf3, 0x1a, 0xd7, 0x65, 0x32, 0xa6, 0x1d,
    0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];
const MANAGED_MARKER: &str = ".lumen_managed";

/// Top-level resource categories used to detect shorthand mod-relative `assets/<category>/...`
/// layouts (like `examples/generator/assets/textures/block/generator.png`) vs full vanilla
/// `assets/<namespace>/<category>/...` layouts.
const VANILLA_ASSET_CATEGORIES: &[&str] = &[
    "textures",
    "models",
    "blockstates",
    "items",
    "sounds",
    "sounds.json",
    "lang",
    "atlases",
    "particles",
    "shaders",
    "font",
    "texts",
    "neoforge",
    "optifine",
];

#[derive(Debug, Clone)]
pub struct ModAssetInput {
    pub mod_id: String,
    pub archive: Arc<ModArchive>,
}

#[derive(Debug, Clone, Default)]
pub struct CompileReport {
    #[cfg_attr(not(test), allow(dead_code))]
    pub pack_dir: PathBuf,
    pub copied_files: usize,
    pub generated_files: usize,
    pub lang_entries: usize,
}

fn validate_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.contains('\\')
        || rel.contains('\0')
        || rel.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return Err(format!("unsafe asset path rejected: '{}'", rel));
    }
    Ok(())
}

/// Map a file path inside a mod archive to its destination relative path inside the
/// generated resource pack (e.g. `assets/lumen/textures/block/generator/generator.png`).
/// Returns `None` for non-asset files (`init.lua`, `init.ts`, `mod.toml`, etc.).
fn map_archive_asset_path(mod_id: &str, raw_path: &str) -> Option<String> {
    let clean = raw_path.trim_start_matches("./");
    if validate_rel_path(clean).is_err() {
        return None;
    }

    // Case 1: Path starts with `assets/`
    if let Some(after_assets) = clean.strip_prefix("assets/") {
        let first = after_assets.split('/').next().unwrap_or("");
        if VANILLA_ASSET_CATEGORIES.contains(&first) {
            // Shorthand mod-relative layout: `assets/textures/block/foo.png`
            return Some(prefix_category_with_mod("lumen", mod_id, after_assets));
        }
        // Standard vanilla layout: `assets/<namespace>/<rest>`
        return Some(clean.to_string());
    }

    // Case 2: Top-level shorthand folders (`textures/...`, `models/...`, `sounds/...`, etc.)
    let first = clean.split('/').next().unwrap_or("");
    if matches!(
        first,
        "textures" | "models" | "blockstates" | "items" | "sounds" | "lang"
    ) {
        return Some(prefix_category_with_mod("lumen", mod_id, clean));
    }

    None
}

/// Maps `textures/block/generator.png` -> `assets/lumen/textures/block/<mod_id>/generator.png`,
/// `textures/generator.png` -> `assets/lumen/textures/block/<mod_id>/generator.png`,
/// `models/block/foo.json` -> `assets/lumen/models/block/<mod_id>/foo.json`,
/// `lang/en_us.json` -> `assets/lumen/lang/en_us.json`, etc.
fn prefix_category_with_mod(ns: &str, mod_id: &str, after_assets: &str) -> String {
    let parts: Vec<&str> = after_assets.split('/').collect();
    match parts.as_slice() {
        // `lang/en_us.json` stays merged under `assets/<ns>/lang/en_us.json`
        ["lang", rest @ ..] => format!("assets/{}/lang/{}", ns, rest.join("/")),
        // `sounds.json` stays at `assets/<ns>/sounds.json`
        ["sounds.json"] => format!("assets/{}/sounds.json", ns),
        // `textures/block/...` or `textures/item/...` -> insert `<mod_id>/` if not already present
        ["textures", kind @ ("block" | "item" | "entity" | "gui"), rest @ ..] if !rest.is_empty() => {
            if rest[0] == mod_id {
                format!("assets/{}/textures/{}/{}", ns, kind, rest.join("/"))
            } else {
                format!(
                    "assets/{}/textures/{}/{}/{}",
                    ns,
                    kind,
                    mod_id,
                    rest.join("/")
                )
            }
        }
        // `textures/foo.png` -> default to `textures/block/<mod_id>/foo.png`
        ["textures", rest @ ..] if !rest.is_empty() => {
            if rest[0] == mod_id {
                format!("assets/{}/textures/block/{}", ns, rest.join("/"))
            } else {
                format!("assets/{}/textures/block/{}/{}", ns, mod_id, rest.join("/"))
            }
        }
        // `models/block/...` or `models/item/...` -> insert `<mod_id>/` if not already present
        ["models", kind @ ("block" | "item"), rest @ ..] if !rest.is_empty() => {
            if rest[0] == mod_id {
                format!("assets/{}/models/{}/{}", ns, kind, rest.join("/"))
            } else {
                format!("assets/{}/models/{}/{}/{}", ns, kind, mod_id, rest.join("/"))
            }
        }
        // `blockstates/...` or `items/...` -> insert `<mod_id>/` if not already present
        [cat @ ("blockstates" | "items"), rest @ ..] if !rest.is_empty() => {
            if rest[0] == mod_id {
                format!("assets/{}/{}/{}", ns, cat, rest.join("/"))
            } else {
                format!("assets/{}/{}/{}/{}", ns, cat, mod_id, rest.join("/"))
            }
        }
        // Everything else (`neoforge/...`, `optifine/...`, `sounds/...`, etc.)
        _ => format!("assets/{}/{}", ns, after_assets),
    }
}

fn split_id(id: &str) -> (&str, &str) {
    id.split_once(':').unwrap_or(("lumen", id))
}

fn make_cube_faces(tex_var: &str, tintindex: Option<usize>, cull: bool) -> JsonValue {
    let mut faces = JsonMap::new();
    for dir in ["down", "up", "north", "south", "west", "east"] {
        let mut f = JsonMap::new();
        f.insert("texture".into(), json!(tex_var));
        if cull {
            f.insert("cullface".into(), json!(dir));
        }
        if let Some(ti) = tintindex {
            f.insert("tintindex".into(), json!(ti));
        }
        faces.insert(dir.into(), JsonValue::Object(f));
    }
    JsonValue::Object(faces)
}

fn build_block_model_json(spec: &BlockSpec, texture_ref: &str) -> JsonValue {
    let (from, to, cull) = if let Some(thick) = spec.thickness {
        let t = thick.clamp(2.0, 14.0);
        let min = (16.0 - t) * 0.5;
        let max = min + t;
        ([min, min, min], [max, max, max], false)
    } else {
        ([0.0, 0.0, 0.0], [16.0, 16.0, 16.0], true)
    };

    // Multi-layer texture stack (e.g. vanilla `minecraft:block/stone` + mod `cooc_ore` overlay,
    // optionally with per-layer tintindex so base stone and ore overlay can tint independently!).
    if !spec.layers.is_empty() {
        let mut textures = JsonMap::new();
        let mut elements = Vec::with_capacity(spec.layers.len());

        for (i, layer) in spec.layers.iter().enumerate() {
            let key = format!("layer{}", i);
            let var = format!("#{}", key);
            textures.insert(key, json!(layer.texture));
            if i == 0 {
                textures.insert("particle".into(), json!(layer.texture));
            }
            let ti = if layer.tint.is_some() || layer.tint_source.is_some() {
                Some(i)
            } else {
                None
            };
            elements.push(json!({
                "from": from,
                "to": to,
                "faces": make_cube_faces(&var, ti, cull)
            }));
        }

        let mut model = JsonMap::new();
        model.insert("parent".into(), json!("minecraft:block/block"));
        let render_type = spec.render_type.clone().or_else(|| {
            if spec.layers.len() > 1 {
                Some("minecraft:cutout".to_string())
            } else {
                None
            }
        });
        if let Some(rt) = render_type {
            model.insert("render_type".into(), json!(rt));
        }
        model.insert("textures".into(), JsonValue::Object(textures));
        model.insert("elements".into(), JsonValue::Array(elements));
        return JsonValue::Object(model);
    }

    // Single-layer tinted block (e.g. a `#ff0000` custom stone) or slim cable cuboid.
    let single_tint = spec.tint.is_some() || spec.tint_source.is_some();
    if spec.thickness.is_some() || single_tint || spec.render_type.is_some() {
        let mut model = JsonMap::new();
        model.insert("parent".into(), json!("minecraft:block/block"));
        if let Some(rt) = &spec.render_type {
            model.insert("render_type".into(), json!(rt));
        }
        model.insert(
            "textures".into(),
            json!({
                "all": texture_ref,
                "particle": texture_ref
            }),
        );
        model.insert(
            "elements".into(),
            json!([{
                "from": from,
                "to": to,
                "faces": make_cube_faces("#all", single_tint.then_some(0), cull)
            }]),
        );
        return JsonValue::Object(model);
    }

    json!({
        "parent": "minecraft:block/cube_all",
        "textures": {
            "all": texture_ref
        }
    })
}

/// Build optional 26.3 item definition `tints` array so multi-layer / tinted blocks
/// render with their exact tint colors inside inventories and hands too.
fn build_item_tints_json(spec: &BlockSpec) -> Option<JsonValue> {
    let layers = spec.effective_tint_layers()?;
    let mut arr = Vec::with_capacity(layers.len());
    for entry in layers {
        match entry {
            Some((Some(rgb), _)) => {
                // 26.3 constant item tint expects signed 32-bit ARGB int (or RGB int)
                let argb = (0xFF00_0000u32 | (rgb & 0x00FF_FFFF)) as i32;
                arr.push(json!({ "type": "minecraft:constant", "value": argb }));
            }
            Some((None, Some(src))) => match src.to_ascii_lowercase().as_str() {
                "grass" | "grass_block" => arr.push(json!({ "type": "minecraft:grass", "temperature": 0.5, "downfall": 1.0 })),
                "foliage" => arr.push(json!({ "type": "minecraft:constant", "value": -12012264 })),
                "water" => arr.push(json!({ "type": "minecraft:constant", "value": -12618012 })),
                _ => arr.push(json!({ "type": "minecraft:constant", "value": -1 })),
            },
            _ => {
                arr.push(json!({ "type": "minecraft:constant", "value": -1 }));
            }
        }
    }
    Some(JsonValue::Array(arr))
}

/// Compile all Lua/TS mod assets and auto-generate missing blockstates, block/item models,
/// 26.3 item definitions, and `en_us.json` translations into
/// `<instance_dir>/resourcepacks/Lumen_Mods/`.
pub fn compile_resource_pack(
    instance_dir: &Path,
    mods: &[ModAssetInput],
    blocks: &[BlockSpec],
    items: &[ItemSpec],
) -> Result<CompileReport, String> {
    let pack_dir = instance_dir.join("resourcepacks").join("Lumen_Mods");
    let marker = pack_dir.join(MANAGED_MARKER);

    // Clean previous managed build so uninstalled mods don't leave stale assets behind.
    if pack_dir.exists() {
        if marker.exists() {
            let assets_dir = pack_dir.join("assets");
            if assets_dir.exists() {
                let _ = fs::remove_dir_all(&assets_dir);
            }
        }
    } else {
        fs::create_dir_all(&pack_dir).map_err(|e| format!("create Lumen_Mods dir: {}", e))?;
    }
    fs::write(&marker, b"managed by Lumen\n").map_err(|e| e.to_string())?;

    // Collect output files in memory first so we can merge lang/sounds.json & check existence cleanly.
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut lang_by_ns: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut sounds_by_ns: BTreeMap<String, JsonMap<String, JsonValue>> = BTreeMap::new();
    let mut copied_files = 0usize;

    // 1. Always embed Lumen's fallback error texture & model.
    files.insert(
        "assets/lumen/textures/block/err.png".to_string(),
        ERR_PNG_BYTES.to_vec(),
    );
    files.insert(
        "assets/lumen/models/block/err.json".to_string(),
        serde_json::to_vec_pretty(&json!({
            "parent": "minecraft:block/cube_all",
            "textures": { "all": "lumen:block/err" }
        }))
        .unwrap(),
    );

    // 2. Copy & normalize assets from every loaded mod archive.
    for m in mods {
        for (raw_path, bytes) in &m.archive.files {
            let Some(dest) = map_archive_asset_path(&m.mod_id, raw_path) else {
                continue;
            };
            if validate_rel_path(&dest).is_err() {
                continue;
            }

            // Merge `assets/<ns>/lang/en_us.json` and `assets/<ns>/sounds.json` across mods.
            if let Some(rest) = dest.strip_prefix("assets/") {
                if let Some((ns, tail)) = rest.split_once('/') {
                    if tail == "lang/en_us.json" {
                        if let Ok(JsonValue::Object(map)) =
                            serde_json::from_slice::<JsonValue>(bytes)
                        {
                            let entry = lang_by_ns.entry(ns.to_string()).or_default();
                            for (k, v) in map {
                                if let Some(s) = v.as_str() {
                                    entry.insert(k, s.to_string());
                                }
                            }
                            copied_files += 1;
                            continue;
                        }
                    } else if tail == "sounds.json" {
                        if let Ok(JsonValue::Object(map)) =
                            serde_json::from_slice::<JsonValue>(bytes)
                        {
                            let entry = sounds_by_ns.entry(ns.to_string()).or_default();
                            for (k, v) in map {
                                entry.insert(k, v);
                            }
                            copied_files += 1;
                            continue;
                        }
                    } else if let Some(ogg_rel) =
                        tail.strip_prefix("sounds/").and_then(|p| p.strip_suffix(".ogg"))
                    {
                        let event_key = ogg_rel.replace('/', ".");
                        let entry = sounds_by_ns.entry(ns.to_string()).or_default();
                        entry.entry(event_key).or_insert_with(|| {
                            json!({
                                "sounds": [format!("{}:{}", ns, ogg_rel)]
                            })
                        });
                    }
                }
            }

            files.insert(dest, bytes.clone());
            copied_files += 1;
        }
    }

    let existing_keys: HashSet<String> = files.keys().cloned().collect();
    let mut generated_files = 0usize;

    // 3. Auto-generate missing blockstates, block models, item models, 26.3 item defs & lang.
    for spec in blocks {
        let (ns, path) = split_id(&spec.id);
        let tex_candidate = format!("assets/{}/textures/block/{}.png", ns, path);
        let texture_ref = if existing_keys.contains(&tex_candidate) {
            format!("{}:block/{}", ns, path)
        } else {
            "lumen:block/err".to_string()
        };

        let blockstate_path = format!("assets/{}/blockstates/{}.json", ns, path);
        if !files.contains_key(&blockstate_path) {
            let bs = json!({
                "variants": {
                    "": { "model": format!("{}:block/{}", ns, path) }
                }
            });
            files.insert(blockstate_path, serde_json::to_vec_pretty(&bs).unwrap());
            generated_files += 1;
        }

        let block_model_path = format!("assets/{}/models/block/{}.json", ns, path);
        if !files.contains_key(&block_model_path) {
            let model = build_block_model_json(spec, &texture_ref);
            files.insert(block_model_path, serde_json::to_vec_pretty(&model).unwrap());
            generated_files += 1;
        }

        if spec.with_item {
            let item_model_path = format!("assets/{}/models/item/{}.json", ns, path);
            if !files.contains_key(&item_model_path) {
                let im = json!({ "parent": format!("{}:block/{}", ns, path) });
                files.insert(item_model_path, serde_json::to_vec_pretty(&im).unwrap());
                generated_files += 1;
            }

            let item_def_path = format!("assets/{}/items/{}.json", ns, path);
            if !files.contains_key(&item_def_path) {
                let mut model_obj = JsonMap::new();
                model_obj.insert("type".into(), json!("minecraft:model"));
                model_obj.insert("model".into(), json!(format!("{}:block/{}", ns, path)));
                if let Some(tints) = build_item_tints_json(spec) {
                    model_obj.insert("tints".into(), tints);
                }
                let idef = json!({
                    "model": JsonValue::Object(model_obj)
                });
                files.insert(item_def_path, serde_json::to_vec_pretty(&idef).unwrap());
                generated_files += 1;
            }
        }

        let dot_path = path.replace('/', ".");
        let lang = lang_by_ns.entry(ns.to_string()).or_default();
        lang.entry(format!("block.{}.{}", ns, dot_path))
            .or_insert_with(|| spec.display_name.clone());
        if spec.with_item {
            lang.entry(format!("item.{}.{}", ns, dot_path))
                .or_insert_with(|| spec.display_name.clone());
        }
    }

    // 4. Auto-generate missing standalone item models, 26.3 item defs & lang.
    for spec in items {
        let (ns, path) = split_id(&spec.id);
        let tex_candidate = format!("assets/{}/textures/item/{}.png", ns, path);
        let texture_ref = if existing_keys.contains(&tex_candidate) {
            format!("{}:item/{}", ns, path)
        } else {
            "lumen:block/err".to_string()
        };

        let item_model_path = format!("assets/{}/models/item/{}.json", ns, path);
        if !files.contains_key(&item_model_path) {
            let im = json!({
                "parent": "minecraft:item/generated",
                "textures": { "layer0": texture_ref }
            });
            files.insert(item_model_path, serde_json::to_vec_pretty(&im).unwrap());
            generated_files += 1;
        }

        let item_def_path = format!("assets/{}/items/{}.json", ns, path);
        if !files.contains_key(&item_def_path) {
            let idef = json!({
                "model": {
                    "type": "minecraft:model",
                    "model": format!("{}:item/{}", ns, path)
                }
            });
            files.insert(item_def_path, serde_json::to_vec_pretty(&idef).unwrap());
            generated_files += 1;
        }

        let dot_path = path.replace('/', ".");
        let lang = lang_by_ns.entry(ns.to_string()).or_default();
        lang.entry(format!("item.{}.{}", ns, dot_path))
            .or_insert_with(|| spec.display_name.clone());
    }

    // 5. Write merged `en_us.json` lang files per namespace.
    let mut lang_entries = 0usize;
    for (ns, entries) in lang_by_ns {
        if entries.is_empty() {
            continue;
        }
        lang_entries += entries.len();
        let mut obj = JsonMap::new();
        for (k, v) in entries {
            obj.insert(k, JsonValue::String(v));
        }
        let lang_path = format!("assets/{}/lang/en_us.json", ns);
        files.insert(
            lang_path,
            serde_json::to_vec_pretty(&JsonValue::Object(obj)).unwrap(),
        );
        generated_files += 1;
    }

    // 5b. Write merged & auto-generated `sounds.json` per namespace (for `.ogg` sounds).
    for (ns, map) in sounds_by_ns {
        if map.is_empty() {
            continue;
        }
        let sounds_path = format!("assets/{}/sounds.json", ns);
        files.insert(
            sounds_path,
            serde_json::to_vec_pretty(&JsonValue::Object(map)).unwrap(),
        );
        generated_files += 1;
    }

    // 6. Write `pack.mcmeta` compatible with modern vanilla / Sunrise 26.3.
    let pack_mcmeta = json!({
        "pack": {
            "pack_format": 64,
            "min_format": [48, 0],
            "max_format": [999, 0],
            "supported_formats": [48, 999],
            "description": "Auto-generated assets for Lumen Lua & TypeScript mods"
        }
    });
    files.insert(
        "pack.mcmeta".to_string(),
        serde_json::to_vec_pretty(&pack_mcmeta).unwrap(),
    );

    // 7. Flush everything to `<instance_dir>/resourcepacks/Lumen_Mods/`.
    for (rel, data) in files {
        validate_rel_path(&rel)?;
        let full = pack_dir.join(&rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create dir {:?}: {}", parent, e))?;
        }
        fs::write(&full, data).map_err(|e| format!("write {:?}: {}", full, e))?;
    }

    Ok(CompileReport {
        pack_dir,
        copied_files,
        generated_files,
        lang_entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_shorthand_and_vanilla_asset_paths_correctly() {
        assert_eq!(
            map_archive_asset_path("generator", "assets/textures/block/generator.png").as_deref(),
            Some("assets/lumen/textures/block/generator/generator.png")
        );
        assert_eq!(
            map_archive_asset_path("my_mod", "textures/crusher.png").as_deref(),
            Some("assets/lumen/textures/block/my_mod/crusher.png")
        );
        assert_eq!(
            map_archive_asset_path("my_mod", "assets/lumen/models/block/my_mod/crusher.json")
                .as_deref(),
            Some("assets/lumen/models/block/my_mod/crusher.json")
        );
        assert_eq!(map_archive_asset_path("my_mod", "init.ts"), None);
        assert_eq!(map_archive_asset_path("my_mod", "assets/../evil.png"), None);
    }

    #[test]
    fn compiles_resource_pack_with_textures_fallbacks_models_and_lang() {
        let tmp = std::env::temp_dir().join(format!("lumen_assets_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let mut gen_arch = ModArchive::new("generator");
        gen_arch.insert("assets/textures/block/generator.png", vec![1, 2, 3, 4]);
        let mods = vec![ModAssetInput {
            mod_id: "generator".into(),
            archive: Arc::new(gen_arch),
        }];

        let blocks = vec![
            BlockSpec {
                id: "lumen:generator/generator".into(),
                template: "minecraft:furnace".into(),
                hardness: Some(3.5),
                resistance: Some(3.5),
                display_name: "Lumen Generator".into(),
                light: None,
                requires_tool: None,
                occludes: None,
                replaceable: None,
                sounds: None,
                connects_to: None,
                thickness: None,
                with_item: true,
                layers: vec![],
                render_type: None,
                tint: None,
                tint_source: None,
            },
            BlockSpec {
                id: "lumen:power_demo/cable".into(),
                template: "minecraft:chorus_plant".into(),
                hardness: Some(1.0),
                resistance: Some(1.0),
                display_name: "Basic Power Cable".into(),
                light: None,
                requires_tool: None,
                occludes: Some(false),
                replaceable: None,
                sounds: None,
                connects_to: None,
                thickness: Some(6.0),
                with_item: true,
                layers: vec![],
                render_type: None,
                tint: None,
                tint_source: None,
            },
            BlockSpec {
                id: "lumen:ore_demo/cooc_ore".into(),
                template: "minecraft:stone".into(),
                hardness: Some(3.0),
                resistance: Some(3.0),
                display_name: "Cooc Ore".into(),
                light: None,
                requires_tool: Some(true),
                occludes: Some(true),
                replaceable: None,
                sounds: Some("stone".into()),
                connects_to: None,
                thickness: None,
                with_item: true,
                layers: vec![
                    crate::registry::BlockTextureLayer {
                        texture: "minecraft:block/stone".into(),
                        tint: Some(0xFF0000),
                        tint_source: None,
                    },
                    crate::registry::BlockTextureLayer {
                        texture: "lumen:block/ore_demo/cooc_ore".into(),
                        tint: Some(0x00FFAA),
                        tint_source: None,
                    },
                ],
                render_type: Some("minecraft:cutout".into()),
                tint: None,
                tint_source: None,
            },
        ];

        let items = vec![ItemSpec {
            id: "lumen:tools/wrench".into(),
            template: "minecraft:stick".into(),
            max_stack: 1,
            display_name: "Configurator Wrench".into(),
        }];

        let report = compile_resource_pack(&tmp, &mods, &blocks, &items).unwrap();
        assert!(report.pack_dir.join("pack.mcmeta").exists());

        // Generator got its real texture!
        let gen_model: JsonValue = serde_json::from_str(
            &fs::read_to_string(
                report
                    .pack_dir
                    .join("assets/lumen/models/block/generator/generator.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(gen_model["textures"]["all"], "lumen:block/generator/generator");

        // Cable (no texture supplied) got slim 6px cuboid model + err fallback!
        let cable_model: JsonValue = serde_json::from_str(
            &fs::read_to_string(
                report
                    .pack_dir
                    .join("assets/lumen/models/block/power_demo/cable.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(cable_model["textures"]["all"], "lumen:block/err");
        assert_eq!(cable_model["elements"][0]["from"], json!([5.0, 5.0, 5.0]));
        assert_eq!(cable_model["elements"][0]["to"], json!([11.0, 11.0, 11.0]));

        // 26.3 item definition exists for both block items and standalone items
        assert!(report
            .pack_dir
            .join("assets/lumen/items/generator/generator.json")
            .exists());
        assert!(report
            .pack_dir
            .join("assets/lumen/items/tools/wrench.json")
            .exists());

        // Multi-layer cutout ore model references vanilla stone + overlay with independent tintindex!
        let ore_model: JsonValue = serde_json::from_str(
            &fs::read_to_string(
                report
                    .pack_dir
                    .join("assets/lumen/models/block/ore_demo/cooc_ore.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(ore_model["render_type"], "minecraft:cutout");
        assert_eq!(ore_model["textures"]["layer0"], "minecraft:block/stone");
        assert_eq!(ore_model["textures"]["layer1"], "lumen:block/ore_demo/cooc_ore");
        assert_eq!(ore_model["elements"].as_array().unwrap().len(), 2);
        assert_eq!(ore_model["elements"][0]["faces"]["north"]["tintindex"], 0);
        assert_eq!(ore_model["elements"][1]["faces"]["north"]["tintindex"], 1);

        // 26.3 item definition carries constant tints for both layers!
        let ore_item_def: JsonValue = serde_json::from_str(
            &fs::read_to_string(
                report
                    .pack_dir
                    .join("assets/lumen/items/ore_demo/cooc_ore.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(ore_item_def["model"]["tints"].as_array().unwrap().len(), 2);

        // Merged en_us.json has all display names
        let lang: JsonValue = serde_json::from_str(
            &fs::read_to_string(report.pack_dir.join("assets/lumen/lang/en_us.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(lang["block.lumen.generator.generator"], "Lumen Generator");
        assert_eq!(lang["item.lumen.tools.wrench"], "Configurator Wrench");

        let _ = fs::remove_dir_all(&tmp);
    }
}
