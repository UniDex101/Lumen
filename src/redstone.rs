//! Redstone signal & comparator output overrides for Lumen blocks (`Lumen.redstone.*`).
//!
//! Consumed directly by `LumenMachinePart::block_signal` and `LumenMachinePart::analog_output`.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

static SIGNALS: LazyLock<Mutex<HashMap<(String, i32, i32, i32), i32>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static COMPARATORS: LazyLock<Mutex<HashMap<(String, i32, i32, i32), i32>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn set_signal(dim: &str, x: i32, y: i32, z: i32, power: i32) {
    if let Ok(mut m) = SIGNALS.lock() {
        let clamped = power.clamp(0, 15);
        if clamped == 0 {
            m.remove(&(dim.to_string(), x, y, z));
        } else {
            m.insert((dim.to_string(), x, y, z), clamped);
        }
    }
}

pub fn get_signal(dim: &str, x: i32, y: i32, z: i32) -> i32 {
    SIGNALS
        .lock()
        .ok()
        .and_then(|m| m.get(&(dim.to_string(), x, y, z)).copied())
        .unwrap_or(0)
}

pub fn set_comparator(dim: &str, x: i32, y: i32, z: i32, power: i32) {
    if let Ok(mut m) = COMPARATORS.lock() {
        let clamped = power.clamp(0, 15);
        m.insert((dim.to_string(), x, y, z), clamped);
    }
}

pub fn get_comparator(dim: &str, x: i32, y: i32, z: i32) -> Option<i32> {
    COMPARATORS
        .lock()
        .ok()
        .and_then(|m| m.get(&(dim.to_string(), x, y, z)).copied())
}

pub fn clear_pos(dim: &str, x: i32, y: i32, z: i32) {
    if let Ok(mut m) = SIGNALS.lock() {
        m.remove(&(dim.to_string(), x, y, z));
    }
    if let Ok(mut m) = COMPARATORS.lock() {
        m.remove(&(dim.to_string(), x, y, z));
    }
}
