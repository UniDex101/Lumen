use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

const MAX_LUA_BYTES: u64 = 1_000_000;
const MAX_ASSET_BYTES: u64 = 16_000_000;
const MAX_ARCHIVE_BYTES: u64 = 128_000_000;

#[derive(Debug, Clone)]
pub struct ModArchive {
    #[allow(dead_code)]
    pub name: String,
    pub files: HashMap<String, Vec<u8>>,
    /// Package ID when loaded from a Sunrise `served_by = "lumen"` package.
    pub served_package: Option<String>,
}

impl ModArchive {
    /// Empty archive (used by the inline test).
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            files: HashMap::new(),
            served_package: None,
        }
    }

    /// Load a mod from a directory (recursive, with the same size caps as zip archives).
    /// Paths are stored with forward slashes and no leading slash.
    pub fn from_dir(dir: &Path) -> Result<Self, String> {
        let mut files = HashMap::new();
        let mut total = 0u64;
        Self::walk_dir(dir, dir, &mut files, &mut total)?;
        Ok(Self {
            name: dir.file_name().unwrap_or_default().to_string_lossy().into(),
            files,
            served_package: None,
        })
    }

    /// Load a mod's Luau scripts and optional manifest from a Sunrise content `.smod`
    /// package declaring `served_by = "lumen"` (`sunrise#4162` / `#4209`).
    ///
    /// Convention: scripts live under `data/<pkg_id>/lumen/` (e.g. `main.luau`,
    /// `init.luau`, `init.lua`, `mod.toml`, plus helper modules and `.wav` clips).
    /// The `data/<pkg_id>/lumen/` prefix is stripped so `require("foo")` works identically
    /// to drop-in `Lumen/` mods.
    pub fn from_package_files(
        pkg_id: &str,
        pf: &mod_api::PackageFiles,
    ) -> Result<Self, String> {
        let prefix = format!("data/{}/lumen", pkg_id);
        let strip_prefix = format!("{}/", prefix);
        let mut files = HashMap::new();
        let mut total = 0u64;

        for rel_path in pf.list(&prefix) {
            let Some(stripped) = rel_path.strip_prefix(&strip_prefix) else {
                continue;
            };
            if stripped.is_empty() || stripped.contains("..") || stripped.starts_with('/') {
                continue;
            }
            let data = pf
                .read(rel_path)
                .map_err(|e| format!("failed to read '{}' from package '{}': {}", rel_path, pkg_id, e))?;
            let size = data.len() as u64;
            let limit = if stripped.ends_with(".lua") || stripped.ends_with(".luau") {
                MAX_LUA_BYTES
            } else {
                MAX_ASSET_BYTES
            };
            if size > limit {
                return Err(format!("file too large in package '{}': {}", pkg_id, stripped));
            }
            total = total.saturating_add(size);
            if total > MAX_ARCHIVE_BYTES {
                return Err(format!("package '{}' lumen/ scripts exceed 128 MB cap", pkg_id));
            }
            files.insert(stripped.to_string(), data);
        }

        if files.is_empty() {
            return Err(format!(
                "package '{}' declares served_by = \"lumen\" but has no files under {}/",
                pkg_id, prefix
            ));
        }

        Ok(Self {
            name: pkg_id.to_string(),
            files,
            served_package: Some(pkg_id.to_string()),
        })
    }

    /// Load a mod from a .zip or .lumen archive (in-memory, with zip-slip and size limits).
    pub fn from_zip(path: &Path) -> Result<Self, String> {
        let file = fs::File::open(path).map_err(|e| e.to_string())?;
        let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
        let mut files = HashMap::new();
        let mut total = 0u64;

        for i in 0..archive.len() {
            let entry = archive.by_index(i).map_err(|e| e.to_string())?;

            let name = entry
                .enclosed_name()
                .ok_or_else(|| format!("zip-slip rejected: {}", entry.name()))?
                .to_string_lossy()
                .replace('\\', "/");

            if name.contains("..") || name.starts_with('/') {
                return Err(format!("zip-slip rejected: {}", name));
            }

            let size = entry.size();
            total += size;
            if total > MAX_ARCHIVE_BYTES {
                return Err("archive too large".into());
            }
            let limit = if name.ends_with(".lua") || name.ends_with(".luau") {
                MAX_LUA_BYTES
            } else {
                MAX_ASSET_BYTES
            };
            if size > limit {
                return Err(format!("file too large: {}", name));
            }

            let mut data = Vec::new();
            entry
                .take(limit)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            files.insert(name, data);
        }

        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into();
        Ok(Self {
            name,
            files,
            served_package: None,
        })
    }

    fn walk_dir(
        base: &Path,
        current: &Path,
        files: &mut HashMap<String, Vec<u8>>,
        total: &mut u64,
    ) -> Result<(), String> {
        for entry in fs::read_dir(current).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if path.is_dir() {
                Self::walk_dir(base, &path, files, total)?;
            } else if path.is_file() {
                let rel = path
                    .strip_prefix(base)
                    .map_err(|e| e.to_string())?
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel.contains("..") || rel.starts_with('/') {
                    return Err(format!("invalid path rejected: {}", rel));
                }
                let meta = fs::metadata(&path).map_err(|e| e.to_string())?;
                let size = meta.len();
                let limit = if rel.ends_with(".lua") || rel.ends_with(".luau") {
                    MAX_LUA_BYTES
                } else {
                    MAX_ASSET_BYTES
                };
                if size > limit {
                    return Err(format!("file too large: {}", rel));
                }
                *total = total.saturating_add(size);
                if *total > MAX_ARCHIVE_BYTES {
                    return Err("mod directory exceeds 128 MB cap".into());
                }
                let file = fs::File::open(&path).map_err(|e| e.to_string())?;
                let mut data = Vec::new();
                file.take(limit)
                    .read_to_end(&mut data)
                    .map_err(|e| e.to_string())?;
                files.insert(rel, data);
            }
        }
        Ok(())
    }

    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(|v| v.as_slice())
    }

    pub fn contains(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    /// Insert a file into an existing archive (used by the inline test).
    pub fn insert(&mut self, path: impl Into<String>, data: impl Into<Vec<u8>>) {
        self.files.insert(path.into(), data.into());
    }
}
