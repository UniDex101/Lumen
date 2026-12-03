use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::templates::{TRANSPILER_MJS, TRANSPILER_PACKAGE_JSON};

fn has_installed_transpiler(dir: &Path) -> bool {
    dir.join("transpile.mjs").is_file()
        && dir
            .join("node_modules")
            .join("typescript-to-lua")
            .join("package.json")
            .is_file()
        && dir
            .join("node_modules")
            .join("typescript")
            .join("package.json")
            .is_file()
}

pub fn cached_transpiler_dir() -> Result<PathBuf, String> {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return Ok(PathBuf::from(xdg).join("lumen-sdk").join("transpiler"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return Ok(PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("lumen-sdk")
            .join("transpiler"));
    }
    Err("cannot determine HOME or XDG_DATA_HOME for lumen-sdk transpiler cache".into())
}

pub fn check_node_available() -> Result<String, String> {
    let out = Command::new("node")
        .arg("--version")
        .output()
        .map_err(|e| {
            format!(
                "Node.js is required for TypeScript->Luau transpilation, but `node` could not be executed: {}",
                e
            )
        })?;
    if !out.status.success() {
        return Err("`node --version` exited with non-zero status".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Locate a ready transpiler directory or bootstrap `~/.local/share/lumen-sdk/transpiler`.
pub fn ensure_transpiler_dir(auto_install: bool) -> Result<PathBuf, String> {
    if let Ok(override_dir) = std::env::var("LUMEN_TRANSPILER_DIR") {
        let p = PathBuf::from(&override_dir);
        if has_installed_transpiler(&p) {
            return Ok(p);
        }
        return Err(format!(
            "LUMEN_TRANSPILER_DIR='{}' does not contain transpile.mjs + node_modules",
            override_dir
        ));
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            for candidate in [
                exe_dir.join("transpiler"),
                exe_dir.join("../transpiler"),
                exe_dir.join("../../transpiler"),
                exe_dir.join("../../../sdk/transpiler"),
                exe_dir.join("../../../../sdk/transpiler"),
            ] {
                if has_installed_transpiler(&candidate) {
                    return Ok(candidate);
                }
            }
        }
    }

    let repo_transpiler = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("transpiler");
    if has_installed_transpiler(&repo_transpiler) {
        return Ok(repo_transpiler);
    }

    let cache_dir = cached_transpiler_dir()?;
    if has_installed_transpiler(&cache_dir) {
        // Keep embedded driver script fresh in cache
        let _ = fs::write(cache_dir.join("transpile.mjs"), TRANSPILER_MJS);
        return Ok(cache_dir);
    }

    if !auto_install {
        return Err(format!(
            "TypeScript->Luau transpiler not installed yet; run `lumen setup` (will install into {})",
            cache_dir.display()
        ));
    }

    install_cached_transpiler(&cache_dir)?;
    Ok(cache_dir)
}

pub fn install_cached_transpiler(cache_dir: &Path) -> Result<(), String> {
    let _ = check_node_available()?;
    fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    fs::write(cache_dir.join("package.json"), TRANSPILER_PACKAGE_JSON)
        .map_err(|e| e.to_string())?;
    fs::write(cache_dir.join("transpile.mjs"), TRANSPILER_MJS).map_err(|e| e.to_string())?;

    eprintln!(
        "lumen: installing TypeScript-to-Luau transpiler into {} ...",
        cache_dir.display()
    );
    let status = Command::new("npm")
        .args(["install", "--no-audit", "--no-fund"])
        .current_dir(cache_dir)
        .status()
        .map_err(|e| format!("failed to run `npm install`: {}", e))?;
    if !status.success() {
        return Err("`npm install` failed while bootstrapping the TypeScript-to-Luau transpiler".into());
    }
    Ok(())
}

pub fn project_uses_typescript(project_dir: &Path) -> bool {
    project_dir.join("tsconfig.json").is_file()
        && (project_dir.join("ts").is_dir() || project_dir.join("src").is_dir())
}

/// Transpile `src/**/*.ts` -> `data/<mod_id>/lumen/**/*.luau` via `typescript-to-lua` (`--luaTarget Luau`).
pub fn transpile_project(project_dir: &Path, mod_id: &str) -> Result<Vec<String>, String> {
    let _node_ver = check_node_available()?;
    let transpiler_dir = ensure_transpiler_dir(true)?;
    let script = transpiler_dir.join("transpile.mjs");

    let output = Command::new("node")
        .arg(&script)
        .arg(project_dir)
        .arg(mod_id)
        .output()
        .map_err(|e| format!("failed to execute node transpiler: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "TypeScript->Luau compilation failed:\n{}{}",
            stderr.trim(),
            if stdout.trim().is_empty() {
                String::new()
            } else {
                format!("\n{}", stdout.trim())
            }
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(stdout.trim()).map_err(|e| {
        format!(
            "unexpected output from transpiler ({}): {}",
            e,
            stdout.trim()
        )
    })?;
    let files = parsed
        .get("files")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    Ok(files)
}
