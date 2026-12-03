//! Persistent scoped key-value storage (`Lumen.storage`) for Lua & TypeScript mods.
//!
//! Stores arbitrary JSON values per `mod_id` in `<instance_dir>/config/Lumen/_storage/<mod_id>.json`,
//! cached in memory for zero-I/O reads during ticks and flushed on writes / `level_save`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde_json::Value as JsonValue;

const MAX_STORAGE_KEYS: usize = 256;
const MAX_STORAGE_VALUE_BYTES: usize = 64 * 1024;
const MAX_STORAGE_FILE_BYTES: usize = 1_000_000;

static STORAGE_DIR: LazyLock<Mutex<Option<PathBuf>>> = LazyLock::new(|| Mutex::new(None));
static CACHE: LazyLock<Mutex<HashMap<String, BTreeMap<String, JsonValue>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn set_instance_dir(dir: &Path) {
    if let Ok(mut guard) = STORAGE_DIR.lock() {
        *guard = Some(dir.join("config").join("Lumen").join("_storage"));
    }
}

fn sanitize_mod_id(mod_id: &str) -> Result<String, String> {
    let trimmed = mod_id.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(format!("invalid mod_id for storage: '{}'", mod_id));
    }
    Ok(trimmed.to_string())
}

fn file_path(mod_id: &str) -> Result<PathBuf, String> {
    let safe = sanitize_mod_id(mod_id)?;
    let base = STORAGE_DIR
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| {
            std::env::var("SUNRISE_GAME_DIR")
                .ok()
                .map(|p| PathBuf::from(p).join("config").join("Lumen").join("_storage"))
        })
        .unwrap_or_else(|| {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("config")
                .join("Lumen")
                .join("_storage")
        });
    Ok(base.join(format!("{}.json", safe)))
}

fn ensure_loaded(mod_id: &str) -> Result<(), String> {
    let mut cache = CACHE.lock().map_err(|e| e.to_string())?;
    if cache.contains_key(mod_id) {
        return Ok(());
    }
    let path = file_path(mod_id)?;
    let map = if path.exists() {
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        serde_json::from_str(&text).unwrap_or_default()
    } else {
        BTreeMap::new()
    };
    cache.insert(mod_id.to_string(), map);
    Ok(())
}

pub fn get(mod_id: &str, key: &str) -> Result<JsonValue, String> {
    ensure_loaded(mod_id)?;
    let cache = CACHE.lock().map_err(|e| e.to_string())?;
    Ok(cache
        .get(mod_id)
        .and_then(|m| m.get(key))
        .cloned()
        .unwrap_or(JsonValue::Null))
}

pub fn set(mod_id: &str, key: &str, value: JsonValue) -> Result<(), String> {
    if key.len() > 256 {
        return Err("storage key exceeds 256 bytes".into());
    }
    if !value.is_null() {
        let val_bytes = serde_json::to_string(&value)
            .map_err(|e| e.to_string())?
            .len();
        if val_bytes > MAX_STORAGE_VALUE_BYTES {
            return Err(format!(
                "storage value for '{}' exceeds {} byte cap",
                key, MAX_STORAGE_VALUE_BYTES
            ));
        }
    }
    ensure_loaded(mod_id)?;
    let snapshot = {
        let mut cache = CACHE.lock().map_err(|e| e.to_string())?;
        let map = cache.entry(mod_id.to_string()).or_default();
        if value.is_null() {
            map.remove(key);
        } else {
            if !map.contains_key(key) && map.len() >= MAX_STORAGE_KEYS {
                return Err(format!(
                    "mod '{}' exceeded storage key limit ({})",
                    mod_id, MAX_STORAGE_KEYS
                ));
            }
            let mut candidate = map.clone();
            candidate.insert(key.to_string(), value.clone());
            let total_bytes = serde_json::to_string_pretty(&candidate)
                .map_err(|e| e.to_string())?
                .len();
            if total_bytes > MAX_STORAGE_FILE_BYTES {
                return Err(format!(
                    "mod '{}' exceeded {} byte storage quota",
                    mod_id, MAX_STORAGE_FILE_BYTES
                ));
            }
            map.insert(key.to_string(), value);
        }
        map.clone()
    };
    write_mod(mod_id, &snapshot)
}

pub fn delete(mod_id: &str, key: &str) -> Result<bool, String> {
    ensure_loaded(mod_id)?;
    let (removed, snapshot) = {
        let mut cache = CACHE.lock().map_err(|e| e.to_string())?;
        let map = cache.entry(mod_id.to_string()).or_default();
        let removed = map.remove(key).is_some();
        (removed, map.clone())
    };
    if removed {
        write_mod(mod_id, &snapshot)?;
    }
    Ok(removed)
}

pub fn keys(mod_id: &str) -> Result<Vec<String>, String> {
    ensure_loaded(mod_id)?;
    let cache = CACHE.lock().map_err(|e| e.to_string())?;
    Ok(cache
        .get(mod_id)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default())
}

pub fn flush_all() {
    let snapshots: Vec<(String, BTreeMap<String, JsonValue>)> = CACHE
        .lock()
        .map(|c| c.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    for (mod_id, map) in snapshots {
        let _ = write_mod(&mod_id, &map);
    }
}

fn write_mod(mod_id: &str, map: &BTreeMap<String, JsonValue>) -> Result<(), String> {
    let path = file_path(mod_id)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn persists_and_reloads_mod_storage() {
        let tmp = std::env::temp_dir().join(format!("lumen_storage_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        set_instance_dir(&tmp);

        set("test_storage_mod", "reactor_temp", json!(1450)).unwrap();
        set("test_storage_mod", "channels", json!(["main_eu", "steam"])).unwrap();
        assert_eq!(get("test_storage_mod", "reactor_temp").unwrap(), json!(1450));

        // Drop cache to verify real disk persistence
        CACHE.lock().unwrap().remove("test_storage_mod");
        assert_eq!(get("test_storage_mod", "reactor_temp").unwrap(), json!(1450));
        assert_eq!(
            get("test_storage_mod", "channels").unwrap(),
            json!(["main_eu", "steam"])
        );
        assert!(delete("test_storage_mod", "reactor_temp").unwrap());
        assert_eq!(get("test_storage_mod", "reactor_temp").unwrap(), JsonValue::Null);

        let _ = fs::remove_dir_all(&tmp);
    }
}
