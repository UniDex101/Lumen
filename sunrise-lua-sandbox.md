# Project Lumen: Sandboxed Luau Modding & Scripting Bridge for Sunrise / Horizon

## 1. Project Overview & Philosophy
**Lumen** is a native Rust mod for **Sunrise** (and **Horizon**) that embeds a strictly sandboxed **Luau** (`mlua`) runtime on top of the Sunrise native Mod SDK.

**Trust model (read this first):**  
**The Lua side is strictly sandboxed. Lumen itself is a native `.smod` that runs with full user rights, like every other native mod.** Users should treat the Lumen binary with the same level of trust as any other native Sunrise/Horizon mod.

* **Core Goal (Functional Parity via High-Level Abstractions):** Provide **1:1 creative capability parity**—allowing modders to build everything from Minescript-style client automation bots to full tech/content mods (custom blocks, multi-block machines, inventories, fluids, energy, 3D animated entities, and custom UIs)—without exposing raw Rust FFI pointers, memory unsafe code, or slow per-frame Rust↔Lua loops.
* **The Roblox / Luanti Model:** Lua scripts describe *what* should happen declaratively or react to game events (`on_tick`, `on_block_break`, `on_right_click`), while **Rust executes all heavy lifting** (voxel meshing, instanced 3D model animation, pipe/energy graph ticks, and rendering) at native speed.
* **Zero-Trust Security (Lua layer):** Unlike CPython or native Rust `.smod` binaries, Lumen *mods* (the Lua scripts) run in an isolated capability-based sandbox. Players can safely load community `.zip` / `.Lumen` mods or consented server-pushed scripts without risking session token theft, arbitrary file deletion, or OS command execution from the Lua side.
* **Client automation policy:** Minescript-style automation (`walk_to`, `mine_block`, inventory control, etc.) is **enabled by default only in singleplayer / offline / LAN**. On multiplayer servers it is disabled unless the player explicitly opts in for that specific server. This keeps the official distribution safe by default. Open-source forks can remove the restriction if desired.

---

## 2. Official Sunrise & Horizon SDK Reference Links
Use these official resources and CLI workflows when scaffolding and checking the native Rust bridge mod (`cargo clippy` / `cargo sunrise-mod`):

* **Sunrise Documentation Root:** https://playsunrise.net/docs
* **Sunrise Releases (Launcher, Nightly Builds & Mod SDK):** https://playsunrise.net/releases
* **Sunrise API Overview:** https://playsunrise.net/docs/api
* **Mod SDK Reference:** https://playsunrise.net/docs/modding/reference/sdk
* **SDK CLI Commands (`cargo sunrise-mod`):** https://playsunrise.net/docs/modding/reference/sdk/commands
* **Native Mod Concept & Structure:** https://playsunrise.net/docs/modding/concepts/native-route
* **Modding Recipes (Native Template):** https://playsunrise.net/docs/recipes
* **Checking a Mod Against a Build Surface:** https://playsunrise.net/docs/modding/how-to/native-mods/checking-a-mod-against-a-build
* **Testing a Mod:** https://playsunrise.net/docs/test-a-mod
* **Upstream Horizon Repository & Docs:** https://github.com/horizon-rust/horizon & https://playhorizon.dev/docs/api

### Sunrise SDK Workflow for the Native Bridge
1. Scaffold the native Rust bridge mod:
   ```bash
   cargo sunrise-mod new Lumen --template native
   ```

*(Generated API crates live in `.sunrise/sdk/` inside the project directory).*
2. Validate API compatibility and lint:

```bash
cargo clippy ; cargo sunrise-mod update # Checks compatibility if pinned build surface changes
```

---

## 3. System Architecture & Filesystem Layout

### Directory Structure (Linux / Cross-Platform Game Dir)

Sunrise separates compiled native Rust builds (`~/.local/share/sunrise/launcher/`) from runtime game data (`~/.local/share/sunrise/game/`). Lumen reads mods from `game/Lumen/` and stores per-mod configuration files in `game/config/Lumen/`:

```text
~/.local/share/sunrise/game/
├── assets/
├── config/
│   └── Lumen/
│       └── <mod_id>.toml          # Scoped per-mod config storage (managed by Rust)
├── mods/
│   └── Lumen.smod                 # The compiled Rust bridge mod (only native mod needed)
└── Lumen/                         # User & server Luau mods directory
    ├── mekanism_lite.zip          # Distributed single-file mod archive (also supports .Lumen)
    └── my_dev_mod/                # Unzipped directory for instant hot-reload during development
        ├── mod.toml               # Mod manifest (id, name, version, entry = "init.lua")
        ├── init.lua               # Entrypoint script
        ├── blocks/
        │   └── crusher.lua
        ├── models/
        │   └── crusher.gltf
        └── textures/
            └── crusher.png
```

### Layered Execution Stack

```text
  ┌─────────────────────────────────────────────────────────────────┐
  │ Sunrise / Horizon Core Engine (Rust)                            │
  │  - ECS World, Chunk Meshing, WGPU/Vulkan Renderer, Networking   │
  └───────────────────────────────┬─────────────────────────────────┘
                                  │ (Sunrise Mod SDK: .sunrise/sdk/)
  ┌───────────────────────────────▼─────────────────────────────────┐
  │ Lumen Native Bridge (Rust + `mlua` [luau] + `zip`)              │
  │  - Virtual In-Memory Archive VFS (`HashMap<String, Vec<u8>>`)   │
  │  - Isolated Luau VM per mod (`lua.sandbox(true)`)               │
  │  - Coroutine Scheduler (yield/resume on main game tick)         │
  │  - Native Primitives (Models, Tanks, Inventories, UI, Pathing)  │
  │  - Automation gate (offline/SP default)                         │
  │  - Server-push consent + reduced API                            │
  └───────────────────────────────┬─────────────────────────────────┘
                                  │ (Exposes `Lumen.*` global API)
  ┌───────────────────────────────▼─────────────────────────────────┐
  │ Sandboxed Luau Mod (`init.lua` + `require("blocks.crusher")`)   │
  └─────────────────────────────────────────────────────────────────┘
```

---

## 4. Security & Sandboxing Specification

### 4.1 Luau VM Hardening (`mlua` crate with `features = ["luau", "serialize"]`)

1. **Strict Stdlib Whitelist:**
Initialize the VM with **only** `StdLib::MATH | StdLib::TABLE | StdLib::STRING | StdLib::UTF8 | StdLib::COROUTINE | StdLib::BIT | StdLib::BUFFER`.
* Completely omit `os`, `io`, `package` (filesystem), `debug`, and `ffi`.
* Even if obfuscated malware uses ROT13/Base64 string concatenation (`_G["o".."s"]`), the lookup resolves to `nil`.

2. **Read-Only Sandbox Mode (`lua.sandbox(true)`):**
Freezes all built-in metatables (`string`, `math`, etc.) and isolates the global environment so mods cannot monkey-patch shared state or hijack other mods.
3. **Text-Only Chunk Compilation (`ChunkMode::Text`):**
Explicitly reject pre-compiled binary Luau bytecode in `load()` / `require()` to prevent bytecode-verifier memory corruption exploits. All `.lua` files must be compiled from plain-text source by Lumen's trusted compiler.
4. **One VM Instance Per Mod:**
Each mod runs in its own separate `Lua` state (`mlua::Lua`), preventing Mod A from hooking `Lumen.chat.send` or reading globals belonging to Mod B.
5. **Anti-Freeze Watchdogs (DoS Protection):**
* **Memory Cap:** `lua.set_memory_limit(64 * 1024 * 1024)` (64 MB per mod; configurable).
* **Instruction / Time Interrupt:** Use `lua.set_interrupt(...)` with a per-tick `Instant` deadline (e.g., max `2ms`–`5ms` per tick) to cleanly abort infinite loops (`while true do end`).

6. **Zero Auth / Session Leakage:**
Never expose Microsoft/launcher tokens, `account-secrets.keychain`, or raw HTTP sockets to Lua.

7. **Automation Restriction:**
Client automation primitives are gated behind an offline/singleplayer check by default. Multiplayer use requires explicit per-server player consent.

8. **Server-Pushed Script Model:**
- On join, if the server offers Lumen scripts, the client shows a consent prompt listing the requested API capabilities.
- Player may accept or deny. Deny results in a kick if the server requires the scripts (configurable, same model as resource packs).
- Acceptance is remembered per server.
- Accepted server-pushed VMs receive a reduced API surface relative to local mods.

### 4.2 Virtual Archive Loader & Custom `require()`

* **Supported Formats:** `.zip` (and `.Lumen` renamed zips) for distribution + plain folders for local development hot-reloading. *(Skip `.7z`/`.rar` to avoid solid-archive decompression latency and parser attack surface).*
* **In-Memory Virtual Filesystem:** On load, Rust reads the `.zip` archive once using the `zip` crate into an in-memory `HashMap<String, Vec<u8>>` keyed by normalized relative paths. Never extract untrusted mods to disk.
* **Archive Attack Mitigations:**
* **Zip Slip Protection:** Use `ZipFile::enclosed_name()` and reject any path containing `..`, leading `/`, or backslashes.
* **Zip Bomb Protection:** Wrap archive readers in `std::io::Read::take(MAX_BYTES)` (e.g., max `1 MB` per `.lua` file, `16 MB` per texture/model, `128 MB` total uncompressed archive size).

* **Custom `require(module_name)`:**
* Converts `"blocks.crusher"` -> `"blocks/crusher.lua"`.
* Looks up the key **only** inside that specific mod's `HashMap` (or shared `lib/` dependencies declared in `mod.toml`).
* Compiles with `ChunkMode::Text` and caches the result in a per-VM `loaded_modules` table.

---

## 5. High-Level `Lumen.*` API Surface (Target Feature Parity)

### A. Minescript-Parity Client Automation (Coroutine-Driven) — Offline / Singleplayer by Default

Blocking/sequential commands automatically yield the active Lua coroutine on the current tick and resume on subsequent game ticks—eliminating callback hell and thread races.

**Availability:** Enabled in singleplayer, offline, and LAN by default. Disabled on multiplayer servers unless the player has explicitly opted in for that server.

* `Lumen.player.walk_to(x, y, z)` / `Lumen.player.look_at(x, y, z)`
* `Lumen.player.mine_block(x, y, z)` / `Lumen.player.place_block(x, y, z, slot)`
* `Lumen.player.get_pos()` -> `{ x, y, z, yaw, pitch }`
* `Lumen.player.get_inventory()` / `Lumen.player.select_slot(slot)`
* `Lumen.chat.send(msg)` / `Lumen.chat.echo(local_msg)` (client-only feedback)
* `Lumen.world.get_block(x, y, z)`
* `Lumen.world.find_blocks(min_pos, max_pos, block_id)` *(Batch spatial query executed in Rust so Lua doesn't loop 32,768 times per chunk)*

### B. Event Hooks & Command Registration

* `Lumen.events.on_tick(fn(dt))`
* `Lumen.events.on_block_break(fn(event))` / `Lumen.events.on_block_place(fn(event))`
* `Lumen.events.on_interact(fn(event))`
* `Lumen.events.on_chat(fn(msg, sender))`
* `Lumen.commands.register(name, schema, fn(ctx, args))`

### C. Declarative Content Registration (Create / Mekanism Tier)

Lua registers definitions at startup; Rust handles rendering, physics, and ticking natively:

* `Lumen.registry.register_block(spec_table)`
* Supports custom `.gltf` / Blockbench models (`model = "models/crusher.gltf"`), textures (`textures/crusher.png`), hardness, rotation axes, and animations (`entity:set_angular_velocity(0, 30, 0)` interpolated on GPU by Rust).

* `Lumen.registry.register_item(spec_table)`
* **Machine & Logistics Primitives (Rust-backed):**
* `Lumen.machine.new_inventory(slots)`
* `Lumen.machine.new_fluid_tank(capacity_mb)`
* `Lumen.machine.new_energy_buffer(capacity_fe, max_io)`
* `Lumen.machine.register_recipe_processor(block_id, recipes)` *(Rust ticks progress and transfers items/fluids/energy natively, firing Lua callbacks only on state transitions like `on_craft_complete`).*

### D. Declarative UI / HUD & Scoped Config

* `Lumen.hud.draw_rect(...)`, `Lumen.hud.draw_text(...)`, `Lumen.gui.create_screen(layout_table)`
* `Lumen.config.load()` / `Lumen.config.save(table)` *(Serializes safely to `game/config/Lumen/<mod_id>.toml` in Rust).*
* Hot-reload command/keybind (`/Lumen reload`) that drops existing `Lua` VMs, re-reads `game/Lumen/`, and re-registers scripts cleanly without restarting Sunrise.

### E. Server-Pushed Mods

Server-pushed content follows a resource-pack-style consent flow:

1. Server offers one or more Lumen mods/scripts on join.
2. Client displays a prompt that includes:
   - Mod name / description
   - Explicit list of requested API capabilities (e.g., world queries, inventory access, chat, etc.)
3. Player accepts or denies.
4. If the server marks the content as required and the player denies, the player is kicked.
5. Decision is stored and remembered for that server.
6. Accepted server-pushed VMs are instantiated with a reduced API surface (subset of the full local-mod API).

---

## 6. Inter-Mod API (`Lumen.interop`) — Fabric/Forge-Level Compatibility for Sandboxed Luau

Isolated VMs are non-negotiable for zero-trust, but full mod ecosystems require controlled cross-mod communication (energy networks, item converters, recipe integration, shared capabilities, etc.). Lumen provides a **mediated inter-mod API** owned entirely by the Rust bridge. No Lua state ever shares memory, globals, or metatables with another. All calls cross the VM boundary through Rust proxies that enforce the same memory limits, instruction budgets, and interrupt watchdogs already applied to normal script execution.

### Design Goals
- **Capability-based & declarative**: Exports are declared in `mod.toml` and can only be published for those names.
- **Load-order independent**: Imports succeed or return `nil` cleanly; no hard crashes if a soft dependency is missing.
- **Zero shared mutable state**: All data crossing the boundary is serialized (or passed by value). Functions become Rust-mediated proxies.
- **Performance**: Hot paths (energy transfer, inventory ops) stay in Rust when possible; Lua callbacks are only invoked on meaningful state transitions.
- **KubeJS / Fabric API / NeoForge inter-mod parity**: Support both direct API imports and a global event bus.

### 6.1 Declaration in `mod.toml`

```toml
[mod]
id = "mekanism_lite"
name = "Mekanism Lite"
version = "1.0.0"
entry = "init.lua"

# Optional soft dependencies (informational + load ordering hint)
depends = ["lumen"]                  # Lumen itself is always required
optional_depends = ["projecte_lite"]

# Explicit export surface (only these names can be exported)
exports = ["energy", "gas", "recipe"]

# Optional import requests (used for documentation & future static analysis)
imports = [
  { mod = "projecte_lite", api = "emc", optional = true }
]
```

### 6.2 Exporting an API

```lua
-- mekanism_lite/init.lua
local EnergyAPI = {
  -- Rust will wrap these into proxies when imported
  get_stored = function(pos)
    local machine = Lumen.machine.get(pos)
    return machine and machine.energy:get() or 0
  end,

  extract = function(pos, amount, simulate)
    local machine = Lumen.machine.get(pos)
    if not machine then return 0 end
    return machine.energy:extract(amount, simulate)
  end,

  insert = function(pos, amount, simulate)
    local machine = Lumen.machine.get(pos)
    if not machine then return 0 end
    return machine.energy:insert(amount, simulate)
  end,

  -- Optional: register a capability provider for spatial queries
  can_connect = function(pos, side) return true end
}

Lumen.interop.export("energy", EnergyAPI)
```

Rust stores a reference to the exporting mod’s VM + a table of function IDs. The actual Lua functions stay inside their original sandbox.

### 6.3 Importing an API

```lua
-- projecte_compat/init.lua
local energy = Lumen.interop.import("mekanism_lite", "energy")

if energy then
  Lumen.events.on_tick(function(dt)
    -- Example: convert EMC into FE at a fixed rate
    local pos = { x = 10, y = 64, z = 10 }
    local extracted = energy.extract(pos, 1000, false)
    if extracted > 0 then
      -- do EMC logic...
    end
  end)
else
  Lumen.chat.echo("Mekanism Lite not found – energy compat disabled")
end
```

`import` returns either a proxy table or `nil`. Calling a missing method on the proxy is a safe no-op that returns `nil`.

### 6.4 Event Bus (Loose Coupling)

For cases where you don’t want a hard API dependency:

```lua
-- Any mod
Lumen.events.on("mekanism:energy_changed", function(pos, delta)
  print("Energy changed at", pos.x, pos.y, pos.z, "by", delta)
end)

-- Emitting (from the owning mod or from Rust)
Lumen.events.emit("mekanism:energy_changed", pos, delta)
```

Events are delivered by the Rust scheduler on the next tick (or immediately if already on the main thread). Receivers run under their own interrupt budgets.

### 6.5 Capability Registry (Spatial / Typed Lookups)

Inspired by Forge’s capability system and Fabric’s API lookups:

```lua
-- Register a provider (usually done once at startup)
Lumen.interop.register_capability("fe", function(pos, side)
  local machine = Lumen.machine.get(pos)
  if machine and machine.energy then
    return machine.energy   -- returns a Rust-backed energy buffer handle
  end
  return nil
end)

-- Query from any mod
local buffer = Lumen.interop.query_capability("fe", pos, side)
if buffer then
  buffer:insert(500)
end
```

Rust maintains the capability map. Providers are called under the provider’s interrupt budget; the returned handle is a safe Rust object (inventory, tank, energy buffer, etc.).

### 6.6 Security & Sandbox Guarantees

- Export tables are frozen after registration.
- Every cross-VM function call:
  - Runs inside the *target* mod’s interrupt / memory budget.
  - Serializes arguments and return values (tables are deep-copied; userdata becomes handles).
  - Can be aborted cleanly if the target mod exceeds its time slice.
- A mod can only export names listed in its `mod.toml`.
- Imports never grant access to the target mod’s global environment or other exports.
- Optional: `Lumen.interop.require_version("mekanism_lite", ">=1.2.0")` for hard version checks.

### 6.7 Rust Implementation Sketch (inside Lumen bridge)

```rust
// Pseudocode – lives in the native Lumen mod
struct InteropRegistry {
  exports: HashMap<(ModId, String), ExportEntry>,
  capabilities: HashMap<String, Vec<CapabilityProvider>>,
}

struct ExportEntry {
  owner: ModId,
  functions: HashMap<String, LuaFunction>, // or function IDs
}

// export() / import() / query_capability() are mlua-bound methods
// that perform the mediation, serialization, and budget checks.
```

This design gives Lumen the same practical power as Fabric API + KubeJS events while remaining strictly sandboxed. A third-party “Mekanism ↔ ProjectE” compat mod can be written entirely in Luau without any native code or sandbox escape.

---

## 7. Implementation Milestones for Grok VM

1. **Scaffold & Build Check:** Initialize the native Sunrise mod project (`cargo sunrise-mod new Lumen --template native`), add `mlua` (`luau`, `serialize`), `zip`, and `toml` to `Cargo.toml`, and verify `cargo clippy` passes against `.sunrise/sdk/`.
2. **Sandboxed VM & VFS Loader:** Implement the `ModArchive` in-memory `HashMap` loader (with `enclosed_name()` and `Read::take` limits), `ChunkMode::Text` compiler, `lua.sandbox(true)`, memory/interrupt caps, and custom in-memory `require()`.
3. **Tick Loop & Coroutine Scheduler:** Hook into Sunrise's client tick event to resume yielded automation coroutines and dispatch `Lumen.events.*` callbacks.
4. **Core Minescript API:** Bind `Lumen.player`, `Lumen.world`, and `Lumen.chat` to Sunrise's host API (`Host::entity_position`, block queries, chat). Gate automation behind offline/singleplayer check by default.
5. **Declarative Content & Hot-Reload:** Add `Lumen.registry` (blocks/items/models from VFS bytes), scoped `Lumen.config`, and `/Lumen reload`.
6. **Inter-Mod API:** Implement `Lumen.interop` (export/import, event bus, capability registry) with full mediation, serialization, and budget enforcement. Add corresponding `mod.toml` fields and hot-reload support for exports.
7. **Server-Pushed Consent Flow:** Implement join-time prompt (with API surface display), per-server decision memory, reduced API for server VMs, and optional kick-on-deny.
