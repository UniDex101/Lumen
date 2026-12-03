use serde::Deserialize;

pub const LUMEN_API_VERSION: &str = "0.1.0";

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestFile {
    #[serde(rename = "mod")]
    pub meta: ModManifest,
    #[serde(default)]
    pub keybinds: Vec<KeybindDecl>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct KeybindDecl {
    pub id: String,
    pub label: String,
    pub key: String,
}

impl KeybindDecl {
    /// Normalizes `"c"` -> `"key.keyboard.c"`, leaving full keys untouched.
    pub fn normalized_key(&self) -> String {
        if self.key.contains('.') {
            self.key.clone()
        } else {
            format!("key.keyboard.{}", self.key.to_ascii_lowercase())
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub struct ImportDecl {
    #[serde(rename = "mod", alias = "mod_id")]
    pub mod_id: String,
    pub api: String,
    #[serde(default)]
    pub optional: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub struct ModManifest {
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    /// Entrypoint Lua file inside the mod archive/folder.
    #[serde(alias = "entry", default = "default_main")]
    pub main: String,
    /// Target Lumen API version (e.g. "0.1.0").
    #[serde(default = "default_api_version")]
    pub lumen_api: String,

    // Cargo.toml-style metadata
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,

    // Future-proofing for Milestone 6 (Lumen.interop)
    #[serde(default)]
    pub depends: Vec<String>,
    #[serde(default)]
    pub optional_depends: Vec<String>,
    #[serde(default)]
    pub exports: Vec<String>,
    #[serde(skip)]
    pub keybinds: Vec<KeybindDecl>,
    #[serde(default)]
    pub imports: Vec<ImportDecl>,
}

fn default_version() -> String {
    "0.1.0".to_string()
}

fn default_main() -> String {
    "init.lua".to_string()
}

fn default_api_version() -> String {
    LUMEN_API_VERSION.to_string()
}

impl ModManifest {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let text =
            std::str::from_utf8(bytes).map_err(|_| "mod.toml is not valid UTF-8".to_string())?;
        let mut parsed: ManifestFile =
            toml::from_str(text).map_err(|e| format!("invalid mod.toml: {}", e))?;
        parsed.meta.keybinds = parsed.keybinds;
        parsed.meta.validate()?;
        Ok(parsed.meta)
    }

    /// Fallback manifest for single-file `.lua` dev scripts or folders without `mod.toml`.
    pub fn fallback(id: impl Into<String>, main: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            id,
            version: default_version(),
            main: main.into(),
            lumen_api: LUMEN_API_VERSION.to_string(),
            authors: Vec::new(),
            license: None,
            description: None,
            repository: None,
            depends: Vec::new(),
            optional_depends: Vec::new(),
            exports: Vec::new(),
            imports: Vec::new(),
            keybinds: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("mod.toml: `id` cannot be empty".into());
        }
        if self.main.contains("..") || self.main.starts_with('/') {
            return Err(format!("mod.toml: invalid `main` path: {}", self.main));
        }
        if self.lumen_api != LUMEN_API_VERSION {
            return Err(format!(
                "mod '{}' targets lumen_api {}, but Lumen is {}",
                self.id, self.lumen_api, LUMEN_API_VERSION
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_documented_imports_and_keybinds() {
        let toml = r#"
[mod]
id = "mekanism_lite"
name = "Mekanism Lite"
version = "1.0.0"
entry = "init.lua"
exports = ["energy", "gas"]
imports = [
    { mod = "projecte_lite", api = "emc", optional = true }
]

[[keybinds]]
id = "jetpack"
label = "Toggle Jetpack"
key = "j"
"#;
        let m = ModManifest::from_bytes(toml.as_bytes()).unwrap();
        assert_eq!(m.id, "mekanism_lite");
        assert_eq!(m.exports, vec!["energy", "gas"]);
        assert_eq!(m.imports.len(), 1);
        assert_eq!(m.imports[0].mod_id, "projecte_lite");
        assert_eq!(m.imports[0].api, "emc");
        assert!(m.imports[0].optional);
        assert_eq!(m.keybinds.len(), 1);
        assert_eq!(m.keybinds[0].normalized_key(), "key.keyboard.j");
    }
}
