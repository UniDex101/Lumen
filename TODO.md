#### Tier 1 — Tech Mods (Mekanism / GregTech) — COMPLETE
| Area | Available in Sunrise SDK | Status in Lumen |
|---|---|---|
| **EU/t Energy, Custom Fluids & 3-Medium Cached Networks + Wireless Wormholes** | `FluidsRegistrar`, `ModFluidTanks`, `ENERGY`/`FLUIDS`/`ITEMS` caps, `TicketsRegistrar`, `Hooks::explosion_detonate` | **Done.** Standardized on `EU/t` (`eu_per_tick`, `generate_eu_per_tick`, `max_eu_in`, `max_eu_out`); added `Lumen.registry.register_fluid`, `Lumen.fluid.*`, and unified 3-medium (`energy` / `fluid` / `item`) isolated cached hidden networks + visible named wireless wormhole channels (`Lumen.network.*`) with automatic Sunrise `TicketController` chunk loading, Creeper/TNT/Wither explosion invalidation, and `_networks.json` persistence. |
| **Vanilla Crafting / Smelting / Tags / Data Packs** | `AddPackFindersEvent` (`ServerData`), vanilla datapacks | **Done.** Added `Lumen.recipes.add_shaped` / `add_shapeless` / `add_smelting`, `Lumen.tags.add_block` / `add_item` / `add_fluid`, `Lumen.loot.set_block_drop`, and `datapack::compile_data_pack` compiling mod `data/` trees + declarations to `<instance_dir>/datapacks/Lumen_Data/` and mirroring to `saves/*/datapacks/Lumen_Data/`. |
| **Creative Tabs** | `Hooks::build_creative_mode_tab_contents` | **Done.** All registered Lumen blocks (`with_item`) appear in `minecraft:functional_blocks` and standalone items in `minecraft:ingredients` (plus Creative Search). Upstream gap for custom mod tabs logged in `bug.md`. |
| **Item & Block Parts (Wrenches, Tools, Redstone)** | `ItemPart` (`use_item`, `use_on`), `BlockPart` (`block_signal`, `analog_output`) | **Done.** Wired `LumenItemPart` (`Lumen.events.on_item_use`, `on_item_use_on`) for Wrenches/Configurators and `BlockPart` (`Lumen.redstone.set_signal` / `get_signal` / `set_comparator` + automatic EU comparator readout). |
| **Chunk Loading & Wireless Wormholes** | `TicketsRegistrar` (`register_ticket_controller`), `ChunkRef::set_mod_forced` | **Done.** Wireless transmitters (`role = "transmitter"` / `channel` + `chunk_load = true`) automatically force-load their chunks via Sunrise's `TicketController` and release tickets when broken/exploded/unlinked. |
| **Persistent World / Mod Data** | `Hooks::level_save`, `Hooks::server_started` | **Done.** Added scoped per-mod persistent JSON KV storage (`Lumen.storage.get` / `set` / `delete` / `keys`) flushed to `<instance_dir>/config/Lumen/_storage/<mod_id>.json` and persisted on `level_save`. |

#### Tier 2 — Horror / ARG / Dweller Mods (Broken Script / `wonderland.jar`) — COMPLETE
| Area | Available in Sunrise SDK | Status in Lumen |
|---|---|---|
| **Carpet-Style Fake Players (Full Horror & Script Control)** | `ServerHost::fake_player`, `PlayerRef::simulate_move`, `PlayerRef::perform_action`, `PlayerRef::disconnect`, `PlayerRef::remove_fake` | **Done.** Built `Lumen.fake_player.*` (`src/fake_player.rs`): real connectionless `ServerPlayer` actors with full vanilla `LocalPlayer.aiStep` physics (`set_input`), real packet actions (`use_on`, `use_item`, `attack`, `break_block`, `place_block`, `give_item`, `swing`, `chat`), authentic join/leave announcements + Tab list presence, and 8 built-in Rust autopilot modes (`manual`, `walk_to`, `follow`, `stalk`, `freeze_on_sight`, `flee_on_sight`, `chase`, `mimic`). |
| **Custom Entities / Mobs + Renderers + AI** | `GeneralTypesRegistrar::declare_general_entity`, `EntityPart`, `Hooks::register_entity_renderers` (`EntityRenderer`) | **Done.** Built `Lumen.registry.register_entity` (`src/custom_entity.rs`) with articulated 3D cube `EntityRenderer` (head pitch/yaw, animated limb swing, full-bright glowing eyes, custom cube rigs + instant `"humanoid"` & `"tall_dweller"` presets) and server-side AI (`idle`, `stalk`, `freeze_on_sight`, `chase`). |
| **Atmosphere: Fog, Camera Shake, Screen Overlays / HUD & Boss Bars** | `Hooks::compute_fog_color`, `render_fog`, `camera_shake`, `gui_layer_pre`/`post` (`DrawContext`), `BossBarsServerHost` | **Done.** Built `Lumen.atmosphere.set_fog`/`reset_fog`, `Lumen.camera.shake`/`stop_shake`, `Lumen.hud.*` (`hide_layer`, `rect`, `gradient`, `text`, `sprite`, `vignette`, `scanlines` VHS filter, `glitch` static bars, `flash`), and `Lumen.boss_bar.*` (`darken_screen`, `create_world_fog`). |
| **Custom Audio Streams & Sound Interception** | `AudioClientHost::open_audio_stream` (raw PCM!), `Hooks::play_sound`, `ClientHost::play_local_sound`, `muffle_sounds` | **Done.** Built `Lumen.audio.*` (`src/audio.rs`): pure-Rust WAV decoder playing straight from mod archives (`play_wav`), built-in procedural horror/tech synth (`play_synth`: `drone`, `heartbeat`, `static`, `screech`, `hum`, `pink_noise`, waveforms + sweeps), raw PCM streams (`open_stream`/`push_pcm`), controllable local sound handles (`play_local`/`fade_sound`/`move_sound`/`set_sound_pitch`/`stop_sound`), OpenAL sound muffling (`muffle`/`unmuffle`), and zero-overhead `Hooks::play_sound` interception (`mute_music`, `mute_category`, `add_rule`). |
| **Particles, Lighting, Weather, Time & Explosions** | `level.send_particles`, `level.set_clock_time`, `level.set_weather`, `level.strike_lightning`, `level.explode`, `level.clip` | **Done.** Added `Lumen.world.spawn_particles`, `set_time`, `set_weather`, `set_weather_levels`, `strike_lightning`, `explode`, and `raycast` (`level.clip`). |
| **Entity / Player Manipulation & Line-of-Sight** | `EntityRef`, `LivingRef`, `PlayerRef`, `EntitySightBackend`, `LevelRef::entities_in` / `clip` | **Done.** Added `Lumen.entity.*` (`find_nearby`, `teleport`, `set_velocity`, `set_rotation`, `hurt`, `get_health`/`set_health`, `add_effect`, `set_name`, `remove`, `is_looking_at`) and `Lumen.player.*` (`get_health`/`set_health`, `hurt`, `teleport`, `add_effect`, `give_item`, `get_inventory`, `kick`, `action_bar`, `tab_list`, `is_looking_at` with real 3D eye-vector + block-occlusion raycast!). |
| **Custom Slash Commands & Rich Chat Styling** | `RegisterCommandsEvent`, `PlayerCommandEvent`, `TextStyle` (hex colors, bold, italic, `obfuscated` `§k`) | **Done.** Added `Lumen.commands.register(name, fn)` (`src/commands.rs`) and `Lumen.chat.send_styled` / `broadcast_styled` with full `TextStyle` (`color`, `bold`, `italic`, `underlined`, `strikethrough`, `obfuscated`). |

#### Tier 3 — Worldgen, Multi-Layer Block Textures, Dimensions & Multiplayer — COMPLETE
| Area | Available in Sunrise SDK | Status in Lumen |
|---|---|---|
| **Multi-Layer / Overlaying Block Textures & Tinting** | `Hooks::register_block_tint_sources` (`TintLayer`, `VanillaTint`), cutout multi-element models, 26.3 item `tints` | **Done.** `Lumen.registry.register_block` supports `layers`, `base_texture` + `overlay_texture`, `tint` (`#RRGGBB`), `tint_source` (`grass`/`foliage`/`water`/`redstone`), `render_type`, and inline `tags`. Base layers like `minecraft:block/stone` adapt live to any user resource pack, and `Lumen.worldgen.add_ore` with `overlay_texture` + `target_tag: "#stone"` auto-generates multi-layer ore variants on vanilla stones AND other mods' custom `#stone` blocks (inheriting their texture & tint)! |
| **Worldgen (Ores, Biomes, Biome Regions, Modifiers, Dimensions & Schematics)** | `BiomeModifiersRegistrar`, `BiomeRegionsRegistrar`, `DimensionsRegistrar`, `ChunkGenerator` | **Done.** Built `Lumen.worldgen.*` (`src/worldgen.rs`): `add_ore`, `add_biome`, `add_biome_region`, `add_mob_spawn`, `remove_mob_spawn`, `modify_biome`, `register_dimension` (with 4 stateless Rust `ChunkGenerator` presets: `void`, `flat`, `backrooms`, `islands` + vanilla `noise`), and runtime `place_schematic`. |
| **Client ↔ Server Custom Networking** | `PayloadsRegistrar::add_payload`, `PlayerRef::send_payload`, `ClientHost::send_payload_to_server` | **Done.** Built `Lumen.net.*` (`src/net.rs`): multiplexed bidirectional Play payload channel `lumen:script_msg` (`send_to_client`, `send_to_server`, `on_client`, `on_server`) with 256 KiB cap & 1:1 Luau/TS parity. |
| **Server-Pushed Consent Flow & Mod Fingerprinting** | Spec'd in `sunrise-lua-sandbox.md` §5E & `SERVER_FINGERPRINT.md` | **Done.** Built `src/consent.rs` + `Lumen.security.*`: pure-Rust SHA-256 canonical archive fingerprinting, per-server trust store (`_trusted_servers.json`) with automatic re-approval on bundle changes, and `/lumen fingerprint`, `/lumen trust`, `/lumen revoke` commands. |

#### Tier 4 — Upstream Sunrise Integration & Multi-Version Compatibility
1. **Native Content-Mod Packaging via `served_by = "lumen"` + `serves_content = true` (`sunrise#4162` / `#4209`) — DONE** — Enabled `serves_content = true` under `[native]` in `sunrise-mod.toml` (SDK `ba1f24e4ad`). Lumen now discovers content `.smod` packages declaring `served_by = "lumen"` via `cx.mods()` + `cx.package_files(pkg.id())` (scripts under `data/<mod_id>/lumen/`), granting each mod its own true namespace (`my_mod:<id>`), native Sunrise `assets/` & `data/` loading without duplicating into `Lumen_Mods`/`Lumen_Data`, and `--dev-mod` unzipped folder `/lumen reload` support alongside legacy drop-in `Lumen/` folders!
2. **Kid-Safe Sandbox Hardening & `/lumen panic` — DONE** — Removed `rquickjs`, `swc_ts_fast_strip`, `swc_common`, and `src/ts_vm.rs` so Lumen executes 100% sandboxed Luau (`.luau` / `.lua`) in-game (no C JS-engine attack surface when children download random mods via a Mod Manager UI). Added hard bounds on disk storage/config (`1 MB`, `256` keys, `64 KB` max value), directory VFS caps (`1 MB` script / `16 MB` asset / `128 MB` archive), audio (`0..=1` volume, `0.25..=4.0` pitch, `<= 8` streams, `<= 16` local handles, `<= 30s` synth, `<= 600t` muffle), visuals/camera (NaN/Inf rejection, FOV `0.2..=2.5`, shake `<= 2.0`, HUD overlays `<= 32`), world (`explode <= 16`, `particles <= 256`, `summon <= 16/tick`, `lightning <= 8/tick`, `fake_player <= 16/mod / 32 global`, chat `<= 512 chars / 32 lines/tick`), and `/lumen panic`.
3. **Wire `MenusRegistrar::register_menu_screen` in `Hooks::register` — DONE** — Declared custom Sunrise container menu definitions `data/lumen/sunrise/menu/machine_1.json` .. `machine_54.json`, wired `LumenMenuPart` and `build_lumen_menu_screen` via `reg.register_menu_screen` (`MenuScreenFactory`), and added an automatic centered grid layout fallback (`MenuLayout::default_for_slots`) for machines without `Lumen.layout.declare`. Also enforced per-mod namespace isolation (`id::NamespaceScopeGuard`) for `served_by = "lumen"` packages and added release metadata (`license = "MPL-2.0"`, `icon.png`, `page.toml`).
4. **Multi-Version Sunrise Abstraction Layer (26.3, 1.8, 1.7, 1.6, …)** — Since Sunrise maintains separate SDKs per game era (where vanilla block IDs and hook signatures differ), split Lumen's Sunrise bridge into thin version-adapter modules (`src/compat/v26_3.rs`, `src/compat/v1_8.rs`, `src/compat/v1_7.rs`, `src/compat/v1_6.rs`, etc.) behind a single stable `Lumen.*` API and canonical ID translation table, so Luau mods written for Lumen can run across almost every supported Sunrise version without rewriting mod code.
5. **Offline Lumen SDK CLI (`sdk/` -> `lumen` binary) — DONE** — Built the standalone `lumen-sdk` Rust CLI (`lumen new`, `lumen transpile`, `lumen check`, `lumen build`, `lumen update-types`, `lumen setup`, `lumen doctor`) with bundled `TypeScriptToLua` (`--luaTarget Luau`, `--noImplicitSelf`, `--noImplicitGlobalVariables`), refactored `lumen.d.ts` with `/** @noSelf */` ambient interfaces + runtime `JSON`/`console` shims, built-in Luau sandbox & namespace linter, deterministic flat `.smod` zip packer, and blank `icon.png` / omakase templates with zero Sunrise Rust toolchain required.
6. **Clean In-Game Lumen Mod Manager UI & Curated Index** — Safe browsing/install/uninstall UI built with kid-safe defaults, SHA-256 bundle verification, and one-click `/lumen panic` toggle.

Lumen.input.is_key_down(id)
Lumen.input.on_key_press(id, callback)
Lumen.input.on_key_release(id, callback)

Lumen.input.register_keybind(id, category, default_key)

Lumen.camera.set_fov(multiplier_factor)
Lumen.camera.get_fov()
Lumen.camera.reset_fov()
Lumen.camera.set_sensitivity_multiplier(factor)

# Baritone? Is that you?

Lumen.camera.set_camera_offset(x, y, z)
Lumen.camera.set_camera_rot(yaw, pitch, roll)

Lumen.client.get_base_fov()
Lumen.client.get_gui_scale()
Lumen.client.get_render_distance()
Lumen.client.set_smooth_camera(bool)

Lumen.events.on_unload()
Lumen.events.on_load()

---

# Stuff

* **Multi-mod FOV & Sensitivity stacking:** If two mods call `set_fov(multiplier_factor)` (e.g., a sprint-FOV mod and a zoom mod), storing a `HashMap<ModId, f32>` on the Rust side and multiplying them together (`base_fov * mod_a * mod_b`) prevents one mod from overwriting the other. When a VM unloads or crashes, simply dropping its entry from the map automatically restores the player's FOV and sensitivity without even needing `on_unload` to run cleanly.

* **Keybind ID namespacing:** Prefixing `id` internally with the mod's ID from `mod.toml` (e.g., `simple_zoom:zoom`) stops two mods from colliding if both register `"zoom"`.

* **Camera offset/rot ownership:** Unlike FOV multipliers, camera overrides (`set_camera_offset`, `set_camera_rot`) conflict directly if two mods try to control the camera at once—a simple priority or "last active lock wins" flag in Rust keeps freecam mods from fighting each other.
