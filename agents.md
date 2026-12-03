# AI Agent Guide for Project Lumen (`agents.md`)

This document is written specifically for AI coding agents (Gemini, Claude, Codex, Cursor, etc.) working **either** on Project Lumen's native Rust host codebase **or** authoring Luau mods that run inside Lumen.

---

## 1. Non-Negotiable Rules & Constraints

1. **NEVER fork, edit, or patch `.sunrise/sdk/`.**
   - `.sunrise/sdk/` is Sunrise's upstream SDK checkout.
   - If you hit a Sunrise SDK bug, missing method, or API limitation, work around it cleanly in Lumen and document it in [`bug.md`](./bug.md) for the Sunrise maintainers (Sunny, Umut, Ari).
2. **100% Luau-Only In-Game Runtime (`.luau` / `.lua`).**
   - Raw JavaScript (`.js`, `.mjs`, `.cjs`), raw `.ts`, and `rquickjs` / `swc_ts_fast_strip` are **NOT** shipped in-game (threat model: children downloading random mods from a Mod Manager UI).
   - TypeScript support is strictly **offline** (compiling `ts/*.ts` → `data/<id>/lumen/*.luau` via the **`lumen` SDK CLI** in `sdk/` before packaging into `.smod`s).
   - Do **NOT** re-add `rquickjs`, SWC, WASM, Python, or plain JS runtimes.
3. **NEVER use `include_bytes!` or `include_str!` on non-`.rs` files under `src/`.**
   - `cargo sunrise-mod build` stages native mod sources into `.cache/sunrise-mod/work/.../stage-.../native-api/lumen/` and does **not** copy non-`.rs` files from `src/` (see `bug.md #5`).
   - Embed static binary assets directly as Rust byte slice constants (like `ERR_PNG_BYTES` in `src/assets.rs`).
4. **`served_by = "lumen"` / `serves_content = true` (`sunrise#4162`) IS ENABLED!**
   - `sunrise-mod.toml` pins `ba1f24e4ad41246b558230aa665539dc768b1287` with `serves_content = true` under `[native]`.
   - Keep both loaders working: `served_by = "lumen"` content `.smod` packages (`cx.mods()` + `cx.package_files`, scripts under `data/<pkg_id>/lumen/`) AND legacy `<instance_dir>/Lumen/` drop-in mods.
5. **Kid-Safe Sandbox Limiters Must Stay Intact:**
   - Every visual, audio, world, storage, config, and entity API **must** clamp inputs, reject `NaN`/`Infinity`, and enforce per-mod quotas (`storage`/`config` 1 MB & 256 keys, `audio` volume `0..=1` & 8 streams, `explode <= 16`, `particles <= 256`, `summon <= 16/tick`, `fake_player <= 16/mod`, HUD overlays `<= 32/mod`) plus `/lumen panic`.

---

## 2. Rust Codebase Architecture Map

```text
src/
  lib.rs            Sunrise Hooks impl, ServedPackage discovery (#4162), LoadedMod (Luau),
                    BlockPart, BlockEntityPart, ItemPart, MenuPart, /lumen panic kill-switch
  vm.rs             Sandboxed mlua Luau VM (64 MB cap, text-only, 5ms tick watchdog, .luau/.lua require)
  api.rs            Core + Tier 1 Luau bindings, CURRENT_HOST guard & summon/lightning tick quotas
  api_tier2.rs      Luau bindings for Tier 2 (delegates to tier2_ops.rs)
  tier2_ops.rs      Tier 2 host operation dispatcher (Fake Players, Entities, World, HUD, Fog, BossBars)
  api_tier3.rs      Luau bindings for Tier 3 (delegates to tier3_ops.rs)
  tier3_ops.rs      Tier 3 operation & multi-layer BlockSpec dispatcher (Worldgen, Net, Security, BlockSpec)
  events.rs         ModEvents (Luau listeners for engine hooks, commands, bus, net) + lua_to_json/json_to_lua
  scheduler.rs      ModScheduler (Luau on_tick + Lumen.spawn/sleep coroutines)
  interop.rs        Cross-mod Luau export/import registry (serde_json marshaling)
  registry.rs       BlockSpec (with BlockTextureLayer + tints), ItemSpec, EnchantmentSpec queues
  machine.rs        MachineSpec, MachineRole (energy/fluid/item roles), fallback inventory
  recipe.rs         Native Rust machine recipe processor & fuel burner
  layout.rs         Declarative Machine GUI -> Sunrise MenuScreenLayout + custom grid fallback
  network.rs        3-medium isolated cached hidden networks + visible wireless wormholes + TicketController
  energy.rs         Fallback EU storage
  fluid.rs          FluidsRegistrar specs & multi-tank fluid storage
  io.rs             Per-face side I/O configuration (marks networks dirty on change)
  redstone.rs       Per-position redstone & comparator signal overrides
  audio.rs          Pure-Rust WAV decoder/resampler, procedural horror/tech synth, pull-based AudioStream,
                    SoundRef local sounds, OpenAL muffling, play_sound interception & kid-safe caps
  atmosphere.rs     Fog, Camera Shake (ViewTransform), HUD overlays (<=32), Boss Bars, Rich TextStyle
  fake_player.rs    Carpet-style Fake Players (ServerHost::fake_player, physics, actions, 8 AI modes, <=16/mod)
  custom_entity.rs  GeneralTypesRegistrar entities, articulated 3D cube EntityRenderer, Dweller AI
  commands.rs       Custom slash command registry (Lumen.commands.register)
  worldgen.rs       Ores (with deferred cross-mod #stone expansion), Biomes, Regions, Modifiers,
                    Dimensions, 4 stateless Rust ChunkGenerators (void/flat/backrooms/islands), Schematics
  net.rs            Bidirectional Play custom payload channel `lumen:script_msg`
  consent.rs        Pure-Rust FIPS 180-4 SHA-256 canonical archive fingerprinting & `_trusted_servers.json`
  assets.rs         Client resource pack compiler (`resourcepacks/Lumen_Mods/`, multi-layer models & tints)
  datapack.rs       Server datapack compiler (`datapacks/Lumen_Data/` + `saves/*/datapacks/Lumen_Data/`)
  storage.rs        Quota-enforced per-mod JSON KV store (`config/Lumen/_storage/<mod_id>.json`, 1 MB cap)
  config.rs         Quota-enforced per-mod TOML config loader (1 MB cap)
  client_state.rs   Keybinds (ModKeyMappingRef), finite/clamped FOV stack & camera offsets
  manifest.rs       mod.toml parser & LUMEN_API_VERSION validation
  vfs.rs            Sandboxed dir/zip/.lumen/PackageFiles loader with traversal & 1/16/128 MB caps
  id.rs             Resource location validation & per-mod ThreadLocal NamespaceScopeGuard
sdk/
  Cargo.toml        Standalone `lumen-sdk` binary crate (`lumen` CLI — zero Sunrise toolchain required)
  src/              `main.rs`, `templates.rs` (omakase TS/Luau scaffolds), `checker.rs` (Luau & namespace linter),
                    `packer.rs` (flat `.smod` zip + SHA-256), `transpiler.rs` (TSTL driver runner)
  transpiler/       Node + TypeScriptToLua (`--luaTarget Luau`) compiler script (`transpile.mjs`)
```

### Critical Startup Hook Order in `src/lib.rs`
1. `Hooks::blocks` / `Hooks::items` / `Hooks::register` call `ensure_mods_registered(cx, inst)` once.
2. `ensure_mods_registered` discovers `served_by = "lumen"` content `.smod` packages (`cx.mods()` + `cx.package_files(id)`) AND drop-in `Lumen/` mods, runs every Luau entrypoint -> calls `worldgen::finalize_tag_ores()` -> compiles drop-in assets (`resourcepacks/Lumen_Mods/`) & datapacks (`datapacks/Lumen_Data/`).
3. `Hooks::blocks` drains `registry::take_blocks()` and submits via `event.register(block)`.
4. `Hooks::items` drains `registry::take_items()` and submits via `event.register(item)`.
5. `Hooks::register` registers keybinds, `TicketController`, fluids, 37 common `ParticleKey`s, custom entities (`GeneralTypesRegistrar` + `EntityPart`), `lumen:script_msg` payload, built-in `ChunkGenerator`s + dimensions + biome modifiers + biome regions, `LumenMenuPart`, `LumenItemPart`, and all machines (`block_entity_type`, `block_entity_part`, `block_container`, `block_energy`, `block_fluids`).
6. `Hooks::register_entity_renderers` & `Hooks::register_block_tint_sources` register client renderers and tints from `all_entities()` / `all_blocks()`.
7. `Hooks::server_started` sets `REGISTRATION_CLOSED = true` and loads `_networks.json` / `_trusted_servers.json`.

---

## 3. Hard-Won Sunrise SDK & Lumen Gotchas (DO NOT REINTRODUCE THESE!)

Every single item below was hit during real builds or in-game testing:

1. **NEVER attach `LumenMachinePart` with BOTH `reg.block_entity_part` AND `reg.block_part`!**
   - `BlockEntityPart` is a subtrait of `BlockPart`. Sunrise's `expand_block_entity_parts` automatically expands every `block_entity_part` onto its blocks as a `BlockPart`. Calling `reg.block_part` too causes a fatal startup error: `"mod_lumen::LumenMachinePart is attached to <id> twice, by lumen and lumen"`.
2. **NEVER overwrite an existing `Lumen.<subtable>` in `src/api.rs`!**
   - `ModScheduler::install` and `ModEvents::install` run **before** `api::install_all`, populating `Lumen.events`, `Lumen.commands.register`, and `Lumen.net.on_client/on_server`.
   - Always fetch-or-create existing subtables (`match lumen.get::<Value>(name) { Value::Table(t) => t, ... }`) rather than calling `lua.create_table()` and clobbering prior bindings.
3. **Sunrise `Block` validation rules (guarded in `Hooks::blocks`):**
   - `block.thickness` is **only** valid when `block.connects_to.is_some()`, and MUST be in **pixels (`2.0..=14.0`)**, never fractional blocks like `0.375`.
   - `block.connects_to` MUST be a block tag **without** a leading `#` (`"lumen:eu_connectable"`, not `"#lumen:eu_connectable"`).
   - `block.properties.sounds` MUST be a namespaced vanilla block ID (`"minecraft:stone"`, not `"stone"`).
4. **Sunrise `Hand` enum formats as `"main"` / `"off"` (NOT `"mainhand"`).**
   - `format!("{:?}", click.hand).to_ascii_lowercase()` yields `"main"` or `"off"`.
5. **Sunrise `ChunkGenerator` registration & `BlockKey` lookup:**
   - `reg.register_chunk_generator(name, gen)` takes `T: ChunkGenerator` directly (NOT `Arc<T>`).
   - `BlockMetadata` does NOT have `.block_key(&str)`. Pre-resolve all `BlockKey`s once in `Hooks::register` via `reg.block_key(id)` and store them in a lock-free/pre-resolved table for worker threads.
6. **Sunrise SDK `ba1f24e4ad` Refactors (`Event` & `Host` patterns):**
   - `BlockEntityPart::block_entity_tick` uses sequential `event.subject.with_view(...)` and `event.subject.host()`, `EntityPart::general_entity_tick` uses `event.subject`, and `MenuPart::menu_button` uses `event.block` + `event.context.pos: Option<[i32; 3]>`.
   - `LevelRef::visit_entities_in` replaces `LevelRef::entities_in`; `LevelRef::summon` replaces `host.summon`; `PlayerRef::with_inventory` replaces `inventory_slots`; `host.mod_key_mapping(owner, id)` returns `ModKeyMappingRef`.
   - `AudioClientHost::open_audio_stream` takes `Box<dyn AudioStream>` (pull-based worker).
   - `Hooks::render_view_transform` (`ViewTransform`) & `Hooks::camera_position` (`CameraPosition`) replace `camera_shake` & `camera_pose`.
   - `PlayerRef::name(host)` returns `Option<&str>` (clone to `String` before borrowing `host` mutably!).
   - `Host::particle_key` does not exist at runtime (`bug.md #7`); resolve particle keys at registration time in `atmosphere::register_common_particles`.
7. **Always sort `ModArchive.files` before hashing!**
   - `ModArchive.files` is a `HashMap<String, Vec<u8>>` with randomized iteration order. Always sort by key before computing SHA-256 fingerprints (`consent::fingerprint_archive`).
8. **Watch the 5 ms per-tick script watchdog!**
   - In Luau mods, never loop `Lumen.world.get_block` dozens of times per tick (48 FFI calls in one tick trips the 5 ms watchdog!). Use single native Rust calls like `Lumen.world.raycast(...)`, `Lumen.world.find_blocks(...)`, or `Lumen.world.get_light(...).can_see_sky`, and throttle periodic tick work (`if tick % 5 == 0`).

---

## 4. Guide for AI Agents Authoring Lumen Mods

When asked to write a Lumen mod:

1. **Use the `lumen` SDK CLI (`sdk/`) workflow (`served_by = "lumen"`):**
   - For **TypeScript** (full static checking via `lumen.d.ts` + auto-transpiled offline to Luau):
     ```bash
     lumen new my_mod
     # Edit my_mod/ts/init.ts (IMPORTANT: TS source lives in ts/, NOT src/, so Sunrise --dev-mod doesn't confuse it with Rust!)
     lumen check && lumen build
     ```
   - For **direct Luau** (zero Node.js dependency):
     ```bash
     lumen new my_mod --luau
     # Edit my_mod/data/my_mod/lumen/init.luau
     lumen check && lumen build
     ```
2. **Respect Namespace Isolation Strictly:**
   - For `served_by = "lumen"` packages (`lumen new <id>`), **every** declared block, item, fluid, entity, machine, layout, recipe, ore, biome, and dimension **MUST** use `<id>:<name>` (e.g. `my_mod:crusher`). Registering under `lumen:*` or another mod's namespace is rejected both offline by `lumen check` and in-game by `id::NamespaceScopeGuard`.
   - For legacy `<instance_dir>/Lumen/<id>/` drop-in folders only, use `lumen:<id>/<name>` with a `[mod]` `mod.toml`.
3. **TypeScript Rules for `TypeScriptToLua` (`Luau` target):**
   - Keep `"lib": ["ESNext"]` in `tsconfig.json` (never include `"DOM"`, whose `window.print()` collides with Luau `print`).
   - All `Lumen.*`, `JSON.*`, and `console.*` interfaces in [`lumen.d.ts`](./lumen.d.ts) carry `/** @noSelf */`, so TS emits dot calls (`Lumen.registry.register_block(...)`, `JSON.stringify(...)`) cleanly instead of Lua colon `:` self-calls.
   - Standard TS `Array.map`/`filter`, `Map`/`Set`, `class`, `try/catch`, `JSON.stringify`/`parse`, `console.log`/`print`, and `import` across `ts/*.ts` modules are supported (TSTL emits `lualib_bundle.luau` automatically when needed, and Lumen's `require("lualib_bundle")` + `JSON` + `console` execute cleanly inside `LumenVm`). If calling a hand-written `.luau` module via `require("my_luau_mod")`, type its functions with `(this: void, ...)` (or `/** @noSelf */` on an interface) so TS emits `.` dot calls instead of `:` self calls.
4. **Always include a valid `mod.toml` with a `[mod]` table header inside `data/<id>/lumen/` (created automatically by `lumen new`):**
   ```toml
   [mod]
   id = "my_mod"
   name = "My Mod"
   version = "0.1.0"
   entry = "init.luau"    # or "init.lua" — NEVER .ts or .js inside data/!
   exports = ["my_api"]   # required if calling Lumen.interop.export("my_api", ...)
   ```
5. **Always use lazy `Lumen.interop.import(...)`** inside event/command/tick handlers — never at top-level file scope — because mods load in filesystem/package order.
6. **Prefer multi-layer / tinted vanilla textures when you don't ship custom PNGs:**
   - Setting `texture: "minecraft:block/blast_furnace_front", tint: "#44ccff"` or `base_texture: "minecraft:block/stone", overlay_texture: "my_mod:block/ore"` makes blocks look distinct immediately and automatically match any user resource pack.
   - For ores that should spawn on vanilla stones **and** other mods' `#stone` blocks, use `Lumen.worldgen.add_ore({ id, overlay_texture, target_tag: "#stone", ... })`.
7. **Use `EU/t` for tech mods** (`eu_per_tick`, `generate_eu_per_tick`, `max_eu_in`, `max_eu_out`). Keep energy, fluid, and item conduits on separate `role` / `fluid_role` / `item_role` declarations with distinct `connects_to` tags (no `#`) and `template: "minecraft:chorus_plant"`, `thickness: 6`.
8. **Pre-flight verify before delivering a mod:**
   - Always run `lumen check` (and `lumen build`) — never deliver `.ts` files inside `data/` or unverified `lumen:` IDs inside a `served_by = "lumen"` mod.
   - Remember restart vs. hot-reload: logic/recipes/layouts/events/commands/AI hot-reload with `/lumen reload`; new blocks, items, fluids, entities, dimensions, or keybinds require a full game restart.

---

## 5. Build, Test & In-Game Verification Commands

- **Run all Rust unit & integration tests (fast, ~3–5s incremental):**
  ```bash
  cd /home/redacted/Projects/Lumen && cargo test
  cd /home/redacted/Projects/Lumen/sdk && cargo test
  ```
- **Build the native Sunrise `.smod` archive (NixOS / Linux):**
  ```bash
  nix-shell -p gcc udev alsa-lib --run 'NIX_ENFORCE_PURITY=0 cargo sunrise-mod build'
  ```
  Output artifact: `./target/sunrise-mod/lumen.smod`
- **Install into local Sunrise game directory:**
  ```bash
  cp ./target/sunrise-mod/lumen.smod ~/.local/share/sunrise/game/sunrise-native-mods/lumen.smod
  ```
- **Live mod drop-in directory:** `~/.local/share/sunrise/game/Lumen/`
- **Compiled packs (auto-managed by Lumen):**
  - Client assets: `~/.local/share/sunrise/game/resourcepacks/Lumen_Mods/`
  - Server data: `~/.local/share/sunrise/game/datapacks/Lumen_Data/` (and mirrored into `saves/*/datapacks/Lumen_Data/`)
- **Live game log for debugging startup/runtime errors:**
  - `~/.local/share/sunrise/game/logs/latest.log`
