# Project Lumen — Complete Modding & API Documentation

> **Project Lumen** is a native Rust Sunrise / Horizon mod (`lumen.smod`) that embeds an isolated, Roblox-style sandboxed **Luau** (`mlua`) runtime on top of the Sunrise Mod SDK (`serves_content = true`). Mod authors ship **Luau** (`.luau` / `.lua`) scripts directly **or** author in **TypeScript** against `lumen.d.ts` and compile offline to `.luau` using the **`lumen` SDK CLI (`sdk/`)** (zero JS/C runtime in-game!) without touching Rust or `cargo`, while Rust executes cached 3-medium logistics networks, custom machine GUIs, PCM audio synthesis/streaming, articulated 3D entity renderers, custom chunk generators, networking, persistence, and strict kid-safe limiters.

Every feature below starts with a **Summary** (the one-line quick reference) followed by **How It Works & Full Reference** (exact parameters, defaults, limits, internal Rust/Sunrise mechanics, and Luau examples).

---

## Table of Contents

1. [Architecture, Lifecycle & Sandbox](#1-architecture-lifecycle--sandbox)
2. [Mod Packaging, `mod.toml` & Asset / Datapack Compilers](#2-mod-packaging-modtoml--asset--datapack-compilers)
3. [Built-In `/lumen` Commands](#3-built-in-lumen-commands)
4. [Global Functions, Coroutines & Runtime Info](#4-global-functions-coroutines--runtime-info)
5. [Chat & Rich Styled Text (`Lumen.chat`)](#5-chat--rich-styled-text-lumenchat)
6. [Events, Engine Hooks & Cross-Mod Event Bus (`Lumen.events`)](#6-events-engine-hooks--cross-mod-event-bus-lumenevents)
7. [Cross-Language Interop (`Lumen.interop`)](#7-cross-language-interop-lumeninterop)
8. [Content Registry & Multi-Layer Tinted Blocks (`Lumen.registry`)](#8-content-registry--multi-layer-tinted-blocks-lumenregistry)
9. [Machines, Declarative Recipes & Custom GUIs (`Lumen.machine`, `Lumen.layout`)](#9-machines-declarative-recipes--custom-guis-lumenmachine-lumenlayout)
10. [Energy (`EU/t`), Fluids, Side I/O, Redstone & 3-Medium Cached + Wireless Networks](#10-energy-eut-fluids-side-io-redstone--3-medium-cached--wireless-networks)
11. [Vanilla Recipes, Tags & Block Loot (`Lumen.recipes`, `Lumen.tags`, `Lumen.loot`)](#11-vanilla-recipes-tags--block-loot-lumenrecipes-lumentags-lumenloot)
12. [Persistent Storage & Configuration (`Lumen.storage`, `Lumen.config`)](#12-persistent-storage--configuration-lumenstorage-lumenconfig)
13. [World Queries & Manipulation (`Lumen.world`)](#13-world-queries--manipulation-lumenworld)
14. [Player Control & Line-of-Sight (`Lumen.player`)](#14-player-control--line-of-sight-lumenplayer)
15. [Entity Control (`Lumen.entity`)](#15-entity-control-lumenentity)
16. [Custom Slash Commands (`Lumen.commands`)](#16-custom-slash-commands-lumencommands)
17. [Carpet-Style Fake Players (`Lumen.fake_player`)](#17-carpet-style-fake-players-lumenfake_player)
18. [Audio Engine (`Lumen.audio`)](#18-audio-engine-lumenaudio)
19. [Camera, Input, Atmosphere, HUD & Boss Bars (`Lumen.camera`, `Lumen.input`, `Lumen.atmosphere`, `Lumen.hud`, `Lumen.boss_bar`)](#19-camera-input-atmosphere-hud--boss-bars)
20. [Worldgen, Cross-Mod `#stone` Tag Ores, Biomes, Dimensions & Schematics (`Lumen.worldgen`)](#20-worldgen-cross-mod-stone-tag-ores-biomes-dimensions--schematics-lumenworldgen)
21. [Client ↔ Server Custom Networking (`Lumen.net`)](#21-client--server-custom-networking-lumennet)
22. [Security, SHA-256 Fingerprinting & Server Consent (`Lumen.security`)](#22-security-sha-256-fingerprinting--server-consent-lumensecurity)

---

## 1. Architecture, Lifecycle & Sandbox

### Mod Lifecycle (Startup Registration vs. Runtime vs. Hot-Reload)

**Summary:** Lumen executes each mod twice across its lifecycle: once during Sunrise's startup registration phase to collect static content (blocks, items, fluids, entities, worldgen), and again inside a live VM when a world opens (and on `/lumen reload`).

**How It Works & Full Reference:**
1. **Startup Registration Phase (`Hooks::blocks`, `Hooks::items`, `Hooks::register`):**
   - On game launch, Lumen discovers BOTH:
     - Sunrise content `.smod` packages declaring `served_by = "lumen"` (`sunrise#4162` / `#4209`) via `cx.mods()` + `cx.package_files(pkg.id())` (scripts under `data/<mod_id>/lumen/`). Their `assets/` and `data/` are loaded natively by Sunrise under `<mod_id>:<name>` without duplicating into `Lumen_Mods` / `Lumen_Data`.
     - Drop-in mods in `<instance_dir>/Lumen/` (unzipped folders, `.zip`/`.lumen` archives, or single `.luau`/`.lua` files).
   - Every valid mod is loaded into a temporary registration Luau VM (`load_archive_for_registration`) and its entrypoint runs with no live `ServerHost`.
   - Calls to `Lumen.registry.*`, `Lumen.machine.declare`, `Lumen.layout.declare`, `Lumen.recipes.*`, `Lumen.tags.*`, `Lumen.loot.*`, and `Lumen.worldgen.*` enqueue immutable declarations into Rust registries.
   - After **all** mods finish registering, Lumen runs `worldgen::finalize_tag_ores()` (expanding cross-mod `#stone` tag ores), compiles `resourcepacks/Lumen_Mods/` and `datapacks/Lumen_Data/` for drop-in mods, and hands all blocks, items, fluids, block entities, tint sources, entity renderers, chunk generators, dimensions, biome modifiers, biome regions, and network payloads to Sunrise.
2. **Registration Freeze (`Hooks::server_started`):**
   - Once the integrated or dedicated server starts, `REGISTRATION_CLOSED` flips to `true`.
   - Re-declaring an **already-registered** block/item/fluid/entity/machine ID during runtime startup or `/lumen reload` is a safe no-op.
   - Declaring a **brand-new** block/item/fluid/entity ID after startup fails with `called after registration closed` — adding new static registries always requires a game restart.
3. **Live Runtime Phase (`Hooks::player_logged_in` & `/lumen reload`):**
   - Each mod receives its own isolated Luau (`LumenVm`) instance stored in `LOADED_MODS`.
   - All runtime hooks (`on_tick`, `on_interact`, `on_block_changed`, `on_chat`, `on_command`, `on_client`, `on_server`, `Lumen.interop`) run inside `api::with_host(host, ...)`, exposing live Sunrise `ServerHost` access safely on the server thread.
   - **`/lumen reload`** tears down all live VMs, clears interop exports, audio rules/streams, HUD/fog state, and fake players, re-reads every `served_by = "lumen"` package (including `--dev-mod` unzipped folders!) and `Lumen/` folder from disk, re-syncs drop-in packs, and boots fresh VMs without restarting the game.

### Luau-Only Sandbox & Kid-Safe Resource Limiters

**Summary:** Every mod runs in an isolated 64 MB Luau sandbox (`.luau` / `.lua` only) with zero OS/filesystem/network escape, a strict 5 ms CPU watchdog, `/lumen panic`, and hard Rust resource limiters designed so a child downloading random mods safely cannot crash, deafen, flash-lock, or disk-fill their PC.

**How It Works & Full Reference:**
- **Luau-Only Runtime (`.luau` / `.lua`):**
  - Powered by Roblox's battle-tested **Luau** (`mlua`) with `lua.sandbox(true)` and **text-only** chunk compilation (`ChunkMode::Text`, rejecting untrusted precompiled bytecode).
  - Whitelisted standard libraries only: `math`, `table`, `string`, `utf8`, `coroutine`, `bit32`, `buffer`.
  - Explicitly absent (`nil`): `os`, `io`, `package`, `debug`, `ffi`, `loadfile`, `dofile`.
  - Raw `.js`, `.mjs`, `.cjs`, and uncompiled `.ts` entrypoints or `require()` targets are **hard-rejected** in-game with an error directing developers to transpile `.ts` → `.luau` offline using the **`lumen` SDK CLI (`sdk/`)**. (TypeScript ambient types live in `lumen.d.ts` for IDE autocomplete + offline CLI builds.)
  - Hard VM limits: **64 MB** memory cap, **10,000 ms** load-time execution budget, **5 ms** per-tick / per-event / per-interop wall-clock interrupt watchdog.
- **Kid-Safe Host Resource Limiters:**
  - **VFS / Archives / Folders (`src/vfs.rs`):** Enforced uniformly on `.zip`, `.lumen`, unzipped folders, and `PackageFiles`: **1 MB** per `.lua`/`.luau` file, **16 MB** per asset file, **128 MB** total mod size, path-traversal (`..` / leading `/`) rejection.
  - **Disk Quotas (`src/storage.rs`, `src/config.rs`):** Max **1 MB** serialized file size and **256** keys per mod; max **64 KB** value size and **256 byte** key name in `Lumen.storage`.
  - **Audio Safety (`src/audio.rs`):** Volume strictly clamped `0.0..=1.0`, pitch clamped `0.25..=4.0`, max **8** active PCM/WAV/synth streams and **16** active local `SoundRef`s per mod, synth duration capped at **30,000 ms**, `push_pcm` chunk capped at **48,000** samples, OpenAL muffling capped at **600 ticks**, NaN/Inf rejected.
  - **Camera & HUD Safety (`src/atmosphere.rs`, `src/client_state.rs`):** All non-finite floats (`NaN` / `Infinity`) rejected; FOV multiplier clamped **`0.2..=2.5`**; camera offset clamped **`±16.0` blocks**; camera shake intensity clamped **`0.0..=2.0`**, duration capped at **200 ticks**, max **8** active shakes per mod; max **32** HUD overlays per mod; fog distances clamped `0.0..=1024.0`.
  - **World, Entities, Fake Players & Chat (`src/tier2_ops.rs`, `src/api.rs`, `src/fake_player.rs`, `src/lib.rs`):** `explode` radius clamped **`0.0..=16.0`**; `spawn_particles` count clamped **`1..=256`**; `fake_player.spawn` capped at **16 per mod** / **32 global**; `entity.summon` throttled to **16 per tick per mod**; `strike_lightning` throttled to **8 per tick per mod**; chat queue capped at **512 chars/line** and **32 lines per tick/hook per mod**.
- **Fault Isolation & Panic Button:** If any listener errors, panics, or exceeds 5 ms, Lumen disables only that specific callback cleanly. If a mod spams nuisance audio, overlays, or entities anyway, **`/lumen panic`** *(alias `/lumen stop`)* immediately kills all running Luau VMs, stops all audio, clears all overlays/fog/camera effects, and despawns all fake players.

---

## 2. Mod Packaging, Lumen SDK CLI, `mod.toml`, `served_by = "lumen"` & Compilers

### Offline Lumen SDK CLI & TypeScript-to-Luau Transpiler (`sdk/`)

**Summary:** The standalone `lumen` CLI scaffolds omakase `served_by = "lumen"` mods (`lumen new`), transpiles TypeScript to Luau via `TypeScriptToLua` (`--luaTarget Luau`), validates manifests/namespace isolation/sandbox rules (`lumen check`), and packs flat `.smod` zips (`lumen build`) with zero Rust toolchain required.

**How It Works & Full Reference:**
- **Install / Bootstrap:**
  - Build once with `cargo install --path sdk` (or invoke `./sdk/target/release/lumen`).
  - TypeScript → Luau transpilation requires `Node.js`; `lumen setup` (or the first TypeScript `lumen check`/`build`) ensures `typescript` + `typescript-to-lua` are ready in the cached transpiler (`~/.local/share/lumen-sdk/transpiler/` or `sdk/transpiler/`). Pure `--luau` projects need zero Node.js.
- **Commands:**
  - `lumen new <id> [--luau|--ts] [--name <Name>] [--author <Author>]` — Creates `<id>/` containing `sunrise-mod.toml` (`served_by = "lumen"`, `license = "MPL-2.0"`, `api = "0.2"`, `side = "both"`), blank 64×64 transparent `icon.png`, `page.toml`, `data/<id>/lumen/mod.toml`, `assets/<id>/textures/{block,item,gui}/`, `agents.md`, and either `ts/init.ts` + `tsconfig.json` + `lumen.d.ts` (default TypeScript) or `data/<id>/lumen/init.luau` (`--luau`).
  - `lumen transpile [path]` — Compiles `ts/**/*.ts` → `data/<id>/lumen/**/*.luau` with `luaTarget = "Luau"`, `extension = ".luau"`, `luaLibImport = "require-minimal"` (emitting `lualib_bundle.luau` when Array/Map/Class/try-catch helpers are needed), `noImplicitGlobalVariables = true`, and `noImplicitSelf = true`. Useful alongside `--dev-mod <path>` + `/lumen reload` for rapid live iteration.
  - `lumen check [path]` — Transpiles TS (if `ts/` + `tsconfig.json` exist), validates `sunrise-mod.toml` & `data/<id>/lumen/mod.toml`, rejects un-transpiled `.ts`/`.js` inside `data/`, verifies `1 MB / 16 MB / 128 MB` size caps, parses JSON under `data/<id>/`, enforces `<id>:*` namespace ownership in ID literals, catches accidental `:` colon calls or blocked sandbox globals (`os.`, `io.`, `debug.`, `loadstring`, `dofile`, `getfenv`, `setfenv`), and runs optional `luau-analyze` if installed.
  - `lumen build [path] [--out <file.smod>]` — Runs `lumen check` then packs a flat zip archive containing `sunrise-mod.toml`, `icon.png`, `data/`, and `assets/` into `target/lumen/<id>.smod` and prints its SHA-256 hash. Developer sources (`ts/`, `tsconfig.json`, `lumen.d.ts`, `node_modules/`, `target/`) are never packed inside the `.smod`.
  - `lumen update-types [path]` — Syncs the latest embedded `lumen.d.ts` into the mod folder.
  - `lumen doctor` — Reports `node`, transpiler cache, optional `luau-analyze`, and optional `cargo sunrise-mod` status.
- **Why `ts/` Instead of `src/`:** Sunrise assumes a `src/` directory at a package root belongs to a native Rust crate. Placing TypeScript sources under `ts/` keeps your project directory directly compatible with `sunrise --dev-mod` and `cargo sunrise-mod check`.
- **Per-Mod Namespace Isolation (`src/id.rs`):** Every `served_by = "lumen"` package may ONLY declare content IDs in its own `<pkg_id>:*` namespace (enforced during both registration and runtime loading by `id::NamespaceScopeGuard`, and checked offline by `lumen check`). Drop-in `<instance_dir>/Lumen/` mods remain scoped to `lumen:*`.

### Mod Folder, Content `.smod` & Archive Formats

**Summary:** Ship either a native Sunrise content `.smod` declaring `served_by = "lumen"` (`sunrise#4162`) OR drop a folder, `.zip`, `.lumen`, or standalone `.luau`/`.lua` file into `<instance_dir>/Lumen/`.

**How It Works & Full Reference:**
- **Content `.smod` Packages (`served_by = "lumen"`, Recommended):**
  - Lumen declares `serves_content = true` in `sunrise-mod.toml`. Any no-Rust content `.smod` can set `served_by = "lumen"` in its own `sunrise-mod.toml`.
  - Sunrise loads the package's `assets/<mod_id>/...` and `data/<mod_id>/...` natively (giving it its own `<mod_id>:<name>` namespace!), and Lumen reads scripts from `data/<mod_id>/lumen/` (`main.luau`, `init.luau`, `main.lua`, `init.lua`, optional `mod.toml`, helper modules, `.wav` clips).
- **Drop-In `<instance_dir>/Lumen/` Formats:**
  - **Directories:** `<instance_dir>/Lumen/my_mod/` (recursively loaded with the exact same `1 MB / 16 MB / 128 MB` caps as zips).
  - **Archives:** `.zip` or `.lumen` (zip-format) files, checked for zip-slip (`..` or leading `/`) and size caps.
  - **Single-file scripts:** `<instance_dir>/Lumen/my_script.luau` or `my_script.lua` (capped at **1 MB**).
- **Resource Location Rule (`src/id.rs`):** Every registered ID (`block`, `item`, `fluid`, `entity`, `recipe`, `biome`, `dimension`, etc.) must be `namespace:path` with **exactly one colon** and lowercase characters `a-z 0-9 / . _ -` in the path.

### `mod.toml` Manifest Reference

**Summary:** Declares a mod's ID, entrypoint (`init.luau` or `init.lua`), API version, interop exports/imports, and client keybinds.

**How It Works & Full Reference:**
```toml
[mod]
id = "my_tech_mod"               # Required: unique lowercase identifier (used for storage, config, interop, keybinds)
name = "My Tech Mod"             # Required: human-readable display name
version = "0.1.0"                # Optional (default "0.1.0")
main = "init.luau"               # Optional (alias: `entry`, default "init.lua"); must end in .luau or .lua
lumen_api = "0.1.0"              # Optional (default "0.1.0"); must match Lumen's LUMEN_API_VERSION
authors = ["You"]                # Optional metadata
license = "MIT"                  # Optional metadata
description = "Does cool stuff"  # Optional metadata
repository = "https://..."       # Optional metadata
depends = []                     # Optional metadata
optional_depends = []            # Optional metadata
exports = ["power_api"]          # Required allowlist for `Lumen.interop.export("power_api", ...)`
imports = [
  { mod = "other_mod", api = "some_api", optional = true }
]

[[keybinds]]
id = "toggle_hud"                # Registered in Sunrise Controls as `lumen:<mod_id>_<id>`
label = "Toggle Tech HUD"        # Display label in Controls menu
key = "h"                        # Shorthand "h" auto-normalizes to "key.keyboard.h"
```
- `[[keybinds]]` is read during `Hooks::register` and registered via Sunrise's `KeyRegistration` under category `"<mod.name> (Lumen)"`, making keybinds rebindable in Sunrise's standard Controls menu.

### Automatic Client Asset Compiler (`resourcepacks/Lumen_Mods/`)

**Summary:** Merges every mod's textures, models, blockstates, `sounds.json`, `.ogg` files, and `en_us.json` into `<instance_dir>/resourcepacks/Lumen_Mods/`, auto-generating missing models/items/lang and embedding a fallback texture.

**How It Works & Full Reference:**
- **Path Normalization:** Supports **both** full vanilla layout (`assets/lumen/textures/block/<mod_id>/foo.png`) and shorthand mod-relative layouts (`assets/textures/block/foo.png`, `textures/block/foo.png`, or `textures/foo.png`), automatically mapping shorthand paths into `assets/lumen/<category>/<mod_id>/...`.
- **Auto-Generation for Every Registered Block & Item:**
  - If `assets/<ns>/blockstates/<path>.json` is missing, generates a default variant pointing to `<ns>:block/<path>`.
  - If `assets/<ns>/models/block/<path>.json` is missing, generates:
    - Multi-element `"render_type": "minecraft:cutout"` model with per-layer `"tintindex"` if `layers` is defined.
    - Slim centered cuboid (`thickness` pixels wide) or tinted cube if `thickness`, `tint`, `tint_source`, or `render_type` is defined.
    - Standard `minecraft:block/cube_all` otherwise, falling back to the embedded magenta-black `lumen:block/err` texture if no PNG exists.
  - Generates item models (`models/item/<path>.json`) and Sunrise 26.3 item definitions (`items/<path>.json`, including `"tints"` arrays so tinted blocks render with their exact tint in inventories and hands!).
  - Merges `lang/en_us.json` across all mods and inserts fallback `block.<ns>.<dot_path>` / `item.<ns>.<dot_path>` entries from `display_name`.
  - Merges `sounds.json` across all mods and automatically creates sound event entries for any `.ogg` file dropped under `assets/<ns>/sounds/...` (`sounds/horror/step.ogg` -> event `<ns>:horror.step`).
- **Activating In-Game:** Enable **`Lumen_Mods`** once in **Options → Resource Packs** (and press `F3+T` after `/lumen reload` if you edited textures).

### Automatic Server Data Pack Compiler (`datapacks/Lumen_Data/`)

**Summary:** Merges every mod's `data/` tree plus all scripted recipes, tags, loot tables, and worldgen JSONs into `<instance_dir>/datapacks/Lumen_Data/` and mirrors it into every existing world save.

**How It Works & Full Reference:**
- Copies mod-bundled `data/<ns>/...` files, merging overlapping `data/<ns>/tags/<kind>/<path>.json` arrays instead of overwriting them.
- Emits JSON files for all `Lumen.recipes.*`, `Lumen.tags.*`, `Lumen.loot.*`, and `Lumen.worldgen.*` (`configured_feature`, `placed_feature`, `biome`) declarations.
- Writes `<instance_dir>/datapacks/Lumen_Data/` **and** copies it into every `<instance_dir>/saves/<world>/datapacks/Lumen_Data/` folder containing a `level.dat` (cleaned safely via a `.lumen_data_managed` marker so uninstalled mods leave no stale files).

---

## 3. Built-In `/lumen` Commands

**Summary:** Built-in chat commands for hot-reloading scripts, inspecting loaded mods, viewing SHA-256 mod fingerprints, and managing server trust.

**How It Works & Full Reference:**
- `/lumen reload` *(alias `/lumen r`)* — Tears down all live Luau VMs, clears interop exports, audio streams/rules, HUD/fog/camera overrides, and fake players, re-reads all `served_by = "lumen"` packages and `Lumen/` mods from disk, re-syncs drop-in packs, and boots fresh VMs on the next server tick.
- `/lumen panic` *(alias `/lumen stop`)* — **Emergency kill-switch!** Immediately stops and unloads all Luau VMs, stops all active audio streams/rules/muffling, clears all HUD overlays, hidden layers, fog, camera shake, FOV, and camera offsets, and despawns all fake players until `/lumen reload` is run.
- `/lumen list` *(alias `/lumen ls`)* — Lists every currently loaded mod (`[luau]`).
- `/lumen fingerprint [mod_id]` *(alias `/lumen fp`)* — Prints the canonical SHA-256 fingerprint, file count, and byte size for one mod or a 12-char summary for all loaded mods.
- `/lumen trust [server_id]` — Lists all servers in `_trusted_servers.json` or approves a pending server-pushed mod bundle.
- `/lumen revoke <server_id>` — Revokes and removes a server from the persistent trust store.
- `/lumen help` — Prints the command summary to the executing player.

---

## 4. Global Functions, Coroutines & Runtime Info

### `print(...args)`

**Summary:** Formats all arguments and sends them to game chat (and stdout).

**How It Works & Full Reference:**
- **Luau:** Lumen wraps the standard `print(...)` function during VM setup (`install_print_redirect`). It converts every argument via `tostring()`, joins them with two spaces (`"  "`), pushes up to **32 lines per tick** (max **512 characters** per message) onto the mod's `chat_queue` via `Lumen.chat.echo(line)`, and calls the original stdout `print`. At the end of each server tick / hook invocation, `flush_all_chat` drains every mod's `chat_queue` and broadcasts each line to all players via `host.messages().broadcast(Text::literal(msg))`.

```lua
-- Luau
print("Generator online:", 4000, "EU")
```

### `require(module_name)`

**Summary:** Loads and caches another `.luau` or `.lua` module from inside the same mod's archive/folder.

**How It Works & Full Reference:**
- Strictly sandboxed to the calling mod's own `ModArchive` VFS (cannot escape via `..` or leading `/`, and cannot read other mods' files).
- Strips leading `./` and trailing `.luau`/`.lua`, converts dots to slashes, tries `<path>.luau` then `<path>.lua` (`require("lib.math_util")` -> `lib/math_util.luau` or `.lua`), compiles text-only, evaluates, and caches the return value in a hidden Lua registry table `__lumen_loaded` (caching `true` if the module returned `nil`).
- Rejects `.ts` / `.js` / `.mjs` / `.cjs` targets with a message to transpile TypeScript to Luau offline using the Lumen SDK CLI.

### `JSON` and `console` Compatibility Shims (`JSON.stringify`, `JSON.parse`, `console.log`)

**Summary:** Lightweight global `JSON` and `console` tables (`src/api.rs`) let TypeScript-transpiled (`ESNext`) mods and scripts serialize JSON safely and log via Lumen's `print` pipeline.

**How It Works & Full Reference:**
- `JSON.stringify(value) -> string` — Converts any Luau value via `lua_to_json` (max nesting depth **16**) to compact JSON, capped at **64 KB** output.
- `JSON.parse(text) -> value` — Parses JSON (capped at **64 KB** input) cleanly back into Luau tables/primitives via `json_to_lua`.
- `console.log / info / warn / error(...args)` — Forwards dynamically to Lumen's redirected `print(...)` function (capped at **32 lines/tick**, **512 chars/line**), while `lumen.d.ts` marks both `JSON` and `console` with `/** @noSelf */` so TS never passes an implicit `self`.

### `Lumen.is_singleplayer()`

**Summary:** Returns `true` in singleplayer / integrated server mode and `false` on dedicated multiplayer servers.

**How It Works & Full Reference:**
- Reads `IS_DEDICATED`, which is set from `ServerStartedEvent::dedicated` during `Hooks::server_started`.
- Automation-restricted APIs (`Lumen.commands.run`, `Lumen.player.select_slot`, `Lumen.player.push`) check this flag and throw an error on dedicated servers to prevent client automation abuse in multiplayer.

### `Lumen.spawn(fn)` and `Lumen.sleep(ticks)` *(Luau Coroutines)*

**Summary:** Runs a Luau function as a tick-scheduled coroutine that can pause for `N` game ticks without blocking the server.

**How It Works & Full Reference:**
- `Lumen.spawn(fn)` creates a Lua `Thread` (`lua.create_thread(fn)`), stores its `RegistryKey` in `ModScheduler`, and resumes it on every server tick (20 TPS) inside the mod's 5 ms per-tick budget.
- `Lumen.sleep(ticks)` yields `math.floor(math.max(1, ticks))` via `coroutine.yield`. The scheduler decrements `wait_ticks` each server tick and resumes the coroutine automatically once due.
- Coroutines calling `Lumen.spawn` inside themselves are safe (the scheduler swaps the queue out before resuming to prevent mutex deadlocks). Any runtime error terminates only that coroutine and logs `[Lumen coroutine error]`.

```lua
Lumen.spawn(function()
    print("Countdown: 3")
    Lumen.sleep(20) -- 1 second (20 ticks)
    print("Countdown: 2")
    Lumen.sleep(20)
    print("Go!")
end)
```

---

## 5. Chat & Rich Styled Text (`Lumen.chat`)

### `Lumen.chat.echo(message)` / `Lumen.chat.send(message)`

**Summary:** Queues a plain-text message to broadcast to game chat.

**How It Works & Full Reference:**
- Appends `message` to the mod's `chat_queue`. Messages are flushed in FIFO order via `host.messages().broadcast(Text::literal(msg))` immediately after every server tick, event hook, item interaction, or command handler completes. `send` is an exact alias for `echo`.

### `Lumen.chat.send_styled(text, style?, player?)`

**Summary:** Sends a formatted chat message with hex/named colors, bold, italic, underline, strikethrough, or obfuscated (`§k`) glitch text to one player or everyone.

**How It Works & Full Reference:**
- Builds a native Sunrise `mod_api::Text` using `mod_api::text::TextStyle`.
- `style` fields:
  - `color`: hex string `"#RRGGBB"` (e.g. `"#ff2244"`) or named vanilla color (`"red"`, `"dark_red"`, `"gold"`, `"yellow"`, `"green"`, `"dark_green"`, `"aqua"`, `"dark_aqua"`, `"blue"`, `"dark_blue"`, `"light_purple"`, `"dark_purple"`, `"white"`, `"gray"`, `"dark_gray"`, `"black"`).
  - `bold`, `italic`, `underlined`, `strikethrough`, `obfuscated` (booleans — `obfuscated: true` renders vanilla's constantly scrambling `§k` horror text!).
- If `player` is omitted or `null`/`nil`, broadcasts to all online players; otherwise sends privately via `PlayerRef::tell`. Returns `bool`.

### `Lumen.chat.broadcast_styled(parts, player?)`

**Summary:** Sends a single chat line composed of multiple independently styled text spans.

**How It Works & Full Reference:**
- `parts` is an array of `{ text, color?, bold?, italic?, underlined?, strikethrough?, obfuscated? }`.
- Rust concatenates each styled span into one compound `Text` component via `Text::append`, then sends it to `player` (or broadcasts to all players if `null`/`nil`). Returns `bool`.

```lua
Lumen.chat.broadcast_styled({
  { text = "[ALERT] ", color = "#ff2222", bold = true },
  { text = "SIGNAL LOST ", color = "#cccccc" },
  { text = "0xDEAD", color = "#880000", obfuscated = true },
})
```

---

## 6. Events, Engine Hooks & Cross-Mod Event Bus (`Lumen.events`)

> **Shared Behavior:** All engine hooks run under a **5 ms** execution budget per invocation. Cancellable hooks receive an event object with `event.cancel()` (or returning `false` in Luau also cancels). Throwing an error disables only that listener.

### `Lumen.events.on_tick(fn(dt))`

**Summary:** Runs a callback every server tick (20 times per second, `dt = 0.05`).

**How It Works & Full Reference:**
- Invoked at the end of every `Hooks::server_tick` (`ServerTickPhase::ServerTickEnd`) after cached logistics networks and fake players tick.
- `dt` is `0.05` seconds. Every tick callback shares the mod's **5 ms** per-tick watchdog — avoid scanning huge block volumes in Lua/TS loops; prefer `Lumen.world.raycast`, `Lumen.world.find_blocks`, or throttling heavy logic with `if tick % 10 == 0`.

### `Lumen.events.on_block_break(fn(event))` *(Cancellable)*

**Summary:** Fires when a block is about to be broken; call `event.cancel()` to prevent breaking.

**How It Works & Full Reference:**
- Backed by Sunrise's `Hooks::break_block`.
- Event fields: `{ x, y, z, block, dimension, cancelled, cancel() }`.
- `block` is the base block ID stripped of `[state=...]`. Calling `event.cancel()` sets `BreakBlockEvent::cancelled = true` and returns `Flow::Cancel`.
- *Note:* Sunrise's `BreakBlockEvent` does not currently include the dimension (`bug.md #4`), so `dimension` defaults to `"minecraft:overworld"`.

### `Lumen.events.on_block_changed(fn(event))` / `on_block_place(fn(event))`

**Summary:** Fires whenever any block state changes in any dimension (placing, breaking, pistons, redstone, world edits).

**How It Works & Full Reference:**
- Backed by Sunrise's `Hooks::block_changed`. `on_block_place` is an alias for `on_block_changed`.
- Event fields: `{ x, y, z, old_block, new_block, block, dimension }` (`block` mirrors `new_block`).
- Automatically runs **after** Lumen updates its 3-medium cached logistics networks for `(dimension, x, y, z)`.
- *Note:* Fires directly from `LevelHost` (not `ServerHost`), so live `ServerHost` mutations should be deferred to `on_tick` if needed.

### `Lumen.events.on_interact(fn(event))` / `on_right_click(fn(event))` *(Cancellable)*

**Summary:** Fires on the server when a player right-clicks a block.

**How It Works & Full Reference:**
- Backed by Sunrise's `Hooks::right_click_block` (server side only). `on_right_click` is an alias.
- Event fields: `{ x, y, z, block, player, hand, face, dimension, cancelled, cancel() }`.
- `hand` is `"main"` or `"off"`; `face` is `"up" | "down" | "north" | "south" | "east" | "west"`.
- Calling `event.cancel()` stops vanilla block interaction (e.g. prevents opening a GUI or placing a block).

### `Lumen.events.on_chat(fn(event))` *(Cancellable)*

**Summary:** Fires when a player sends a chat message; call `event.cancel()` to suppress it.

**How It Works & Full Reference:**
- Backed by Sunrise's `Hooks::server_chat`.
- Event fields: `{ sender, username, message, cancelled, cancel() }`.
- Cancelling returns `Flow::Cancel`, ideal for custom chat channels, ARG triggers, or replacing player messages with distorted horror text.

### `Lumen.events.on_player_join(fn(event))`

**Summary:** Fires when a player joins the server.

**How It Works & Full Reference:**
- Backed by Sunrise's `Hooks::player_logged_in`.
- Event fields: `{ name, uuid }` (`uuid` is a 32-char lowercase hex string).

### `Lumen.events.on_item_use(fn(event))` & `on_item_use_on(fn(event))` *(Cancellable)*

**Summary:** Fires when a player right-clicks in the air (`on_item_use`) or on a block (`on_item_use_on`) while holding a Lumen-registered standalone item (such as a Wrench or Configurator).

**How It Works & Full Reference:**
- Backed by `LumenItemPart` (`ItemPart::use_item` and `ItemPart::use_on`), automatically attached to every standalone item registered via `Lumen.registry.register_item`.
- `on_item_use` fields: `{ item, player, hand, cancelled, cancel() }`.
- `on_item_use_on` fields: `{ item, x, y, z, face, player, hand, cancelled, cancel() }`.
- Cancelling (or returning `false`) returns `Some(InteractionResult::Success)` to Sunrise, consuming the click and playing the arm swing.

### `Lumen.events.on(event_name, fn(payload))` & `Lumen.events.emit(event_name, payload?)`

**Summary:** Publishes and subscribes to arbitrary cross-mod JSON events across isolated Luau VMs.

**How It Works & Full Reference:**
- `emit` deep-converts the payload into an immutable `serde_json::Value` (max nesting depth **16**) and enqueues it onto a global bus (capped at **2,048** queued events per tick).
- On the next `server_tick`, every queued event is delivered to every subscribed mod. Each listener receives a **fresh deserialized copy** so mutating `payload` in Mod A can never leak into Mod B.
- **Built-In Engine Bus Events:**
  - `"lumen:menu_button"` — emitted when a player clicks a custom button in a `Lumen.layout.declare` machine GUI: `{ block, x, y, z, button }`.
  - `"lumen:craft_complete"` — emitted when a declarative machine finishes crafting a recipe: `{ machine, x, y, z, item, count }`.

---

## 7. Cross-Language Interop (`Lumen.interop`)

### `Lumen.interop.export(api_name, api_object)`

**Summary:** Exposes a table of functions from your mod so other Luau mods can call them synchronously.

**How It Works & Full Reference:**
- Security check: `api_name` **must** be listed in your `mod.toml`'s `[mod] exports = [...]` array; otherwise `export()` fails with an authorization error.
- Records all function names in Rust's global `INTEROP_REGISTRY` bound to a `Weak` handle of your VM.

### `Lumen.interop.import(mod_id, api_name)`

**Summary:** Returns a frozen proxy object for calling another mod's exported API, or `nil`/`null` if that mod isn't loaded.

**How It Works & Full Reference:**
- Every method call on the returned proxy deep-serializes all arguments through `serde_json::Value`, invokes the target VM under a **5 ms** watchdog, and deep-serializes the return value back into the caller's VM. No Lua tables, JS objects, or closures ever cross VM boundaries.
- **Important Best Practice:** Mods load in arbitrary filesystem order! Always call `Lumen.interop.import(...)` **lazily** inside an event, command, or tick helper (not at top-level startup), so load order never causes a `nil`/`null` import.

### `Lumen.interop.list_exports()`

**Summary:** Returns an array of `{ mod_id, api, methods }` describing every currently registered cross-mod export.

**How It Works & Full Reference:**
- Queries Rust's `INTEROP_REGISTRY` and returns a snapshot list of all active exports and their callable method names.

---

## 8. Content Registry & Multi-Layer Tinted Blocks (`Lumen.registry`)

> All `Lumen.registry.*` calls must run during startup registration (calling them again with the **same** ID during runtime/hot-reload is a safe no-op; calling with a **new** ID after registration closes returns an error).

### `Lumen.registry.register_block(spec)`

**Summary:** Registers a custom Sunrise block (and optional block item), supporting vanilla templates, slim connecting cables/pipes, multi-layer cutout overlay textures, RGB/biome tinting, and inline tags.

**How It Works & Full Reference:**
- Queues a `BlockSpec` handed to Sunrise in `Hooks::blocks`, auto-injected into the **`minecraft:functional_blocks`** Creative tab (if `item !== false`), compiled into `resourcepacks/Lumen_Mods/`, and wired into `Hooks::register_block_tint_sources` if tinted.
- **All `spec` fields:**
  - `id` *(required)*: resource location (`"lumen:my_mod/generator"`).
  - `display_name` *(alias `name`)*: localized `en_us.json` name.
  - `template` *(default `"minecraft:stone"`)*: vanilla block behavior template (e.g. `"minecraft:furnace"`, `"minecraft:chorus_plant"` for connecting pipes/cables, `"minecraft:daylight_detector"`, `"minecraft:glass"`, `"minecraft:iron_block"`).
  - `hardness`, `resistance` *(numbers)*, `light` *(0..=15)*, `requires_tool`, `occludes`, `replaceable`, `item` *(default `true`, creates block item)*.
  - `sounds`: vanilla block ID whose sound group to borrow (e.g. `"minecraft:stone"`, `"minecraft:metal"` — bare names like `"stone"` are auto-prefixed with `"minecraft:"`).
  - `connects_to`: block tag **without `#`** for `minecraft:chorus_plant` connecting pipes/cables (e.g. `"lumen:eu_connectable"`; any leading `#` is automatically stripped by Lumen).
  - `thickness`: pixel width (`2.0..=14.0`, e.g. `6`) for connecting pipes/cables (requires `connects_to`; fractional block values `0..=1` like `0.375` are auto-scaled `× 16` and clamped to `2..=14`).
  - **Single-layer & Multi-layer Textures + Tinting:**
    - `texture`: single texture ref (e.g. `"minecraft:block/stone"`, `"minecraft:stone"`, or `"lumen:block/my_mod/tex"`).
    - `base_texture` + `overlay_texture` (+ optional `base_tint`, `overlay_tint`, `base_tint_source`, `overlay_tint_source`): 2-layer cutout shorthand. Layer 0 (`base_texture`) pulls live from whatever resource pack the user has equipped!
    - `layers`: array of strings or `{ texture, tint?, tint_source? }` objects for 2+ arbitrary stacked layers. Each tinted layer receives `"tintindex": i` in the generated block model and a matching `TintLayer` in `Hooks::register_block_tint_sources` + 26.3 item `"tints"`.
    - `tint`: constant 24-bit RGB (`"#ff0000"` or `0xFF0000`, converted to ARGB `0xFF_RRGGBB` via `VanillaTint::Constant`).
    - `tint_source`: vanilla dynamic tint (`"grass"`, `"grass_block"`, `"foliage"`, `"dry_foliage"`, `"water"`, `"redstone"`, `"stem"`).
    - `render_type`: `"cutout"`, `"translucent"`, `"solid"` (auto-defaults to `"minecraft:cutout"` when `layers.length > 1`).
  - `tags`: string or string array of block tags to register immediately (e.g. `["#lumen:stone", "#minecraft:mineable/pickaxe"]`).

```lua
Lumen.registry.register_block({
  id = "lumen:my_mod/emerald_deepslate",
  display_name = "Emerald-Vein Deepslate",
  template = "minecraft:deepslate",
  hardness = 4.5,
  requires_tool = true,
  base_texture = "minecraft:block/deepslate",         -- Adapts to user resource packs!
  overlay_texture = "lumen:block/my_mod/ore_overlay", -- Transparent PNG overlay
  overlay_tint = "#00ff88",
  tags = { "#minecraft:mineable/pickaxe" },
})
```

### `Lumen.registry.register_item(spec)`

**Summary:** Registers a standalone item (like a Wrench, Ingot, or Battery) with `on_item_use` / `on_item_use_on` hooks and Creative tab placement.

**How It Works & Full Reference:**
- Handed to Sunrise in `Hooks::items`, automatically attached to `LumenItemPart` in `Hooks::register`, injected into the **`minecraft:ingredients`** Creative tab, and given an auto-generated `minecraft:item/generated` model + 26.3 item definition.
- `spec`: `{ id, display_name?, template? (default "minecraft:paper"), max_stack? (1..=99, default 64) }`.

### `Lumen.registry.register_fluid(spec)`

**Summary:** Registers either a tank-only industrial fluid (steam, gas, acid) or a placeable flowing in-world fluid with an automatic bucket item.

**How It Works & Full Reference:**
- Backed by Sunrise's `FluidsRegistrar::declare_fluid` (`world = false`) or `declare_world_fluid` (`world = true`).
- `spec`: `{ id, display_name?, world? (default false), bucket? (default = world), tick_delay? (default 5), drop_off? (1..=7, default 1), slope_find_distance? (1..=4, default 4), source_conversion? (default false) }`.

### `Lumen.registry.register_enchantment(spec)`

**Summary:** Queues a custom enchantment declaration (`id`, `max_level` 1..=10, `display_name`).

**How It Works & Full Reference:**
- Validates resource location and `max_level` (1..=10) and queues an `EnchantmentSpec` in `registry.rs` for future enchantment hooks.

### `Lumen.registry.register_entity(spec)`

**Summary:** Registers a custom Sunrise entity / horror Dweller with an articulated 3D cube `EntityRenderer` and server-side Rust AI.

**How It Works & Full Reference:**
- Declares a real Sunrise general entity via `GeneralTypesRegistrar::declare_general_entity`, attaches `LumenEntityPart` (`EntityPart::general_entity_tick`) for native Rust AI, and registers `LumenEntityRenderer` in `Hooks::register_entity_renderers`!
- **Renderer Presets & Custom Rigs:**
  - `preset: "humanoid"` (classic 1.8m Steve proportions) or `"tall_dweller"` (unsettling 3.0m elongated Cave Dweller silhouette with glowing eyes!).
  - `cubes`: optional custom array of articulated cuboids `{ from: [x,y,z], to: [x,y,z], pivot?, texture?, tint?, part?: "body"|"head"|"left_arm"|"right_arm"|"left_leg"|"right_leg"|"glow", emissive?: boolean }` animated automatically by head pitch/yaw and walk limb swing!
- **Server-Side AI Modes (`ai`):** `"idle"`, `"stalk"`, `"freeze_on_sight"` (stops dead when any player looks directly at it!), or `"chase"` (pursues and deals `damage` on contact).
- Other fields: `id`, `display_name`, `texture`, `tint`, `eye_color`, `width`, `height`, `scale`, `speed`, `damage`, `pickable`, `summonable`, `save`, `tracking_chunks`.
- Summon anytime via `Lumen.entity.summon("lumen:my_mod/void_dweller", x, y, z)`.

---

## 9. Machines, Declarative Recipes & Custom GUIs (`Lumen.machine`, `Lumen.layout`)

### `Lumen.machine.declare(spec)`

**Summary:** Turns a registered block into a persistent Sunrise Block Entity with item slots, `EU/t` energy buffer, fluid tanks, network roles, fuel burning, and declarative recipe processing in native Rust.

**How It Works & Full Reference:**
- During `Hooks::register`, Lumen creates a Sunrise `block_entity_type`, attaches `LumenMachinePart` (`BlockEntityPart` + `BlockPart` for redstone/comparator), and conditionally attaches:
  - `ModContainer` (auto-picks `minecraft:generic_3x3` for ≤9 slots, `9x3` for ≤27, `9x6` for >27).
  - `ModEnergyBuffer` (when `energy.capacity > 0`).
  - `ModFluidTanks` (when `fluids.tanks` is non-empty).
- Every tick, `LumenMachinePart::block_entity_tick` runs **entirely in native Rust** (zero Lua/TS overhead!) — burning fuels, advancing recipe progress, transforming input slots to output slots, emitting `"lumen:craft_complete"`, and syncing live GUI data slots:
  - `data[0]` = current stored EU
  - `data[1]` = EU capacity
  - `data[2]` = current recipe progress ticks
  - `data[3]` = remaining fuel burn ticks
- **All `spec` fields:**
  - `id`, `display_name`, `slots` *(0..54)*, `inputs` *(slot index array)*, `outputs` *(slot index array)*.
  - `role`: Energy (`EU`) network role — `"none" | "generator" | "cable" | "battery" | "consumer" | "machine" | "transmitter"`.
  - `fluid_role`: Fluid (`mB`) network role (strictly isolated from Energy & Item!).
  - `item_role`: Item conduit network role + `item_rate` *(items/tick, default 1)*.
  - `channel`: default visible wireless wormhole channel name (for `"transmitter"` role).
  - `chunk_load`: boolean (defaults `true` for transmitters) — auto force-loads the transmitter's chunk via Sunrise `TicketController`!
  - `energy`: `{ capacity, max_io?, max_eu_in? (alias max_insert), max_eu_out? (alias max_extract), generate_eu_per_tick? (alias generate_per_tick), fuels?: { [item_id]: { burn_ticks, eu_per_tick } } }`.
  - `fluids`: `{ tanks: number[], transfer_rate? (default 250 mB/t) }`.
  - `recipes`: array of `{ input, input_count?, output, output_count?, ticks? (default 100), eu_per_tick? (alias energy_per_tick), input_slot? (default 0), output_slot? (default 1) }`.

### `Lumen.machine.register_recipes(block_id, recipes)`

**Summary:** Adds or replaces declarative recipes for an already-declared machine block (safe to call on `/lumen reload`).

**How It Works & Full Reference:**
- Replaces the Rust recipe list for `block_id` in `src/recipe.rs`. Can be called by addon mods to inject cross-mod recipes into another mod's crusher/furnace!

### `Lumen.machine.get_slot(x, y, z, slot, dim?)` & `set_slot(x, y, z, slot, item, count?, dim?)`

**Summary:** Reads or writes an item stack in a machine Block Entity's inventory slot.

**How It Works & Full Reference:**
- When a live `ServerHost` is active, reads/writes Sunrise's persistent `BlockEntity` slot transactionally via `be.item_slot` / `be.set_item_slot` + `be.set_changed(host)`. Passing `null`/`nil` for `item` clears the slot. Falls back to an in-memory inventory map in headless tests.

### `Lumen.layout.declare(spec)`

**Summary:** Defines a custom machine GUI (slot positions, vertical/horizontal progress & EU bars, clickable buttons, hover tooltips, and optional background sprite) rendered via Sunrise's `MenusRegistrar::register_menu_screen`.

**How It Works & Full Reference:**
- Lumen declares 54 exact-slot-count custom container menus (`data/lumen/sunrise/menu/machine_1.json` .. `machine_54.json`, each with `data_slots: 4`) and binds `LumenMenuPart` + `build_lumen_menu_screen` via `reg.register_menu_screen` (`MenuScreenFactory`).
- Machines with `slots = N` (`1..=54`) open `lumen:machine_<N>`, matching `ModContainer.slots == N` cleanly. If `Lumen.layout.declare` was called for that block, your custom slots, bars, buttons, tooltips, and background sprite render; otherwise `MenuLayout::default_for_slots` synthesizes a clean centered 9-column grid layout automatically.
- Unused slots in `spec.slots` are automatically hidden; only listed slots appear at `[x, y]`.
- `bars`: `{ id, kind?: "horizontal"|"vertical", x, y, w, h, value_slot?, max_slot?, max_value?, bg_color?, fg_color?, background?, foreground?, tooltip? }` read live from synced `event.data[0..=3]` (`[energy, capacity, progress, burn_time]`).
- `buttons`: `{ id, x, y, w, h, label?, tooltip?, bg_color?, hover_color? }` — clicking a button sends its `id` to the server and emits `"lumen:menu_button"` on `Lumen.events`!

---

## 10. Energy (`EU/t`), Fluids, Side I/O, Redstone & 3-Medium Cached + Wireless Networks

> **Architecture Note — Hidden Cached Networks & Visible Wireless Wormholes:**
> Lumen runs **three strictly isolated logistics graphs** in native Rust (`src/network.rs`): **Energy (`EU/t`)**, **Fluid (`mB/t`)**, and **Item (`items/t`)**.
> - **Hidden Cached Networks:** Any connected group of conduits + producers + buffers + consumers collapses into **one cached network object** (32 twisted cables in a 3×3 spiral tick as a single cached unit with **zero per-tick 6-neighbor world scanning**). Adjacent conduits of different mediums (e.g., an EU cable touching a Fluid Pipe touching an Item Pipe) **never** cross-connect. Networks are rebuilt lazily **only** when topology changes (`block_changed`, `break_block`, `explosion_detonate` from Creepers/TNT/Withers, or `Lumen.io.set`).
> - **Visible Wireless Wormholes:** Transmitters bound to a named channel (`"main_eu"`) teleport EU, fluids, or items across **any distance and any dimension** (thousands of chunks apart) and automatically force-load their chunks via Sunrise's `TicketController` (`ChunkRef::set_mod_forced`).
> - All network topology and wireless channel bindings persist to `<instance_dir>/config/Lumen/_networks.json` on `level_save`.

### `Lumen.energy.get / capacity / set / add / network_info`

**Summary:** Reads, modifies, or inspects EU stored at a block position and its cached energy network.

**How It Works & Full Reference:**
- `Lumen.energy.get(x, y, z, dim?) -> number` — reads Sunrise's live `ENERGY` block capability (`cap.amount(host)`), falling back to `energy.rs`.
- `Lumen.energy.capacity(x, y, z, dim?) -> number` — reads `cap.capacity(host)`.
- `Lumen.energy.set(x, y, z, value, dim?)` — computes the delta against live `ENERGY` capability and inserts/extracts transactionally.
- `Lumen.energy.add(x, y, z, delta, dim?) -> number` — adds (positive) or drains (negative) EU transactionally and returns the new stored EU.
- `Lumen.energy.network_info(x, y, z, dim?) -> { id, cables, producers, buffers, consumers } | null` — inspects the cached hidden EU network containing `(x, y, z)`.

### `Lumen.fluid.get / set / insert / extract`

**Summary:** Inspects or manipulates fluid tanks (`mB`) at a block position.

**How It Works & Full Reference:**
- `get(x, y, z, tank?, dim?) -> { fluid: string | null, amount: number, capacity: number }` (default `tank = 0`).
- `set(x, y, z, fluid_or_null, amount, tank?, dim?)` — directly sets a tank's contents.
- `insert(x, y, z, fluid_id, amount, tank?, dim?) -> number` — inserts up to `amount` mB (default fallback capacity 4,000 mB if not declared) and returns actual mB accepted.
- `extract(x, y, z, amount, tank?, dim?) -> { fluid, amount } | null` — drains up to `amount` mB and returns what was extracted.

### `Lumen.network.set_channel / list_channels / info`

**Summary:** Manages visible named wireless wormhole channels (with automatic chunk loading) and inspects cached hidden networks for any of the 3 mediums.

**How It Works & Full Reference:**
- `set_channel(x, y, z, medium, channel_or_null, mode?, chunk_load?, dim?)`:
  - `medium`: `"energy" | "fluid" | "item"`.
  - `channel_or_null`: channel name string (e.g. `"gt_main_eu"`) to bind, or `null`/`nil` to unlink (automatically releasing its chunk-loading ticket!).
  - `mode`: `"send" | "receive" | "both"` (default `"both"`).
  - `chunk_load`: boolean (default `true`).
- `list_channels(medium?) -> Array<{ medium, channel, endpoints: [{ dim, x, y, z, mode, chunk_loaded }] }>` — lists all visible wireless channels and whether each endpoint chunk is forced-loaded.
- `info(x, y, z, medium?, dim?) -> { id, medium, cables, producers, buffers, consumers, transmitters } | null` — returns cached hidden network stats for `"energy"`, `"fluid"`, or `"item"`.

### `Lumen.io.set(x, y, z, face, mode)` & `Lumen.io.get(x, y, z, face)`

**Summary:** Configures Mekanism-style per-face input/output rules (`"none" | "input" | "output" | "both"`) on a machine block.

**How It Works & Full Reference:**
- `face`: `"north" | "south" | "east" | "west" | "up" | "down"`.
- Calling `Lumen.io.set` immediately marks affected hidden logistics networks dirty so they rebuild cleanly on the next tick respecting face directionality.

### `Lumen.redstone.set_signal / get_signal / set_comparator`

**Summary:** Controls direct redstone signal output (0..=15) and comparator analog output (0..=15) emitted by Lumen machine blocks.

**How It Works & Full Reference:**
- Backed by `LumenMachinePart`'s `BlockPart::block_signal` and `BlockPart::analog_output`.
- If `set_comparator` is not explicitly overridden for a machine/battery, `analog_output` **automatically** outputs a proportional EU fill level `0..=15` (just like vanilla containers!).
- Signals are automatically cleared if the block is broken or exploded.

---

## 11. Vanilla Recipes, Tags & Block Loot (`Lumen.recipes`, `Lumen.tags`, `Lumen.loot`)

### `Lumen.recipes.add_shaped / add_shapeless / add_smelting`

**Summary:** Emits standard Minecraft 26.3 crafting and furnace smelting recipe JSONs into `datapacks/Lumen_Data/`.

**How It Works & Full Reference:**
- `add_shaped({ id, pattern: string[] (1..=3 rows), key: { [char]: item_or_#tag }, result, count? })` -> `data/<ns>/recipe/<path>.json` (`minecraft:crafting_shaped`).
- `add_shapeless({ id, ingredients: string[] (1..=9), result, count? })` -> `minecraft:crafting_shapeless`.
- `add_smelting({ id, ingredient, result, experience? (default 0.1), cooking_time? (default 200) })` -> `minecraft:smelting`.

### `Lumen.tags.add_block / add_item / add_fluid`

**Summary:** Adds blocks, items, or fluids to vanilla or custom tags (`#lumen:eu_connectable`, `#stone`, `#minecraft:mineable/pickaxe`, etc.).

**How It Works & Full Reference:**
- `add_block(tag_id, entry_or_array)`, `add_item(tag_id, entry_or_array)`, `add_fluid(tag_id, entry_or_array)` (leading `#` on `tag_id` is optional).
- Merged with `"replace": false` across all mods into `data/<ns>/tags/<block|item|fluid>/<path>.json`.
- Also queried live by `Lumen.worldgen.add_ore` during cross-mod `#stone` multi-layer ore expansion!

### `Lumen.loot.set_block_drop(block_id, item_id, min?, max?)`

**Summary:** Sets what item (and quantity range) a custom block drops when mined.

**How It Works & Full Reference:**
- Emits a vanilla `minecraft:block` loot table with `minecraft:survives_explosion` into `data/<ns>/loot_table/blocks/<path>.json`. If `min == max`, uses a constant roll; otherwise uses `minecraft:uniform`.

---

## 12. Persistent Storage & Configuration (`Lumen.storage`, `Lumen.config`)

### `Lumen.storage.get / set / delete / keys`

**Summary:** Scoped, persistent per-mod JSON key-value store that survives game restarts and `/lumen reload`.

**How It Works & Full Reference:**
- Automatically isolated per `mod_id` and stored at `<instance_dir>/config/Lumen/_storage/<mod_id>.json`.
- Cached in memory for zero-disk-I/O reads during `on_tick`; written to disk on mutations (`set`/`delete`) and flushed cleanly on `Hooks::level_save`.
- **Disk Quotas:** Max **256** keys, max **256 byte** key names, max **64 KB** serialized value size, max **1 MB** total file size per mod.
- `set(key, nil)` deletes the key. `keys()` returns all stored key names as a string array.

### `Lumen.config.load()` & `Lumen.config.save(table)`

**Summary:** Loads or saves user-editable mod configuration in `<instance_dir>/config/Lumen/<mod_id>.toml`.

**How It Works & Full Reference:**
- Path-traversal-guarded per `mod_id` and capped at **256 keys / 1 MB**. `load()` returns `{}` if no config file exists yet; `save(tbl)` serializes the table to pretty TOML on disk.

---

## 13. World Queries & Manipulation (`Lumen.world`)

> All world methods accept an optional `dim` string defaulting to `"minecraft:overworld"` (e.g. `"minecraft:the_nether"`, `"minecraft:the_end"`, or a custom dimension like `"lumen:my_mod/backrooms"`).

### `Lumen.world.get_block(x, y, z, dim?)`

**Summary:** Returns the canonical block ID string at `(x, y, z)` (e.g. `"minecraft:stone"`), or `nil`/`null` if unloaded.

**How It Works & Full Reference:**
- Queries `host.level(dim).block(host, [x, y, z])` and resolves its canonical ID via `host.block_states().name(key)`.

### `Lumen.world.set_block(x, y, z, state, dim?)`

**Summary:** Places a block state at `(x, y, z)` and notifies neighbors and clients.

**How It Works & Full Reference:**
- Parses `state` via `host.block_state_id(state)` (supports both base IDs like `"minecraft:stone"` and full blockstate strings like `"minecraft:oak_stairs[facing=north,half=top]"`).
- Writes it with `BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS`, automatically firing `block_changed` so cached logistics networks update immediately. Returns `bool`.

### `Lumen.world.find_blocks(min_pos, max_pos, block_id, dim?)`

**Summary:** Scans a 3D box natively in Rust and returns all positions matching `block_id`.

**How It Works & Full Reference:**
- `min_pos` and `max_pos` are `{ x, y, z }`. Runs the triple loop entirely in native Rust (avoiding Lua/TS per-block FFI overhead), capped at **65,536 blocks** per call to protect server TPS. Matches exact ID or substring (`name == target || name.contains(target)`). Returns an array of `{ x, y, z }`.

### `Lumen.world.play_sound(sound_id, x, y, z, volume?, pitch?, source?, dim?)`

**Summary:** Plays a 3D positioned sound event in the world audible to nearby players.

**How It Works & Full Reference:**
- Calls `level.play_sound(host, sound_id, [x, y, z], source, volume, pitch, None)`.
- Defaults: `volume = 1.0`, `pitch = 1.0`, `source = "master"`.
- Valid `source` values: `"master"`, `"music"`, `"records"`, `"weather"`, `"blocks"`, `"hostile"`, `"neutral"`, `"players"`, `"ambient"`. Returns `bool`.

### `Lumen.world.get_time(dim?)` & `Lumen.world.set_time(time, dim?)`

**Summary:** Reads world time/daylight state or jumps the dimension's clock to a specific tick.

**How It Works & Full Reference:**
- `get_time` returns `{ game_time, day_time, time_of_day, is_night }` where `time_of_day = day_time % 24000` (`0` = sunrise, `6000` = noon, `12000` = sunset, `18000` = midnight) and `is_night` is `true` for `13000..23000`.
- `set_time(time, dim?)` calls `level.set_clock_time(host, time)`. Returns `bool`.

### `Lumen.world.get_light(x, y, z, dim?)`

**Summary:** Returns block light, sky light, and direct sky visibility at `(x, y, z)`.

**How It Works & Full Reference:**
- Calls `level.brightness(LightLayer::Block)`, `level.brightness(LightLayer::Sky)`, and `level.can_see_sky([x, y, z])`.
- Returns `{ block: 0..15, sky: 0..15, can_see_sky: boolean } | null`. Ideal for solar panels, light-sensitive machines, and horror entities that only manifest in darkness (`block < 4`).

### `Lumen.world.spawn_particles(particle, x, y, z, opts?)`

**Summary:** Spawns server-broadcast vanilla particles at `(x, y, z)`.

**How It Works & Full Reference:**
- Uses 37 pre-resolved `ParticleKey`s registered during `Hooks::register` (`smoke`, `large_smoke`, `campfire_cosy_smoke`, `campfire_signal_smoke`, `portal`, `reverse_portal`, `soul`, `soul_fire_flame`, `flame`, `small_flame`, `ash`, `white_ash`, `crimson_spore`, `warped_spore`, `squid_ink`, `glow_squid_ink`, `sculk_soul`, `sculk_charge_pop`, `poof`, `crit`, `enchanted_hit`, `angry_villager`, `dust`, `end_rod`, `witch`, `explosion`, `explosion_emitter`, `sonic_boom`, `mycelium`, `electric_spark`, `heart`, `damage_indicator`, `rain`, `snowflake`, `lava`, `dripping_lava`, `dripping_water`; `"minecraft:"` prefix optional).
- `opts`: `{ count? (default 10, clamped 1..=256), dx?, dy?, dz?, speed? (default 0.05), scale? (for dust), r?, g?, b? (0..1 for dust), dim? }`. Calls `level.send_particles(...)`. Returns `bool`.

### `Lumen.world.set_weather(mode, duration?, dim?)` & `set_weather_levels(rain, thunder, dim?)`

**Summary:** Changes the dimension's weather (`"clear"`, `"rain"`, `"thunder"`) or sets exact rain/thunder intensity levels (`0.0..=1.0`).

**How It Works & Full Reference:**
- `set_weather` calls `level.set_weather(host, ...)` with optional `duration` in ticks (default `6000` = 5 minutes).
- `set_weather_levels(rain, thunder, dim?)` directly sets visual rain/thunder strength floats (`0.0..=1.0`) for instant horror storm ramps.

### `Lumen.world.strike_lightning(x, y, z, visual_only?, dim?)`

**Summary:** Strikes lightning at `(x, y, z)`, optionally visual-only (no fire or damage).

**How It Works & Full Reference:**
- Calls `level.strike_lightning(host, [x, y, z], visual_only.unwrap_or(false))` (finite coords, throttled to **8 strikes per tick per mod**). Returns `bool`.

### `Lumen.world.explode(x, y, z, radius, opts?)`

**Summary:** Triggers a configurable explosion at `(x, y, z)` (radius clamped `0.0..=16.0`).

**How It Works & Full Reference:**
- Calls `level.explode(host, [x, y, z], radius, fire, interaction)` where `interaction` is `"none" | "block" | "mob" | "tnt" | "trigger"` (default `"block"`). Non-finite coordinates are ignored and `radius` is clamped to `0.0..=16.0`.
- Explosions that destroy blocks fire `Hooks::explosion_detonate`, which automatically unregisters and invalidates any Lumen cached energy/fluid/item networks and releases wireless chunk-loading tickets!

### `Lumen.world.raycast(x1, y1, z1, x2, y2, z2, dim?)`

**Summary:** Casts a single native 3D block ray from `(x1, y1, z1)` to `(x2, y2, z2)` and reports the first solid hit.

**How It Works & Full Reference:**
- Calls Sunrise's native `level.clip(host, [x1, y1, z1], [x2, y2, z2])`.
- Returns `{ hit: true, x, y, z, bx, by, bz }` (exact hit point + hit block coordinates) or `{ hit: false, ... }` / `null` if no block was struck.
- **Performance Tip:** Use a single `raycast` call instead of looping `get_block` in scripts — e.g. casting `(x+0.5, y+1.05, z+0.5) -> (x+0.5, 319, z+0.5)` checks the entire sky column in ~0.01 ms!

---

## 14. Player Control & Line-of-Sight (`Lumen.player`)

> Whenever a method takes `player_name`, passing `null`/`nil` targets either the first online player (for getters) or **all** online players (for actions like `tell`, `play_sound`, `action_bar`, `tab_list`).

### `Lumen.player.count()` & `get_all()` & `get_pos(player_name?)`

**Summary:** Queries online player count, all player states, or a single player's position, rotation, and dimension.

**How It Works & Full Reference:**
- Reads `host.players().server_players()` / `player_by_name(name)`.
- Returns `PlayerInfo`: `{ name, uuid, x, y, z, yaw, pitch, dimension }`.

### `Lumen.player.play_sound(player_name_or_null, sound_id, volume?, pitch?, source?)`

**Summary:** Plays a private sound directly to one player (or everyone if `null`/`nil`), ideal for horror whispers and stingers.

**How It Works & Full Reference:**
- Calls `PlayerRef::play_sound(host, sound_id, source, volume, pitch)`. Defaults: `volume = 1.0`, `pitch = 1.0`, `source = "master"`.

### `Lumen.player.tell(player_name_or_null, message)`

**Summary:** Sends a plain-text chat message privately to one player (or broadcasts to all if `null`/`nil`).

**How It Works & Full Reference:**
- Uses `PlayerRef::tell(host, Text::literal(message))` when `player_name` is given, or `host.messages().broadcast(...)` when `null`/`nil`.

### `Lumen.player.select_slot(slot)` & `Lumen.player.push(vx, vy, vz)` *(Singleplayer Only)*

**Summary:** Selects hotbar slot `0..=8` or applies a client-side velocity impulse to the local player (blocked on dedicated multiplayer servers).

**How It Works & Full Reference:**
- Guarded by `require_automation()` (throws an error if `!Lumen.is_singleplayer()`).
- Enqueues `ClientAction::SelectSlot` / `ClientAction::PushPlayer`, flushed on the client thread in `Hooks::client_tick_post` via `ClientHost::select_hotbar_slot` / `ClientHost::push_player`.

### `Lumen.player.get_health / set_health / hurt`

**Summary:** Reads health, sets exact HP, or inflicts typed damage (`"generic"`, `"magic"`, `"void"`, `"lightning"`, `"wither"`, `"starve"`, etc.).

**How It Works & Full Reference:**
- Resolves `host.living(player.entity())` and calls `LivingRef::health`, `set_health`, or `hurt(host, amount, damage_type)`.

### `Lumen.player.teleport(player_name, x, y, z, yaw?, pitch?, dim?)`

**Summary:** Teleports a player to exact coordinates, rotation, and (optionally) another dimension (including custom Lumen dimensions like Backrooms!).

**How It Works & Full Reference:**
- Uses Sunrise's `PlayerRef::teleport` / cross-dimension transfer when `dim` differs from the player's current dimension.

### `Lumen.player.add_effect(player_name, effect, duration, amplifier?, visible?)`

**Summary:** Applies a vanilla potion/status effect (e.g. `"minecraft:darkness"`, `"minecraft:blindness"`, `"minecraft:slowness"`, `"minecraft:nausea"`).

**How It Works & Full Reference:**
- Resolves `host.effect_key(effect)` (`"minecraft:"` auto-prefixed if omitted) and applies it to `host.living(player.entity())` for `duration` ticks at level `amplifier` (0 = Level I).

### `Lumen.player.give_item(player_name, item, count?)` & `get_inventory(player_name?)`

**Summary:** Adds items directly into a player's inventory or inspects every non-empty slot.

**How It Works & Full Reference:**
- `give_item` resolves `host.item_key(&Identifier::parse(item))`, builds `ItemStack::new(key, count)`, and inserts it into the player's inventory transactionally.
- `get_inventory` returns `Array<{ slot, item, count }>`.

### `Lumen.player.kick(player_name, reason?)`

**Summary:** Disconnects a player with a custom kick reason (great for ARG/horror fake-crash disconnects or server admin scripts).

**How It Works & Full Reference:**
- Calls `PlayerRef::disconnect(host, Text::literal(reason))`.

### `Lumen.player.action_bar(player_name, message, style?)` & `tab_list(player_name, header, footer)`

**Summary:** Displays styled text above the player's hotbar (`action_bar`) or customizes their Tab-list header and footer (`tab_list`).

**How It Works & Full Reference:**
- `action_bar` builds a `RichTextStyle`-formatted `Text` and calls `PlayerRef::tell_action_bar(host, text)`.
- `tab_list` updates the player's Tab overlay header/footer via `PlayerRef::set_tab_list_header_footer`.

### `Lumen.player.is_looking_at(player_name, x, y, z, max_distance?, fov_cos?, dim?)`

**Summary:** Performs a true 3D eye-vector cone check **plus** block-occlusion raycast to test if the player can actually see `(x, y, z)`.

**How It Works & Full Reference:**
- Reads the player's exact `eye_position` and unit `view_vector` from Sunrise, computes dot product `dot` and Euclidean `distance`, checks `distance <= max_distance` (default `48.0`) and `dot >= fov_cos` (default `0.85` ≈ ±31° cone), and casts `level.clip` to check whether solid blocks occlude line-of-sight!
- Returns `{ looking: boolean, occluded: boolean, dot: number, distance: number } | null`. Essential for Weeping Angel / Enderman / Dweller horror mechanics!

---

## 15. Entity Control (`Lumen.entity`)

### `Lumen.entity.summon(kind, x, y, z, dim?)`

**Summary:** Spawns any vanilla or Lumen-registered entity at `(x, y, z)` and returns its numeric `entity_id`.

**How It Works & Full Reference:**
- Calls `host.summon(dim, kind, [x, y, z], Compound::default())`. Works for vanilla mobs (`"minecraft:warden"`, `"minecraft:enderman"`) and custom Lumen entities (`"lumen:my_mod/void_dweller"`).

### `Lumen.entity.get_pos(entity_id)` & `find_nearby(x, y, z, radius, kind?, dim?)`

**Summary:** Reads one entity's position/rotation or finds all entities within a radius (optionally filtered by entity type ID).

**How It Works & Full Reference:**
- `get_pos` returns `{ x, y, z, yaw, pitch } | null`.
- `find_nearby` uses Sunrise's native spatial query `level.entities_in(host, min, max)` and returns `Array<{ id, kind, x, y, z, distance }>` sorted by distance.

### `Lumen.entity.play_sound / teleport / set_velocity / set_rotation / hurt / get_health / set_health / add_effect / set_name / remove / is_looking_at`

**Summary:** Full runtime control over any live entity's sound, physics, rotation, health, status effects, custom nametag, removal, and 3D line-of-sight.

**How It Works & Full Reference:**
- `play_sound(id, sound_id, volume?, pitch?)`: plays a sound at the entity's live position.
- `teleport(id, x, y, z, yaw?, pitch?)`, `set_velocity(id, vx, vy, vz)`, `set_rotation(id, yaw, pitch)`.
- `hurt(id, amount, damage_type?)`, `get_health(id)`, `set_health(id, hp)`, `add_effect(id, effect, duration, amplifier?, visible?)`.
- `set_name(id, name_or_null, visible?)`: sets or clears the floating custom nametag.
- `remove(id)`: cleanly despawns the entity.
- `is_looking_at(id, x, y, z, max_distance?, fov_cos?, dim?)`: same 3D eye-cone + occlusion raycast as `Lumen.player.is_looking_at`.

---

## 16. Custom Slash Commands (`Lumen.commands`)

### `Lumen.commands.register(name, callback(player, args, raw))`

**Summary:** Registers a custom top-level slash command (e.g. `"/kit"`, `"/mimic"`) handled directly by your Luau callback.

**How It Works & Full Reference:**
- `name` is lowercased (leading `/` optional). Reserved names (`"lumen"`, `"help"`, `"stop"`, `"op"`, `"deop"`, `"ban"`, `"kick"`, `"gamemode"`, `"give"`, `"tp"`, `"kill"`, etc.) are rejected to protect vanilla server commands.
- Registered with Sunrise's command tree in `Hooks::register_commands` so tab-completion recognizes `/<name>`.
- When executed (`Hooks::player_command`), Lumen passes:
  - `player`: executing player's username string.
  - `args`: 1-indexed Lua array of whitespace-split argument strings after the command name.
  - `raw`: the full command string without leading `/`.
- Automatically cancels vanilla "unknown command" errors when handled.

### `Lumen.commands.run(command)` *(Singleplayer Only)*

**Summary:** Executes a vanilla or mod slash command string with server privileges (blocked on dedicated servers).

**How It Works & Full Reference:**
- Guarded by `require_automation()`. Runs `host.commands().run_command(command)` and returns `bool`.

---

## 17. Carpet-Style Fake Players (`Lumen.fake_player`)

> Backed by Sunrise's native `ServerHost::fake_player`, `PlayerRef::simulate_move` (real vanilla `LocalPlayer.aiStep` physics — gravity, collisions, step-up, sneaking, jumping, sprinting!), and `PlayerRef::perform_action`. Unlike mobs, fake players appear as **real players** in the Tab list, trigger authentic join/leave messages, hold armor/items, swing arms, break/place blocks, and speak in chat!

### `Lumen.fake_player.spawn(opts)`

**Summary:** Spawns a Carpet-style Fake Player at `(x, y, z)` and returns its unique numeric `id` (capped at **16** per mod / **32** global).

**How It Works & Full Reference:**
- `opts`: `{ name (required, ≤16 chars), x, y, z, dim?, yaw?, pitch?, uuid? (auto-derived deterministic offline UUID if omitted), gamemode? ("survival"|"creative"|"adventure"|"spectator"), health? (default 20), announce_join? (default true -> yellow "<name> joined the game" broadcast!), show_in_tab? (default true) }`.

### `Lumen.fake_player.despawn(id, opts?)`

**Summary:** Disconnects and removes a fake player, optionally broadcasting a vanilla leave message and spawning smoke/poof particles.

**How It Works & Full Reference:**
- Calls `PlayerRef::disconnect` + `PlayerRef::remove_fake`.
- `opts`: `{ announce_leave? (default true), reason?, poof? (default false) }`. All fake players are automatically cleaned up on `/lumen reload`.

### `Lumen.fake_player.set_input(id, input)`

**Summary:** Drives raw movement controls on a fake player (switches it to `"manual"` mode).

**How It Works & Full Reference:**
- `input`: `{ forward? (-1..1), strafe? (-1..1), jump?, sneak?, sprint?, yaw?, pitch? }`.
- Applied every server tick via `PlayerRef::simulate_move`, executing full vanilla Minecraft player physics!

### `Lumen.fake_player.set_behavior(id, mode, opts?)`

**Summary:** Assigns one of 8 native Rust autopilot AI behaviors to a fake player (zero per-tick Lua/TS overhead!).

**How It Works & Full Reference:**
- Supported `mode` values (all run natively in Rust `fake_player::tick_server` every tick):
  1. `"manual"` — obeys only explicit `set_input` / `teleport` / action calls.
  2. `"walk_to"` — walks smoothly toward `{ x, y, z, sprint?, stop_distance? }`, jumping up 1-block ledges automatically.
  3. `"follow"` — follows `{ target?: player_name, distance? (default 3.0), sprint? }` like a companion/bot.
  4. `"stalk"` — maintains ominous watching distance (`{ target?, distance? (default 14.0) }`) and always faces the target.
  5. `"freeze_on_sight"` — Weeping Angel / Broken Script mode! Moves closer ONLY when no player has 3D line-of-sight on it; freezes dead still the instant a player looks at it!
  6. `"flee_on_sight"` — watches from afar, then sprints away and/or despawns the moment a player spots it!
  7. `"chase"` — relentlessly sprints toward the target (`{ target?, attack_range?, damage_cooldown? }`) and performs real `Attack` swings!
  8. `"mimic"` — mirrors the target player's relative movement, sneaking, jumping, and sprinting while staring back at them!

### Fake Player Actions, Chat & Queries

**Summary:** Full interactive player actions (`teleport`, `look_at`, `swing`, `chat`, `give_item`, `attack`, `use_item`, `use_on`, `break_block`, `place_block`, `set_health`, `set_gamemode`, `get`, `list`).

**How It Works & Full Reference:**
- `teleport(id, x, y, z, yaw?, pitch?)` & `look_at(id, x, y, z)`.
- `swing(id, hand?)` (`"main" | "off"`), `use_item(id, hand?)`, `use_on(id, x, y, z, face?, hand?)`.
- `attack(id, entity_id_or_player_name)` — executes a real `PerformAction::Attack`.
- `break_block(id, x, y, z)` & `place_block(id, x, y, z, block_state)`.
- `give_item(id, item, count?)` — places the item into the fake player's active hand so it renders visibly in their hand!
- `chat(id, message, style?)` — broadcasts `<FakePlayerName> message` in chat with optional `RichTextStyle` (hex color, italic, `obfuscated` `§k`).
- `set_health(id, hp)` & `set_gamemode(id, mode)`.
- `get(id) -> FakePlayerSnapshot | null` & `list() -> FakePlayerSnapshot[]` returning `{ id, name, uuid, dim, x, y, z, yaw, pitch, health, on_ground, sprinting, sneaking, is_watched, behavior }`.

---

## 18. Audio Engine (`Lumen.audio`)

> Backed by Sunrise's native pull-based `AudioClientHost::open_audio_stream` (`AudioStream`), `ClientHost::play_local_sound`, OpenAL `muffle_sounds`, and zero-overhead `Hooks::play_sound` interception. All volumes are clamped to **`0.0..=1.0`**, pitches to **`0.25..=4.0`**, active streams to **`<= 8`** per mod, and local handles to **`<= 16`** per mod.

### `Lumen.audio.play_wav(path, opts?)`

**Summary:** Decodes and streams any `.wav` file directly from your mod's archive/folder (no resource pack `.ogg` conversion required!) and returns a `handle_id`.

**How It Works & Full Reference:**
- Pure-Rust WAV parser (`src/audio.rs`) supporting **8-bit unsigned, 16-bit signed, 24-bit signed, 32-bit signed PCM, and 32-bit IEEE float** WAVs.
- Automatically resamples out-of-range sample rates into Sunrise's 8–48 kHz window, and automatically downmixes stereo to mono when 3D spatial coordinates `(x, y, z)` are supplied (OpenAL requirement for 3D attenuation!).
- `opts`: `{ category?, volume? (default 1.0), x?, y?, z?, range? (default 24.0), looping? (default false) }`.

### `Lumen.audio.play_synth(opts)`

**Summary:** Generates and plays procedural horror or industrial synth audio in real time in native Rust (zero audio files needed!) and returns a `handle_id`.

**How It Works & Full Reference:**
- Supported `kind` modes:
  - Waveforms (with optional pitch sweep `frequency` -> `frequency_end`): `"sine"`, `"square"`, `"saw"`, `"triangle"`.
  - Noise: `"white_noise"`, `"pink_noise"`, `"static"` (radio/VHS crackle).
  - Horror & Tech presets: `"drone"` (detuned dark sub-bass horror drone), `"heartbeat"` (realistic dual lub-dub pulse at `bpm`), `"screech"` (harsh FM horror stinger), `"hum"` (60 Hz industrial machine / Backrooms fluorescent buzz!).
- `opts`: `{ kind, frequency? (default 55), frequency_end?, duration_ms? (default 2000), looping?, bpm? (default 72), sample_rate? (default 22050), volume? (default 0.7), category?, x?, y?, z?, range? (default 24.0) }`.

### Raw PCM Streaming: `open_stream / push_pcm / set_stream_volume / set_stream_pos / stop_stream / stop_all`

**Summary:** Opens a live raw 16-bit PCM audio stream that your script can feed samples to dynamically, move in 3D space, fade, or stop.

**How It Works & Full Reference:**
- `open_stream(opts?) -> handle_id`: `{ category?, channels? (1|2), rate? (default 22050), volume?, x?, y?, z?, range?, prebuffer_ms? (default 120) }`.
- `push_pcm(handle_id, samples)`: pushes an array of signed 16-bit integer PCM samples (`-32768..=32767`).
- `set_stream_volume(handle_id, volume)`, `set_stream_pos(handle_id, x, y, z)` (pass `null` to switch to 2D non-spatial), `stop_stream(handle_id)`, `stop_all()` (stops all streams belonging to your mod).

### Controllable Local Sound Handles: `play_local / stop_sound / fade_sound / move_sound / set_sound_pitch`

**Summary:** Plays any vanilla or `.ogg` sound event on the client and returns a live handle you can fade, pitch-bend, move in 3D, or stop mid-playback.

**How It Works & Full Reference:**
- Backed by Sunrise's `ClientHost::play_local_sound` (`SoundRef`).
- `play_local(sound_id, { category?, volume?, pitch?, x?, y?, z?, looping?, loop_delay?, delay_ticks? }) -> handle_id`.
- `fade_sound(handle_id, target_volume, ticks)`: smoothly ramps volume over `ticks`.
- `move_sound(handle_id, x, y, z)`, `set_sound_pitch(handle_id, pitch)`, `stop_sound(handle_id)`.

### OpenAL Muffling & Sound Interception: `muffle / unmuffle / mute_music / mute_category / add_rule / remove_rule / clear_rules`

**Summary:** Applies underwater/concussion OpenAL low-pass muffling, silences vanilla music/categories, or intercepts/distorts/replaces any vanilla sound event with zero Lua/TS per-sound overhead.

**How It Works & Full Reference:**
- `muffle(amount, lowpass, ticks, exempt?)`: applies Sunrise's OpenAL low-pass filter (`amount` & `lowpass` in `0..=1`) for `ticks` while keeping `exempt` sound IDs crystal clear (e.g. heartbeats/whispers during a jumpscare!). `unmuffle()` cancels immediately.
- `mute_music(muted)` & `mute_category(category, muted)`: cancels matching sounds inside `Hooks::play_sound`.
- `add_rule(rule_id, { sound?, category?, cancel?, replace_with?, volume_mul?, pitch_mul?, volume?, pitch? })`:
  - `sound` supports exact matches or `*` wildcards (e.g. `"minecraft:block.*.step"` -> lower pitch by `pitch_mul: 0.6` for eerie distorted footsteps!).
  - Evaluated entirely in Rust inside `Hooks::play_sound` (zero VM calls!). Cleaned up automatically on `/lumen reload` or via `remove_rule` / `clear_rules`.

---

## 19. Camera, Input, Atmosphere, HUD & Boss Bars

### Camera (`Lumen.camera`)

**Summary:** Multiplicatively stacks FOV changes across mods, offsets/rotates the camera, and drives procedural trauma camera shake.

**How It Works & Full Reference:**
- `set_fov(factor)` / `get_fov()` / `reset_fov()`: stored per-`mod_id` and multiplied together inside `Hooks::compute_fov_modifier` (finite values clamped `0.2..=2.5`) so a zoom mod and a sprint-FOV mod never overwrite each other!
- `set_camera_offset(x, y, z)`, `set_camera_rot(yaw, pitch)`, `reset_camera()`: finite values clamped (`±16.0` blocks) and applied inside `Hooks::camera_position`.
- `shake(intensity, duration_ticks, opts?)` & `stop_shake()`: drives `Hooks::render_view_transform` (`ViewTransform`) with decaying sinusoidal pitch/yaw/roll/offset trauma (intensity clamped `0.0..=2.0`, duration `<= 200` ticks, max `8` shakes per mod).

### Input & Keybinds (`Lumen.input`)

**Summary:** Polls raw keys or `mod.toml`-registered keybinds and lets scripts inspect or rebind their own mod keybinds.

**How It Works & Full Reference:**
- `is_key_down(key)`: checks your mod's `[[keybinds]]` ID first (e.g. `"toggle_hud"`), then global mapping name, then raw key name (`"c"`, `"key.keyboard.c"`, `"left_shift"`). Tracked via `Hooks::key_mapping_pre`, `Hooks::input_key`, and `Hooks::client_tick_post`.
- `get_key(key_id)`, `set_key(key_id, key)`, `reset_key(key_id)`: reads or updates the player's Sunrise key binding for your mod's `key_id`.

### Atmosphere & Fog (`Lumen.atmosphere`)

**Summary:** Dynamically overrides world fog color and near/far fog clip distances in real time.

**How It Works & Full Reference:**
- `set_fog({ r?, g?, b? (0..1), start?, end?, sky_end?, cloud_end?, fog_type? ("atmospheric"|"water"|"lava"|"powder_snow"|"all") })`: applied live in `Hooks::compute_fog_color` and `Hooks::render_fog`. Set `start: 2, end: 18` for oppressive Silent Hill / Broken Script claustrophobic fog!
- `reset_fog()`: restores vanilla biome fog immediately.

### Custom HUD, Jumpscare Overlays & VHS/Glitch Filters (`Lumen.hud`)

**Summary:** Hides vanilla HUD layers (hotbar, crosshair, health) and renders layered 2D overlays, sprites, vignettes, VHS scanlines, glitch static bars, and screen flashes.

**How It Works & Full Reference:**
- `hide_layer(layer, hidden?)`: cancels a vanilla HUD layer in `Hooks::gui_layer_pre` (e.g. `"minecraft:hotbar"`, `"minecraft:crosshair"`, `"minecraft:player_health"`, `"minecraft:experience_bar"`).
- `set_overlay(id, spec)` / `remove_overlay(id)` / `clear()`: rendered in `z_order` inside `Hooks::gui_layer_post` via `DrawContext` (capped at **32** active overlays per mod). Supports optional `ttl_ticks` (auto-expires!) and `normalized: true` (0..1 screen percentages instead of pixels).
- **All 8 Overlay `kind`s:**
  - `"rect"` (`x, y, w, h, color`)
  - `"gradient"` (`x, y, w, h, top_color, bottom_color`)
  - `"text"` (`x, y, text, color?, scale?, shadow?, centered?`)
  - `"sprite"` (`sprite, x, y, w, h, src_x?, src_y?, src_w?, src_h?, tint?`) — full-screen jumpscare images or custom icons!
  - `"vignette"` (`color?, thickness? (0..0.5), alpha? (0..1)`) — dark/blood-red pulsing screen edge vignette!
  - `"scanlines"` (`spacing?, alpha?, color?, jitter?`) — authentic CRT / VHS horizontal scanline filter!
  - `"glitch"` (`intensity? (0..1), bars?, color?`) — randomized tearing glitch static bars!
  - `"flash"` (`color?, alpha?, duration_ticks?`) — full-screen flash that smoothly fades out!

### Boss Bars (`Lumen.boss_bar`)

**Summary:** Creates and updates server-synced Minecraft Boss Bars with optional screen darkening and world fog.

**How It Works & Full Reference:**
- Backed by Sunrise's `BossBarsServerHost`.
- `create(id, title, opts?)`, `update(id, opts)`, `add_player(id, player_name?)`, `remove_player(id, player_name?)`, `remove(id)`.
- `opts`: `{ title?, value?, max?, color? ("pink"|"blue"|"red"|"green"|"yellow"|"purple"|"white"), overlay? ("progress"|"notched_6"|"notched_10"|"notched_12"|"notched_20"), darken_screen?, play_music?, create_world_fog?, visible?, add_all? }`.

---

## 20. Worldgen, Cross-Mod `#stone` Tag Ores, Biomes, Dimensions & Schematics (`Lumen.worldgen`)

### `Lumen.worldgen.add_ore(spec)`

**Summary:** Generates modded ore veins in the world — supporting both standard ore blocks **and** automatic multi-layer resource-pack-compatible ores across `#stone` (including other mods' custom stones!).

**How It Works & Full Reference:**
- Emits `worldgen/configured_feature/<path>.json` (`minecraft:ore`) and `worldgen/placed_feature/<path>.json` (`count`, `in_square`, `height_range` with `"uniform"` or `"triangle"`/`"trapezoid"`, `biome`) into `datapacks/Lumen_Data/`, AND registers a Sunrise `BiomeModifier` (`AddFeatures` in step `"underground_ores"`).
- **Dynamic Cross-Mod `#stone` Tag Mode (`overlay_texture`):**
  - Instead of specifying a single static `block`, pass `overlay_texture: "lumen:block/my_mod/cooc_ore"` (and optional `overlay_tint: "#00ffaa"`) with `target_tag: "#stone"` (or `"#minecraft:base_stone_overworld"`, `"#minecraft:base_stone_nether"`, etc.).
  - After **all** mods finish registering (regardless of load order!), `worldgen::finalize_tag_ores()` inspects every block in `target_tag` — vanilla stones (`stone`, `deepslate`, `granite`, `diorite`, `andesite`, `tuff`) **plus** any custom `#stone`-tagged blocks registered by *other* Lumen mods (e.g., Mod B's `#ff0000` red stone!).
  - For every matching host block, Lumen automatically generates a 2-layer cutout ore variant block inheriting the host block's texture **and** RGB tint on Layer 0 + your `overlay_texture` on Layer 1, sets its loot drop if `drop_item` is specified, and wires every variant into the `minecraft:ore` target list!
  - Because Layer 0 points directly at `minecraft:block/stone` (or the host block's own texture), your ore automatically matches whatever resource pack the player installs!
- **All `spec` fields:** `id`, `display_name`, `block` OR `overlay_texture`, `deepslate_block`, `overlay_tint`/`tint`, `target_tag` (default `"#minecraft:base_stone_overworld"`), `targets` (extra explicit host block IDs), `vein_size` (1..=64, default 8), `veins_per_chunk` (1..=256, default 8), `min_y` (default -64), `max_y` (default 64), `distribution` (`"uniform" | "triangle"`), `biomes` (default `["#minecraft:is_overworld"]`), `hardness`, `resistance`, `requires_tool`, `drop_item`.

### `Lumen.worldgen.add_biome(spec)` & `add_biome_region(spec)`

**Summary:** Declares a custom biome JSON (colors, climate, particles, horror sounds) and injects it into Overworld or Nether worldgen via Sunrise's `BiomeRegionsRegistrar`.

**How It Works & Full Reference:**
- `add_biome` emits `data/<ns>/worldgen/biome/<path>.json`. Supports `temperature`, `downfall`, `has_precipitation`, `sky_color`, `fog_color`, `water_color`, `water_fog_color`, `grass_color`, `foliage_color` (hex `#RRGGBB` or `0xRRGGBB`), `ambient_particle: { particle, probability }`, `ambient_sound`, `mood_sound`, plus an optional inline `region: { dimension?, weight?, temperature?, humidity?, continentalness?, erosion?, depth?, weirdness?, offset? }` shorthand!
- `add_biome_region` registers a multi-point `BiomeRegion` (`dimension` = `"minecraft:overworld"` or `"minecraft:nether"`, `weight` 1..=1000 against vanilla's 10, climate intervals in `-2.0..=2.0`, `offset` in `0.0..=1.0`).

### `Lumen.worldgen.add_mob_spawn / remove_mob_spawn / modify_biome`

**Summary:** Adds or removes natural mob spawns or overrides sky/fog/water/grass/foliage colors on existing vanilla biomes via `BiomeModifiersRegistrar`.

**How It Works & Full Reference:**
- `add_mob_spawn({ id, entity, biomes?, weight?, min_count?, max_count? })` -> `BiomeModifierOperation::AddSpawns`.
- `remove_mob_spawn({ id, biomes, entities })` -> `BiomeModifierOperation::RemoveSpawns`.
- `modify_biome({ id, biomes, sky_color?, fog_color?, water_color?, water_fog_color?, grass_color?, foliage_color? })` -> `BiomeModifierOperation::ModifyBiome`.

### `Lumen.worldgen.register_dimension(spec)`

**Summary:** Registers a real custom Sunrise dimension with configurable lighting, skybox, fog, and 4 built-in stateless Rust `ChunkGenerator` presets (or vanilla `noise`).

**How It Works & Full Reference:**
- Backed by `DimensionsRegistrar::register_dimension` + 4 pre-registered Rust `ChunkGenerator`s (`lumen:void`, `lumen:flat`, `lumen:backrooms`, `lumen:islands`):
  - `"void"`: empty void with a 5×5 spawn platform at `(0, floor_y, 0)` made of `floor_block`.
  - `"flat"`: infinite flat floor at `floor_y` (`floor_block`) above a bedrock floor at `min_y`.
  - `"backrooms"` *(alias `"liminal"`)*: deterministic procedural endless fluorescent-lit hallway maze with carpeted `floor_block`, `wall_block` rooms/pillars/doorways (`room_height`), `ceiling_block`, and recessed `light_block` grids!
  - `"islands"`: deterministic floating void islands (`floor_block` cap over `wall_block` stone undersides).
  - `"noise"`: vanilla `minecraft:noise` terrain using `noise_settings` (`"minecraft:overworld"`, `"minecraft:nether"`, `"minecraft:end"`, `"minecraft:floating_islands"`, `"minecraft:caves"`).
- Supports `min_y` (multiple of 16), `height` (multiple of 16), `has_skylight`, `has_ceiling`, `has_fixed_time`, `ambient_light` (0..1), `biome`, `skybox` (`"overworld"|"end"|"none"`), `day_cycle` (`"overworld"|"nether"|"end"|"none"`), `sky_color`, `fog_color` (`"#rrggbb"`), `sea_level`, `coordinate_scale`.
- Teleport players into it anytime via `Lumen.player.teleport(player, 0, 66, 0, 0, 0, "lumen:my_mod/backrooms")`!

### `Lumen.worldgen.place_schematic(spec)`

**Summary:** Places a layered 3D ASCII block schematic (ruin, horror shrine, multiblock factory) into a live world natively in Rust.

**How It Works & Full Reference:**
- `spec`: `{ x, y, z, dim?, palette: { [single_char]: block_state_str }, layers: string[][] }` (`layers[dy][dz]` strings; `' '` and `'.'` are skipped).
- Pre-resolves every palette block state once, writes up to **65,536** blocks natively in Rust, and returns the exact count of placed blocks.

---

## 21. Client ↔ Server Custom Networking (`Lumen.net`)

> Backed by Sunrise's `PayloadsRegistrar::add_payload` registering a single multiplexed bidirectional Play channel **`lumen:script_msg`** (`version = "1"`, `PayloadProtocol::Play`, `PayloadDirection::Bidirectional`, `optional = true`, `HandlerThread::Main`). Every packet is wrapped in a JSON envelope `{ mod_id, channel, payload }` capped at **256 KiB** (`262,144` bytes).

### `Lumen.net.send_to_client(player_or_null, channel, payload?)`

**Summary:** Sends a JSON packet from the server to one player (or broadcasts to all online players if `null`/`nil`), returning how many players received it.

**How It Works & Full Reference:**
- Encodes the envelope and calls `PlayerRef::send_payload` (single player) or `ServerHost::players_send_payload` (broadcast).

### `Lumen.net.send_to_server(channel, payload?)`

**Summary:** Queues a JSON packet from the client to the connected server on `channel`.

**How It Works & Full Reference:**
- Validates the 256 KiB cap immediately, pushes the envelope into `OUTBOUND_C2S`, and transmits it on the next `Hooks::client_tick_post` via `ClientHost::send_payload_to_server`.

### `Lumen.net.on_client(channel, fn(payload))` & `Lumen.net.on_server(channel, fn(player, payload))`

**Summary:** Registers client-side or server-side packet listeners for `channel`.

**How It Works & Full Reference:**
- Inbound `lumen:script_msg` packets are decoded by Sunrise's main-thread `IPayloadHandler`, queued safely, and dispatched on `client_tick_post` (`on_client(payload)`) and `server_tick` (`on_server(player_name, payload)` with live `ServerHost` access!).
- Each listener runs under the 5 ms watchdog; faulty listeners auto-disable cleanly without kicking the player.

---

## 22. Security, SHA-256 Fingerprinting & Server Consent (`Lumen.security`)

### `Lumen.security.fingerprint(mod_id?)` & `list_fingerprints()`

**Summary:** Returns the canonical SHA-256 hex digest of your mod (or another loaded mod), or lists fingerprints for all loaded mods.

**How It Works & Full Reference:**
- Computed in pure Rust (FIPS 180-4 SHA-256 in `src/consent.rs`) over every file in the mod's `ModArchive` sorted lexicographically by path with explicit 64-bit length framing (`"lumen-archive-v1\0" || path_len || path || bytes_len || bytes`), guaranteeing identical hashes across OSes, zip tools, and filesystems.
- `list_fingerprints()` returns `Array<{ mod_id, sha256, file_count, total_bytes }>`.

### `Lumen.security.server_status(server_id)`

**Summary:** Queries the local trust store status (`"approved" | "pending" | "denied" | "unknown"`) for a multiplayer server's pushed mod bundle.

**How It Works & Full Reference:**
- Backed by `<instance_dir>/config/Lumen/_trusted_servers.json`.
- Whenever a server presents a mod bundle whose aggregate SHA-256 differs from a previously approved bundle (e.g. the server edited a script), Lumen automatically invalidates the old approval and transitions the server back to `"pending"` until the player explicitly re-approves via `/lumen trust <server_id>` (or removes it via `/lumen revoke <server_id>`).
