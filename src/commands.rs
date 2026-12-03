//! Tier 2 — Custom Slash Commands (`Lumen.commands.register(name, fn)`).
//!
//! Lets Lua and TypeScript mods register custom `/mycmd` commands at load time
//! (declared in `Hooks::register_commands` and dispatched on `Hooks::player_command`).

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

static REGISTERED_COMMANDS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub fn register_command_name(raw: &str) -> Result<String, String> {
    let clean = raw.trim().trim_start_matches('/').to_ascii_lowercase();
    if clean.is_empty()
        || !clean
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(format!(
            "invalid command name '{}' (use lowercase letters, digits, '_' or '-')",
            raw
        ));
    }
    if clean == "lumen" {
        return Err("command '/lumen' is reserved by Lumen".into());
    }
    if let Ok(mut set) = REGISTERED_COMMANDS.lock() {
        set.insert(clean.clone());
    }
    Ok(clean)
}

pub fn all_command_names() -> Vec<String> {
    REGISTERED_COMMANDS
        .lock()
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn is_registered(name: &str) -> bool {
    let clean = name.trim().trim_start_matches('/').to_ascii_lowercase();
    REGISTERED_COMMANDS
        .lock()
        .map(|s| s.contains(&clean))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_valid_commands_and_rejects_reserved() {
        assert_eq!(register_command_name("/summon_null").unwrap(), "summon_null");
        assert!(is_registered("summon_null"));
        assert!(register_command_name("lumen").is_err());
        assert!(register_command_name("bad cmd!").is_err());
    }
}
