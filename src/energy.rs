//! Energy store keyed by dimension and position.
//!
//! Used as the fast in-memory store for script-driven nodes, headless tests,
//! and fallback when no Sunrise `ModEnergyBuffer` block entity exists at a position.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

pub const DEFAULT_DIM: &str = "minecraft:overworld";

#[derive(Debug, Clone, Copy, Default)]
struct EnergyCell {
    stored: i64,
    capacity: i64,
}

static ENERGY: LazyLock<Mutex<HashMap<(String, i32, i32, i32), EnergyCell>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn get_in(dim: &str, x: i32, y: i32, z: i32) -> i64 {
    ENERGY
        .lock()
        .ok()
        .and_then(|m| m.get(&(dim.to_string(), x, y, z)).map(|c| c.stored))
        .unwrap_or(0)
}

pub fn capacity_in(dim: &str, x: i32, y: i32, z: i32) -> i64 {
    ENERGY
        .lock()
        .ok()
        .and_then(|m| m.get(&(dim.to_string(), x, y, z)).map(|c| c.capacity))
        .unwrap_or(0)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn set_capacity_in(dim: &str, x: i32, y: i32, z: i32, capacity: i64) {
    if let Ok(mut m) = ENERGY.lock() {
        let cell = m.entry((dim.to_string(), x, y, z)).or_default();
        cell.capacity = capacity.max(0);
        if cell.capacity > 0 && cell.stored > cell.capacity {
            cell.stored = cell.capacity;
        }
    }
}

pub fn set_in(dim: &str, x: i32, y: i32, z: i32, value: i64) {
    if let Ok(mut m) = ENERGY.lock() {
        let cell = m.entry((dim.to_string(), x, y, z)).or_default();
        let clamped = if cell.capacity > 0 {
            value.clamp(0, cell.capacity)
        } else {
            value.max(0)
        };
        cell.stored = clamped;
    }
}

pub fn add_in(dim: &str, x: i32, y: i32, z: i32, delta: i64) -> i64 {
    if let Ok(mut m) = ENERGY.lock() {
        let cell = m.entry((dim.to_string(), x, y, z)).or_default();
        let next = (cell.stored + delta).max(0);
        cell.stored = if cell.capacity > 0 {
            next.min(cell.capacity)
        } else {
            next
        };
        cell.stored
    } else {
        0
    }
}

pub fn insert_in(dim: &str, x: i32, y: i32, z: i32, amount: i64, default_cap: i64) -> i64 {
    if amount <= 0 {
        return 0;
    }
    if let Ok(mut m) = ENERGY.lock() {
        let cell = m.entry((dim.to_string(), x, y, z)).or_insert(EnergyCell {
            stored: 0,
            capacity: default_cap.max(0),
        });
        let cap = if cell.capacity > 0 {
            cell.capacity
        } else {
            default_cap.max(0)
        };
        let room = if cap > 0 {
            (cap - cell.stored).max(0)
        } else {
            amount
        };
        let accepted = amount.min(room);
        cell.stored += accepted;
        accepted
    } else {
        0
    }
}

pub fn extract_in(dim: &str, x: i32, y: i32, z: i32, amount: i64) -> i64 {
    if amount <= 0 {
        return 0;
    }
    if let Ok(mut m) = ENERGY.lock() {
        let Some(cell) = m.get_mut(&(dim.to_string(), x, y, z)) else {
            return 0;
        };
        let taken = amount.min(cell.stored.max(0));
        cell.stored -= taken;
        taken
    } else {
        0
    }
}

pub fn remove_in(dim: &str, x: i32, y: i32, z: i32) {
    if let Ok(mut m) = ENERGY.lock() {
        m.remove(&(dim.to_string(), x, y, z));
    }
}
