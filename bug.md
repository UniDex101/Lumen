# Sunrise SDK Bugs & API Gaps Found During Lumen Development

This file tracks upstream Sunrise Mod SDK limitations and friction discovered while implementing Lumen's Tier 1 (Tech Mods) and asset/datapack pipelines. Lumen does **not** fork or patch `.sunrise/sdk/`; instead we work around these where possible and record them here for Sunny / Umut / Ari.

---

## 1. `AddPackFindersEvent` Cannot Mount External or In-Memory Resource / Data Packs *(SOLVED for content `.smod`s via `sunrise#4162`)*
- **Status:** **Resolved for `.smod` packages (`sunrise#4162` / `#4209`, landed in SDK `ba1f24e4ad`+).** Content mods declaring `served_by = "lumen"` get native `assets/`, `data/`, and true per-mod namespaces (`my_mod:<id>`), and Lumen reads `data/<mod_id>/lumen/` via `RegistrationContext::package_files(id)`. The `resourcepacks/Lumen_Mods/` + `datapacks/Lumen_Data/` fallback remains in place only for loose drop-in folders under `<instance_dir>/Lumen/`.
- **Area:** `Hooks::add_pack_finders` / `PackRegistration` (`sunrise-mod-vocab/src/client/pack_finders.rs`)
- **Behavior:** `PackRegistration.location` is strictly scoped to a subdirectory inside the declaring `.smod`'s own package (`mod/<location>`). Attempting to reference an external directory (such as `<instance_dir>/Lumen/<mod>/assets`) or supply generated/in-memory bytes returns `PackFinderError::InvalidPath` / `MissingPackage`.
- **Impact:** Meta-loaders and dynamic content mods (like Lumen, KubeJS-style loaders, or procedural texture/datapack generators) cannot auto-mount generated client assets (`PackType::ClientResources`) or server data (`PackType::ServerData` — recipes, tags, loot tables) seamlessly.
- **Current Lumen Workaround:**
  - Client assets are compiled on startup and `/lumen reload` into `<instance_dir>/resourcepacks/Lumen_Mods/` (requires a one-time user toggle in Resource Packs).
  - Server data packs (recipes, tags, loot tables) are compiled into `<instance_dir>/datapacks/Lumen_Data/` and mirrored into existing `saves/*/datapacks/Lumen_Data/`.
- **Suggested Upstream API:** Allow `PackFinders::add_pack_finders` to register either a `Path`-backed external pack or an in-memory `HashMap<String, Vec<u8>>` virtual pack (equivalent to NeoForge's `PathPackResources` / `InMemoryResourcePack`), supporting `always_active = true` and `hidden = true`.

---

## 2. No Custom Creative Mode Tab Registration API
- **Area:** `Hooks::build_creative_mode_tab_contents` (`sunrise-mod-vocab/src/item/creative_tabs.rs`)
- **Behavior:** Mods can inject items into existing vanilla Creative Mode tabs via `BuildCreativeModeTabContentsEvent` (`CreativeTabEdit::insert`), but there is no `CreativeModeTabsRegistrar` to declare a brand-new custom Creative tab (e.g., `"Lumen"` or per-sub-mod tabs like `"Mekanism"` / `"GregTech"`).
- **Impact:** Large tech mods with dozens or hundreds of blocks/items must share vanilla tabs (`minecraft:functional_blocks`, `minecraft:ingredients`) instead of having dedicated category tabs.
- **Current Lumen Workaround:** Lumen injects all registered Luau blocks into `minecraft:functional_blocks` and standalone items into `minecraft:ingredients` with `CreativeTabVisibility::Both` (so they also appear in Creative Search).

---

## 3. `BlockEntityTickEvent` Does Not Supply the Block Entity's Dimension
- **Area:** `BlockEntityPart::block_entity_tick` (`BlockEntityTickEvent` in `sunrise-mod-vocab`, updated in SDK `ba1f24e4ad`)
- **Behavior:** `BlockEntityTickEvent` exposes `kind` and `subject: BlockEntityScope` (`subject.with_view(|v| v.level())`), rather than carrying a direct `dimension` string field on the event itself (while `block_entity_load_additional` receives `LevelHost`).
- **Current Lumen Workaround:** `block_changed` supplies `event.dimension` and registers power/fluid/item nodes under the true dimension; `block_entity_tick` uses `DEFAULT_DIM` when registering lazy fallback nodes if a chunk loaded without a prior `block_changed`.

---

## 4. `BreakBlockEvent` Does Not Supply Dimension or Player
- **Area:** `Hooks::break_block` (`BreakBlockEvent` in `sunrise-mod-vocab`)
- **Behavior:** `BreakBlockEvent` provides `pos: [i32; 3]`, `state: BlockState`, `exp_to_drop`, and `cancelled`, without a `dimension` or `player` field.
- **Impact:** Scripts listening to `Lumen.events.on_block_break` cannot inspect which player broke the block or which dimension it occurred in directly from the event.
- **Current Lumen Workaround:** Lumen defaults `event.dimension` to `"minecraft:overworld"` on `on_block_break` (while `on_block_changed` reports the exact dimension from `BlockChangedEvent::dimension`).

---

## 5. `cargo sunrise-mod build` Staging Does Not Copy Non-`.rs` Files Referenced by `include_bytes!`
- **Area:** `cargo sunrise-mod build` prebuilt staging (`stage-<hash>/native-api/<mod>`)
- **Behavior:** When `cargo sunrise-mod build` stages a mod crate into its build directory, non-`.rs` files under `src/` (e.g. `src/assets/err.png` referenced via `include_bytes!("assets/err.png")`) are not copied into the staged tree, causing `rustc` to fail with `No such file or directory (os error 2)`.
- **Current Lumen Workaround:** Embedded the 172-byte fallback PNG directly as a `const ERR_PNG_BYTES: &[u8]` byte literal in `src/assets.rs`.
- **Suggested Upstream Fix:** Copy non-`.rs` files inside `src/` (or symlink the crate's `src/` tree) when staging native mods for `cargo sunrise-mod build`.

---

## 6. Runtime Note (FIXED in Lumen): Duplicate Part Attachment on Game Startup
- **Status:** **Fixed.**
- **Symptom:** Launching Sunrise with the built `Lumen.smod` reported `"everything is attached twice"` (~20 lines of duplicate attachment errors).
- **Root Cause:** Sunrise's `expand_block_entity_parts` (`sunrise-mod-api/src/parts/block_entities.rs`) automatically expands every `BlockEntityPart` onto its blocks as a `BlockPart`. Calling both `reg.block_entity_part(&kind, LumenMachinePart)` AND `reg.block_part(block, LumenMachinePart)` in `src/lib.rs` attached `LumenMachinePart` twice to every machine block!
- **Fix Applied:** Removed the redundant `reg.block_part(block, LumenMachinePart)` call in `Hooks::register` (`LumenMachinePart`'s `BlockPart` hooks `block_signal` and `analog_output` remain active via `reg.block_entity_part`) and added a `HashSet` deduplication guard on `reg.item_part`.

---

## 7. No Runtime `Host::particle_key(&self, id: &str)` Lookup (Unlike `Host::effect_key`)
- **Area:** `sunrise-mod-vocab/src/client/particle_keys.rs` vs `src/host/keys.rs`
- **Behavior:** `Host::effect_key(&self, id: &str)` exists for runtime lookup of status effects, and `Registrar::particle_key(&mut self, id: &str)` exists at registration time, but `particle_keys::particle_key` is `pub(crate)` and not exposed on `Host`.
- **Current Lumen Workaround:** Lumen pre-resolves a curated set of 37 common vanilla particles during `Hooks::register` (`atmosphere::register_common_particles`) for `Lumen.world.spawn_particles`.
- **Suggested Upstream API:** Expose `Host::particle_key(&self, id: &str) -> Option<ParticleKey>` alongside `Host::effect_key`.

---

## 8. `MenuScreen` / `MenusRegistrar::register_menu_screen` (SDK `ba1f24e4ad`) Only Targets Custom Menu Types
- **Area:** `MenusRegistrar::register_menu_screen` (`sunrise-mod-vocab/src/parts/menus.rs`)
- **Behavior:** In SDK `ba1f24e4ad`, `MenuPart::screen`/`screen_draw`/`screen_click`/`screen_tooltip` were replaced by `MenusRegistrar::register_menu_screen(menu, factory)`. Built-in stock menus that already have a vanilla screen (`minecraft:generic_3x3`, `generic_9x3`, `generic_9x6`) refuse screen factory replacement ("To customize a stock layout (such as a hopper), declare a distinct mod menu type with the same slots and open it from your block").
- **Resolution in Lumen:** Lumen declares custom container menu types `data/lumen/sunrise/menu/machine_1.json` .. `machine_54.json` (`slots: 1..=54, data_slots: 4`) and attaches both `LumenMenuPart` and `build_lumen_menu_screen` via `reg.register_menu_screen` (matching each machine's exact `slots` count, with a centered grid fallback when `Lumen.layout.declare` is omitted).
