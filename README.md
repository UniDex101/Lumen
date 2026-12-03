<div align="center">
  <img src="./svgs/logo_supported.svg" alt="Logo" width="60%">
</div>
<div align="center">
  <img src="./svgs/banner-darkmode.svg#gh-dark-mode-only" alt="Banner" width="60%">
  <img src="./svgs/banner-lightmode.svg#gh-light-mode-only" alt="Banner" width="60%">
</div>

**Sandboxed Luau Modding Engine for Sunrise / Horizon**

> **Luau scripts are strictly sandboxed and kid-safe. Lumen itself is a native `.smod` that runs with normal Sunrise native mod permissions.**

Lumen is a native Rust Sunrise mod that embeds an isolated, Roblox-style sandboxed **Luau** (`mlua`) runtime on top of the Sunrise Mod SDK. Mod authors ship safe **Luau** (`.luau` / `.lua`) scripts directly **or** write in **TypeScript** against `lumen.d.ts` and transpile offline to `.luau` using the bundled **`lumen` SDK CLI** (**no QuickJS / JS engine in-game**), while Rust handles the heavy lifting: cached 3-medium logistics networks, custom machine GUIs, PCM audio synthesis/streaming, persistence, hard safety limiters, and Sunrise SDK hooks.

**Long-term vision:**
1. **100% creative capability parity with Sunrise's native SDK** — capable of powering both **Mekanism / GregTech-tier tech & automation mods** and **Broken Script / `wonderland.jar` / Dweller-tier horror & ARG mods**.
2. **Write once, run across Sunrise versions** — Sunrise ships separate SDKs per game version (26.3, 1.8, 1.7, 1.6, …) because vanilla block IDs and APIs differ across eras. Lumen aims to act as a **stable version-abstraction layer** so mods written against `Lumen.*` can run across almost every supported Sunrise version without modders maintaining 10 forks.

---

## Current Progress

| Tier | Focus | Status |
|------|-------|--------|
| **Core Runtime** | Sandboxed **Luau-only** in-game runtime (`.luau` / `.lua`), kid-safe resource limiters + `/lumen panic`, cross-mod event bus, auto resource pack & datapack compilers | **Complete** |
| **Tier 1 — Tech Mods** | `EU/t` energy, custom fluids, 3-medium isolated cached hidden networks + visible wireless wormholes with chunk loading, custom Machine GUIs, vanilla recipes/tags/loot, Creative tabs, wrenches/redstone, persistent storage | **Complete** |
| **Tier 2 — Horror / ARG / Dweller** | Audio Engine (`Lumen.audio.*`), Carpet-style Fake Players (`Lumen.fake_player.*`), Custom Entities/Dwellers (`register_entity` + 3D `EntityRenderer`), Atmosphere (fog/shake/HUD/VHS/glitch/boss bars), Particles/Weather/Time/Explosions/Raycast, Entity & Player manipulation + 3D Line-of-Sight, Custom `/commands` & Styled/Obfuscated `§k` Chat | **Complete** |
| **Tier 3 — Worldgen, Multi-Layer Textures & Multiplayer** | Multi-layer cutout/tinted block textures & automatic `#stone` cross-mod tag ores, custom biomes & BiomeRegions, custom dimensions (`void` / `flat` / `backrooms` / `islands` + `noise`), schematics, client ↔ server `lumen:script_msg` payloads (`Lumen.net.*`), SHA-256 mod fingerprinting & per-server consent store (`Lumen.security.*`) | **Complete** |
| **Tier 4 — Upstream Integration & SDK Tooling** | `served_by = "lumen"` + `serves_content = true` (`sunrise#4162`), custom Machine GUI `MenuScreenFactory` (`lumen:machine_1..54`), per-mod namespace isolation, & offline **Lumen SDK CLI (`lumen` + TS→Luau transcoder)** **Done**; multi-version Sunrise adapters in progress | **Active** |

See [DOCUMENTATION.md](./DOCUMENTATION.md) for the complete API & internals reference, [agents.md](./agents.md) for AI agent contributor/modder guidelines, [TODO.md](./TODO.md) for the tiered roadmap, and [bug.md](./bug.md) for tracked Sunrise SDK friction & known issues.

---

## What Works Today

### Runtime, Kid-Safe Sandbox & Assets
- **100% Luau-Only In-Game Runtime:** Powered by Roblox's battle-tested **Luau** (`mlua`, `.luau` / `.lua`, text-only chunks — precompiled bytecode, `.js`, and raw `.ts` are rejected in-game; TypeScript authors use the offline [`lumen` SDK CLI](./sdk/) to transpile `.ts` → `.luau` before shipping).
- **Per-Mod Namespace Isolation:** Every `served_by = "lumen"` package is strictly isolated to its own `<pkg_id>:*` namespace (cannot spoof `lumen:*` or another mod's IDs), and fluids, entities, block entities, dimensions, and biome modifiers preserve `<pkg_id>:<name>`.
- **Kid-Safe Sandbox & Resource Limiters:** Zero `os`, `io`, `package`, `debug`, `ffi`, filesystem, or socket access; 64 MB VM memory cap; 5 ms per-tick CPU watchdog; **1 MB** storage/config disk cap per mod (256 keys, 64 KB max value); audio clamped to `0.0..=1.0` volume, `0.25..=4.0` pitch, `<= 8` streams & `<= 16` local handles per mod; explosions capped at radius `16`; particles capped at `256` per call; fake players capped at `16` per mod / `32` global; entity summons (`16`/tick) & lightning (`8`/tick) throttled; HUD overlays capped at `32` per mod with NaN/Inf rejection on all camera/FOV inputs.
- **Offline Lumen SDK CLI (`sdk/`):** Single `lumen` binary supporting `lumen new` (TypeScript or `--luau` omakase defaults), `lumen transpile` (`TypeScriptToLua` targeting `Luau`), `lumen check` (TS typecheck + Luau sandbox & namespace linting + size caps), and `lumen build` (flat Sunrise `.smod` zip packer with zero Rust toolchain required).
- **Native Content `.smod` Support (`sunrise#4162`):** Ships with `serves_content = true`! Any content `.smod` declaring `served_by = "lumen"` in `sunrise-mod.toml` (with Luau scripts under `data/<mod_id>/lumen/`) gets its own true namespace (`my_mod:<id>`), native asset/datapack loading, launcher visibility, and `--dev-mod` hot reload!
- **Cross-Mod Interop (`Lumen.interop`) & Event Bus (`Lumen.events`):** Luau mods seamlessly export/import APIs and emit/listen to cross-mod events across isolated VM boundaries.
- **Auto-Compiled Drop-In Assets (`resourcepacks/Lumen_Mods/`):** For drop-in `Lumen/` folder mods, merges textures, models, blockstates, `lang/en_us.json`, and `sounds.json` (auto-registering `.ogg` files), generates missing blockstates/models/26.3 item defs, and embeds a `lumen:block/err` fallback PNG.
- **Hot Reload, Emergency Panic & Commands:** `/lumen reload`, `/lumen panic` *(instant kill-switch stopping all Luau VMs, audio, HUD overlays, camera overrides, and fake players)*, `/lumen list`, `/lumen fingerprint`, `/lumen trust`, `/lumen revoke`, `/lumen help`.

### Tier 1 — Tech Mods (Mekanism / GregTech Foundation)
- **`EU/t` Energy & Custom Fluids:** Standardized on `EU/t` (`eu_per_tick`, `generate_eu_per_tick`, `max_eu_in`, `max_eu_out`); custom tank-only gases/steam and in-world flowing liquids via `Lumen.registry.register_fluid` (`FluidsRegistrar`) and `Lumen.fluid.*` (`ModFluidTanks`).
- **3-Medium Cached Hidden Networks (`src/network.rs`):** Strictly isolated **Energy (`EU/t`)**, **Fluid (`mB/t`)**, and **Item (`items/t`)** logistics graphs. Adjacent pipes/cables of different mediums never cross-connect; 32+ twisted cables collapse into a single cached network with zero per-tick 6-neighbor world scanning. Rebuilt lazily only on `block_changed`, `break_block`, `explosion_detonate` (Creepers/TNT/Withers), or `Lumen.io.set`.
- **Visible Wireless Wormhole Channels + Auto Chunk Loading:** Named channels (`Lumen.network.set_channel` / `list_channels` / `info` or `role = "transmitter"`) teleport EU, fluids, or items across any distance or dimension, automatically force-loading chunks via Sunrise's `TicketController` (`ChunkRef::set_mod_forced`). Topology persists in `config/Lumen/_networks.json`.
- **Custom Machine GUIs (`Lumen.layout.declare`):** Declarative slot positions, vertical/horizontal progress & energy bars, clickable buttons, and tooltips rendered via Sunrise's `MenusRegistrar::register_menu_screen` against `lumen:machine_1`..`lumen:machine_54` (plus automatic centered grid fallback when no layout is declared).
- **Declarative Machine Recipes & Fuel Generators:** `Lumen.machine.declare` + `register_recipes` run in native Rust ticks.
- **Vanilla Crafting, Smelting, Tags, Loot & Data Packs:** `Lumen.recipes.*`, `Lumen.tags.*`, `Lumen.loot.*`, plus mod `data/` trees compiled into `datapacks/Lumen_Data/` and mirrored to existing worlds.
- **Creative Tabs, Wrenches/Tools, Redstone & Persistent Storage:** Blocks/items auto-injected into Creative tabs, `LumenItemPart` (`on_item_use` / `on_item_use_on`), `BlockPart` (`Lumen.redstone.*` + EU comparator output), and scoped persistent per-mod KV storage (`Lumen.storage.*`).

### Tier 2 — Horror / ARG / Dweller Mods & Carpet Fake Players
- **Carpet-Style Fake Players (`Lumen.fake_player.*`):** Real connectionless `ServerPlayer` actors via `ServerHost::fake_player` + vanilla `LocalPlayer.aiStep` physics (`set_input`, gravity, jumping, sneaking, sprinting), real packet actions (`use_on`, `use_item`, `attack`, `break_block`, `place_block`, `give_item`, `swing`, `chat`), join/leave announcements + Tab list presence, and 8 built-in Rust autopilot modes (`manual`, `walk_to`, `follow`, `stalk`, `freeze_on_sight`, `flee_on_sight`, `chase`, `mimic`).
- **Custom Entities / Dwellers (`Lumen.registry.register_entity`):** Real namespaced Sunrise entity types with articulated 3D cube `EntityRenderer` (head pitch/yaw, limb swing, full-bright glowing eyes, custom cube rigs + instant `"humanoid"` & `"tall_dweller"` presets) and server-side AI (`idle`, `stalk`, `freeze_on_sight`, `chase`).
- **Atmosphere, Fog, Camera Shake, HUD / Jumpscare Overlays & Boss Bars:** `Lumen.atmosphere.set_fog` / `reset_fog`, `Lumen.camera.shake`, `Lumen.hud.*` (`hide_layer`, `rect`, `gradient`, `text`, `sprite`, `vignette`, `scanlines` VHS filter, `glitch` static bars, `flash`), and `Lumen.boss_bar.*` (with `darken_screen` & `create_world_fog`).
- **Audio Engine (`Lumen.audio.*`):** Direct `.wav` streaming from mod archives (`play_wav`), procedural horror/tech synth (`drone`, `heartbeat`, `static`, `screech`, `hum`, `pink_noise`, waveforms + sweeps), raw PCM streams, controllable local sound handles (`SoundRef`), OpenAL muffling, and zero-overhead `Hooks::play_sound` interception (`mute_music`, `mute_category`, wildcard `add_rule`).
- **World, Entity & Player Control + Line-of-Sight + Custom Commands:** `spawn_particles`, `set_time`, `set_weather`, `strike_lightning`, `explode`, `raycast`, `find_nearby`, `hurt`/`set_health`/`add_effect`/`give_item`/`kick`/`action_bar`/`tab_list`, real 3D eye-vector + occlusion `is_looking_at`, `Lumen.commands.register`, and styled/obfuscated (`§k`) chat.

### Tier 3 — Multi-Layer Block Textures, Worldgen, Dimensions & Multiplayer
- **Multi-Layer / Overlaying Block Textures & Tinting (`Hooks::register_block_tint_sources`):** `Lumen.registry.register_block` supports `layers`, `base_texture` + `overlay_texture`, constant RGB `tint` (`#RRGGBB`), vanilla biome/state `tint_source` (`grass`/`foliage`/`water`/`redstone`), `render_type`, and 26.3 inventory `tints`. Base layers like `minecraft:block/stone` adapt live to any user resource pack.
- **Dynamic Cross-Mod `#stone` Tag Ores & Worldgen (`Lumen.worldgen.*`):** `add_ore` with `overlay_texture` + `target_tag: "#stone"` automatically expands multi-layer cutout ore variants onto vanilla stones **and** other Lumen mods' custom `#stone`-tagged blocks (inheriting their texture and tint!), emits `configured_feature` / `placed_feature` datapack JSONs, and registers Sunrise `BiomeModifier`s. Also includes `add_biome`, `add_biome_region`, `add_mob_spawn`, `remove_mob_spawn`, `modify_biome`, and runtime `place_schematic`.
- **Custom Dimensions & Built-In Rust ChunkGenerators:** `Lumen.worldgen.register_dimension` ships with 4 stateless Rust `ChunkGenerator` presets (`void`, `flat`, `backrooms`, `islands`) plus vanilla `minecraft:noise`.
- **Client ↔ Server Custom Payloads (`Lumen.net.*`):** Multiplexed bidirectional `lumen:script_msg` Play channel via Sunrise's `PayloadsRegistrar` (`send_to_client`, `send_to_server`, `on_client`, `on_server`).
- **Mod Archive Fingerprinting & Server Consent (`Lumen.security.*`):** Pure-Rust canonical SHA-256 archive fingerprinting, per-server trust store (`config/Lumen/_trusted_servers.json`) with automatic re-approval on bundle changes, and `/lumen fingerprint` / `/lumen trust` / `/lumen revoke`.

---

## Quick Start

### 1. For Players / Installing Lumen
1. Download or build `lumen.smod` (`cargo sunrise-mod build` -> `target/sunrise-mod/lumen.smod`) and place it in your Sunrise `sunrise-native-mods/` folder.
2. Add any Lumen content `.smod` mods (or drop-in folders inside `<instance_dir>/Lumen/`).
3. In multiplayer or when trying unfamiliar mods, use `/lumen fingerprint`, `/lumen trust`, and **`/lumen panic`** *(emergency instant mute/stop)*.

### 2. For Mod Authors & AI Agents (`lumen` SDK CLI — Zero Rust Required!)

Install the offline `lumen` CLI once (`Node.js` is only needed when using TypeScript → Luau transpilation):
```bash
cargo install --path sdk
# Or pre-warm the transpiler cache:
lumen setup && lumen doctor
```

**TypeScript Workflow (Recommended for IDEs & AI Agents):**
```bash
lumen new my_tech_mod          # Scaffolds sunrise-mod.toml (served_by="lumen"), ts/init.ts, tsconfig.json, lumen.d.ts, icon.png
cd my_tech_mod
lumen check                    # Runs strict TypeScript check + TSTL Luau transpiler + sandbox/namespace lint
lumen build                    # Outputs target/lumen/my_tech_mod.smod ready for Sunrise
```
Inside `ts/init.ts`, register every resource under your own mod ID namespace (`my_tech_mod:*`):
```ts
const BLOCK_ID = "my_tech_mod:generator";

Lumen.registry.register_block({
  id: BLOCK_ID,
  display_name: "Mini Generator",
  template: "minecraft:iron_block",
  hardness: 3.0,
});
```

**Direct Luau Workflow (Zero Node.js Needed):**
```bash
lumen new my_luau_mod --luau   # Scaffolds pure data/my_luau_mod/lumen/init.luau + mod.toml + sunrise-mod.toml
cd my_luau_mod
lumen check && lumen build     # Validates & packs target/lumen/my_luau_mod.smod
```

> **Quick Playtesting:** Run Sunrise with `--dev-mod ./my_tech_mod` (and press `/lumen reload` in-game after running `lumen transpile`), OR copy `target/lumen/<id>.smod` into your game's mod directory alongside `lumen.smod` in `sunrise-native-mods/`.
> **Quick Drop-In Alternative:** You can still drop a folder or `.zip`/`.lumen` directly into `<instance_dir>/Lumen/my_mod/` using `lumen:<mod>/<name>` IDs with a `[mod]` `mod.toml`.

---

## Trust Model

- **Luau scripts** are strictly sandboxed — no filesystem, processes, sockets, or launcher tokens, plus hard caps on audio, particles, explosions, storage, overlays, camera effects, and `/lumen panic`.
- **The Lumen `.smod`** is a standard native Rust Sunrise mod and runs with normal native mod permissions.

---

## Project Layout

```text
src/
  lib.rs            Sunrise Hooks, ServedPackage (#4162), BlockEntityPart, BlockPart, ItemPart, MenuPart, EntityPart
  api.rs            Luau Lumen.* bindings (Core + Tier 1 + summon/lightning quotas)
  api_tier2.rs      Luau Lumen.* bindings (Tier 2 Horror / Fake Players)
  api_tier3.rs      Luau Lumen.* bindings (Tier 3 Worldgen / Net / Security)
  tier2_ops.rs      Tier 2 host operation dispatcher (explosions/particles/world/entities/HUD)
  tier3_ops.rs      Tier 3 operation & multi-layer BlockSpec dispatcher
  vm.rs             Sandboxed Luau VM setup (64 MB cap, 5ms watchdog, text-only chunks)
  interop.rs        Cross-mod Luau export/import registry (serde_json marshaling)
  events.rs         Cancellable hooks, custom commands & cross-mod event bus
  registry.rs       Block, item & enchantment registration queues
  machine.rs        Machine specs, roles, containers & fallback inventory
  recipe.rs         Declarative machine recipe processor & fuel generator ticker
  layout.rs         Declarative Machine GUI specs -> Sunrise MenuScreenLayout
  network.rs        3-medium isolated cached hidden networks + wireless wormholes & chunk loading
  energy.rs         EU/t energy fallback storage
  fluid.rs          Custom fluid registration & multi-tank fluid storage
  redstone.rs       Per-position redstone & comparator signal overrides
  audio.rs          Tier 2 Audio Engine (WAV decoder, synth, pull-based AudioStream, clampers)
  atmosphere.rs     Tier 2 Fog, Camera Shake (ViewTransform), HUD/VHS/Glitch overlays, Boss Bars & Rich Text
  fake_player.rs    Tier 2 Carpet-style Fake Players (ServerHost::fake_player, physics, horror AI, caps)
  custom_entity.rs  Tier 2 Custom Entities / Dwellers & articulated 3D cube EntityRenderer
  commands.rs       Tier 2 Custom slash command registry (Lumen.commands.register)
  worldgen.rs       Tier 3 Ores, multi-layer #stone variants, Biomes, Regions, Dimensions & ChunkGenerators
  net.rs            Tier 3 Client <-> Server bidirectional custom payload channel (lumen:script_msg)
  consent.rs        Tier 3 Pure-Rust SHA-256 archive fingerprinting & per-server trust store
  assets.rs         Client resource pack compiler (resourcepacks/Lumen_Mods/)
  datapack.rs       Vanilla recipes, tags, loot & data/ compiler (datapacks/Lumen_Data/)
  storage.rs        Quota-enforced persistent per-mod JSON KV store (Lumen.storage, 1 MB cap)
  config.rs         Quota-enforced per-mod TOML config loader (1 MB cap)
  client_state.rs   Keybinds, finite-clamped FOV multipliers, camera offsets/rotations
  manifest.rs       mod.toml parser
  vfs.rs            Sandboxed zip/directory/PackageFiles reader with size caps
  id.rs             Resource location validation
lumen.d.ts          TypeScript declarations (@noSelf ambient interfaces) for offline TS -> Luau SDK workflows
sdk/                Standalone `lumen` CLI crate + TypeScriptToLua (Luau target) offline transpiler
data/lumen/sunrise/menu/  Custom Sunrise container menu definitions (`machine_1.json` .. `machine_54.json`)
DOCUMENTATION.md    Complete API & internals reference (Summary + thorough mechanics for every feature)
agents.md           Guide for AI coding agents working on Lumen or authoring Lumen mods
TODO.md             Tiered capability roadmap (Tech -> Horror -> Worldgen/MP -> Upstream/Multi-version)
bug.md              Tracked Sunrise SDK bugs, limitations & workarounds
```

---

## References

- [Sunrise Documentation](https://playsunrise.net/docs)
- [Mod SDK Reference](https://playsunrise.net/docs/modding/reference/sdk)
- [Horizon](https://github.com/horizon-rust/horizon)
