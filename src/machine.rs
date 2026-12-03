//! Machine / block-entity declarations and runtime specs for Mekanism & GregTech style mods.
//!
//! Each declared machine registers a real Sunrise `BlockEntityType`, `LumenMachinePart`,
//! optional `ModContainer` (persistent inventory), optional `ModEnergyBuffer` (persistent EU),
//! and optional `ModFluidTanks` (persistent mB).
//!
//! Machines can participate in up to 3 strictly isolated transport mediums:
//! - Energy (`EU/t`)
//! - Fluid (`mB/t`)
//! - Item (`items/t`)
//! and can optionally act as **visible wireless wormhole transmitters** (with auto chunk loading).

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};

use crate::id;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MachineRole {
    #[default]
    None,
    Generator,
    Cable,
    Battery,
    Consumer,
    Machine,
    /// Wireless wormhole transmitter (visible named channel, auto chunk-loaded).
    Transmitter,
}

impl MachineRole {
    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "generator" | "producer" | "source" | "pump" => Self::Generator,
            "cable" | "conduit" | "wire" | "pipe" => Self::Cable,
            "battery" | "buffer" | "storage" | "tank" | "chest" => Self::Battery,
            "consumer" | "sink" => Self::Consumer,
            "machine" | "processor" => Self::Machine,
            "transmitter" | "wireless" | "wormhole" | "quantum" => Self::Transmitter,
            _ => Self::None,
        }
    }

    pub fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }
}

#[derive(Debug, Clone)]
pub struct FuelSpec {
    pub burn_ticks: u32,
    /// EU generated per tick while burning this fuel.
    pub energy_per_tick: i32,
}

#[derive(Debug, Clone)]
pub struct EnergySpec {
    pub capacity: i32,
    pub max_insert: i32,
    pub max_extract: i32,
    /// Passive EU generated per tick (or when burning fuel if `fuels` is non-empty).
    pub generate_per_tick: i32,
    /// Optional fuel items (`item_id -> FuelSpec`) for fuel-burning generators.
    pub fuels: HashMap<String, FuelSpec>,
}

#[derive(Debug, Clone)]
pub struct FluidSpec {
    /// Capacity of each tank in millibuckets.
    pub tanks: Vec<i32>,
    /// Max mB/tick transfer rate for fluid pipes/transmitters/tanks.
    pub transfer_rate: i32,
}

#[derive(Debug, Clone)]
pub struct MachineSpec {
    pub id: String,
    pub slots: u32,
    #[cfg_attr(not(test), allow(dead_code))]
    pub display_name: String,
    /// Primary Energy (EU) role.
    pub role: MachineRole,
    /// Optional Fluid (mB) transport role (completely isolated from Energy & Item pipes).
    pub fluid_role: MachineRole,
    /// Optional Item transport role (completely isolated from Energy & Fluid pipes).
    pub item_role: MachineRole,
    /// Max items/tick for item conduits/transmitters.
    pub item_transfer_rate: i32,
    /// Optional default visible wireless channel name (turns this block into a wormhole endpoint).
    pub default_channel: Option<String>,
    /// Whether wireless transmitters of this block automatically keep their chunk loaded.
    pub chunk_load: bool,
    pub energy: Option<EnergySpec>,
    pub fluids: Option<FluidSpec>,
    pub input_slots: Vec<usize>,
    pub output_slots: Vec<usize>,
}

impl MachineSpec {
    /// Namespaced block-entity kind passed to `reg.block_entity_type(&kind_name)`.
    /// Preserves the mod's own namespace so `served_by = "lumen"` packages stay isolated.
    pub fn kind_name(&self) -> String {
        if let Some((ns, path)) = self.id.split_once(':') {
            format!("{}:{}", ns, path.replace('/', "_"))
        } else {
            self.id.replace('/', "_")
        }
    }

    pub fn participates_in_any_network(&self) -> bool {
        self.role.is_active() || self.fluid_role.is_active() || self.item_role.is_active()
    }
}

static MACHINES_QUEUE: LazyLock<Mutex<Vec<MachineSpec>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static MACHINE_IDS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
static MACHINE_BY_ID: LazyLock<Mutex<HashMap<String, MachineSpec>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static MACHINE_BY_KIND: LazyLock<Mutex<HashMap<String, MachineSpec>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// In-memory fallback inventories keyed by `"x,y,z"` (or `"dim:x,y,z"`).
static INVENTORIES: LazyLock<Mutex<HashMap<String, Vec<Option<String>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn queue_machine(spec: MachineSpec) -> Result<(), String> {
    id::validate_owned_resource_location(&spec.id)?;
    if spec.slots > 54 {
        return Err("machine slots must be 0..=54".into());
    }

    let kind_full = spec.kind_name();
    if let Ok(mut map) = MACHINE_BY_ID.lock() {
        map.insert(spec.id.clone(), spec.clone());
    }
    if let Ok(mut map) = MACHINE_BY_KIND.lock() {
        map.insert(kind_full, spec.clone());
    }

    if crate::registration_closed() {
        if is_machine_id(&spec.id) {
            return Ok(());
        }
        return Err(format!(
            "machine.declare('{}') called after registration closed",
            spec.id
        ));
    }

    if let Ok(mut ids) = MACHINE_IDS.lock() {
        if !ids.insert(spec.id.clone()) {
            return Ok(());
        }
    }
    MACHINES_QUEUE
        .lock()
        .map_err(|e| e.to_string())?
        .push(spec);
    Ok(())
}

pub fn is_machine_id(id: &str) -> bool {
    MACHINE_IDS
        .lock()
        .map(|ids| ids.contains(id))
        .unwrap_or(false)
}

pub fn take_machines() -> Vec<MachineSpec> {
    MACHINES_QUEUE
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}

pub fn get_spec(block_id: &str) -> Option<MachineSpec> {
    MACHINE_BY_ID.lock().ok()?.get(block_id).cloned()
}

pub fn get_spec_by_kind(kind_id: &str) -> Option<MachineSpec> {
    let guard = MACHINE_BY_KIND.lock().ok()?;
    if let Some(spec) = guard.get(kind_id) {
        return Some(spec.clone());
    }
    if let Some((_, suffix)) = kind_id.split_once(':') {
        return guard.get(suffix).cloned();
    }
    None
}

pub fn pos_key(x: i32, y: i32, z: i32) -> String {
    format!("{},{},{}", x, y, z)
}

pub fn get_inventory(pos: &str, min_slots: usize) -> Vec<Option<String>> {
    INVENTORIES
        .lock()
        .map(|mut m| {
            let inv = m
                .entry(pos.to_string())
                .or_insert_with(|| vec![None; min_slots]);
            if inv.len() < min_slots {
                inv.resize(min_slots, None);
            }
            inv.clone()
        })
        .unwrap_or_default()
}

pub fn set_slot(pos: &str, slot: usize, item: Option<String>) {
    if let Ok(mut m) = INVENTORIES.lock() {
        let inv = m.entry(pos.to_string()).or_default();
        if slot >= inv.len() {
            inv.resize(slot + 1, None);
        }
        inv[slot] = item;
    }
}

/// Move one item from fallback inventory `src` to `dst` (used in headless item-pipe tests).
pub fn move_fallback_item(src: &str, dst: &str, dst_slots: usize) -> bool {
    let Ok(mut m) = INVENTORIES.lock() else {
        return false;
    };
    let taken = {
        let Some(src_inv) = m.get_mut(src) else {
            return false;
        };
        let mut found = None;
        for slot in src_inv.iter_mut() {
            if let Some(item) = slot.take() {
                found = Some(item);
                break;
            }
        }
        found
    };
    let Some(item) = taken else {
        return false;
    };
    let dst_inv = m
        .entry(dst.to_string())
        .or_insert_with(|| vec![None; dst_slots.max(1)]);
    if dst_inv.len() < dst_slots {
        dst_inv.resize(dst_slots, None);
    }
    for slot in dst_inv.iter_mut() {
        if slot.is_none() {
            *slot = Some(item);
            return true;
        }
    }
    // Put back if destination was full
    if let Some(src_inv) = m.get_mut(src) {
        for slot in src_inv.iter_mut() {
            if slot.is_none() {
                *slot = Some(item);
                break;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_slot_auto_grows_inventory() {
        let key = "test_grow:1,2,3";
        set_slot(key, 4, Some("minecraft:iron_ingot".into()));
        let inv = get_inventory(key, 5);
        assert_eq!(inv.len(), 5);
        assert_eq!(inv[4].as_deref(), Some("minecraft:iron_ingot"));
        assert_eq!(inv[0], None);
    }
}
