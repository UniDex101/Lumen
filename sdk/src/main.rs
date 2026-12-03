mod checker;
mod packer;
mod templates;
mod transpiler;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use templates::{TemplateLang, title_case_id};

fn print_help() {
    println!(
        "lumen {} — Offline SDK CLI & TypeScript-to-Luau Transpiler for Project Lumen\n\n\
         USAGE:\n\
         \x20 lumen <COMMAND> [OPTIONS]\n\n\
         COMMANDS:\n\
         \x20 new <id> [--luau|--ts] [--name <Name>] [--author <Author>]\n\
         \x20     Scaffold a Sunrise `served_by = \"lumen\"` mod directory (defaults to TypeScript -> Luau).\n\
         \x20 transpile [path]\n\
         \x20     Compile ts/**/*.ts -> data/<id>/lumen/*.luau using TypeScriptToLua (Luau target).\n\
         \x20 check [path]\n\
         \x20     Transpile (if TS), validate manifests, namespace isolation, sandbox rules & size caps.\n\
         \x20 build [path] [--out <file.smod>]\n\
         \x20     Run `check` then pack a flat Sunrise content mod into target/lumen/<id>.smod.\n\
         \x20 update-types [path]\n\
         \x20     Write the latest embedded `lumen.d.ts` into the project directory.\n\
         \x20 setup\n\
         \x20     Pre-install/verify the cached TypeScript-to-Luau transpiler runtime.\n\
         \x20 doctor\n\
         \x20     Inspect local toolchain availability (Node.js, TSTL cache, luau-analyze, sunrise-mod).\n\
         \x20 help | --help | --version",
        env!("CARGO_PKG_VERSION")
    );
}

fn cmd_new(args: &[String]) -> Result<(), String> {
    let mut id: Option<String> = None;
    let mut lang = TemplateLang::TypeScript;
    let mut name: Option<String> = None;
    let mut author: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--luau" | "--lua" => lang = TemplateLang::Luau,
            "--ts" | "--typescript" => lang = TemplateLang::TypeScript,
            "--name" => {
                i += 1;
                name = Some(args.get(i).ok_or("--name expects a value")?.clone());
            }
            "--author" => {
                i += 1;
                author = Some(args.get(i).ok_or("--author expects a value")?.clone());
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown option '{}' for `lumen new`", flag));
            }
            pos => {
                if id.is_some() {
                    return Err(format!("unexpected extra argument '{}'", pos));
                }
                id = Some(pos.to_string());
            }
        }
        i += 1;
    }

    let mod_id = id.ok_or("usage: lumen new <id> [--luau|--ts] [--name <Name>] [--author <Author>]")?;
    let mod_name = name.unwrap_or_else(|| title_case_id(&mod_id));
    let author_name = author.unwrap_or_else(|| {
        env::var("USER")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "ModAuthor".into())
    });

    let target_dir = PathBuf::from(&mod_id);
    templates::create_project(&target_dir, &mod_id, &mod_name, &author_name, lang)?;

    let lang_label = match lang {
        TemplateLang::TypeScript => "TypeScript -> Luau",
        TemplateLang::Luau => "Direct Luau",
    };
    println!("Created Lumen content mod '{}' ({}) at ./{}/", mod_id, lang_label, mod_id);
    println!("Next steps:");
    println!("  cd {}", mod_id);
    if lang == TemplateLang::TypeScript {
        println!("  # Edit ts/init.ts (full autocomplete via ./lumen.d.ts)");
    } else {
        println!("  # Edit data/{}/lumen/init.luau", mod_id);
    }
    println!("  lumen check");
    println!("  lumen build");
    Ok(())
}

fn cmd_transpile(args: &[String]) -> Result<(), String> {
    let project_dir = resolve_project_dir(args.first().map(String::as_str))?;
    let manifest = checker::load_sunrise_manifest(&project_dir)?;
    if !transpiler::project_uses_typescript(&project_dir) {
        return Err(format!(
            "no TypeScript project found at '{}' (expected tsconfig.json and ts/)",
            project_dir.display()
        ));
    }
    let files = transpiler::transpile_project(&project_dir, &manifest.id)?;
    println!(
        "Transpiled TypeScript -> Luau ({} file{}):",
        files.len(),
        if files.len() == 1 { "" } else { "s" }
    );
    for f in files {
        println!("  {}", f);
    }
    Ok(())
}

fn run_check_flow(project_dir: &Path) -> Result<checker::CheckReport, String> {
    let manifest = checker::load_sunrise_manifest(project_dir)?;
    if transpiler::project_uses_typescript(project_dir) {
        let emitted = transpiler::transpile_project(project_dir, &manifest.id)?;
        println!(
            "Transpiled TypeScript -> Luau ({} file{})",
            emitted.len(),
            if emitted.len() == 1 { "" } else { "s" }
        );
    }
    let report = checker::check_project(project_dir);
    for w in &report.warnings {
        eprintln!("warning: {}", w);
    }
    for e in &report.errors {
        eprintln!("error: {}", e);
    }
    if !report.errors.is_empty() {
        return Err(format!(
            "check failed with {} error(s)",
            report.errors.len()
        ));
    }
    Ok(report)
}

fn cmd_check(args: &[String]) -> Result<(), String> {
    let project_dir = resolve_project_dir(args.first().map(String::as_str))?;
    let report = run_check_flow(&project_dir)?;
    println!(
        "{} ({}): OK — {} script(s), {} asset/data file(s), {} bytes total",
        report.mod_name,
        report.mod_id,
        report.script_count,
        report.asset_count,
        report.total_bytes
    );
    Ok(())
}

fn cmd_build(args: &[String]) -> Result<(), String> {
    let mut dir_arg: Option<String> = None;
    let mut out_arg: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" | "-o" => {
                i += 1;
                let val = args.get(i).ok_or("--out expects a file path")?;
                out_arg = Some(PathBuf::from(val));
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown option '{}' for `lumen build`", flag));
            }
            pos => {
                if dir_arg.is_some() {
                    return Err(format!("unexpected extra argument '{}'", pos));
                }
                dir_arg = Some(pos.to_string());
            }
        }
        i += 1;
    }

    let project_dir = resolve_project_dir(dir_arg.as_deref())?;
    let report = run_check_flow(&project_dir)?;
    let artifact = packer::build_smod(&project_dir, &report.mod_id, out_arg.as_deref())?;

    println!(
        "Built {} ({} entries, {} bytes)",
        artifact.output_path.display(),
        artifact.file_count,
        artifact.bytes
    );
    println!("SHA-256: {}", artifact.sha256);
    println!(
        "Run with Lumen installed in Sunrise: load {} alongside `lumen.smod` (or test live edits with `--dev-mod {}`)",
        artifact.output_path.display(),
        project_dir.display()
    );
    Ok(())
}

fn cmd_update_types(args: &[String]) -> Result<(), String> {
    let project_dir = resolve_project_dir(args.first().map(String::as_str))?;
    let dest = project_dir.join("lumen.d.ts");
    fs::write(&dest, templates::LUMEN_D_TS).map_err(|e| e.to_string())?;
    println!("Updated {}", dest.display());
    Ok(())
}

fn cmd_setup() -> Result<(), String> {
    let node_ver = transpiler::check_node_available()?;
    println!("Node.js: {}", node_ver);
    let cache = transpiler::cached_transpiler_dir()?;
    transpiler::install_cached_transpiler(&cache)?;
    println!("TypeScript-to-Luau transpiler ready at {}", cache.display());
    Ok(())
}

fn cmd_doctor() -> Result<(), String> {
    println!("lumen-sdk v{}", env!("CARGO_PKG_VERSION"));
    match transpiler::check_node_available() {
        Ok(v) => println!("  [ok] node: {}", v),
        Err(e) => println!("  [missing] node: {}", e),
    }
    match transpiler::ensure_transpiler_dir(false) {
        Ok(p) => println!("  [ok] transpiler (TypeScript + TSTL Luau): {}", p.display()),
        Err(e) => println!("  [info] transpiler: {}", e),
    }
    if let Ok(out) = Command::new("luau-analyze").arg("--version").output() {
        println!(
            "  [ok] luau-analyze: {}",
            String::from_utf8_lossy(&out.stdout).trim()
        );
    } else {
        println!("  [optional] luau-analyze: not installed (built-in Luau safety linter still active)");
    }
    if let Ok(out) = Command::new("cargo").args(["sunrise-mod", "--version"]).output()
        && out.status.success()
    {
        println!(
            "  [ok] cargo-sunrise-mod: {}",
            String::from_utf8_lossy(&out.stdout).trim()
        );
    } else {
        println!("  [optional] cargo-sunrise-mod: not installed (not required for Lumen content .smod builds)");
    }
    Ok(())
}

fn resolve_project_dir(arg: Option<&str>) -> Result<PathBuf, String> {
    let p = match arg {
        Some(raw) => PathBuf::from(raw),
        None => env::current_dir().map_err(|e| e.to_string())?,
    };
    fs::canonicalize(&p).map_err(|e| format!("invalid path '{}': {}", p.display(), e))
}

fn main() -> ExitCode {
    let raw: Vec<String> = env::args().skip(1).collect();
    if raw.is_empty() {
        print_help();
        return ExitCode::SUCCESS;
    }

    let cmd = raw[0].as_str();
    let rest = &raw[1..];
    let res = match cmd {
        "new" => cmd_new(rest),
        "transpile" => cmd_transpile(rest),
        "check" => cmd_check(rest),
        "build" => cmd_build(rest),
        "update-types" => cmd_update_types(rest),
        "setup" => cmd_setup(),
        "doctor" => cmd_doctor(),
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("lumen {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(format!("unknown subcommand '{}' (run `lumen --help`)", other)),
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {}", e);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_mod_ids_strictly() {
        assert!(templates::validate_mod_id("my_mod").is_ok());
        assert!(templates::validate_mod_id("tech2").is_ok());
        assert!(templates::validate_mod_id("lumen").is_err());
        assert!(templates::validate_mod_id("minecraft").is_err());
        assert!(templates::validate_mod_id("MyMod").is_err());
        assert!(templates::validate_mod_id("my-mod").is_err());
        assert!(templates::validate_mod_id("a").is_err());
    }

    #[test]
    fn scaffolds_luau_and_builds_valid_smod() {
        let base = env::temp_dir().join(format!("lumen_cli_luau_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let proj = base.join("demo_luau");

        templates::create_project(&proj, "demo_luau", "Demo Luau", "Tester", TemplateLang::Luau)
            .expect("create luau project");
        let report = checker::check_project(&proj);
        assert!(report.errors.is_empty(), "errors: {:?}", report.errors);

        let artifact = packer::build_smod(&proj, "demo_luau", None).expect("build smod");
        assert!(artifact.output_path.is_file());
        assert_eq!(artifact.sha256.len(), 64);

        let f = fs::File::open(&artifact.output_path).unwrap();
        let zip = zip::ZipArchive::new(f).unwrap();
        let names: Vec<String> = (0..zip.len())
            .map(|i| zip.name_for_index(i).unwrap().to_string())
            .collect();
        assert!(names.contains(&"sunrise-mod.toml".to_string()));
        assert!(names.contains(&"icon.png".to_string()));
        assert!(names.contains(&"data/demo_luau/lumen/mod.toml".to_string()));
        assert!(names.contains(&"data/demo_luau/lumen/init.luau".to_string()));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn checker_catches_spoofed_namespace_and_sandbox_violations() {
        let base = env::temp_dir().join(format!("lumen_cli_lint_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let proj = base.join("alpha_mod");

        templates::create_project(&proj, "alpha_mod", "Alpha", "Tester", TemplateLang::Luau)
            .unwrap();
        fs::write(
            proj.join("data/alpha_mod/lumen/init.luau"),
            "Lumen.registry.register_block({ id = \"lumen:hack\", template = \"minecraft:stone\" })\nos.execute(\"rm\")\n",
        )
        .unwrap();

        let report = checker::check_project(&proj);
        assert!(report.errors.iter().any(|e| e.contains("alpha_mod:*")));
        assert!(report.errors.iter().any(|e| e.contains("os.execute")));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn transpiles_typescript_project_and_builds_valid_smod() {
        let base = env::temp_dir().join(format!("lumen_cli_ts_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let proj = base.join("demo_ts");

        templates::create_project(
            &proj,
            "demo_ts",
            "Demo TypeScript",
            "Tester",
            TemplateLang::TypeScript,
        )
        .expect("create ts project");

        fs::write(
            proj.join("ts/init.ts"),
            "const ores = [\"iron\", \"gold\"].map((n) => `minecraft:${n}_ore`);\n\
             Lumen.registry.register_block({ id: \"demo_ts:furnace\", template: \"minecraft:stone\" });\n\
             console.log(JSON.stringify({ ores }));\n",
        )
        .unwrap();

        let emitted = transpiler::transpile_project(&proj, "demo_ts").expect("transpile ts");
        assert!(emitted.iter().any(|f| f.ends_with("init.luau")));
        assert!(proj.join("data/demo_ts/lumen/lualib_bundle.luau").is_file());

        let report = checker::check_project(&proj);
        assert!(report.errors.is_empty(), "errors: {:?}", report.errors);

        let artifact = packer::build_smod(&proj, "demo_ts", None).expect("build smod");
        let f = fs::File::open(&artifact.output_path).unwrap();
        let zip = zip::ZipArchive::new(f).unwrap();
        let names: Vec<String> = (0..zip.len())
            .map(|i| zip.name_for_index(i).unwrap().to_string())
            .collect();
        assert!(names.contains(&"data/demo_ts/lumen/init.luau".to_string()));
        assert!(names.contains(&"data/demo_ts/lumen/lualib_bundle.luau".to_string()));
        assert!(!names.iter().any(|n| n.starts_with("ts/")));

        let _ = fs::remove_dir_all(&base);
    }
}
