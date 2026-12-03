//! Lumen: Sandboxed Luau modding bridge for Sunrise / Horizon.
//!
//! Native Rust host bridge embedding isolated, Roblox-grade sandboxed Luau (`mlua`)
//! VMs per mod, with cross-mod interop (`Lumen.interop`), a cross-mod event bus,
//! persistent block-entity machines & 3-medium cached networks, custom machine GUIs,
//! `#4162` `served_by = "lumen"` content `.smod` support, and kid-safe binding limiters.

mod api;
mod api_tier2;
mod api_tier3;
mod assets;
mod atmosphere;
mod audio;
mod client_state;
mod commands;
mod config;
mod consent;
mod custom_entity;
mod datapack;
mod energy;
mod events;
mod fake_player;
mod fluid;
mod id;
mod interop;
mod io;
mod layout;
mod machine;
mod manifest;
mod net;
mod network;
mod recipe;
mod redstone;
mod registry;
mod scheduler;
mod storage;
mod tier2_ops;
mod tier3_ops;
mod vfs;
mod vm;
mod worldgen;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use mod_api::{
    self, AnalogOutputEvent, Block, BlockChangedEvent, BlockEntityPart, BlockEntityTickEvent,
    BlockMetadata, BlockPart, BlockSignalEvent, BreakBlockEvent, BuildCreativeModeTabContentsEvent,
    CameraPositionEvent, ClientHost, ClientTickPostEvent, Command, ComputeFogColorEvent,
    ComputeFovModifierEvent, CreativeTabPlacement, CreativeTabVisibility, ExplosionDetonateEvent,
    Flow, GeneralEntityCategory, GeneralSavePolicy, GuiLayerPostEvent, GuiLayerPreEvent, Hooks,
    Host, HostBlockStates, HostSide, Identifier, InputKeyEvent, InteractionResult, Item, ItemPart,
    ItemStack, KeyMappingPreEvent, KeyRegistration, LevelHost, LevelRandomHost, LevelSaveEvent,
    MenuButtonEvent, MenuPart, MenuScreen, MenuScreenFactory, MenuScreenFrame, MenuScreenOpen,
    ModContainer,
    ModEnergyBuffer, ModFluidTanks, PlaySoundEvent, PlayerCommandEvent, PlayerLoggedInEvent,
    RegisterBlockTintSourcesEvent, RegisterCommandsEvent, RegisterEntityRenderersEvent, Registrar,
    RegistrationContext, RenderFogEvent, RenderViewTransformEvent, RightClickBlockEvent,
    ServerChatEvent, ServerHost, ServerStartedEvent, ServerTickEvent, ServerTickPhase, Tag, Text,
    TintLayer, UseItemEvent, UseOnEvent, VanillaTint, WorldFluid,
};

use events::ModEvents;
use manifest::ModManifest;
use network::Pos;
use recipe::{MachineTickState, SimpleStack};
use scheduler::ModScheduler;
use vfs::ModArchive;
use vm::LumenVm;

struct LoadedMod {
    vm: Arc<LumenVm>,
    scheduler: ModScheduler,
    events: ModEvents,
}

impl LoadedMod {
    fn tick(&self, dt: f64) {
        self.scheduler.tick(&self.vm, dt);
    }

    fn drain_chat(&self, out: &mut Vec<String>) {
        if let Ok(mut q) = self.scheduler.chat_queue.lock() {
            out.append(&mut *q);
        }
    }

    fn dispatch_block_break(&self, pos: [i32; 3], block: &str, dim: &str) -> bool {
        self.events.dispatch_block_break(&self.vm, pos, block, dim)
    }

    fn dispatch_block_changed(&self, pos: [i32; 3], old_block: &str, new_block: &str, dim: &str) {
        self.events
            .dispatch_block_changed(&self.vm, pos, old_block, new_block, dim);
    }

    fn dispatch_interact(
        &self,
        pos: [i32; 3],
        block: &str,
        player: &str,
        hand: &str,
        face: &str,
        dim: &str,
    ) -> bool {
        self.events
            .dispatch_interact(&self.vm, pos, block, player, hand, face, dim)
    }

    fn dispatch_chat(&self, username: &str, message: &str) -> bool {
        self.events.dispatch_chat(&self.vm, username, message)
    }

    fn dispatch_player_join(&self, name: &str, uuid: u128) {
        self.events.dispatch_player_join(&self.vm, name, uuid);
    }

    fn dispatch_custom(&self, evt: &events::BusEvent) {
        self.events.dispatch_custom(&self.vm, evt);
    }

    fn dispatch_item_use(&self, item: &str, player: &str, hand: &str) -> bool {
        self.events.dispatch_item_use(&self.vm, item, player, hand)
    }

    fn dispatch_item_use_on(
        &self,
        item: &str,
        pos: [i32; 3],
        face: &str,
        player: &str,
        hand: &str,
    ) -> bool {
        self.events
            .dispatch_item_use_on(&self.vm, item, pos, face, player, hand)
    }

    fn dispatch_command(&self, name: &str, player: &str, args: &[String], raw: &str) -> bool {
        self.events
            .dispatch_command(&self.vm, name, player, args, raw)
    }

    fn dispatch_net_client(&self, channel: &str, payload: &serde_json::Value) {
        self.events.dispatch_net_client(&self.vm, channel, payload);
    }

    fn dispatch_net_server(&self, channel: &str, player: &str, payload: &serde_json::Value) {
        self.events
            .dispatch_net_server(&self.vm, channel, player, payload);
    }
}

#[derive(Default)]
struct Mod;

struct LumenMachinePart;

#[mod_api::sunrise_part]
impl BlockPart for LumenMachinePart {
    fn block_signal(&self, _level: &dyn LevelHost, event: &mut BlockSignalEvent) {
        let dim = dim_to_str(&event.dimension);
        let sig = redstone::get_signal(&dim, event.pos.x, event.pos.y, event.pos.z);
        if sig > 0 {
            event.signal = sig;
        }
    }

    fn analog_output(&self, _level: &mut dyn LevelRandomHost, event: &mut AnalogOutputEvent) {
        let dim = dim_to_str(&event.dimension);
        if let Some(custom) = redstone::get_comparator(&dim, event.pos.x, event.pos.y, event.pos.z) {
            event.output = custom;
            return;
        }
        // Default comparator output for machines/batteries: proportional EU fill level (0..=15)
        let cap = energy::capacity_in(&dim, event.pos.x, event.pos.y, event.pos.z);
        if cap > 0 {
            let stored = energy::get_in(&dim, event.pos.x, event.pos.y, event.pos.z).clamp(0, cap);
            event.output = if stored == 0 {
                0
            } else {
                (1 + (14 * stored) / cap) as i32
            };
        }
    }
}

struct LumenItemPart;

#[mod_api::sunrise_part]
impl ItemPart for LumenItemPart {
    fn use_item(&self, side: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = side else {
            return None;
        };
        let item_id = event
            .stack
            .item()
            .id(host)
            .map(str::to_string)
            .unwrap_or_default();
        let player_name = host
            .player(event.player)
            .and_then(|p| p.name(host).map(str::to_string))
            .unwrap_or_default();
        let hand = format!("{:?}", event.hand).to_ascii_lowercase();

        let mut handled = false;
        api::with_host(host, || {
            if let Ok(mods) = LOADED_MODS.lock() {
                for loaded in mods.values() {
                    if loaded.dispatch_item_use(&item_id, &player_name, &hand) {
                        handled = true;
                    }
                }
            }
        });
        flush_all_chat(host);
        handled.then_some(InteractionResult::Success)
    }

    fn use_on(&self, side: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = side else {
            return None;
        };
        let item_id = event
            .stack
            .item()
            .id(host)
            .map(str::to_string)
            .unwrap_or_default();
        let player_name = host
            .player(event.player)
            .and_then(|p| p.name(host).map(str::to_string))
            .unwrap_or_default();
        let hand = format!("{:?}", event.hand).to_ascii_lowercase();
        let face = format!("{:?}", event.hit.face).to_ascii_lowercase();

        let mut handled = false;
        api::with_host(host, || {
            if let Ok(mods) = LOADED_MODS.lock() {
                for loaded in mods.values() {
                    if loaded.dispatch_item_use_on(
                        &item_id,
                        event.pos,
                        &face,
                        &player_name,
                        &hand,
                    ) {
                        handled = true;
                    }
                }
            }
        });
        flush_all_chat(host);
        handled.then_some(InteractionResult::Success)
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for LumenMachinePart {
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        let read_int = |nbt: &mod_api::Compound, key: &str| -> i32 {
            match nbt.get(&key.into()) {
                Some(Tag::Int(v)) => *v,
                Some(Tag::Long(v)) => (*v).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                _ => 0,
            }
        };

        // Snapshot metadata, NBT, and item keys from the resident view first.
        let Some((spec, pos, handle, mut state, raw_slots)) = event.subject.with_view(|view| {
            let spec = machine::get_spec_by_kind(view.id())?;
            let pos = view.position();
            let handle = view.handle();
            let nbt = view.nbt();
            let energy = read_int(nbt, "energy");
            let progress = read_int(nbt, "lumen_progress");
            let burn_time = read_int(nbt, "lumen_burn_time");
            let burn_energy_per_tick = read_int(nbt, "lumen_burn_ept");
            let slot_count = view.item_slots();
            let mut raw_slots = Vec::with_capacity(slot_count);
            for idx in 0..slot_count {
                let entry = view
                    .item_slot(idx as u32)
                    .and_then(|s| s.item().map(|k| (k, s.count())));
                raw_slots.push(entry);
            }
            Some((
                spec,
                pos,
                handle,
                MachineTickState {
                    energy,
                    progress,
                    burn_time,
                    burn_energy_per_tick,
                    slots: Vec::new(),
                },
                raw_slots,
            ))
        })
        .flatten() else {
            return;
        };

        if spec.participates_in_any_network() {
            network::register_machine_nodes(
                energy::DEFAULT_DIM,
                Pos(pos[0], pos[1], pos[2]),
                &spec,
            );
        }

        let recipes = recipe::recipes_for(&spec.id);
        let is_gen = spec.role == machine::MachineRole::Generator
            && spec
                .energy
                .as_ref()
                .is_some_and(|e| e.generate_per_tick > 0 || !e.fuels.is_empty());

        if !is_gen && recipes.is_empty() {
            return;
        }

        // Resolve item IDs using the sequential Host loan.
        {
            let host = event.subject.host();
            state.slots = raw_slots
                .into_iter()
                .map(|entry| {
                    entry.and_then(|(key, count)| {
                        key.id(host).map(|id| SimpleStack {
                            item: id.to_string(),
                            count,
                        })
                    })
                })
                .collect();
        }

        let outcome = recipe::step_machine(&spec, &recipes, &mut state);
        if !outcome.changed {
            return;
        }

        // Resolve output ItemStacks using the Host loan before writing back into the view.
        let resolved_stacks: Vec<Option<ItemStack>> = {
            let host = event.subject.host();
            state
                .slots
                .into_iter()
                .map(|simple_opt| {
                    simple_opt.and_then(|s| {
                        let ident = Identifier::parse(&s.item).ok()?;
                        let key = host.item_key(&ident)?;
                        ItemStack::new(key, s.count)
                    })
                })
                .collect()
        };

        let capacity = spec.energy.as_ref().map(|e| e.capacity).unwrap_or(0);
        let wrote = event
            .subject
            .with_view(|mut view| {
                view.set_nbt("energy".into(), Some(Tag::Int(state.energy.max(0))));
                view.set_nbt(
                    "lumen_progress".into(),
                    Some(Tag::Int(state.progress.max(0))),
                );
                view.set_nbt(
                    "lumen_burn_time".into(),
                    Some(Tag::Int(state.burn_time.max(0))),
                );
                view.set_nbt(
                    "lumen_burn_ept".into(),
                    Some(Tag::Int(state.burn_energy_per_tick.max(0))),
                );

                let slot_count = view.item_slots();
                for (idx, stack) in resolved_stacks.into_iter().enumerate() {
                    if idx >= slot_count {
                        break;
                    }
                    let _ = view.set_item_slot(idx as u32, stack);
                }

                // Sync live menu data slots to clients: [energy, capacity, progress, burn_time]
                let _ = view.set_data_slots(&[
                    state.energy,
                    capacity,
                    state.progress,
                    state.burn_time,
                ]);
            })
            .is_some();

        if wrote {
            let host = event.subject.host();
            let _ = handle.set_changed(host);
        }

        if let Some((out_item, out_count)) = outcome.crafted_output {
            events::emit(
                "lumen:craft_complete",
                serde_json::json!({
                    "machine": spec.id,
                    "x": pos[0],
                    "y": pos[1],
                    "z": pos[2],
                    "item": out_item,
                    "count": out_count,
                }),
            );
        }
    }
}

/// Custom declarative Machine GUI handler backed by Sunrise's `MenuPart` & `MenuScreenFactory`.
struct LumenMenuPart;

#[mod_api::sunrise_part]
impl MenuPart for LumenMenuPart {
    fn menu_button(&self, event: &mut MenuButtonEvent<'_>) {
        let block_id = event
            .block
            .map(str::to_string)
            .or_else(|| {
                event.subject.with_view(|view| {
                    machine::get_spec_by_kind(view.id())
                        .map(|s| s.id)
                        .unwrap_or_else(|| view.id().to_string())
                })
            })
            .unwrap_or_else(|| event.menu.to_string());
        let [x, y, z] = event.context.pos.unwrap_or([0, 0, 0]);
        events::emit(
            "lumen:menu_button",
            serde_json::json!({
                "block": block_id,
                "x": x,
                "y": y,
                "z": z,
                "button": event.context.id,
            }),
        );
    }
}

/// Build a Sunrise `MenuScreen` from a declarative `Lumen.layout.declare` entry (or a clean
/// centered fallback grid when none was declared) for Lumen's custom machine menu types.
fn build_lumen_menu_screen(open: MenuScreenOpen<'_>) -> Option<MenuScreen> {
    let slot_count = open.backing_slots;
    let layout = open
        .block
        .and_then(layout::get_layout)
        .unwrap_or_else(|| layout::MenuLayout::default_for_slots(open.block.unwrap_or(""), slot_count));
    let screen_layout = layout.to_sunrise_screen(slot_count);
    let draw_layout = layout.clone();
    let click_layout = layout.clone();
    let tip_layout = layout;

    Some(
        MenuScreen::new(screen_layout)
            .with_draw(move |_host, frame: MenuScreenFrame<'_>, draw| {
                let ox = frame.origin[0];
                let oy = frame.origin[1];
                let rel_mx = frame.pointer[0] as f32 - ox;
                let rel_my = frame.pointer[1] as f32 - oy;

                if let Some(bg) = &draw_layout.background {
                    let _ = draw.sprite(
                        bg,
                        [0.0, 0.0, draw_layout.width, draw_layout.height],
                        [ox, oy, draw_layout.width, draw_layout.height],
                        None,
                    );
                }

                for bar in &draw_layout.bars {
                    let bx = ox + bar.x as f32;
                    let by = oy + bar.y as f32;
                    let bw = bar.w.max(1) as f32;
                    let bh = bar.h.max(1) as f32;

                    let cur = frame.data.get(bar.value_slot).copied().unwrap_or(0).max(0);
                    let max = bar
                        .max_value
                        .or_else(|| bar.max_slot.and_then(|idx| frame.data.get(idx).copied()))
                        .unwrap_or(100)
                        .max(1);
                    let frac = (cur as f32 / max as f32).clamp(0.0, 1.0);

                    if let Some(bg_sprite) = &bar.background {
                        let _ = draw.sprite(bg_sprite, [0.0, 0.0, bw, bh], [bx, by, bw, bh], None);
                    } else {
                        draw.fill([bx, by, bw, bh], bar.bg_color);
                    }

                    if frac > 0.0 {
                        let (fx, fy, fw, fh) = if bar.kind.eq_ignore_ascii_case("vertical") {
                            let h = bh * frac;
                            (bx, by + (bh - h), bw, h)
                        } else {
                            (bx, by, bw * frac, bh)
                        };
                        if let Some(fg_sprite) = &bar.foreground {
                            let _ =
                                draw.sprite(fg_sprite, [0.0, 0.0, fw, fh], [fx, fy, fw, fh], None);
                        } else {
                            draw.fill([fx, fy, fw, fh], bar.fg_color);
                        }
                    }
                }

                for btn in &draw_layout.buttons {
                    let bx = ox + btn.x as f32;
                    let by = oy + btn.y as f32;
                    let bw = btn.w.max(1) as f32;
                    let bh = btn.h.max(1) as f32;
                    let hovered = rel_mx >= btn.x as f32
                        && rel_mx <= (btn.x + btn.w) as f32
                        && rel_my >= btn.y as f32
                        && rel_my <= (btn.y + btn.h) as f32;
                    let color = if hovered {
                        btn.hover_color
                    } else {
                        btn.bg_color
                    };
                    draw.fill([bx, by, bw, bh], color);
                    if let Some(label) = &btn.label {
                        draw.text(label, [bx + 3.0, by + (bh - 8.0) * 0.5], 0xFFFFFFFF, true);
                    }
                }
            })
            .with_click(move |_host, frame: MenuScreenFrame<'_>, _right| {
                let mx = frame.at[0];
                let my = frame.at[1];
                for btn in &click_layout.buttons {
                    if mx >= btn.x as f32
                        && mx <= (btn.x + btn.w) as f32
                        && my >= btn.y as f32
                        && my <= (btn.y + btn.h) as f32
                    {
                        return Some(btn.id);
                    }
                }
                None
            })
            .with_tooltip(
                move |_host, frame: MenuScreenFrame<'_>, _slot, lines: &mut Vec<(Text, u32)>| {
                    let mx = frame.at[0];
                    let my = frame.at[1];
                    for bar in &tip_layout.bars {
                        if mx >= bar.x as f32
                            && mx <= (bar.x + bar.w) as f32
                            && my >= bar.y as f32
                            && my <= (bar.y + bar.h) as f32
                        {
                            if let Some(prefix) = &bar.tooltip {
                                let cur =
                                    frame.data.get(bar.value_slot).copied().unwrap_or(0).max(0);
                                let max = bar
                                    .max_value
                                    .or_else(|| {
                                        bar.max_slot.and_then(|idx| frame.data.get(idx).copied())
                                    })
                                    .unwrap_or(100)
                                    .max(1);
                                lines.push((
                                    Text::literal(format!("{}: {} / {}", prefix, cur, max)),
                                    0xFFFFFFFF,
                                ));
                            }
                            return;
                        }
                    }

                    for btn in &tip_layout.buttons {
                        if mx >= btn.x as f32
                            && mx <= (btn.x + btn.w) as f32
                            && my >= btn.y as f32
                            && my <= (btn.y + btn.h) as f32
                        {
                            if let Some(tip) = &btn.tooltip {
                                lines.push((Text::literal(tip.clone()), 0xFFFFFFFF));
                            }
                            return;
                        }
                    }
                },
            ),
    )
}

#[derive(Clone)]
struct ServedPackage {
    id: String,
    name: String,
    version: String,
    files: mod_api::PackageFiles,
}

static LOADED_MODS: LazyLock<Mutex<HashMap<String, LoadedMod>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static SERVED_PACKAGES: LazyLock<Mutex<Vec<ServedPackage>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static RELOAD_REQUESTED: LazyLock<Mutex<bool>> = LazyLock::new(|| Mutex::new(false));
static DEBUG_REG: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(String::new()));
static MODS_REGISTERED: LazyLock<Mutex<bool>> = LazyLock::new(|| Mutex::new(false));
static REGISTRATION_CLOSED: LazyLock<Mutex<bool>> = LazyLock::new(|| Mutex::new(false));

pub fn registration_closed() -> bool {
    REGISTRATION_CLOSED.lock().map(|c| *c).unwrap_or(false)
}

fn set_debug_reg(msg: String) {
    if let Ok(mut d) = DEBUG_REG.lock() {
        *d = msg;
    }
}

fn append_debug_reg(part: String) {
    if let Ok(mut d) = DEBUG_REG.lock() {
        if d.is_empty() {
            *d = part;
        } else {
            d.push_str(" | ");
            d.push_str(&part);
        }
    }
}

fn take_debug_reg() -> String {
    DEBUG_REG
        .lock()
        .map(|mut d| std::mem::take(&mut *d))
        .unwrap_or_default()
}

fn instance_path_from_cx(cx: &RegistrationContext) -> Option<PathBuf> {
    let dir = cx.instance_dir()?;
    let path = dir.to_path_buf()?;
    if path.as_os_str().is_empty() {
        None
    } else {
        config::set_instance_dir(&path);
        storage::set_instance_dir(&path);
        network::set_instance_dir(&path);
        consent::set_instance_dir(&path);
        Some(path)
    }
}

fn load_archive_and_manifest(path: &Path) -> Result<(Arc<ModArchive>, ModManifest), String> {
    let archive = if path.is_dir() {
        ModArchive::from_dir(path).map_err(|e| format!("from_dir: {}", e))?
    } else if path
        .extension()
        .map(|e| e == "zip" || e == "lumen")
        .unwrap_or(false)
    {
        ModArchive::from_zip(path).map_err(|e| format!("from_zip: {}", e))?
    } else {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "js" || ext == "mjs" || ext == "cjs" || ext == "ts" {
            return Err("Lumen executes sandboxed Luau (.luau / .lua) only; compile TypeScript mods to .luau with the offline Lumen SDK CLI before shipping".into());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        if bytes.len() > 1_000_000 {
            return Err("file too large".into());
        }
        let entry_name = if ext == "luau" { "init.luau" } else { "init.lua" };
        let mut a = ModArchive::new(path.file_stem().unwrap_or_default().to_string_lossy());
        a.insert(entry_name, bytes);
        a
    };
    let archive = Arc::new(archive);
    let manifest = if let Some(bytes) = archive.get("mod.toml") {
        ModManifest::from_bytes(bytes)?
    } else {
        let id = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let entry = if archive.contains("init.luau") {
            "init.luau"
        } else if archive.contains("main.luau") {
            "main.luau"
        } else {
            "init.lua"
        };
        ModManifest::fallback(id, entry)
    };
    Ok((archive, manifest))
}

fn is_mod_entry(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    path.is_dir()
        || name.ends_with(".zip")
        || name.ends_with(".lumen")
        || name.ends_with(".lua")
        || name.ends_with(".luau")
}

fn validate_luau_entrypoint(mod_id: &str, entry: &str) -> Result<(), String> {
    if entry.ends_with(".lua") || entry.ends_with(".luau") {
        Ok(())
    } else {
        Err(format!(
            "mod '{}' entrypoint '{}' is not Luau (.luau / .lua); compile TypeScript to Luau offline with the Lumen SDK CLI",
            mod_id, entry
        ))
    }
}

fn load_served_package_archive_and_manifest(
    pkg: &ServedPackage,
) -> Result<(Arc<ModArchive>, ModManifest), String> {
    let archive = Arc::new(ModArchive::from_package_files(&pkg.id, &pkg.files)?);
    let manifest = if let Some(bytes) = archive.get("mod.toml") {
        let mut m = ModManifest::from_bytes(bytes)?;
        if !m.id.trim().is_empty() && m.id != pkg.id {
            return Err(format!(
                "served package '{}' mod.toml id '{}' does not match package id",
                pkg.id, m.id
            ));
        }
        m.id = pkg.id.clone();
        m
    } else {
        let entry = if archive.contains("main.luau") {
            "main.luau"
        } else if archive.contains("init.luau") {
            "init.luau"
        } else if archive.contains("main.lua") {
            "main.lua"
        } else {
            "init.lua"
        };
        let mut m = ModManifest::fallback(pkg.id.clone(), entry);
        if !pkg.name.trim().is_empty() {
            m.name = pkg.name.clone();
        }
        if !pkg.version.trim().is_empty() {
            m.version = pkg.version.clone();
        }
        m
    };
    Ok((archive, manifest))
}

/// Run Luau mod entrypoints once during startup registration so
/// `register_block`, `register_item`, `machine.declare`, and `layout.declare`
/// populate the queues before Sunrise queries them.
///
/// Discovers BOTH:
/// 1. Content `.smod` packages declaring `served_by = "lumen"` (`sunrise#4162` / `#4209`)
///    via `cx.mods()` + `cx.package_files(pkg.id())` (scripts under `data/<id>/lumen/`).
/// 2. Legacy drop-in mods in `<instance_dir>/Lumen/` (folders, `.zip`, `.lumen`, `.luau`, `.lua`).
fn ensure_mods_registered(cx: &RegistrationContext, instance_dir: Option<&Path>) {
    if let Some(dir) = instance_dir {
        config::set_instance_dir(dir);
    }

    let already = MODS_REGISTERED.lock().map(|f| *f).unwrap_or(false);
    if already {
        return;
    }
    if let Ok(mut flag) = MODS_REGISTERED.lock() {
        *flag = true;
    }

    let mut ran = 0usize;
    let mut served_count = 0usize;
    let mut errors = Vec::new();
    let mut asset_inputs = Vec::new();

    // 1. Discover Sunrise content `.smod` packages declaring `served_by = "lumen"` (#4162).
    let mut discovered_served = Vec::new();
    for pkg in cx.mods().iter() {
        if pkg.served_by() != Some("lumen") {
            continue;
        }
        match cx.package_files(pkg.id()) {
            Ok(files) => {
                let entry = ServedPackage {
                    id: pkg.id().to_string(),
                    name: pkg.name().to_string(),
                    version: pkg.version().to_string(),
                    files,
                };
                match load_served_package_archive_and_manifest(&entry)
                    .and_then(|(arch, man)| load_archive_for_registration(arch, man))
                {
                    Ok(_input) => {
                        // Sunrise serves `assets/<pkg_id>/...` and `data/<pkg_id>/...` natively
                        // for `served_by = "lumen"` packages, so we do NOT duplicate them into
                        // `Lumen_Mods`/`Lumen_Data`.
                        discovered_served.push(entry);
                        served_count += 1;
                        ran += 1;
                    }
                    Err(e) => errors.push(format!("smod '{}': {}", pkg.id(), e)),
                }
            }
            Err(e) => errors.push(format!("smod '{}' files: {}", pkg.id(), e)),
        }
    }
    if let Ok(mut list) = SERVED_PACKAGES.lock() {
        *list = discovered_served;
    }

    // 2. Discover drop-in mods in `<instance_dir>/Lumen/`.
    if let Some(instance_dir) = instance_dir {
        let lumen_dir = instance_dir.join("Lumen");
        if lumen_dir.exists() {
            if let Ok(entries) = std::fs::read_dir(&lumen_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !is_mod_entry(&path) {
                        continue;
                    }
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    match load_mod_for_registration(&path) {
                        Ok(input) => {
                            asset_inputs.push(input);
                            ran += 1;
                        }
                        Err(e) => errors.push(format!("{}: {}", name, e)),
                    }
                }
            } else {
                append_debug_reg("Lumen/ exists but unreadable".into());
            }
        } else if served_count == 0 {
            set_debug_reg(format!("no Lumen/ at {}", lumen_dir.display()));
        }

        // Expand multi-layer tag-driven ores (e.g. `overlay_texture` on `#stone` including
        // custom blocks registered by OTHER mods!) before compiling assets & datapacks.
        worldgen::finalize_tag_ores();

        // Compile drop-in Luau mod assets + auto-generated models/blockstates/lang into
        // `<instance_dir>/resourcepacks/Lumen_Mods/` and recipes/tags/loot into `Lumen_Data/`.
        match assets::compile_resource_pack(
            instance_dir,
            &asset_inputs,
            &registry::all_blocks(),
            &registry::all_items(),
        ) {
            Ok(report) => append_debug_reg(format!(
                "pack Lumen_Mods: {} copied, {} generated, {} lang",
                report.copied_files, report.generated_files, report.lang_entries
            )),
            Err(e) => append_debug_reg(format!("pack compile error: {}", e)),
        }
        if let Ok(drep) = datapack::compile_data_pack(instance_dir, &asset_inputs) {
            append_debug_reg(format!(
                "datapack Lumen_Data: {} files -> {} dir(s)",
                drep.files_written,
                drep.pack_dirs.len()
            ));
        }
    } else {
        worldgen::finalize_tag_ores();
    }

    if served_count > 0 {
        append_debug_reg(format!("served_by=lumen smods: {}", served_count));
    }
    if !errors.is_empty() {
        append_debug_reg(format!("reg ran {}; errors: {:?}", ran, errors));
    } else if ran == 0 {
        append_debug_reg("reg ran 0 mods".into());
    }
}

fn load_mod_for_registration(path: &Path) -> Result<assets::ModAssetInput, String> {
    let (archive, manifest) = load_archive_and_manifest(path)?;
    load_archive_for_registration(archive, manifest)
}

fn load_archive_for_registration(
    archive: Arc<ModArchive>,
    manifest: ModManifest,
) -> Result<assets::ModAssetInput, String> {
    let scope = match &archive.served_package {
        Some(pkg_id) => id::NamespaceScope::Served(pkg_id.clone()),
        None => id::NamespaceScope::DropIn,
    };
    let _ns_guard = id::enter_namespace_scope(scope);

    consent::record_local_mod(&manifest.id, &archive);
    let asset_input = assets::ModAssetInput {
        mod_id: manifest.id.clone(),
        archive: archive.clone(),
    };
    let chat_queue = Arc::new(Mutex::new(Vec::<String>::new()));

    validate_luau_entrypoint(&manifest.id, &manifest.main)?;

    let vm = Arc::new(LumenVm::new(archive).map_err(|e| e.to_string())?);
    install_lumen_chat(&vm, chat_queue.clone())?;
    install_print_redirect(&vm)?;
    let scheduler = ModScheduler::new(chat_queue.clone());
    scheduler.install(&vm)?;
    let mod_events = ModEvents::new(chat_queue);
    mod_events.install(&vm)?;
    api::install_all(&vm, &manifest.id)?;
    interop::install_lua_interop(vm.clone(), &manifest.id, manifest.exports.clone())?;

    vm.load_entrypoint_string(&manifest.main)
        .map_err(|e| e.to_string())?;
    Ok(asset_input)
}

fn dim_to_str(dim: &mod_api::LevelDimension) -> String {
    let raw = format!("{:?}", dim);
    match raw.as_str() {
        "Overworld" => "minecraft:overworld".to_string(),
        "Nether" => "minecraft:the_nether".to_string(),
        "End" => "minecraft:the_end".to_string(),
        _ => {
            if let Some(inner) = raw
                .strip_prefix("Custom(\"")
                .and_then(|s| s.strip_suffix("\")"))
            {
                inner.to_string()
            } else {
                energy::DEFAULT_DIM.to_string()
            }
        }
    }
}

fn flush_all_chat(host: &mut dyn ServerHost) {
    let mut pending = Vec::new();
    if let Ok(mods) = LOADED_MODS.lock() {
        for loaded in mods.values() {
            loaded.drain_chat(&mut pending);
        }
    }
    for msg in pending {
        let _ = host.messages().broadcast(Text::literal(msg));
    }
}

#[mod_api::sunrise_mod]
impl Hooks for Mod {
    fn blocks(&self, cx: &RegistrationContext, event: &mut mod_api::BlocksEvent<'_>) {
        let inst = instance_path_from_cx(cx);
        ensure_mods_registered(cx, inst.as_deref());
        let specs = registry::take_blocks();
        append_debug_reg(format!("blocks hook: {} specs", specs.len()));
        for spec in specs {
            let mut block = Block::new(&spec.id, &spec.template).with_item(spec.with_item);
            block.properties.hardness = spec.hardness;
            block.properties.explosion_resistance = spec.resistance;
            block.properties.light = spec.light;
            block.properties.requires_tool = spec.requires_tool;
            block.properties.occludes = spec.occludes;
            block.properties.replaceable = spec.replaceable;
            // Sunrise expects `sounds` to be a vanilla block ID (`minecraft:<block>`).
            block.properties.sounds = spec.sounds.as_deref().map(|s| {
                if s.contains(':') {
                    s.to_string()
                } else {
                    format!("minecraft:{}", s)
                }
            });
            // Sunrise expects `connects_to` as a block tag WITHOUT a leading `#`.
            block.connects_to = spec
                .connects_to
                .as_deref()
                .map(|s| s.trim_start_matches('#').to_string());
            // Sunrise requires `thickness` to be in 2..=14 pixels AND only on connecting blocks (`connects_to` set).
            // Convert fractional block units (0..=1, e.g. 0.375 -> 6.0 px) and clamp cleanly so no script can crash startup.
            block.thickness = if block.connects_to.is_some() {
                spec.thickness.map(|t| {
                    let px = if t > 0.0 && t <= 1.0 { t * 16.0 } else { t };
                    px.clamp(2.0, 14.0)
                })
            } else {
                None
            };
            let _ = event.register(block);
        }
    }

    fn items(&self, cx: &RegistrationContext, event: &mut mod_api::ItemsEvent<'_>) {
        let inst = instance_path_from_cx(cx);
        ensure_mods_registered(cx, inst.as_deref());
        let specs = registry::take_items();
        for spec in specs {
            if registry::is_block_id(&spec.id) {
                continue;
            }
            let mut item = Item::new(&spec.id, &spec.template);
            item.max_stack_size = Some(spec.max_stack.clamp(1, 99) as u8);
            let _ = event.register(item);
        }
    }

    fn register(&self, reg: &mut dyn Registrar, cx: &RegistrationContext) {
        let mut dirs = Vec::new();
        let inst = instance_path_from_cx(cx);
        ensure_mods_registered(cx, inst.as_deref());
        if let Some(path) = inst {
            dirs.push(path.join("Lumen"));
        }
        if let Ok(cwd) = std::env::current_dir() {
            dirs.push(cwd.join("Lumen"));
        }
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(home).join(".local/share/sunrise/game/Lumen"));
        }

        // Register keybinds declared in served_by = "lumen" content .smod manifests
        let mut seen = HashSet::new();
        let served_snapshot: Vec<ServedPackage> = SERVED_PACKAGES
            .lock()
            .map(|v| v.clone())
            .unwrap_or_default();
        for pkg in &served_snapshot {
            if let Ok((_arch, manifest)) = load_served_package_archive_and_manifest(pkg) {
                for kb in &manifest.keybinds {
                    if kb.id.trim().is_empty() || kb.key.trim().is_empty() {
                        continue;
                    }
                    let id = client_state::sanitize_keybind_id(&manifest.id, &kb.id);
                    if !seen.insert(id.clone()) {
                        continue;
                    }
                    let mut kr = KeyRegistration::new(&id, &kb.normalized_key());
                    kr.label = if kb.label.trim().is_empty() {
                        kb.id.clone()
                    } else {
                        kb.label.clone()
                    };
                    kr.category = format!("{} (Lumen)", manifest.name);
                    reg.register_key_mapping(kr);
                    client_state::register_tracked_keybind(id, kb.normalized_key());
                }
            }
        }

        // Register keybinds declared in drop-in Lumen/ mod.toml manifests
        for lumen_dir in dirs {
            let Ok(entries) = std::fs::read_dir(&lumen_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let archive = if path.is_dir() {
                    ModArchive::from_dir(&path).ok()
                } else if path
                    .extension()
                    .map(|e| e == "zip" || e == "lumen")
                    .unwrap_or(false)
                {
                    ModArchive::from_zip(&path).ok()
                } else {
                    None
                };
                let Some(archive) = archive else { continue };
                let Some(bytes) = archive.get("mod.toml") else {
                    continue;
                };
                let Ok(manifest) = ModManifest::from_bytes(bytes) else {
                    continue;
                };

                for kb in &manifest.keybinds {
                    if kb.id.trim().is_empty() || kb.key.trim().is_empty() {
                        continue;
                    }
                    let id = client_state::sanitize_keybind_id(&manifest.id, &kb.id);
                    if !seen.insert(id.clone()) {
                        continue;
                    }
                    let mut kr = KeyRegistration::new(&id, &kb.normalized_key());
                    kr.label = if kb.label.trim().is_empty() {
                        kb.id.clone()
                    } else {
                        kb.label.clone()
                    };
                    kr.category = format!("{} (Lumen)", manifest.name);
                    reg.register_key_mapping(kr);
                    client_state::register_tracked_keybind(id, kb.normalized_key());
                }
            }
            break;
        }

        // Register chunk-loading ticket controller for visible wireless wormhole transmitters.
        let ticket_ctrl = reg.register_ticket_controller("wireless_transmitters", None);
        network::set_ticket_controller(ticket_ctrl);

        // Register custom Luau fluids (`Lumen.registry.register_fluid`).
        for f in fluid::take_fluids() {
            if f.world {
                let mut wf = WorldFluid::default();
                wf.tick_delay = f.tick_delay;
                wf.drop_off = f.drop_off;
                wf.slope_find_distance = f.slope_find_distance;
                wf.source_conversion = f.source_conversion;
                wf.bucket = f.bucket;
                let _ = reg.declare_world_fluid(&f.id, wf);
            } else {
                let _ = reg.declare_fluid(&f.id);
            }
        }

        // Pre-resolve common vanilla ParticleKeys for `Lumen.world.spawn_particles` & fake player poof effects.
        atmosphere::register_common_particles(reg);

        // Register custom Luau entities / Dwellers (`Lumen.registry.register_entity`).
        for ent in custom_entity::take_entities() {
            let save_policy = if ent.save {
                GeneralSavePolicy::Save
            } else {
                GeneralSavePolicy::NoSave
            };
            if reg
                .declare_general_entity(
                    &ent.id,
                    GeneralEntityCategory::Misc,
                    ent.width,
                    ent.height,
                    None,
                    save_policy,
                    ent.summonable,
                    ent.pickable,
                    false,
                    None,
                    ent.tracking_chunks,
                    2,
                    1,
                    &[],
                )
                .is_ok()
            {
                reg.entity_part(
                    &ent.id,
                    custom_entity::LumenEntityPart {
                        entity_id: ent.id.clone(),
                    },
                );
            }
        }

        // Register Tier 3 bidirectional script networking payload (`lumen:script_msg`).
        net::register_payloads(reg);

        // Register Tier 3 worldgen (built-in chunk generators, dimensions, biome modifiers & regions).
        worldgen::register_all(reg);

        // Attach LumenMenuPart & MenuScreenFactory for Lumen's custom declarative container menus
        // (`data/lumen/sunrise/menu/machine_{1..=54}.json`), plus LumenMenuPart on vanilla fallbacks.
        let screen_factory: Arc<dyn MenuScreenFactory> = Arc::new(
            |_host: &dyn ClientHost, open: MenuScreenOpen<'_>| build_lumen_menu_screen(open),
        );
        for slots in 1..=54 {
            let custom_menu = format!("lumen:machine_{}", slots);
            reg.menu_part(&custom_menu, LumenMenuPart);
            let _ = reg.register_menu_screen(&custom_menu, Arc::clone(&screen_factory));
        }
        reg.menu_part("minecraft:generic_3x3", LumenMenuPart);
        reg.menu_part("minecraft:generic_9x3", LumenMenuPart);
        reg.menu_part("minecraft:generic_9x6", LumenMenuPart);

        // Attach LumenItemPart to standalone items so Wrenches/Tools work via `on_item_use`/`on_item_use_on`.
        let mut attached_items = HashSet::new();
        for spec in registry::all_items() {
            if registry::is_block_id(&spec.id) || !attached_items.insert(spec.id.clone()) {
                continue;
            }
            let item_key = reg.item_key(&spec.id);
            reg.item_part(item_key, LumenItemPart);
        }

        // Register persistent Sunrise block entities, containers, energy buffers, fluid tanks & redstone parts.
        // NOTE: Sunrise automatically expands every `BlockEntityPart` onto its blocks as a `BlockPart`,
        // so we MUST NOT call `reg.block_part(block, LumenMachinePart)` redundantly (fixes double-attach error!).
        let machines = machine::take_machines();
        for spec in machines {
            let kind_name = spec.kind_name();
            let kind = reg.block_entity_type(&kind_name).blocks(&[&spec.id]).build();
            let _ = reg.block_entity_part(&kind, LumenMachinePart);

            let block = reg.block_key(&spec.id);

            if spec.slots > 0 {
                let slots = (spec.slots as usize).min(54);
                reg.block_container(
                    &block,
                    ModContainer {
                        slots,
                        faces: std::array::from_fn(|_| (0..slots).collect()),
                        inputs: spec.input_slots.clone(),
                        outputs: spec.output_slots.clone(),
                        menu: Some(format!("lumen:machine_{}", slots)),
                        ..Default::default()
                    },
                );
            }

            if let Some(es) = &spec.energy {
                if es.capacity > 0 {
                    reg.block_energy(
                        &block,
                        ModEnergyBuffer {
                            capacity: es.capacity,
                            max_insert: es.max_insert,
                            max_extract: es.max_extract,
                            insert_faces: [es.max_insert > 0; 6],
                            extract_faces: [es.max_extract > 0; 6],
                            ..Default::default()
                        },
                    );
                }
            }

            if let Some(fs) = &spec.fluids {
                if !fs.tanks.is_empty() {
                    let tank_count = fs.tanks.len();
                    let mut mft = ModFluidTanks::default();
                    mft.tanks = fs.tanks.clone();
                    mft.faces = std::array::from_fn(|_| (0..tank_count).collect());
                    mft.inputs = (0..tank_count).collect();
                    mft.outputs = (0..tank_count).collect();
                    reg.block_fluids(&block, mft);
                }
            }
        }
    }

    fn build_creative_mode_tab_contents(
        &self,
        side: HostSide,
        event: &mut BuildCreativeModeTabContentsEvent<'_>,
    ) {
        let host: &dyn Host = match &side {
            HostSide::Server(h) => *h,
            HostSide::Client(h) => *h,
        };
        if event.tab == "minecraft:functional_blocks" {
            for spec in registry::all_blocks() {
                if !spec.with_item {
                    continue;
                }
                if let Ok(ident) = Identifier::parse(&spec.id) {
                    if let Some(key) = host.item_key(&ident) {
                        let _ = event.output.insert(
                            CreativeTabPlacement::Last,
                            ItemStack::of(key),
                            CreativeTabVisibility::Both,
                        );
                    }
                }
            }
        } else if event.tab == "minecraft:ingredients" {
            for spec in registry::all_items() {
                if registry::is_block_id(&spec.id) {
                    continue;
                }
                if let Ok(ident) = Identifier::parse(&spec.id) {
                    if let Some(key) = host.item_key(&ident) {
                        let _ = event.output.insert(
                            CreativeTabPlacement::Last,
                            ItemStack::of(key),
                            CreativeTabVisibility::Both,
                        );
                    }
                }
            }
        }
    }

    fn key_mapping_pre(
        &self,
        _host: &mut dyn ClientHost,
        event: &mut KeyMappingPreEvent<'_>,
    ) -> Flow {
        client_state::set_mapping_state(event.mapping, event.pressed);
        Flow::Continue
    }

    fn register_entity_renderers(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterEntityRenderersEvent<'_>,
    ) {
        for spec in custom_entity::all_entities() {
            event
                .renderers
                .register(spec.id.clone(), custom_entity::LumenEntityRenderer::new(spec.id));
        }
    }

    fn register_block_tint_sources(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterBlockTintSourcesEvent<'_>,
    ) {
        for spec in registry::all_blocks() {
            let Some(layer_tints) = spec.effective_tint_layers() else {
                continue;
            };
            let mut sources: Vec<TintLayer> = Vec::with_capacity(layer_tints.len());
            for entry in layer_tints {
                let vt = match entry {
                    Some((Some(rgb), _)) => VanillaTint::Constant(0xFF00_0000 | (rgb & 0x00FF_FFFF)),
                    Some((None, Some(src))) => match src.to_ascii_lowercase().as_str() {
                        "grass" => VanillaTint::Grass,
                        "grass_block" => VanillaTint::GrassBlock,
                        "foliage" => VanillaTint::Foliage,
                        "dry_foliage" => VanillaTint::DryFoliage,
                        "water" => VanillaTint::Water,
                        "redstone" => VanillaTint::Redstone,
                        "stem" => VanillaTint::Stem,
                        _ => VanillaTint::Constant(0xFFFF_FFFF),
                    },
                    _ => VanillaTint::Constant(0xFFFF_FFFF),
                };
                sources.push(TintLayer::Vanilla(vt));
            }
            event.sources.register(sources, vec![spec.id.clone()]);
        }
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        let noop = |_h: &mut dyn ServerHost, _s: &mod_api::CommandSource, _i: &mod_api::CommandInvocation| Ok(1);
        event.commands.push(Command::new("lumen").executes(noop));
        event
            .commands
            .push(Command::new("lumen reload").executes(noop));
        event
            .commands
            .push(Command::new("lumen list").executes(noop));
        event
            .commands
            .push(Command::new("lumen panic").executes(noop));
        event
            .commands
            .push(Command::new("lumen fingerprint").executes(noop));
        event
            .commands
            .push(Command::new("lumen trust").executes(noop));
        event
            .commands
            .push(Command::new("lumen revoke").executes(noop));
        event
            .commands
            .push(Command::new("lumen help").executes(noop));
        for cmd in commands::all_command_names() {
            event.commands.push(Command::new(&cmd).executes(noop));
        }
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        let block_name = host
            .block_state_string(event.state)
            .unwrap_or_else(|| "unknown".to_string());
        let base_block = block_name.split('[').next().unwrap_or(&block_name);

        let mut cancelled = false;
        api::with_host(host, || {
            if let Ok(mods) = LOADED_MODS.lock() {
                for loaded in mods.values() {
                    if loaded.dispatch_block_break(event.pos, base_block, energy::DEFAULT_DIM) {
                        cancelled = true;
                    }
                }
            }
        });
        flush_all_chat(host);

        if cancelled {
            event.cancelled = true;
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn explosion_detonate(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ExplosionDetonateEvent<'_>,
    ) {
        for &[x, y, z] in event.blocks.iter() {
            network::unregister_all_mediums(event.dimension, Pos(x, y, z), Some(host));
            energy::remove_in(event.dimension, x, y, z);
            fluid::remove_pos(event.dimension, x, y, z);
            redstone::clear_pos(event.dimension, x, y, z);
        }
    }

    fn block_changed(&self, level: &dyn LevelHost, event: &mut BlockChangedEvent) {
        let dim = dim_to_str(&event.dimension);
        let coords = [event.pos.x, event.pos.y, event.pos.z];
        let pos = Pos(coords[0], coords[1], coords[2]);

        let old_name = level
            .block_states()
            .name(event.old.block())
            .unwrap_or("unknown")
            .to_string();
        let new_name = level
            .block_states()
            .name(event.new.block())
            .unwrap_or("unknown")
            .to_string();

        if let Some(spec) = machine::get_spec(&new_name) {
            if spec.participates_in_any_network() {
                network::register_machine_nodes(&dim, pos, &spec);
            } else {
                network::unregister_all_mediums(&dim, pos, None);
            }
        } else {
            network::unregister_all_mediums(&dim, pos, None);
            energy::remove_in(&dim, pos.0, pos.1, pos.2);
            fluid::remove_pos(&dim, pos.0, pos.1, pos.2);
            redstone::clear_pos(&dim, pos.0, pos.1, pos.2);
        }

        if let Ok(mods) = LOADED_MODS.lock() {
            for loaded in mods.values() {
                loaded.dispatch_block_changed(coords, &old_name, &new_name, &dim);
            }
        }
    }

    fn right_click_block(
        &self,
        side: mod_api::HostSide,
        event: &mut RightClickBlockEvent<'_>,
    ) -> Flow {
        let mod_api::HostSide::Server(host) = side else {
            return Flow::Continue;
        };
        let click = event.click;
        let dim = dim_to_str(&click.dimension);
        let block_name = host
            .level(&dim)
            .and_then(|level| level.block(host, click.pos))
            .and_then(|key| host.block_states().name(key).ok().map(str::to_string))
            .unwrap_or_else(|| "unknown".to_string());
        let player_name = host
            .player(click.player)
            .and_then(|p| p.name(host).map(str::to_string))
            .unwrap_or_default();
        let hand = format!("{:?}", click.hand).to_ascii_lowercase();
        let face = format!("{:?}", click.hit.face).to_ascii_lowercase();

        let mut cancelled = false;
        api::with_host(host, || {
            if let Ok(mods) = LOADED_MODS.lock() {
                for loaded in mods.values() {
                    if loaded.dispatch_interact(
                        click.pos,
                        &block_name,
                        &player_name,
                        &hand,
                        &face,
                        &dim,
                    ) {
                        cancelled = true;
                    }
                }
            }
        });
        flush_all_chat(host);

        if cancelled {
            event.cancelled = true;
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn server_chat(&self, host: &mut dyn ServerHost, event: &mut ServerChatEvent<'_>) -> Flow {
        let username = event.username.to_string();
        let raw_text = event.raw_text.to_string();
        let mut cancelled = false;
        api::with_host(host, || {
            if let Ok(mods) = LOADED_MODS.lock() {
                for loaded in mods.values() {
                    if loaded.dispatch_chat(&username, &raw_text) {
                        cancelled = true;
                    }
                }
            }
        });
        flush_all_chat(host);

        if cancelled {
            event.cancelled = true;
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn server_started(&self, host: &mut dyn ServerHost, event: &mut ServerStartedEvent) {
        api::set_dedicated(event.dedicated);
        let inst = host.instance_dir();
        config::set_instance_dir(&inst);
        storage::set_instance_dir(&inst);
        network::set_instance_dir(&inst);
        consent::set_instance_dir(&inst);
        network::load_from_disk();
        if let Ok(mut closed) = REGISTRATION_CLOSED.lock() {
            *closed = true;
        }
    }

    fn level_save(&self, _host: &mut dyn ServerHost, _event: &mut LevelSaveEvent<'_>) {
        storage::flush_all();
        network::save_to_disk();
    }

    fn player_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerCommandEvent<'_, '_>,
    ) -> Flow {
        let cmd = event.command.trim();
        let lower = cmd.to_ascii_lowercase();
        let first_word = lower.split_whitespace().next().unwrap_or("");
        if first_word != "lumen" {
            // Dispatch custom mod-registered slash commands (`Lumen.commands.register`)
            if commands::is_registered(first_word) {
                let player_name = host
                    .player(event.player)
                    .and_then(|p| p.name(host).map(str::to_string))
                    .unwrap_or_default();
                let args: Vec<String> = cmd
                    .split_whitespace()
                    .skip(1)
                    .map(str::to_string)
                    .collect();
                let mut handled = false;
                api::with_host(host, || {
                    if let Ok(mods) = LOADED_MODS.lock() {
                        for loaded in mods.values() {
                            if loaded.dispatch_command(first_word, &player_name, &args, cmd) {
                                handled = true;
                            }
                        }
                    }
                });
                flush_all_chat(host);
                if handled {
                    event.cancelled = true;
                }
            }
            return Flow::Continue;
        }

        let parts: Vec<&str> = lower.split_whitespace().collect();
        let sub = parts.get(1).copied().unwrap_or("");

        match sub {
            "reload" | "r" => {
                interop::clear_all_exports();
                audio::clear_all_mod_state();
                atmosphere::clear_all_client_state();
                fake_player::despawn_all(host);
                if let Ok(mut mods) = LOADED_MODS.lock() {
                    mods.clear();
                }
                if let Ok(mut flag) = RELOAD_REQUESTED.lock() {
                    *flag = true;
                }
                if let Some(player) = host.player(event.player) {
                    let _ = player.tell(host, Text::literal("Lumen: reloading…"));
                }
                event.cancelled = true;
                Flow::Continue
            }
            "list" | "ls" => {
                let names: Vec<String> = LOADED_MODS
                    .lock()
                    .map(|m| m.keys().map(|id| format!("{} [luau]", id)).collect())
                    .unwrap_or_default();
                let msg = if names.is_empty() {
                    "Lumen: 0 mods loaded".to_string()
                } else {
                    format!("Lumen: {} mod(s) loaded: {}", names.len(), names.join(", "))
                };
                if let Some(player) = host.player(event.player) {
                    let _ = player.tell(host, Text::literal(msg));
                }
                event.cancelled = true;
                Flow::Continue
            }
            "fingerprint" | "fp" => {
                let target = parts.get(2).copied();
                let msg = if let Some(mod_id) = target {
                    match consent::get_local_fingerprint(mod_id) {
                        Some(rec) => format!(
                            "Lumen [{}]: sha256={} ({} files, {} B)",
                            rec.mod_id, rec.sha256, rec.file_count, rec.total_bytes
                        ),
                        None => format!("Lumen: no fingerprint recorded for '{}'", mod_id),
                    }
                } else {
                    let list = consent::list_local_fingerprints();
                    if list.is_empty() {
                        "Lumen: 0 mod fingerprints recorded".to_string()
                    } else {
                        let summary: Vec<String> = list
                            .iter()
                            .map(|r| format!("{}={}", r.mod_id, &r.sha256[..12]))
                            .collect();
                        format!("Lumen fingerprints: {}", summary.join(", "))
                    }
                };
                if let Some(player) = host.player(event.player) {
                    let _ = player.tell(host, Text::literal(msg));
                }
                event.cancelled = true;
                Flow::Continue
            }
            "trust" => {
                let raw_parts: Vec<&str> = cmd.split_whitespace().collect();
                let msg = if let Some(server_id) = raw_parts.get(2) {
                    match consent::approve_server(server_id) {
                        Some(entry) => format!(
                            "Lumen: approved server '{}' (bundle {}…)",
                            entry.server_id,
                            &entry.bundle_sha256[..12]
                        ),
                        None => format!(
                            "Lumen: no pending server bundle for '{}' to approve",
                            server_id
                        ),
                    }
                } else {
                    let servers = consent::list_servers();
                    if servers.is_empty() {
                        "Lumen: no servers in trust store. Usage: /lumen trust <server_id>".into()
                    } else {
                        let list: Vec<String> = servers
                            .iter()
                            .map(|s| format!("{} [{}]", s.server_id, s.decision.as_str()))
                            .collect();
                        format!("Lumen servers: {}", list.join(", "))
                    }
                };
                if let Some(player) = host.player(event.player) {
                    let _ = player.tell(host, Text::literal(msg));
                }
                event.cancelled = true;
                Flow::Continue
            }
            "revoke" => {
                let raw_parts: Vec<&str> = cmd.split_whitespace().collect();
                let msg = if let Some(server_id) = raw_parts.get(2) {
                    if consent::revoke_server(server_id) {
                        format!("Lumen: revoked trust for '{}'", server_id)
                    } else {
                        format!("Lumen: server '{}' was not in trust store", server_id)
                    }
                } else {
                    "Usage: /lumen revoke <server_id>".to_string()
                };
                if let Some(player) = host.player(event.player) {
                    let _ = player.tell(host, Text::literal(msg));
                }
                event.cancelled = true;
                Flow::Continue
            }
            "panic" | "stop" => {
                interop::clear_all_exports();
                audio::panic_stop_all();
                atmosphere::clear_all_client_state();
                client_state::clear_all_overrides();
                fake_player::despawn_all(host);
                if let Ok(mut mods) = LOADED_MODS.lock() {
                    mods.clear();
                }
                if let Some(player) = host.player(event.player) {
                    let _ = player.tell(
                        host,
                        Text::literal("Lumen PANIC: stopped all Luau mods, audio, overlays, camera effects, and fake players. Run /lumen reload when ready."),
                    );
                }
                event.cancelled = true;
                Flow::Continue
            }
            "help" | "" => {
                if let Some(player) = host.player(event.player) {
                    let _ = player.tell(
                        host,
                        Text::literal("Lumen commands: /lumen reload, /lumen panic, /lumen list, /lumen fingerprint, /lumen trust, /lumen revoke, /lumen help"),
                    );
                }
                event.cancelled = true;
                Flow::Continue
            }
            other => {
                if let Some(player) = host.player(event.player) {
                    let _ = player.tell(
                        host,
                        Text::literal(format!("Lumen: unknown command '{}'", other)),
                    );
                }
                event.cancelled = true;
                Flow::Continue
            }
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        for action in client_state::drain_actions() {
            match action {
                client_state::ClientAction::SelectSlot(slot) => {
                    let _ = host.select_hotbar_slot(slot);
                }
                client_state::ClientAction::PushPlayer(vel) => {
                    if let Some(p) = host.local_player() {
                        let _ = p
                            .entity()
                            .push(host, [vel[0] as f64, vel[1] as f64, vel[2] as f64]);
                    }
                }
                client_state::ClientAction::SetModKey { id, key } => {
                    if let Ok(mapping) = host.mod_key_mapping("lumen", &id) {
                        let _ = mapping.set_binding(host, &key, Default::default());
                    }
                }
                client_state::ClientAction::ResetModKey { id } => {
                    if let Ok(mapping) = host.mod_key_mapping("lumen", &id) {
                        let _ = mapping.reset_binding(host);
                    }
                }
            }
        }

        for id in client_state::registered_keybinds() {
            if let Ok(mapping) = host.mod_key_mapping("lumen", &id) {
                let down = mapping.is_down(host).unwrap_or(false);
                client_state::set_mapping_state(&id, down);
                if let Ok((bound_key, _mods)) = mapping.binding(host) {
                    let bound_owned = bound_key.to_string();
                    client_state::set_cached_keybind_key(&id, bound_owned);
                }
            }
        }

        // Pump Tier 2 custom PCM audio streams, local sound handles, muffling, camera shake & HUD TTLs
        audio::tick_client(host);
        atmosphere::tick_client();

        // Pump Tier 3 client <-> server script packets (`lumen:script_msg`)
        net::pump_client_outbound(host);
        let inbound_s2c = net::drain_inbound_client();
        if !inbound_s2c.is_empty() {
            if let Ok(mods) = LOADED_MODS.lock() {
                for pkt in &inbound_s2c {
                    for loaded in mods.values() {
                        loaded.dispatch_net_client(&pkt.envelope.channel, &pkt.envelope.payload);
                    }
                }
            }
        }
    }

    fn play_sound(&self, _host: &mut dyn ClientHost, event: &mut PlaySoundEvent<'_>) {
        audio::on_play_sound(event);
    }

    fn compute_fog_color(&self, _host: &dyn ClientHost, event: &mut ComputeFogColorEvent<'_>) {
        atmosphere::on_compute_fog_color(event);
    }

    fn render_fog(&self, _host: &dyn ClientHost, event: &mut RenderFogEvent<'_>) {
        atmosphere::on_render_fog(event);
    }

    fn render_view_transform(
        &self,
        _host: &dyn ClientHost,
        event: &mut RenderViewTransformEvent<'_, '_>,
    ) {
        atmosphere::on_camera_shake(event);
    }

    fn gui_layer_pre(&self, _host: &dyn ClientHost, event: &mut GuiLayerPreEvent<'_>) -> Flow {
        if atmosphere::on_gui_layer_pre(event) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn gui_layer_post(&self, _host: &dyn ClientHost, event: &mut GuiLayerPostEvent<'_>) {
        atmosphere::on_gui_layer_post(event);
    }

    fn compute_fov_modifier(
        &self,
        _host: &dyn ClientHost,
        event: &mut ComputeFovModifierEvent,
    ) {
        event.modifier *= client_state::combined_fov_multiplier();
    }

    fn input_key(&self, _host: &mut dyn ClientHost, event: &mut InputKeyEvent<'_>) {
        let action_str = format!("{:?}", event.action);
        let is_down = action_str.contains("Press") || action_str.contains("Repeat");
        let is_up = action_str.contains("Release");
        if !is_down && !is_up {
            return;
        }
        client_state::set_key_state(event.key, is_down);
        if let Some(stripped) = event
            .key
            .strip_prefix("key.keyboard.")
            .or_else(|| event.key.strip_prefix("Key"))
        {
            client_state::set_key_state(stripped, is_down);
        }
        if let Some(layout) = event.layout_key {
            client_state::set_key_state(layout, is_down);
        }
    }

    fn camera_position(&self, _host: &dyn ClientHost, event: &mut CameraPositionEvent<'_>) {
        if let Some([ox, oy, oz]) = client_state::get_camera_offset() {
            let [cx, cy, cz] = event.position.coordinates();
            let _ = event
                .position
                .set([Some(cx + ox), Some(cy + oy), Some(cz + oz)]);
        }
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if !matches!(event.phase, ServerTickPhase::ServerTickEnd { .. }) {
            return;
        }
        api::reset_tick_quotas();

        let do_reload = RELOAD_REQUESTED
            .lock()
            .map(|mut f| {
                if *f {
                    *f = false;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);

        if do_reload {
            let instance = host.instance_dir();
            config::set_instance_dir(&instance);
            let lumen_dir = instance.join("Lumen");
            let mut messages = Vec::new();
            let mut asset_inputs = Vec::new();

            // 1. Reload served_by = "lumen" content .smod packages (re-reads fresh bytes on --dev-mod!)
            let served_snapshot: Vec<ServedPackage> = SERVED_PACKAGES
                .lock()
                .map(|v| v.clone())
                .unwrap_or_default();
            for pkg in &served_snapshot {
                match load_served_package_archive_and_manifest(pkg)
                    .and_then(|(arch, man)| load_archive_runtime(arch, man, host))
                {
                    Ok(info) => messages.push(format!("smod {}", info)),
                    Err(e) => messages.push(format!("failed smod {}: {}", pkg.id, e)),
                }
            }

            // 2. Reload drop-in Lumen/ folder mods
            if lumen_dir.exists() {
                if let Ok(entries) = std::fs::read_dir(&lumen_dir) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if is_mod_entry(&path) {
                            let name = path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_string();
                            if let Ok((arch, man)) = load_archive_and_manifest(&path) {
                                asset_inputs.push(assets::ModAssetInput {
                                    mod_id: man.id,
                                    archive: arch,
                                });
                            }
                            match load_mod_runtime(&path, host) {
                                Ok(info) => messages.push(info),
                                Err(e) => messages.push(format!("failed {}: {}", name, e)),
                            }
                        }
                    }
                }
            }
            if let Ok(report) = assets::compile_resource_pack(
                &instance,
                &asset_inputs,
                &registry::all_blocks(),
                &registry::all_items(),
            ) {
                messages.push(format!(
                    "assets synced ({} files; press F3+T to reload textures)",
                    report.copied_files + report.generated_files
                ));
            }
            if let Ok(dp) = datapack::compile_data_pack(&instance, &asset_inputs) {
                messages.push(format!(
                    "datapack synced ({} files; run /reload to refresh recipes/tags)",
                    dp.files_written
                ));
            }
            let summary = if messages.is_empty() {
                "Lumen hot-reload: no mods".to_string()
            } else {
                format!("Lumen hot-reload: {}", messages.join(" | "))
            };
            let _ = host.messages().broadcast(Text::literal(summary));
        }

        let _ = network::tick_networks(Some(host));
        fake_player::tick_server(host);

        let bus_events = events::drain_bus_events();
        let inbound_c2s = net::drain_inbound_server();
        api::with_host(host, || {
            if let Ok(mods) = LOADED_MODS.lock() {
                for pkt in &inbound_c2s {
                    for loaded in mods.values() {
                        loaded.dispatch_net_server(
                            &pkt.envelope.channel,
                            &pkt.player,
                            &pkt.envelope.payload,
                        );
                    }
                }
                for bus_evt in &bus_events {
                    for loaded in mods.values() {
                        loaded.dispatch_custom(bus_evt);
                    }
                }
                for loaded in mods.values() {
                    loaded.tick(0.05);
                }
            }
        });

        flush_all_chat(host);
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        let instance = host.instance_dir();
        config::set_instance_dir(&instance);
        storage::set_instance_dir(&instance);
        network::set_instance_dir(&instance);
        consent::set_instance_dir(&instance);
        let lumen_dir = instance.join("Lumen");

        let need_initial_load = LOADED_MODS.lock().map(|m| m.is_empty()).unwrap_or(true);
        let mut messages = Vec::new();

        if need_initial_load {
            match run_inline_test() {
                Ok(result) => messages.push(format!("sandbox ok: {}", result)),
                Err(e) => messages.push(format!("sandbox error: {}", e)),
            }

            if !lumen_dir.exists() {
                match std::fs::create_dir_all(&lumen_dir) {
                    Ok(()) => messages.push("created Lumen/".to_string()),
                    Err(e) => messages.push(format!("failed to create Lumen/: {}", e)),
                }
            }

            // 1. Load served_by = "lumen" content .smod packages (#4162)
            let served_snapshot: Vec<ServedPackage> = SERVED_PACKAGES
                .lock()
                .map(|v| v.clone())
                .unwrap_or_default();
            for pkg in &served_snapshot {
                match load_served_package_archive_and_manifest(pkg)
                    .and_then(|(arch, man)| load_archive_runtime(arch, man, host))
                {
                    Ok(info) => messages.push(format!("smod {}", info)),
                    Err(e) => messages.push(format!("failed smod {}: {}", pkg.id, e)),
                }
            }

            // 2. Load drop-in mods from Lumen/
            if lumen_dir.exists() {
                if let Ok(entries) = std::fs::read_dir(&lumen_dir) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if is_mod_entry(&path) {
                            let name = path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_string();
                            match load_mod_runtime(&path, host) {
                                Ok(info) => messages.push(info),
                                Err(e) => messages.push(format!("failed {}: {}", name, e)),
                            }
                        }
                    }
                }
            }

            let summary = if messages.is_empty() {
                "Lumen ready (no mods in Lumen/)".to_string()
            } else {
                messages.join(" | ")
            };
            let line = format!("Lumen: {} — {}", event.name, summary);
            if let Some(player) = host.player(event.player) {
                let _ = player.tell(host, Text::literal(line));
                let dbg = take_debug_reg();
                if !dbg.is_empty() {
                    let _ = player.tell(host, Text::literal(format!("[Lumen debug] {}", dbg)));
                }
            }
        }

        let player_name = event.name.to_string();
        let player_uuid = event.player;
        api::with_host(host, || {
            if let Ok(mods) = LOADED_MODS.lock() {
                for loaded in mods.values() {
                    loaded.dispatch_player_join(&player_name, player_uuid);
                }
            }
        });
        flush_all_chat(host);
    }
}

fn run_inline_test() -> Result<String, String> {
    let archive = Arc::new(ModArchive::new("inline-test"));
    let vm = LumenVm::new(archive).map_err(|e| e.to_string())?;

    let script = r#"
        local t = {1, 2, 3}
        local sum = 0
        for _, v in ipairs(t) do sum = sum + v end
        return "sum=" .. tostring(sum) .. " math.pi=" .. tostring(math.pi)
    "#;

    let result: String = vm
        .lua
        .load(script)
        .set_mode(mlua::ChunkMode::Text)
        .eval()
        .map_err(|e| e.to_string())?;

    Ok(result)
}

/// Load a Luau mod into a live runtime VM and register it in `LOADED_MODS`.
fn load_mod_runtime(path: &Path, host: &mut dyn ServerHost) -> Result<String, String> {
    let (archive, manifest) = load_archive_and_manifest(path)?;
    load_archive_runtime(archive, manifest, host)
}

fn load_archive_runtime(
    archive: Arc<ModArchive>,
    manifest: ModManifest,
    host: &mut dyn ServerHost,
) -> Result<String, String> {
    let scope = match &archive.served_package {
        Some(pkg_id) => id::NamespaceScope::Served(pkg_id.clone()),
        None => id::NamespaceScope::DropIn,
    };
    let _ns_guard = id::enter_namespace_scope(scope);

    consent::record_local_mod(&manifest.id, &archive);
    audio::register_mod_archive(&manifest.id, archive.clone());
    let chat_queue = Arc::new(Mutex::new(Vec::<String>::new()));

    validate_luau_entrypoint(&manifest.id, &manifest.main)?;

    let vm = Arc::new(LumenVm::new(archive).map_err(|e| e.to_string())?);
    install_lumen_chat(&vm, chat_queue.clone())?;
    install_print_redirect(&vm)?;

    let scheduler = ModScheduler::new(chat_queue.clone());
    scheduler.install(&vm)?;
    let mod_events = ModEvents::new(chat_queue.clone());
    mod_events.install(&vm)?;
    api::install_all(&vm, &manifest.id)?;
    interop::install_lua_interop(vm.clone(), &manifest.id, manifest.exports.clone())?;

    let ret = api::with_host(host, || {
        vm.load_entrypoint_string(&manifest.main)
            .map_err(|e| e.to_string())
    })?;

    if let Ok(mut q) = chat_queue.lock() {
        for msg in q.drain(..) {
            let _ = host.messages().broadcast(Text::literal(msg));
        }
    }

    if let Ok(mut mods) = LOADED_MODS.lock() {
        mods.insert(
            manifest.id.clone(),
            LoadedMod {
                vm,
                scheduler,
                events: mod_events,
            },
        );
    }

    Ok(format!(
        "loaded {} v{} [luau] → {}",
        manifest.name, manifest.version, ret
    ))
}

fn install_lumen_chat(vm: &LumenVm, queue: Arc<Mutex<Vec<String>>>) -> Result<(), String> {
    let lua = &vm.lua;
    let lumen = lua.create_table().map_err(|e| e.to_string())?;
    let chat = lua.create_table().map_err(|e| e.to_string())?;

    let queue_clone = queue.clone();
    let echo = lua
        .create_function(move |_, msg: String| {
            if let Ok(mut q) = queue_clone.lock() {
                if q.len() < 32 {
                    let safe: String = msg.chars().take(512).collect();
                    q.push(safe);
                }
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;

    chat.set("echo", echo.clone()).map_err(|e| e.to_string())?;
    chat.set("send", echo).map_err(|e| e.to_string())?;
    lumen.set("chat", chat).map_err(|e| e.to_string())?;
    lua.globals()
        .set("Lumen", lumen)
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn install_print_redirect(vm: &LumenVm) -> Result<(), String> {
    let script = r##"
        local old_print = print
        print = function(...)
            local parts = {}
            for i = 1, select("#", ...) do
                table.insert(parts, tostring(select(i, ...)))
            end
            local line = table.concat(parts, "  ")
            if Lumen and Lumen.chat and Lumen.chat.echo then
                Lumen.chat.echo(line)
            end
            old_print(...)
        end
    "##;
    vm.lua
        .load(script)
        .set_mode(mlua::ChunkMode::Text)
        .exec()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_typescript_and_javascript_entrypoints_in_luau_only_runtime() {
        assert!(validate_luau_entrypoint("demo", "init.luau").is_ok());
        assert!(validate_luau_entrypoint("demo", "init.lua").is_ok());
        let ts_err = validate_luau_entrypoint("demo", "init.ts").unwrap_err();
        assert!(ts_err.contains("Lumen SDK CLI"));
        let js_err = validate_luau_entrypoint("demo", "main.js").unwrap_err();
        assert!(js_err.contains("Luau"));
    }

    #[test]
    fn enforces_kid_safe_sandbox_limiters() {
        // 1. Storage value size cap (64 KB)
        let tmp = std::env::temp_dir().join(format!("lumen_sandbox_cap_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        storage::set_instance_dir(&tmp);
        let huge = "x".repeat(70_000);
        assert!(storage::set("cap_test_mod", "big", serde_json::json!(huge)).is_err());
        let _ = std::fs::remove_dir_all(&tmp);

        // 2. FOV & camera NaN rejection + clamping
        client_state::clear_all_overrides();
        client_state::set_fov("cap_test_mod", f32::NAN);
        assert!((client_state::combined_fov_multiplier() - 1.0).abs() < 1e-5);
        client_state::set_fov("cap_test_mod", 999.0);
        assert!((client_state::combined_fov_multiplier() - 2.5).abs() < 1e-5);
        client_state::set_camera_offset(Some([f64::INFINITY, 0.0, 0.0]));
        assert!(client_state::get_camera_offset().is_none());
        client_state::set_camera_offset(Some([1000.0, -1000.0, 2.0]));
        assert_eq!(client_state::get_camera_offset(), Some([16.0, -16.0, 2.0]));
        client_state::clear_all_overrides();

        // 3. Per-tick entity summon & lightning quotas
        api::reset_tick_quotas();
        for _ in 0..16 {
            assert!(api::try_consume_summon_quota("spam_mod"));
        }
        assert!(!api::try_consume_summon_quota("spam_mod"));
        for _ in 0..8 {
            assert!(api::try_consume_lightning_quota("spam_mod"));
        }
        assert!(!api::try_consume_lightning_quota("spam_mod"));
        api::reset_tick_quotas();
        assert!(api::try_consume_summon_quota("spam_mod"));

        // 4. HUD overlay cap per mod (32)
        atmosphere::clear_all_client_state();
        for i in 0..40 {
            atmosphere::set_overlay(atmosphere::HudOverlay {
                mod_id: "hud_spam".into(),
                id: format!("ov_{}", i),
                z_order: 0,
                ttl_ticks: None,
                kind: atmosphere::HudOverlayKind::Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 10.0,
                    h: 10.0,
                    color: 0xFFFFFFFF,
                    normalized: false,
                },
            });
        }
        // Only the first 32 were accepted; ov_35 must not exist.
        assert!(atmosphere::remove_overlay("hud_spam", "ov_0"));
        assert!(!atmosphere::remove_overlay("hud_spam", "ov_35"));
        atmosphere::clear_all_client_state();
    }

    #[test]
    fn all_luau_example_mods_load_and_hot_reload_cleanly() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        if !manifest_dir.join("examples").is_dir() {
            // Examples folder was moved/removed by user (e.g. into game/Lumen/); skip cleanly.
            return;
        }
        let examples = [
            "examples/generator",
            "examples/test_machine",
            "examples/power_demo",
            "examples/dweller_ambience",
            "examples/ts_crusher",
            "examples/gt_wireless",
            "examples/tier3_worldgen_demo",
            "examples/broken_script_demo",
        ];

        // TypeScript and JS source mods must be rejected by the Luau-only runtime with guidance to use the offline SDK CLI.
        for bad_ext in ["init.ts", "init.js"] {
            let tmp_bad =
                std::env::temp_dir().join(format!("lumen_reject_{}_{}", std::process::id(), bad_ext));
            let _ = std::fs::remove_dir_all(&tmp_bad);
            std::fs::create_dir_all(&tmp_bad).unwrap();
            std::fs::write(
                tmp_bad.join("mod.toml"),
                format!("[mod]\nid = \"bad_script\"\nname = \"Bad Script\"\nentry = \"{}\"\n", bad_ext),
            )
            .unwrap();
            std::fs::write(tmp_bad.join(bad_ext), "print('nope')").unwrap();
            let err = load_mod_for_registration(&tmp_bad)
                .expect_err("TS/JS entrypoint should be rejected in Luau-only runtime");
            assert!(err.contains("Lumen SDK CLI"), "unexpected error: {}", err);
            let _ = std::fs::remove_dir_all(&tmp_bad);
        }

        let mut asset_inputs = Vec::new();
        for rel in examples {
            let path = manifest_dir.join(rel);
            if !path.exists() {
                continue;
            }
            let input = load_mod_for_registration(&path)
                .unwrap_or_else(|e| panic!("failed initial registration for {}: {}", rel, e));
            asset_inputs.push(input);
        }

        // Expand dynamic multi-layer `#stone` tag ores after all mods finish registering!
        worldgen::finalize_tag_ores();

        // Compile resourcepacks/Lumen_Mods/ and datapacks/Lumen_Data/ from all real example mods!
        let tmp_inst =
            std::env::temp_dir().join(format!("lumen_examples_pack_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_inst);
        let report = assets::compile_resource_pack(
            &tmp_inst,
            &asset_inputs,
            &registry::all_blocks(),
            &registry::all_items(),
        )
        .expect("compile_resource_pack");
        assert!(report.pack_dir.join("pack.mcmeta").exists());

        let dp_report =
            datapack::compile_data_pack(&tmp_inst, &asset_inputs).expect("compile_data_pack");
        let dp_dir = &dp_report.pack_dirs[0];
        assert!(dp_dir.join("pack.mcmeta").exists());
        let _ = std::fs::remove_dir_all(&tmp_inst);

        // Simulate post-registration hot-reload for all Luau examples
        let prev_closed = *REGISTRATION_CLOSED.lock().unwrap();
        *REGISTRATION_CLOSED.lock().unwrap() = true;
        for rel in examples {
            let path = manifest_dir.join(rel);
            if !path.exists() {
                continue;
            }
            let res = load_mod_for_registration(&path);
            if res.is_err() {
                *REGISTRATION_CLOSED.lock().unwrap() = prev_closed;
                panic!("failed post-close reload for {}: {:?}", rel, res);
            }
        }
        *REGISTRATION_CLOSED.lock().unwrap() = prev_closed;
    }

    #[test]
    fn served_package_blocks_cross_namespace_registration_spoofing() {
        let mut spoof = vfs::ModArchive::new("alpha_pkg");
        spoof.served_package = Some("alpha_pkg".into());
        spoof.insert(
            "main.luau",
            b"Lumen.registry.register_block({ id = 'lumen:spoofed', template = 'minecraft:stone' })"
                .to_vec(),
        );
        let err = load_archive_for_registration(
            Arc::new(spoof),
            manifest::ModManifest::fallback("alpha_pkg", "main.luau"),
        )
        .expect_err("served package must not register under lumen:*");
        assert!(
            err.contains("alpha_pkg:*"),
            "unexpected namespace error: {}",
            err
        );

        let mut valid = vfs::ModArchive::new("alpha_pkg");
        valid.served_package = Some("alpha_pkg".into());
        valid.insert(
            "main.luau",
            b"Lumen.registry.register_block({ id = 'alpha_pkg:machine', template = 'minecraft:stone' })"
                .to_vec(),
        );
        load_archive_for_registration(
            Arc::new(valid),
            manifest::ModManifest::fallback("alpha_pkg", "main.luau"),
        )
        .expect("served package should register under its own namespace");
        assert!(registry::is_block_id("alpha_pkg:machine"));
    }

    #[test]
    fn tstl_style_luau_with_json_console_and_require_runs_in_sandbox() {
        let mut arch = vfs::ModArchive::new("tstl_pkg");
        arch.served_package = Some("tstl_pkg".into());
        arch.insert(
            "lualib_bundle.luau",
            b"local function __TS__ArrayMap(self, fn)\n\
                local out = {}\n\
                for i = 1, #self do out[i] = fn(nil, self[i], i - 1, self) end\n\
                return out\n\
              end\n\
              return { __TS__ArrayMap = __TS__ArrayMap }\n"
                .to_vec(),
        );
        arch.insert(
            "init.luau",
            b"local lib = require(\"lualib_bundle\")\n\
              local ores = lib.__TS__ArrayMap({\"iron\", \"gold\"}, function(_, x) return \"minecraft:\" .. x end)\n\
              Lumen.registry.register_block({ id = \"tstl_pkg:smelter\", template = \"minecraft:stone\" })\n\
              local encoded = JSON.stringify({ count = #ores, ok = true })\n\
              local decoded = JSON.parse(encoded)\n\
              console.log(\"TSTL decoded:\", decoded.count)\n\
              assert(decoded.count == 2 and decoded.ok == true)\n"
                .to_vec(),
        );
        load_archive_for_registration(
            Arc::new(arch),
            manifest::ModManifest::fallback("tstl_pkg", "init.luau"),
        )
        .expect("TSTL-style Luau with lualib_bundle + JSON + console should execute in LumenVm sandbox");
        assert!(registry::is_block_id("tstl_pkg:smelter"));
    }

    #[test]
    fn hybrid_ts_and_luau_showcase_mod_loads_and_registers_everything() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("examples/lumen_showcase/data/lumen_showcase/lumen");
        if !dir.is_dir() {
            return;
        }
        let mut arch = vfs::ModArchive::from_dir(&dir).expect("load lumen_showcase archive");
        arch.served_package = Some("lumen_showcase".into());
        let man_bytes = arch.get("mod.toml").expect("mod.toml").to_vec();
        let manifest = manifest::ModManifest::from_bytes(&man_bytes).expect("parse mod.toml");
        load_archive_for_registration(Arc::new(arch), manifest)
            .expect("lumen_showcase hybrid TS+Luau mod should register cleanly");

        assert!(registry::is_block_id("lumen_showcase:prism_stone"));
        assert!(registry::is_block_id("lumen_showcase:electric_smelter"));
        assert!(registry::is_item_id("lumen_showcase:omni_wrench"));
        assert!(fluid::is_fluid_id("lumen_showcase:super_steam"));
        assert!(machine::is_machine_id("lumen_showcase:electric_smelter"));
        assert!(layout::get_layout("lumen_showcase:electric_smelter").is_some());
        assert!(custom_entity::is_entity_id("lumen_showcase:void_watcher"));
    }
}
