use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

pub enum ClientAction {
    SelectSlot(u8),
    PushPlayer([f32; 3]),
    SetModKey { id: String, key: String },
    ResetModKey { id: String },
}

static FOV_MULTIPLIERS: LazyLock<Mutex<HashMap<String, f32>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static KEYS_DOWN: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

static REGISTERED_KEYBINDS: LazyLock<Mutex<Vec<String>>> = LazyLock::new(|| Mutex::new(Vec::new()));

static KEYBIND_KEYS: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static CLIENT_ACTIONS: LazyLock<Mutex<Vec<ClientAction>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

static CAMERA_OFFSET: LazyLock<Mutex<Option<[f64; 3]>>> = LazyLock::new(|| Mutex::new(None));

static CAMERA_ROT: LazyLock<Mutex<Option<[f32; 2]>>> = LazyLock::new(|| Mutex::new(None));

pub fn register_tracked_keybind(sanitized_id: String, default_key: String) {
    if let Ok(mut list) = REGISTERED_KEYBINDS.lock() {
        if !list.contains(&sanitized_id) {
            list.push(sanitized_id.clone());
        }
    }
    if let Ok(mut keys) = KEYBIND_KEYS.lock() {
        keys.entry(sanitized_id).or_insert(default_key);
    }
}

pub fn registered_keybinds() -> Vec<String> {
    REGISTERED_KEYBINDS
        .lock()
        .map(|l| l.clone())
        .unwrap_or_default()
}

pub fn set_cached_keybind_key(sanitized_id: &str, key: String) {
    if let Ok(mut keys) = KEYBIND_KEYS.lock() {
        keys.insert(sanitized_id.to_string(), key);
    }
}

pub fn get_cached_keybind_key(sanitized_id: &str) -> Option<String> {
    KEYBIND_KEYS
        .lock()
        .ok()
        .and_then(|k| k.get(sanitized_id).cloned())
}

pub fn normalize_key_name(key: &str) -> String {
    let trimmed = key.trim();
    if trimmed.contains('.') {
        trimmed.to_ascii_lowercase()
    } else {
        format!("key.keyboard.{}", trimmed.to_ascii_lowercase())
    }
}

pub fn set_fov(mod_id: &str, multiplier: f32) {
    if !multiplier.is_finite() {
        return;
    }
    if let Ok(mut map) = FOV_MULTIPLIERS.lock() {
        map.insert(mod_id.to_string(), multiplier.clamp(0.2, 2.5));
    }
}

pub fn reset_fov(mod_id: &str) {
    if let Ok(mut map) = FOV_MULTIPLIERS.lock() {
        map.remove(mod_id);
    }
}

pub fn combined_fov_multiplier() -> f32 {
    if let Ok(map) = FOV_MULTIPLIERS.lock() {
        map.values().copied().product::<f32>().clamp(0.2, 2.5)
    } else {
        1.0
    }
}

pub fn set_key_state(key: &str, down: bool) {
    if let Ok(mut set) = KEYS_DOWN.lock() {
        let lower = key.to_ascii_lowercase();
        if down {
            set.insert(lower);
        } else {
            set.remove(&lower);
        }
    }
}

pub fn is_key_down(key: &str) -> bool {
    if let Ok(set) = KEYS_DOWN.lock() {
        set.contains(&key.to_ascii_lowercase())
    } else {
        false
    }
}

pub fn push_action(action: ClientAction) {
    if let Ok(mut q) = CLIENT_ACTIONS.lock() {
        q.push(action);
    }
}

pub fn drain_actions() -> Vec<ClientAction> {
    if let Ok(mut q) = CLIENT_ACTIONS.lock() {
        std::mem::take(&mut *q)
    } else {
        Vec::new()
    }
}

pub fn set_camera_offset(offset: Option<[f64; 3]>) {
    let clean = offset.and_then(|[x, y, z]| {
        if x.is_finite() && y.is_finite() && z.is_finite() {
            Some([x.clamp(-16.0, 16.0), y.clamp(-16.0, 16.0), z.clamp(-16.0, 16.0)])
        } else {
            None
        }
    });
    if let Ok(mut o) = CAMERA_OFFSET.lock() {
        *o = clean;
    }
}

pub fn get_camera_offset() -> Option<[f64; 3]> {
    CAMERA_OFFSET.lock().ok().and_then(|o| *o)
}

pub fn set_camera_rot(rot: Option<[f32; 2]>) {
    let clean = rot.and_then(|[yaw, pitch]| {
        if yaw.is_finite() && pitch.is_finite() {
            Some([yaw, pitch.clamp(-90.0, 90.0)])
        } else {
            None
        }
    });
    if let Ok(mut r) = CAMERA_ROT.lock() {
        *r = clean;
    }
}

/// Reset all mod-controlled client visual/camera overrides (called by `/lumen panic`).
pub fn clear_all_overrides() {
    if let Ok(mut map) = FOV_MULTIPLIERS.lock() {
        map.clear();
    }
    if let Ok(mut o) = CAMERA_OFFSET.lock() {
        *o = None;
    }
    if let Ok(mut r) = CAMERA_ROT.lock() {
        *r = None;
    }
    if let Ok(mut q) = CLIENT_ACTIONS.lock() {
        q.clear();
    }
}

static MAPPINGS_DOWN: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub fn set_mapping_state(mapping: &str, pressed: bool) {
    if let Ok(mut set) = MAPPINGS_DOWN.lock() {
        if pressed {
            set.insert(mapping.to_string());
        } else {
            set.remove(mapping);
        }
    }
}

pub fn is_mapping_down(mapping: &str) -> bool {
    if let Ok(set) = MAPPINGS_DOWN.lock() {
        set.contains(mapping)
    } else {
        false
    }
}

/// Builds a Sunrise-safe key mapping ID (only `[a-z0-9_]`), e.g. `demo_mod__zoom`.
pub fn sanitize_keybind_id(mod_id: &str, key_id: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect()
    };
    format!("{}__{}", clean(mod_id), clean(key_id))
}
