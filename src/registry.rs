//! Queued content registrations. Lua & TS calls queue specs; `Hooks::blocks` / `items` /
//! `register_block_tint_sources` apply them.
//!
//! All IDs are validated with `id::validate_resource_location` before acceptance.
//! Re-registering already-known IDs after registration closes is a safe no-op so
//! hot-reload (`/lumen reload`) and runtime VM startup can re-run entrypoints cleanly.

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use crate::id;

/// One texture layer in a multi-layer / tinted block model.
///
/// Layer 0 is the base texture (for example `"minecraft:block/stone"` so an ore
/// automatically adapts to whatever resource pack the player has installed);
/// layer 1+ are cutout overlay textures (e.g. `"lumen:block/my_mod/cooc_ore"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockTextureLayer {
    /// Resource texture reference (e.g. `"minecraft:block/stone"` or `"lumen:block/my_mod/ore"`).
    pub texture: String,
    /// Optional constant 24-bit RGB tint (`0xRRGGBB`), applied via `VanillaTint::Constant`.
    pub tint: Option<u32>,
    /// Optional vanilla biome/state tint source (`"grass"`, `"foliage"`, `"dry_foliage"`, `"water"`, `"redstone"`).
    pub tint_source: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BlockSpec {
    pub id: String,
    pub template: String,
    pub hardness: Option<f32>,
    pub resistance: Option<f32>,
    pub display_name: String,
    pub light: Option<u8>,
    pub requires_tool: Option<bool>,
    pub occludes: Option<bool>,
    pub replaceable: Option<bool>,
    pub sounds: Option<String>,
    pub connects_to: Option<String>,
    pub thickness: Option<f32>,
    pub with_item: bool,
    /// Multi-layer texture stack (empty = standard single-texture block).
    pub layers: Vec<BlockTextureLayer>,
    /// Optional render type (`"minecraft:cutout"`, `"minecraft:translucent"`, `"minecraft:solid"`).
    pub render_type: Option<String>,
    /// Optional constant 24-bit RGB tint for single-layer blocks.
    pub tint: Option<u32>,
    /// Optional vanilla tint source for single-layer blocks.
    pub tint_source: Option<String>,
}

impl BlockSpec {
    /// Returns the effective tint layers indexed by `tintindex`, or `None` if no tinting is needed.
    pub fn effective_tint_layers(&self) -> Option<Vec<Option<(Option<u32>, Option<String>)>>> {
        if !self.layers.is_empty() {
            let any = self
                .layers
                .iter()
                .any(|l| l.tint.is_some() || l.tint_source.is_some());
            if !any {
                return None;
            }
            return Some(
                self.layers
                    .iter()
                    .map(|l| {
                        if l.tint.is_some() || l.tint_source.is_some() {
                            Some((l.tint, l.tint_source.clone()))
                        } else {
                            None
                        }
                    })
                    .collect(),
            );
        }
        if self.tint.is_some() || self.tint_source.is_some() {
            Some(vec![Some((self.tint, self.tint_source.clone()))])
        } else {
            None
        }
    }
}

#[derive(Debug, Clone)]
pub struct ItemSpec {
    pub id: String,
    pub template: String,
    pub max_stack: u32,
    pub display_name: String,
}

#[derive(Debug, Clone)]
pub struct EnchantmentSpec {
    pub id: String,
    pub max_level: u32,
    #[allow(dead_code)]
    pub display_name: String,
}

static BLOCKS: Mutex<Vec<BlockSpec>> = Mutex::new(Vec::new());
static ITEMS: Mutex<Vec<ItemSpec>> = Mutex::new(Vec::new());
static ENCHANTS: Mutex<Vec<EnchantmentSpec>> = Mutex::new(Vec::new());

/// Persistent snapshots of all registered blocks/items for the asset compiler, tint registrar & hot-reload.
static ALL_BLOCKS: LazyLock<Mutex<Vec<BlockSpec>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static ALL_ITEMS: LazyLock<Mutex<Vec<ItemSpec>>> = LazyLock::new(|| Mutex::new(Vec::new()));

static BLOCK_IDS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static ITEM_IDS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static ENCHANT_IDS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// Parse a 24-bit RGB color from `"#ff0000"`, `"0xff0000"`, `"ff0000"`, or a numeric value.
pub fn parse_hex_rgb(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix('#')
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.len() == 6 || hex.len() == 8 {
        u32::from_str_radix(hex, 16)
            .ok()
            .map(|v| v & 0x00FF_FFFF)
    } else {
        None
    }
}

/// Normalize a user-friendly block or texture reference into a vanilla model texture ref:
/// - `"minecraft:stone"` -> `"minecraft:block/stone"`
/// - `"minecraft:block/deepslate"` -> `"minecraft:block/deepslate"`
/// - `"lumen:my_mod/cooc_ore"` -> `"lumen:block/my_mod/cooc_ore"`
/// - `"lumen:block/my_mod/cooc_ore"` -> `"lumen:block/my_mod/cooc_ore"`
/// - `"cooc_ore"` (relative to `owner_block_id = "lumen:my_mod/..."`) -> `"lumen:block/my_mod/cooc_ore"`
pub fn normalize_block_texture_ref(raw: &str, owner_block_id: &str) -> String {
    let s = raw.trim().trim_end_matches(".png");
    if let Some((ns, path)) = s.split_once(':') {
        let clean = path.trim_start_matches('/');
        if clean.starts_with("block/") || clean.starts_with("item/") || clean.starts_with("entity/") {
            format!("{}:{}", ns, clean)
        } else {
            format!("{}:block/{}", ns, clean)
        }
    } else {
        let (owner_ns, owner_path) = owner_block_id.split_once(':').unwrap_or(("lumen", owner_block_id));
        let clean = s.trim_start_matches('/');
        if clean.starts_with("block/") {
            format!("{}:{}", owner_ns, clean)
        } else if let Some((mod_prefix, _)) = owner_path.split_once('/') {
            if clean.starts_with(&format!("{}/", mod_prefix)) {
                format!("{}:block/{}", owner_ns, clean)
            } else {
                format!("{}:block/{}/{}", owner_ns, mod_prefix, clean)
            }
        } else {
            format!("{}:block/{}", owner_ns, clean)
        }
    }
}

/// Normalize a render type shorthand (`"cutout"` -> `"minecraft:cutout"`).
pub fn normalize_render_type(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    if s.contains(':') {
        s
    } else {
        format!("minecraft:{}", s)
    }
}

pub fn queue_block(spec: BlockSpec) -> Result<(), String> {
    id::validate_owned_resource_location(&spec.id)?;
    if crate::registration_closed() {
        if is_block_id(&spec.id) {
            return Ok(());
        }
        return Err(format!(
            "register_block('{}') called after registration closed",
            spec.id
        ));
    }
    if let Ok(mut ids) = BLOCK_IDS.lock() {
        if !ids.insert(spec.id.clone()) {
            return Ok(());
        }
    }
    if let Ok(mut all) = ALL_BLOCKS.lock() {
        all.push(spec.clone());
    }
    BLOCKS.lock().map_err(|e| e.to_string())?.push(spec);
    Ok(())
}

pub fn all_blocks() -> Vec<BlockSpec> {
    ALL_BLOCKS
        .lock()
        .map(|v| v.clone())
        .unwrap_or_default()
}

pub fn get_block(id: &str) -> Option<BlockSpec> {
    ALL_BLOCKS
        .lock()
        .ok()
        .and_then(|v| v.iter().find(|b| b.id == id).cloned())
}

pub fn is_block_id(id: &str) -> bool {
    BLOCK_IDS.lock().map(|ids| ids.contains(id)).unwrap_or(false)
}

pub fn queue_item(spec: ItemSpec) -> Result<(), String> {
    id::validate_owned_resource_location(&spec.id)?;
    if crate::registration_closed() {
        if is_item_id(&spec.id) || is_block_id(&spec.id) {
            return Ok(());
        }
        return Err(format!(
            "register_item('{}') called after registration closed",
            spec.id
        ));
    }
    if let Ok(mut ids) = ITEM_IDS.lock() {
        if !ids.insert(spec.id.clone()) {
            return Ok(());
        }
    }
    if let Ok(mut all) = ALL_ITEMS.lock() {
        all.push(spec.clone());
    }
    ITEMS.lock().map_err(|e| e.to_string())?.push(spec);
    Ok(())
}

pub fn all_items() -> Vec<ItemSpec> {
    ALL_ITEMS
        .lock()
        .map(|v| v.clone())
        .unwrap_or_default()
}

pub fn is_item_id(id: &str) -> bool {
    ITEM_IDS.lock().map(|ids| ids.contains(id)).unwrap_or(false)
}

pub fn take_blocks() -> Vec<BlockSpec> {
    BLOCKS
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}

pub fn take_items() -> Vec<ItemSpec> {
    ITEMS
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}

pub fn queue_enchantment(spec: EnchantmentSpec) -> Result<(), String> {
    id::validate_owned_resource_location(&spec.id)?;
    if spec.max_level == 0 || spec.max_level > 10 {
        return Err("enchantment max_level must be 1..=10".into());
    }
    if crate::registration_closed() {
        if ENCHANT_IDS
            .lock()
            .map(|ids| ids.contains(&spec.id))
            .unwrap_or(false)
        {
            return Ok(());
        }
        return Err(format!(
            "register_enchantment('{}') called after registration closed",
            spec.id
        ));
    }
    if let Ok(mut ids) = ENCHANT_IDS.lock() {
        if !ids.insert(spec.id.clone()) {
            return Ok(());
        }
    }
    ENCHANTS.lock().map_err(|e| e.to_string())?.push(spec);
    Ok(())
}

#[allow(dead_code)]
pub fn take_enchantments() -> Vec<EnchantmentSpec> {
    ENCHANTS
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}
