use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::templates::validate_mod_id;

const MAX_LUA_BYTES: u64 = 1_000_000;
const MAX_ASSET_BYTES: u64 = 16_000_000;
const MAX_ARCHIVE_BYTES: u64 = 128_000_000;

#[derive(Debug, Clone, Deserialize)]
pub struct SunriseModManifest {
    pub id: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub license: Option<String>,
    pub api: Option<String>,
    pub side: Option<String>,
    pub served_by: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct LumenModTomlWrapper {
    #[serde(rename = "mod")]
    mod_section: LumenModSection,
}

#[derive(Debug, Clone, Deserialize)]
struct LumenModSection {
    #[serde(default)]
    id: String,
    #[serde(alias = "entry", default = "default_entry")]
    main: String,
}

fn default_entry() -> String {
    "init.luau".to_string()
}

#[derive(Debug, Default)]
pub struct CheckReport {
    pub mod_id: String,
    pub mod_name: String,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub script_count: usize,
    pub asset_count: usize,
    pub total_bytes: u64,
}

pub fn load_sunrise_manifest(project_dir: &Path) -> Result<SunriseModManifest, String> {
    let manifest_path = project_dir.join("sunrise-mod.toml");
    let raw = fs::read_to_string(&manifest_path).map_err(|e| {
        format!(
            "cannot read '{}' ({}); run inside a Lumen mod project directory",
            manifest_path.display(),
            e
        )
    })?;
    toml::from_str::<SunriseModManifest>(&raw)
        .map_err(|e| format!("invalid sunrise-mod.toml: {}", e))
}

pub fn check_project(project_dir: &Path) -> CheckReport {
    let mut report = CheckReport::default();

    let manifest = match load_sunrise_manifest(project_dir) {
        Ok(m) => m,
        Err(e) => {
            report.errors.push(e);
            return report;
        }
    };

    if let Err(e) = validate_mod_id(&manifest.id) {
        report.errors.push(format!("sunrise-mod.toml: {}", e));
    }
    report.mod_id = manifest.id.clone();
    report.mod_name = manifest
        .name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| manifest.id.clone());

    match manifest.served_by.as_deref() {
        Some("lumen") => {}
        Some(other) => report.errors.push(format!(
            "sunrise-mod.toml: served_by must be \"lumen\", got \"{}\"",
            other
        )),
        None => report.errors.push(
            "sunrise-mod.toml: missing top-level `served_by = \"lumen\"`".into(),
        ),
    }

    if manifest
        .version
        .as_deref()
        .is_none_or(|v| v.trim().is_empty())
    {
        report
            .errors
            .push("sunrise-mod.toml: `version` must be non-empty".into());
    }
    if manifest.api.as_deref().is_none_or(|a| a.trim().is_empty()) {
        report
            .errors
            .push("sunrise-mod.toml: `api` (e.g. \"0.2\") must be set".into());
    }
    match manifest.side.as_deref() {
        Some("both") | Some("client") | Some("server") => {}
        Some(other) => report.errors.push(format!(
            "sunrise-mod.toml: invalid `side = \"{}\"` (expected \"both\", \"client\", or \"server\")",
            other
        )),
        None => report.errors.push(
            "sunrise-mod.toml: `side` must be set (typically \"both\")".into(),
        ),
    }

    if manifest
        .license
        .as_deref()
        .is_none_or(|l| l.trim().is_empty())
    {
        report
            .warnings
            .push("sunrise-mod.toml: `license` not set (required before Sunrise registry release)".into());
    }
    if !project_dir.join("icon.png").is_file() {
        report
            .warnings
            .push("missing icon.png beside sunrise-mod.toml (required before Sunrise release)".into());
    }
    if !project_dir.join("page.toml").is_file() {
        report
            .warnings
            .push("missing page.toml beside sunrise-mod.toml (required before Sunrise release)".into());
    }
    if project_dir.join("src").is_dir() {
        report.warnings.push(
            "folder contains `src/`; prefer `ts/` for TypeScript sources so Sunrise `--dev-mod` does not mistake it for a native Rust crate".into(),
        );
    }

    let lumen_dir = project_dir.join("data").join(&manifest.id).join("lumen");
    if !lumen_dir.is_dir() {
        report.errors.push(format!(
            "missing script directory '{}' (expected data/<id>/lumen/)",
            lumen_dir.display()
        ));
        return report;
    }

    // Validate mod.toml or fallback entrypoint resolution inside data/<id>/lumen/
    let mod_toml_path = lumen_dir.join("mod.toml");
    let entrypoint = if mod_toml_path.is_file() {
        match fs::read_to_string(&mod_toml_path)
            .map_err(|e| e.to_string())
            .and_then(|s| toml::from_str::<LumenModTomlWrapper>(&s).map_err(|e| e.to_string()))
        {
            Ok(parsed) => {
                if !parsed.mod_section.id.trim().is_empty()
                    && parsed.mod_section.id != manifest.id
                {
                    report.errors.push(format!(
                        "data/{}/lumen/mod.toml: id '{}' must match sunrise-mod.toml id '{}'",
                        manifest.id, parsed.mod_section.id, manifest.id
                    ));
                }
                parsed.mod_section.main
            }
            Err(e) => {
                report.errors.push(format!(
                    "data/{}/lumen/mod.toml: invalid TOML ({})",
                    manifest.id, e
                ));
                default_entry()
            }
        }
    } else if lumen_dir.join("main.luau").is_file() {
        "main.luau".into()
    } else if lumen_dir.join("init.luau").is_file() {
        "init.luau".into()
    } else if lumen_dir.join("main.lua").is_file() {
        "main.lua".into()
    } else {
        "init.lua".into()
    };

    if !(entrypoint.ends_with(".luau") || entrypoint.ends_with(".lua")) {
        report.errors.push(format!(
            "entrypoint '{}' must end with .luau or .lua (TS/JS sources belong in src/ and are compiled offline)",
            entrypoint
        ));
    }
    if !lumen_dir.join(&entrypoint).is_file() {
        report.errors.push(format!(
            "missing entrypoint '{}/{}'",
            lumen_dir.display(),
            entrypoint
        ));
    }

    // Walk data/ and assets/ checking size limits, forbidden un-transpiled TS/JS, JSON syntax & Luau lint rules
    let mut luau_files = Vec::new();
    for root_name in ["data", "assets"] {
        let dir = project_dir.join(root_name);
        if !dir.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        if let Err(e) = collect_files(&dir, &dir, &mut files) {
            report.errors.push(e);
            continue;
        }
        for (rel, full) in files {
            if rel.ends_with(".gitkeep") {
                continue;
            }
            let size = fs::metadata(&full).map(|m| m.len()).unwrap_or(0);
            report.total_bytes = report.total_bytes.saturating_add(size);

            if root_name == "data"
                && (rel.ends_with(".ts")
                    || rel.ends_with(".tsx")
                    || rel.ends_with(".js")
                    || rel.ends_with(".mjs")
                    || rel.ends_with(".cjs"))
            {
                report.errors.push(format!(
                    "un-transpiled JS/TS file inside pack: data/{} (move source to src/ so only .luau ships)",
                    rel
                ));
            }

            if rel.ends_with(".luau") || rel.ends_with(".lua") {
                report.script_count += 1;
                if size > MAX_LUA_BYTES {
                    report.errors.push(format!(
                        "script data/{} ({} bytes) exceeds Lumen's 1 MB per-script cap",
                        rel, size
                    ));
                }
                luau_files.push((format!("data/{}", rel), full));
            } else {
                report.asset_count += 1;
                if size > MAX_ASSET_BYTES {
                    report.errors.push(format!(
                        "file {}/{} ({} bytes) exceeds Lumen's 16 MB per-asset cap",
                        root_name, rel, size
                    ));
                }
                if root_name == "data" && rel.ends_with(".json") {
                    validate_data_json(&rel, &full, &mut report);
                }
            }
        }
    }

    if report.total_bytes > MAX_ARCHIVE_BYTES {
        report.errors.push(format!(
            "package contents ({} bytes) exceed Lumen's 128 MB archive cap",
            report.total_bytes
        ));
    }

    for (rel_label, full_path) in &luau_files {
        lint_luau_file(&manifest.id, rel_label, full_path, &mut report);
    }

    if !luau_files.is_empty() {
        run_optional_luau_analyze(&lumen_dir, &mut report);
    }

    report
}

fn collect_files(
    base: &Path,
    cur: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    for entry in fs::read_dir(cur).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(base, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            if rel.contains("..") || rel.starts_with('/') {
                return Err(format!("unsafe relative path '{}'", rel));
            }
            out.push((rel, path));
        }
    }
    Ok(())
}

fn validate_data_json(rel: &str, full: &Path, report: &mut CheckReport) {
    let Ok(text) = fs::read_to_string(full) else {
        report.errors.push(format!("data/{}: invalid UTF-8 JSON", rel));
        return;
    };
    let val: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            report
                .errors
                .push(format!("data/{}: invalid JSON ({})", rel, e));
            return;
        }
    };
    if rel.contains("/sunrise/menu/") && val.get("slots").and_then(|v| v.as_u64()).is_none() {
        report.errors.push(format!(
            "data/{}: Sunrise menu definition missing integer `slots` field",
            rel
        ));
    }
}

fn lint_luau_file(mod_id: &str, rel_label: &str, path: &Path, report: &mut CheckReport) {
    let Ok(src) = fs::read_to_string(path) else {
        report
            .errors
            .push(format!("{}: must be valid UTF-8", rel_label));
        return;
    };

    let forbidden = [
        ("os.execute", "os.execute is blocked in Lumen's sandbox"),
        ("os.remove", "os.remove is blocked in Lumen's sandbox"),
        ("io.open", "io.open is blocked in Lumen's sandbox"),
        ("io.popen", "io.popen is blocked in Lumen's sandbox"),
        ("debug.", "Lua debug library is blocked in Lumen's sandbox"),
        ("loadstring(", "dynamic loadstring is disabled in Lumen's sandbox"),
        ("dofile(", "dofile is disabled in Lumen's sandbox"),
        ("getfenv(", "getfenv is blocked in Lumen's sandbox"),
        ("setfenv(", "setfenv is blocked in Lumen's sandbox"),
    ];

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line_no = line_idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.starts_with("--") {
            continue;
        }
        // Skip TSTL's lualib_bundle internal runtime helpers from custom lint heuristics
        if rel_label.ends_with("/lualib_bundle.luau") {
            continue;
        }

        for (pat, msg) in forbidden {
            if trimmed.contains(pat) {
                report
                    .errors
                    .push(format!("{}:{}: {}", rel_label, line_no, msg));
            }
        }

        // Catch accidental TSTL colon method calls on Lumen / JSON / console APIs
        if let Some(pos) = trimmed.find("Lumen.") {
            let after = &trimmed[pos..];
            if let Some(colon) = after.find(':') {
                let prefix = &after[..colon];
                if !prefix.contains('"') && !prefix.contains('\'') && !prefix.contains('(') {
                    report.errors.push(format!(
                        "{}:{}: accidental colon method call `{}:...` (mark interface with /** @noSelf */ in lumen.d.ts)",
                        rel_label, line_no, prefix
                    ));
                }
            }
        }
        if trimmed.contains("JSON:stringify(") || trimmed.contains("JSON:parse(") {
            report.errors.push(format!(
                "{}:{}: `JSON:stringify` / `JSON:parse` passes implicit self; use dot syntax `JSON.stringify`",
                rel_label, line_no
            ));
        }

        // Verify literal `id = "ns:path"` declarations use `<mod_id>:*` (unless keybind / command id)
        if !trimmed.contains("keybind")
            && let Some(declared_id) = extract_assigned_id_literal(trimmed)
        {
            if let Some((ns, _path)) = declared_id.split_once(':') {
                if ns != mod_id {
                    report.errors.push(format!(
                        "{}:{}: resource id '{}' uses namespace '{}:', but served_by=\"lumen\" requires '{}:*'",
                        rel_label, line_no, declared_id, ns, mod_id
                    ));
                }
            } else {
                report.warnings.push(format!(
                    "{}:{}: resource id '{}' should be namespaced as '{}:{}'",
                    rel_label, line_no, declared_id, mod_id, declared_id
                ));
            }
        }

        if trimmed.contains("connects_to") && trimmed.contains("\"#") {
            report.warnings.push(format!(
                "{}:{}: `connects_to` expects a block tag without leading '#' (Lumen strips it automatically, prefer omitting '#')",
                rel_label, line_no
            ));
        }
    }
}

fn extract_assigned_id_literal(line: &str) -> Option<&str> {
    for key in ["id = \"", "block_id = \""] {
        if let Some(idx) = line.find(key) {
            // Avoid false positives on comparisons (`if evt.block_id ==` or `id ==`)
            let rest = &line[idx + key.len()..];
            if let Some(end) = rest.find('"') {
                let candidate = &rest[..end];
                if candidate.contains(':')
                    && candidate
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ":_./-".contains(c))
                {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn run_optional_luau_analyze(lumen_dir: &Path, report: &mut CheckReport) {
    let Ok(out) = Command::new("luau-analyze").arg(lumen_dir).output() else {
        return;
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stderr.lines().chain(stdout.lines()) {
            let l = line.trim();
            if !l.is_empty() {
                report.warnings.push(format!("luau-analyze: {}", l));
            }
        }
    }
}
