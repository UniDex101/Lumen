//! Custom fluid registration and multi-tank fluid storage (`Lumen.registry.register_fluid` & `Lumen.fluid.*`).
//!
//! Uses Sunrise's `FluidsRegistrar` (`declare_fluid` / `declare_world_fluid`) at startup
//! and `FLUIDS` capability (`ModFluidTanks`) at runtime, with a clean multi-tank in-memory
//! store for script-only nodes and headless unit tests.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use crate::id;

#[derive(Debug, Clone)]
pub struct FluidDecl {
    pub id: String,
    #[allow(dead_code)]
    pub display_name: String,
    /// When true, registers an in-world flowing liquid (`declare_world_fluid`);
    /// when false, registers a tank-only industrial fluid (`declare_fluid`: steam, gases, acids).
    pub world: bool,
    pub bucket: bool,
    pub tick_delay: i32,
    pub drop_off: i32,
    pub slope_find_distance: i32,
    pub source_conversion: bool,
}

static FLUIDS_QUEUE: LazyLock<Mutex<Vec<FluidDecl>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static FLUID_IDS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

pub fn queue_fluid(spec: FluidDecl) -> Result<(), String> {
    id::validate_owned_resource_location(&spec.id)?;
    if crate::registration_closed() {
        if is_fluid_id(&spec.id) {
            return Ok(());
        }
        return Err(format!(
            "register_fluid('{}') called after registration closed",
            spec.id
        ));
    }
    if let Ok(mut ids) = FLUID_IDS.lock() {
        if !ids.insert(spec.id.clone()) {
            return Ok(());
        }
    }
    FLUIDS_QUEUE
        .lock()
        .map_err(|e| e.to_string())?
        .push(spec);
    Ok(())
}

pub fn is_fluid_id(id: &str) -> bool {
    FLUID_IDS
        .lock()
        .map(|ids| ids.contains(id))
        .unwrap_or(false)
}

pub fn take_fluids() -> Vec<FluidDecl> {
    FLUIDS_QUEUE
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}

/// In-memory tank cell used as fallback when no Sunrise `ModFluidTanks` block entity is live.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TankCell {
    pub fluid: Option<String>,
    pub amount: i64,
    pub capacity: i64,
}

static TANKS: LazyLock<Mutex<HashMap<(String, i32, i32, i32, usize), TankCell>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn get_tank(dim: &str, x: i32, y: i32, z: i32, tank: usize) -> TankCell {
    TANKS
        .lock()
        .ok()
        .and_then(|m| m.get(&(dim.to_string(), x, y, z, tank)).cloned())
        .unwrap_or_default()
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn set_tank_capacity(dim: &str, x: i32, y: i32, z: i32, tank: usize, capacity: i64) {
    if let Ok(mut m) = TANKS.lock() {
        let cell = m.entry((dim.to_string(), x, y, z, tank)).or_default();
        cell.capacity = capacity.max(0);
        if cell.capacity > 0 && cell.amount > cell.capacity {
            cell.amount = cell.capacity;
        }
    }
}

pub fn set_tank(dim: &str, x: i32, y: i32, z: i32, tank: usize, fluid: Option<String>, amount: i64) {
    if let Ok(mut m) = TANKS.lock() {
        let cell = m.entry((dim.to_string(), x, y, z, tank)).or_default();
        if fluid.is_none() || amount <= 0 {
            cell.fluid = None;
            cell.amount = 0;
        } else {
            cell.fluid = fluid;
            cell.amount = if cell.capacity > 0 {
                amount.min(cell.capacity)
            } else {
                amount
            };
        }
    }
}

/// Insert up to `amount` mB of `fluid_id` into a tank. Returns mB accepted.
pub fn insert_tank(
    dim: &str,
    x: i32,
    y: i32,
    z: i32,
    tank: usize,
    fluid_id: &str,
    amount: i64,
    default_capacity: i64,
) -> i64 {
    if amount <= 0 || fluid_id.is_empty() {
        return 0;
    }
    let Ok(mut m) = TANKS.lock() else {
        return 0;
    };
    let cell = m
        .entry((dim.to_string(), x, y, z, tank))
        .or_insert_with(|| TankCell {
            fluid: None,
            amount: 0,
            capacity: default_capacity.max(0),
        });
    if let Some(existing) = &cell.fluid {
        if existing != fluid_id {
            return 0;
        }
    }
    let cap = if cell.capacity > 0 {
        cell.capacity
    } else {
        default_capacity.max(0)
    };
    let room = if cap > 0 {
        (cap - cell.amount).max(0)
    } else {
        amount
    };
    let accepted = amount.min(room);
    if accepted > 0 {
        cell.fluid = Some(fluid_id.to_string());
        cell.amount += accepted;
    }
    accepted
}

/// Extract up to `amount` mB from a tank. Returns `Some((fluid_id, extracted_mb))`.
pub fn extract_tank(
    dim: &str,
    x: i32,
    y: i32,
    z: i32,
    tank: usize,
    amount: i64,
) -> Option<(String, i64)> {
    if amount <= 0 {
        return None;
    }
    let mut m = TANKS.lock().ok()?;
    let cell = m.get_mut(&(dim.to_string(), x, y, z, tank))?;
    let fluid_id = cell.fluid.clone()?;
    let taken = amount.min(cell.amount.max(0));
    if taken <= 0 {
        return None;
    }
    cell.amount -= taken;
    if cell.amount == 0 {
        cell.fluid = None;
    }
    Some((fluid_id, taken))
}

pub fn remove_pos(dim: &str, x: i32, y: i32, z: i32) {
    if let Ok(mut m) = TANKS.lock() {
        m.retain(|(d, px, py, pz, _), _| !(d == dim && *px == x && *py == y && *pz == z));
    }
}
