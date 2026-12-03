//! Scoped per-mod config. Writes only under `<instance_dir>/config/Lumen/<mod_id>.toml`.

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

static INSTANCE_DIR: LazyLock<Mutex<Option<PathBuf>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModConfig {
    #[serde(flatten)]
    pub values: std::collections::BTreeMap<String, Value>,
}

/// Record the game instance directory once discovered from Sunrise.
pub fn set_instance_dir(dir: &Path) {
    if let Ok(mut guard) = INSTANCE_DIR.lock() {
        *guard = Some(dir.to_path_buf());
    }
}

/// Sanitize a mod ID so config paths can never escape `config/Lumen/`.
fn sanitize_mod_id(mod_id: &str) -> Result<String, String> {
    let trimmed = mod_id.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(format!("invalid mod_id for config path: '{}'", mod_id));
    }
    Ok(trimmed.to_string())
}

pub fn config_path(mod_id: &str) -> Result<PathBuf, String> {
    let safe_id = sanitize_mod_id(mod_id)?;
    let base = INSTANCE_DIR
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| std::env::var("SUNRISE_GAME_DIR").ok().map(PathBuf::from))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    Ok(base
        .join("config")
        .join("Lumen")
        .join(format!("{}.toml", safe_id)))
}

pub fn load(mod_id: &str) -> Result<ModConfig, String> {
    let path = config_path(mod_id)?;
    if !path.exists() {
        return Ok(ModConfig::default());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    toml::from_str(&text).map_err(|e| e.to_string())
}

const MAX_CONFIG_KEYS: usize = 256;
const MAX_CONFIG_FILE_BYTES: usize = 1_000_000;

pub fn save(mod_id: &str, cfg: &ModConfig) -> Result<(), String> {
    if cfg.values.len() > MAX_CONFIG_KEYS {
        return Err(format!(
            "mod '{}' exceeded config key limit ({})",
            mod_id, MAX_CONFIG_KEYS
        ));
    }
    let path = config_path(mod_id)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = toml::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    if text.len() > MAX_CONFIG_FILE_BYTES {
        return Err(format!(
            "mod '{}' exceeded {} byte config quota",
            mod_id, MAX_CONFIG_FILE_BYTES
        ));
    }
    std::fs::write(&path, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_mod_ids() {
        assert!(config_path("../escape").is_err());
        assert!(config_path("a/b").is_err());
        assert!(config_path("a\\b").is_err());
        assert!(config_path("").is_err());
        assert!(config_path("my_mod").is_ok());
    }
}
