use std::fs;
use std::path::Path;

pub const LUMEN_D_TS: &str = include_str!("../../lumen.d.ts");
pub const TRANSPILER_PACKAGE_JSON: &str = include_str!("../transpiler/package.json");
pub const TRANSPILER_MJS: &str = include_str!("../transpiler/transpile.mjs");

/// Valid blank 64x64 transparent RGBA PNG (`icon.png` default placeholder).
pub const BLANK_ICON_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
    0x52, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x40, 0x08, 0x06, 0x00, 0x00, 0x00, 0xAA,
    0x69, 0x71, 0xDE, 0x00, 0x00, 0x00, 0x27, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0xED, 0xC1,
    0x01, 0x0D, 0x00, 0x00, 0x00, 0xC2, 0xA0, 0xF7, 0x4F, 0x6D, 0x0E, 0x37, 0xA0, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x77,
    0x03, 0x40, 0x40, 0x00, 0x01, 0xAF, 0x7A, 0x0E, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateLang {
    TypeScript,
    Luau,
}

pub fn validate_mod_id(id: &str) -> Result<(), String> {
    if id.len() < 2 || id.len() > 64 {
        return Err(format!("mod id '{}' must be 2..=64 characters", id));
    }
    let first = id.chars().next().unwrap_or('_');
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err(format!(
            "mod id '{}' must start with lowercase letter or digit (a-z, 0-9)",
            id
        ));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(format!(
            "mod id '{}' may only contain lowercase a-z, 0-9, and _ (underscores)",
            id
        ));
    }
    if matches!(id, "minecraft" | "sunrise" | "neoforge" | "lumen") {
        return Err(format!("mod id '{}' is reserved", id));
    }
    Ok(())
}

pub fn title_case_id(id: &str) -> String {
    id.split(['_', '-'])
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn create_project(
    target_dir: &Path,
    mod_id: &str,
    mod_name: &str,
    author: &str,
    lang: TemplateLang,
) -> Result<(), String> {
    validate_mod_id(mod_id)?;
    if target_dir.exists() && fs::read_dir(target_dir).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!(
            "directory '{}' already exists and is not empty",
            target_dir.display()
        ));
    }

    let lumen_dir = target_dir.join("data").join(mod_id).join("lumen");
    let assets_tex = target_dir.join("assets").join(mod_id).join("textures");
    fs::create_dir_all(&lumen_dir).map_err(|e| e.to_string())?;
    for sub in ["block", "item", "gui"] {
        let dir = assets_tex.join(sub);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        fs::write(dir.join(".gitkeep"), "").map_err(|e| e.to_string())?;
    }

    let sunrise_toml = format!(
        "id = \"{mod_id}\"\n\
         name = \"{mod_name}\"\n\
         version = \"0.1.0\"\n\
         description = \"A Lumen content mod for Sunrise\"\n\
         authors = [\"{author}\"]\n\
         license = \"MPL-2.0\"\n\
         api = \"0.2\"\n\
         side = \"both\"\n\
         served_by = \"lumen\"\n"
    );
    fs::write(target_dir.join("sunrise-mod.toml"), sunrise_toml).map_err(|e| e.to_string())?;
    fs::write(target_dir.join("icon.png"), BLANK_ICON_PNG).map_err(|e| e.to_string())?;

    let page_toml = format!(
        "# Before releasing, write a summary (>= 25 chars) and description (>= 125 chars),\n\
         # and attach at least one screenshot under page/.\n\
         summary = \"{mod_name} — built with Lumen SDK for Sunrise\"\n\
         description = \"\"\"\n\
         {mod_name} is a sandboxed Sunrise content mod powered by Project Lumen.\n\
         Customize blocks, items, machines, GUIs, events, and commands in TypeScript or Luau.\n\
         \"\"\"\n\
         # categories = [\"utility\"]\n\
         # [[screenshots]]\n\
         # path = \"page/screenshot.png\"\n\
         # caption = \"In-game preview\"\n"
    );
    fs::write(target_dir.join("page.toml"), page_toml).map_err(|e| e.to_string())?;

    fs::write(
        target_dir.join(".gitignore"),
        "target/\nnode_modules/\n*.smod\n",
    )
    .map_err(|e| e.to_string())?;

    let mod_toml = format!(
        "[mod]\n\
         id = \"{mod_id}\"\n\
         name = \"{mod_name}\"\n\
         version = \"0.1.0\"\n\
         entry = \"init.luau\"\n\
         authors = [\"{author}\"]\n\
         description = \"A Lumen content mod for Sunrise\"\n"
    );
    fs::write(lumen_dir.join("mod.toml"), mod_toml).map_err(|e| e.to_string())?;

    match lang {
        TemplateLang::TypeScript => {
            let ts_dir = target_dir.join("ts");
            fs::create_dir_all(&ts_dir).map_err(|e| e.to_string())?;

            let tsconfig = format!(
                "{{\n  \"compilerOptions\": {{\n    \"target\": \"ESNext\",\n    \"lib\": [\"ESNext\"],\n    \"strict\": true,\n    \"rootDir\": \"./ts\",\n    \"outDir\": \"./data/{mod_id}/lumen\"\n  }},\n  \"tstl\": {{\n    \"luaTarget\": \"Luau\",\n    \"extension\": \".luau\",\n    \"luaLibImport\": \"require-minimal\",\n    \"noImplicitGlobalVariables\": true,\n    \"noImplicitSelf\": true,\n    \"noHeader\": true\n  }},\n  \"include\": [\"lumen.d.ts\", \"ts/**/*.ts\"]\n}}\n"
            );
            fs::write(target_dir.join("tsconfig.json"), tsconfig).map_err(|e| e.to_string())?;
            fs::write(target_dir.join("lumen.d.ts"), LUMEN_D_TS).map_err(|e| e.to_string())?;

            let starter_ts = format!(
                "// {mod_name} (TypeScript -> compiled offline to Luau by `lumen build`)\n\
                 // Namespace rule: every block, item, fluid, entity, or machine MUST use `{mod_id}:*`.\n\n\
                 const BLOCK_ID = \"{mod_id}:starter_block\";\n\n\
                 Lumen.registry.register_block({{\n\
                 \x20\x20id: BLOCK_ID,\n\
                 \x20\x20display_name: \"{mod_name} Block\",\n\
                 \x20\x20template: \"minecraft:stone\",\n\
                 \x20\x20hardness: 2.0,\n\
                 \x20\x20resistance: 6.0,\n\
                 \x20\x20requires_tool: true,\n\
                 \x20\x20texture: \"minecraft:block/iron_block\",\n\
                 \x20\x20tint: \"#44ccff\",\n\
                 }});\n\n\
                 Lumen.commands.register(\"{mod_id}\", (player, args) => {{\n\
                 \x20\x20const sub = args[0] ?? \"ping\";\n\
                 \x20\x20Lumen.player.tell(player, `[{mod_name}] hello ${{player}}! (${{sub}})`);\n\
                 }});\n\n\
                 print(\"{mod_name} ready!\");\n"
            );
            fs::write(ts_dir.join("init.ts"), starter_ts).map_err(|e| e.to_string())?;
        }
        TemplateLang::Luau => {
            let starter_luau = format!(
                "-- {mod_name} (Direct Luau mod for Sunrise via Lumen)\n\
                 -- Namespace rule: every block, item, fluid, entity, or machine MUST use `{mod_id}:*`.\n\n\
                 local BLOCK_ID = \"{mod_id}:starter_block\"\n\n\
                 Lumen.registry.register_block({{\n\
                 \x20\x20\x20\x20id = BLOCK_ID,\n\
                 \x20\x20\x20\x20display_name = \"{mod_name} Block\",\n\
                 \x20\x20\x20\x20template = \"minecraft:stone\",\n\
                 \x20\x20\x20\x20hardness = 2.0,\n\
                 \x20\x20\x20\x20resistance = 6.0,\n\
                 \x20\x20\x20\x20requires_tool = true,\n\
                 \x20\x20\x20\x20texture = \"minecraft:block/iron_block\",\n\
                 \x20\x20\x20\x20tint = \"#44ccff\",\n\
                 }})\n\n\
                 Lumen.commands.register(\"{mod_id}\", function(player, args)\n\
                 \x20\x20\x20\x20local sub = args[1] or \"ping\"\n\
                 \x20\x20\x20\x20Lumen.player.tell(player, \"[{mod_name}] hello \" .. player .. \"! (\" .. sub .. \")\")\n\
                 end)\n\n\
                 print(\"{mod_name} ready!\")\n"
            );
            fs::write(lumen_dir.join("init.luau"), starter_luau).map_err(|e| e.to_string())?;
        }
    }

    let mod_agents_md = format!(
        "# AI Agent Instructions for `{mod_id}`\n\n\
         This is a Sunrise content mod powered by **Project Lumen** (`served_by = \"lumen\"`).\n\n\
         ## Rules\n\
         1. **Namespace ownership:** Every registered ID (`register_block`, `register_item`, `machine.declare`, `layout.declare`, `register_fluid`, `register_entity`, `worldgen.*`) MUST start with `{mod_id}:` (for example `{mod_id}:crusher`).\n\
         2. **Runtime language:** Sunrise loads `.luau`/`.lua` files under `data/{mod_id}/lumen/` (`entry = \"init.luau\"`). NEVER place raw `.ts` or `.js` files inside `data/`.\n\
         3. **TypeScript workflow (if `ts/` exists):** Edit TypeScript in `ts/` against `./lumen.d.ts`, then run `lumen check` (transpiles `ts/*.ts` -> `data/{mod_id}/lumen/*.luau` + type-checks + lints) and `lumen build` (outputs `target/lumen/{mod_id}.smod`).\n\
         4. **Kid-safe sandbox caps:** No `os`, `io`, `debug`, `loadstring`; audio volume `0..=1`, particle count `<= 256`, explosion radius `<= 16`, storage/config `<= 1 MB`, 5 ms per-tick script budget.\n"
    );
    fs::write(target_dir.join("agents.md"), mod_agents_md).map_err(|e| e.to_string())?;

    Ok(())
}
