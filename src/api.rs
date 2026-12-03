use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

const MAX_ENTITY_SUMMONS_PER_TICK: u32 = 16;
const MAX_LIGHTNING_PER_TICK: u32 = 8;

static TICK_SUMMON_COUNTS: LazyLock<Mutex<HashMap<String, u32>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static TICK_LIGHTNING_COUNTS: LazyLock<Mutex<HashMap<String, u32>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Reset per-server-tick mod rate limit counters (called once per `server_tick`).
pub fn reset_tick_quotas() {
    if let Ok(mut m) = TICK_SUMMON_COUNTS.lock() {
        m.clear();
    }
    if let Ok(mut m) = TICK_LIGHTNING_COUNTS.lock() {
        m.clear();
    }
}

pub fn try_consume_summon_quota(mod_id: &str) -> bool {
    let Ok(mut m) = TICK_SUMMON_COUNTS.lock() else {
        return false;
    };
    let c = m.entry(mod_id.to_string()).or_insert(0);
    if *c >= MAX_ENTITY_SUMMONS_PER_TICK {
        return false;
    }
    *c += 1;
    true
}

pub fn try_consume_lightning_quota(mod_id: &str) -> bool {
    let Ok(mut m) = TICK_LIGHTNING_COUNTS.lock() else {
        return false;
    };
    let c = m.entry(mod_id.to_string()).or_insert(0);
    if *c >= MAX_LIGHTNING_PER_TICK {
        return false;
    }
    *c += 1;
    true
}
use std::sync::atomic::{AtomicBool, Ordering};

use mlua::{Table, Value};
use mod_api::{
    BlockMetadata, BlockUpdateFlags, Compound, HostBlockStates, HostTransaction, Identifier,
    ItemStack, LightLayer, ServerHost, SoundSource, Text, ENERGY,
};

use crate::client_state::{self, ClientAction};
use crate::energy::DEFAULT_DIM;
use crate::events::{json_to_lua, lua_to_json};
use crate::machine::{EnergySpec, FluidSpec, FuelSpec, MachineRole, MachineSpec};
use crate::recipe::RecipeSpec;
use crate::vm::LumenVm;

static IS_DEDICATED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static CURRENT_HOST: Cell<Option<*mut dyn ServerHost>> = const { Cell::new(None) };
}

pub fn set_dedicated(dedicated: bool) {
    IS_DEDICATED.store(dedicated, Ordering::Relaxed);
}

pub fn is_automation_allowed() -> bool {
    !IS_DEDICATED.load(Ordering::Relaxed)
}

/// Run a closure while exposing `host` to Lua API calls on this thread.
/// Automatically clears the pointer when the scope exits (even on panic).
pub fn with_host<R>(host: &mut dyn ServerHost, f: impl FnOnce() -> R) -> R {
    struct Guard(Option<*mut dyn ServerHost>);
    impl Drop for Guard {
        fn drop(&mut self) {
            CURRENT_HOST.with(|c| c.set(self.0));
        }
    }

    // SAFETY: The pointer is only dereferenced synchronously inside `f` on this thread
    // and is cleared by `Guard` before `host` is released.
    let raw: *mut dyn ServerHost = unsafe { std::mem::transmute(host as *mut dyn ServerHost) };
    let prev = CURRENT_HOST.with(|c| c.replace(Some(raw)));
    let _guard = Guard(prev);
    f()
}

pub fn try_with_host<R>(f: impl FnOnce(&mut dyn ServerHost) -> R) -> Option<R> {
    let ptr = CURRENT_HOST.with(|c| c.get())?;
    // SAFETY: `with_host` guarantees `ptr` is valid for the duration of the call.
    let host = unsafe { &mut *ptr };
    Some(f(host))
}

fn with_current_host<R>(
    f: impl FnOnce(&mut dyn ServerHost) -> Result<R, String>,
) -> mlua::Result<R> {
    let ptr = CURRENT_HOST
        .with(|c| c.get())
        .ok_or_else(|| mlua::Error::RuntimeError("no active Sunrise host context".into()))?;
    // SAFETY: `with_host` guarantees `ptr` is valid for the duration of the call.
    let host = unsafe { &mut *ptr };
    f(host).map_err(mlua::Error::RuntimeError)
}

fn require_automation() -> mlua::Result<()> {
    if is_automation_allowed() {
        Ok(())
    } else {
        Err(mlua::Error::RuntimeError(
            "automation API is disabled on dedicated/multiplayer servers".into(),
        ))
    }
}

fn parse_sound_source(s: Option<&str>) -> SoundSource {
    match s.unwrap_or("master").to_ascii_lowercase().as_str() {
        "music" => SoundSource::Music,
        "records" | "record" => SoundSource::Records,
        "weather" => SoundSource::Weather,
        "blocks" | "block" => SoundSource::Blocks,
        "hostile" => SoundSource::Hostile,
        "neutral" => SoundSource::Neutral,
        "players" | "player" => SoundSource::Players,
        "ambient" => SoundSource::Ambient,
        _ => SoundSource::Master,
    }
}

fn parse_recipes_table(tbl: &Table) -> mlua::Result<Vec<RecipeSpec>> {
    let mut recipes = Vec::new();
    for entry in tbl.sequence_values::<Table>() {
        let r = entry?;
        let input: String = r.get("input")?;
        let output: String = r.get("output")?;
        let input_count: u32 = r.get("input_count").unwrap_or(1).max(1);
        let output_count: u32 = r.get("output_count").unwrap_or(1).max(1);
        let ticks: u32 = r.get("ticks").unwrap_or(100).max(1);
        let energy_per_tick: i32 = r
            .get::<i32>("eu_per_tick")
            .or_else(|_| r.get::<i32>("energy_per_tick"))
            .unwrap_or(0)
            .max(0);
        let input_slot: usize = r.get("input_slot").unwrap_or(0);
        let output_slot: usize = r.get("output_slot").unwrap_or(1);
        recipes.push(RecipeSpec {
            input,
            input_count,
            output,
            output_count,
            ticks,
            energy_per_tick,
            input_slot,
            output_slot,
        });
    }
    Ok(recipes)
}

fn get_display_name(spec: &Table, fallback: &str) -> String {
    spec.get::<String>("display_name")
        .or_else(|_| spec.get::<String>("name"))
        .unwrap_or_else(|_| fallback.to_string())
}

/// Install all `Lumen.*` API tables into the mod's sandboxed VM.
pub fn install_all(vm: &LumenVm, mod_id: &str) -> Result<(), String> {
    let lua = &vm.lua;
    let lumen: Table = lua.globals().get("Lumen").map_err(|e| e.to_string())?;

    // Lumen.is_singleplayer() -> bool
    let is_sp = lua
        .create_function(|_, ()| Ok(is_automation_allowed()))
        .map_err(|e| e.to_string())?;
    lumen
        .set("is_singleplayer", is_sp)
        .map_err(|e| e.to_string())?;

    // --- Lumen.player ---
    let player = lua.create_table().map_err(|e| e.to_string())?;

    let count = lua
        .create_function(|_, ()| {
            with_current_host(|host| Ok(host.players().server_players().len()))
        })
        .map_err(|e| e.to_string())?;
    player.set("count", count).map_err(|e| e.to_string())?;

    // Lumen.player.get_all() -> { { name, uuid, x, y, z, yaw, pitch, dimension }, ... }
    let get_all = lua
        .create_function(|lua, ()| {
            let players_info = with_current_host(|host| {
                let mut list = Vec::new();
                for p in host.players().server_players() {
                    let name = p.name(host).map(str::to_string).unwrap_or_default();
                    let uuid = format!("{:032x}", p.uuid());
                    let pos = p.entity().position(host).unwrap_or([0.0, 0.0, 0.0]);
                    let rot = p.entity().rotation(host).unwrap_or([0.0, 0.0]);
                    let dim = p
                        .dimension(host)
                        .map(|d| d.to_string())
                        .unwrap_or_else(|| DEFAULT_DIM.to_string());
                    list.push((name, uuid, pos, rot, dim));
                }
                Ok(list)
            })?;

            let out = lua.create_table()?;
            for (idx, (name, uuid, pos, rot, dim)) in players_info.into_iter().enumerate() {
                let t = lua.create_table()?;
                t.set("name", name)?;
                t.set("uuid", uuid)?;
                t.set("x", pos[0])?;
                t.set("y", pos[1])?;
                t.set("z", pos[2])?;
                t.set("yaw", rot[0])?;
                t.set("pitch", rot[1])?;
                t.set("dimension", dim)?;
                out.set(idx + 1, t)?;
            }
            Ok(out)
        })
        .map_err(|e| e.to_string())?;
    player.set("get_all", get_all).map_err(|e| e.to_string())?;

    // Lumen.player.get_pos([player_name]) -> { x, y, z, yaw, pitch, dimension, name } | nil
    let get_pos = lua
        .create_function(|lua, name_opt: Option<String>| {
            let info = with_current_host(|host| {
                let target = if let Some(ref name) = name_opt {
                    host.players().player_by_name(name)
                } else {
                    host.players().server_players().into_iter().next()
                };
                let Some(p) = target else {
                    return Ok(None);
                };
                let pos = p.entity().position(host).unwrap_or([0.0, 0.0, 0.0]);
                let rot = p.entity().rotation(host).unwrap_or([0.0, 0.0]);
                let name = p.name(host).map(str::to_string).unwrap_or_default();
                let dim = p
                    .dimension(host)
                    .map(|d| d.to_string())
                    .unwrap_or_else(|| DEFAULT_DIM.to_string());
                Ok(Some((name, pos, rot, dim)))
            })?;

            let Some((name, pos, rot, dim)) = info else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table()?;
            t.set("name", name)?;
            t.set("x", pos[0])?;
            t.set("y", pos[1])?;
            t.set("z", pos[2])?;
            t.set("yaw", rot[0])?;
            t.set("pitch", rot[1])?;
            t.set("dimension", dim)?;
            Ok(Value::Table(t))
        })
        .map_err(|e| e.to_string())?;
    player.set("get_pos", get_pos).map_err(|e| e.to_string())?;

    // Lumen.player.play_sound(player_name_or_nil, sound_id [, volume, pitch, source]) -> bool
    // Plays a sound directly to one player (or all players if nil) — ideal for horror whispers/stingers.
    let player_play_sound = lua
        .create_function(
            |_,
             (name_opt, sound, volume, pitch, source): (
                Option<String>,
                String,
                Option<f32>,
                Option<f32>,
                Option<String>,
            )| {
                let vol = volume.unwrap_or(1.0);
                let pit = pitch.unwrap_or(1.0);
                let src = parse_sound_source(source.as_deref());
                with_current_host(|host| {
                    if let Some(ref name) = name_opt {
                        if let Some(p) = host.players().player_by_name(name) {
                            return Ok(p.play_sound(host, &sound, src, vol, pit));
                        }
                        return Ok(false);
                    }
                    let mut any = false;
                    for p in host.players().server_players() {
                        any |= p.play_sound(host, &sound, src, vol, pit);
                    }
                    Ok(any)
                })
            },
        )
        .map_err(|e| e.to_string())?;
    player
        .set("play_sound", player_play_sound)
        .map_err(|e| e.to_string())?;

    // Lumen.player.tell(player_name_or_nil, message) -> bool
    let player_tell = lua
        .create_function(|_, (name_opt, msg): (Option<String>, String)| {
            with_current_host(|host| {
                if let Some(ref name) = name_opt {
                    if let Some(p) = host.players().player_by_name(name) {
                        return Ok(p.tell(host, Text::literal(msg)).unwrap_or(false));
                    }
                    return Ok(false);
                }
                let _ = host.messages().broadcast(Text::literal(msg));
                Ok(true)
            })
        })
        .map_err(|e| e.to_string())?;
    player.set("tell", player_tell).map_err(|e| e.to_string())?;

    let select_slot = lua
        .create_function(|_, slot: u8| {
            require_automation()?;
            client_state::push_action(ClientAction::SelectSlot(slot));
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    player
        .set("select_slot", select_slot)
        .map_err(|e| e.to_string())?;

    let push = lua
        .create_function(|_, (vx, vy, vz): (f32, f32, f32)| {
            require_automation()?;
            client_state::push_action(ClientAction::PushPlayer([vx, vy, vz]));
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    player.set("push", push).map_err(|e| e.to_string())?;

    lumen.set("player", player).map_err(|e| e.to_string())?;

    // --- Lumen.world ---
    let world = lua.create_table().map_err(|e| e.to_string())?;

    // Lumen.world.get_block(x, y, z [, dim]) -> string | nil
    let get_block = lua
        .create_function(|_, (x, y, z, dim): (i32, i32, i32, Option<String>)| {
            let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
            with_current_host(|host| {
                let Some(level) = host.level(&dim) else {
                    return Ok(None);
                };
                let Some(block_key) = level.block(host, [x, y, z]) else {
                    return Ok(None);
                };
                Ok(host.block_states().name(block_key).ok().map(str::to_string))
            })
        })
        .map_err(|e| e.to_string())?;
    world.set("get_block", get_block).map_err(|e| e.to_string())?;

    // Lumen.world.set_block(x, y, z, block_state_str [, dim]) -> bool
    let set_block = lua
        .create_function(
            |_, (x, y, z, state_str, dim): (i32, i32, i32, String, Option<String>)| {
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                with_current_host(|host| {
                    let Some(level) = host.level(&dim) else {
                        return Ok(false);
                    };
                    let Some(state) = host.block_state_id(&state_str) else {
                        return Err(format!("unknown block state '{}'", state_str));
                    };
                    let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
                    level
                        .set_block(host, [x, y, z], state, flags)
                        .map_err(|e| format!("{:?}", e))
                })
            },
        )
        .map_err(|e| e.to_string())?;
    world.set("set_block", set_block).map_err(|e| e.to_string())?;

    // Lumen.world.find_blocks(min_pos, max_pos, block_id [, dim]) -> { {x, y, z}, ... }
    // Runs the 3D scan natively in Rust; capped at 65,536 blocks per call.
    let find_blocks = lua
        .create_function(
            |lua, (min_t, max_t, target, dim): (Table, Table, String, Option<String>)| {
                let min_x: i32 = min_t.get("x")?;
                let min_y: i32 = min_t.get("y")?;
                let min_z: i32 = min_t.get("z")?;
                let max_x: i32 = max_t.get("x")?;
                let max_y: i32 = max_t.get("y")?;
                let max_z: i32 = max_t.get("z")?;
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());

                let dx = (max_x - min_x + 1).max(0) as u64;
                let dy = (max_y - min_y + 1).max(0) as u64;
                let dz = (max_z - min_z + 1).max(0) as u64;
                if dx * dy * dz > 65_536 {
                    return Err(mlua::Error::RuntimeError(
                        "find_blocks volume exceeds 65,536 blocks".into(),
                    ));
                }

                let matches = with_current_host(|host| {
                    let Some(level) = host.level(&dim) else {
                        return Ok(Vec::new());
                    };
                    let mut found = Vec::new();
                    for x in min_x..=max_x {
                        for y in min_y..=max_y {
                            for z in min_z..=max_z {
                                if let Some(key) = level.block(host, [x, y, z]) {
                                    if let Ok(name) = host.block_states().name(key) {
                                        if name == target || name.contains(&target) {
                                            found.push((x, y, z));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Ok(found)
                })?;

                let out = lua.create_table()?;
                for (idx, (x, y, z)) in matches.into_iter().enumerate() {
                    let entry = lua.create_table()?;
                    entry.set("x", x)?;
                    entry.set("y", y)?;
                    entry.set("z", z)?;
                    out.set(idx + 1, entry)?;
                }
                Ok(out)
            },
        )
        .map_err(|e| e.to_string())?;
    world
        .set("find_blocks", find_blocks)
        .map_err(|e| e.to_string())?;

    // Lumen.world.play_sound(sound_id, x, y, z [, volume, pitch, source, dim]) -> bool
    let play_sound = lua
        .create_function(
            |_,
             (sound, x, y, z, volume, pitch, source, dim): (
                String,
                f64,
                f64,
                f64,
                Option<f32>,
                Option<f32>,
                Option<String>,
                Option<String>,
            )| {
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                let vol = volume.unwrap_or(1.0);
                let pit = pitch.unwrap_or(1.0);
                let src = parse_sound_source(source.as_deref());
                with_current_host(|host| {
                    let Some(level) = host.level(&dim) else {
                        return Ok(false);
                    };
                    Ok(level.play_sound(host, &sound, [x, y, z], src, vol, pit, None))
                })
            },
        )
        .map_err(|e| e.to_string())?;
    world
        .set("play_sound", play_sound)
        .map_err(|e| e.to_string())?;

    // Lumen.world.get_time([dim]) -> { game_time, day_time, is_night } | nil
    let get_time = lua
        .create_function(|lua, dim: Option<String>| {
            let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
            let times = with_current_host(|host| {
                let Some(level) = host.level(&dim) else {
                    return Ok(None);
                };
                let game_time = level.game_time(host).unwrap_or(0);
                let day_time = level.day_time(host).unwrap_or(0);
                Ok(Some((game_time, day_time)))
            })?;
            let Some((game_time, day_time)) = times else {
                return Ok(Value::Nil);
            };
            let tod = day_time.rem_euclid(24_000);
            let is_night = (13_000..23_000).contains(&tod);
            let t = lua.create_table()?;
            t.set("game_time", game_time)?;
            t.set("day_time", day_time)?;
            t.set("time_of_day", tod)?;
            t.set("is_night", is_night)?;
            Ok(Value::Table(t))
        })
        .map_err(|e| e.to_string())?;
    world.set("get_time", get_time).map_err(|e| e.to_string())?;

    // Lumen.world.get_light(x, y, z [, dim]) -> { block, sky, can_see_sky } | nil
    let get_light = lua
        .create_function(|lua, (x, y, z, dim): (i32, i32, i32, Option<String>)| {
            let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
            let light = with_current_host(|host| {
                let Some(level) = host.level(&dim) else {
                    return Ok(None);
                };
                let block = level
                    .brightness(host, LightLayer::Block, [x, y, z])
                    .unwrap_or(0);
                let sky = level
                    .brightness(host, LightLayer::Sky, [x, y, z])
                    .unwrap_or(0);
                let can_see_sky = level.can_see_sky(host, [x, y, z]).unwrap_or(false);
                Ok(Some((block, sky, can_see_sky)))
            })?;
            let Some((block, sky, can_see_sky)) = light else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table()?;
            t.set("block", block)?;
            t.set("sky", sky)?;
            t.set("can_see_sky", can_see_sky)?;
            Ok(Value::Table(t))
        })
        .map_err(|e| e.to_string())?;
    world.set("get_light", get_light).map_err(|e| e.to_string())?;

    lumen.set("world", world).map_err(|e| e.to_string())?;

    // --- Lumen.entity ---
    let entity_tbl = lua.create_table().map_err(|e| e.to_string())?;

    // Lumen.entity.summon(kind, x, y, z [, dim]) -> entity_id | nil
    let summon_mod = mod_id.to_string();
    let summon = lua
        .create_function(
            move |_, (kind, x, y, z, dim): (String, f64, f64, f64, Option<String>)| {
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return Ok(None);
                }
                if !try_consume_summon_quota(&summon_mod) {
                    return Ok(None);
                }
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                with_current_host(|host| {
                    let spawned = host.level(&dim).and_then(|lvl| {
                        lvl.summon(host, &kind, [x, y, z], Compound::default())
                            .ok()
                            .flatten()
                    });
                    Ok(spawned.map(|e| e.id()))
                })
            },
        )
        .map_err(|e| e.to_string())?;
    entity_tbl.set("summon", summon).map_err(|e| e.to_string())?;

    // Lumen.entity.get_pos(entity_id) -> { x, y, z, yaw, pitch } | nil
    let entity_get_pos = lua
        .create_function(|lua, id: u32| {
            let info = with_current_host(|host| {
                let Some(ent) = host.entity(id) else {
                    return Ok(None);
                };
                let pos = ent.position(host).unwrap_or([0.0, 0.0, 0.0]);
                let rot = ent.rotation(host).unwrap_or([0.0, 0.0]);
                Ok(Some((pos, rot)))
            })?;
            let Some((pos, rot)) = info else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table()?;
            t.set("x", pos[0])?;
            t.set("y", pos[1])?;
            t.set("z", pos[2])?;
            t.set("yaw", rot[0])?;
            t.set("pitch", rot[1])?;
            Ok(Value::Table(t))
        })
        .map_err(|e| e.to_string())?;
    entity_tbl
        .set("get_pos", entity_get_pos)
        .map_err(|e| e.to_string())?;

    // Lumen.entity.play_sound(entity_id, sound [, volume, pitch]) -> bool
    let entity_play_sound = lua
        .create_function(
            |_, (id, sound, volume, pitch): (u32, String, Option<f32>, Option<f32>)| {
                let vol = volume.unwrap_or(1.0);
                let pit = pitch.unwrap_or(1.0);
                with_current_host(|host| {
                    let Some(ent) = host.entity(id) else {
                        return Ok(false);
                    };
                    Ok(ent.play_sound(host, &sound, vol, pit))
                })
            },
        )
        .map_err(|e| e.to_string())?;
    entity_tbl
        .set("play_sound", entity_play_sound)
        .map_err(|e| e.to_string())?;

    lumen
        .set("entity", entity_tbl)
        .map_err(|e| e.to_string())?;

    // --- Lumen.commands (preserve existing table so ModEvents' `commands.register` isn't clobbered!) ---
    let commands: Table = match lumen.get::<Value>("commands").map_err(|e| e.to_string())? {
        Value::Table(t) => t,
        _ => {
            let t = lua.create_table().map_err(|e| e.to_string())?;
            lumen.set("commands", t.clone()).map_err(|e| e.to_string())?;
            t
        }
    };

    let run_cmd = lua
        .create_function(|_, cmd: String| {
            require_automation()?;
            with_current_host(|host| Ok(host.commands().run_command(&cmd)))
        })
        .map_err(|e| e.to_string())?;
    commands.set("run", run_cmd).map_err(|e| e.to_string())?;

    // --- Lumen.registry ---
    let registry = lua.create_table().map_err(|e| e.to_string())?;

    let register_block = lua
        .create_function(|_, spec: Table| {
            let json = lua_to_json(Value::Table(spec), 0)?;
            crate::tier3_ops::register_block_from_json(&json)
                .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    registry
        .set("register_block", register_block)
        .map_err(|e| e.to_string())?;

    let register_item = lua
        .create_function(|_, spec: Table| {
            let id: String = spec.get("id")?;
            let display_name = get_display_name(&spec, &id);
            let template: String = spec
                .get("template")
                .unwrap_or_else(|_| "minecraft:paper".into());
            let max_stack: u32 = spec.get("max_stack").unwrap_or(64);
            crate::registry::queue_item(crate::registry::ItemSpec {
                id,
                template,
                max_stack,
                display_name,
            })
            .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    registry
        .set("register_item", register_item)
        .map_err(|e| e.to_string())?;

    let register_fluid = lua
        .create_function(|_, spec: Table| {
            let id: String = spec.get("id")?;
            let display_name = get_display_name(&spec, &id);
            let world: bool = spec.get("world").unwrap_or(false);
            let bucket: bool = spec.get("bucket").unwrap_or(world);
            let tick_delay: i32 = spec.get("tick_delay").unwrap_or(5).max(1);
            let drop_off: i32 = spec.get("drop_off").unwrap_or(1).clamp(1, 7);
            let slope_find_distance: i32 =
                spec.get("slope_find_distance").unwrap_or(4).clamp(1, 4);
            let source_conversion: bool = spec.get("source_conversion").unwrap_or(false);
            crate::fluid::queue_fluid(crate::fluid::FluidDecl {
                id,
                display_name,
                world,
                bucket,
                tick_delay,
                drop_off,
                slope_find_distance,
                source_conversion,
            })
            .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    registry
        .set("register_fluid", register_fluid)
        .map_err(|e| e.to_string())?;

    let register_enchant = lua
        .create_function(|_, spec: Table| {
            let id: String = spec.get("id")?;
            let display_name = get_display_name(&spec, &id);
            let max_level: u32 = spec.get("max_level").unwrap_or(1);
            crate::registry::queue_enchantment(crate::registry::EnchantmentSpec {
                id,
                max_level,
                display_name,
            })
            .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    registry
        .set("register_enchantment", register_enchant)
        .map_err(|e| e.to_string())?;

    lumen.set("registry", registry).map_err(|e| e.to_string())?;

    // --- Lumen.config ---
    let config = lua.create_table().map_err(|e| e.to_string())?;
    let mod_id_load = mod_id.to_string();
    let load_cfg = lua
        .create_function(move |lua, ()| {
            let cfg = crate::config::load(&mod_id_load).map_err(mlua::Error::RuntimeError)?;
            let table = lua.create_table()?;
            for (k, v) in &cfg.values {
                table.set(k.as_str(), json_to_lua(lua, v)?)?;
            }
            Ok(table)
        })
        .map_err(|e| e.to_string())?;
    config.set("load", load_cfg).map_err(|e| e.to_string())?;

    let mod_id_save = mod_id.to_string();
    let save_cfg = lua
        .create_function(move |_, table: Table| {
            let mut cfg = crate::config::ModConfig::default();
            for pair in table.pairs::<String, Value>() {
                let (k, v) = pair?;
                cfg.values.insert(k, lua_to_json(v, 0)?);
            }
            crate::config::save(&mod_id_save, &cfg).map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    config.set("save", save_cfg).map_err(|e| e.to_string())?;

    lumen.set("config", config).map_err(|e| e.to_string())?;

    // --- Lumen.machine (unified table: declare, register_recipes, get_slot, set_slot) ---
    let machine = lua.create_table().map_err(|e| e.to_string())?;

    let declare = lua
        .create_function(|_, spec: Table| {
            let id: String = spec.get("id")?;
            let display_name = get_display_name(&spec, &id);
            let slots: u32 = spec.get("slots").unwrap_or(0);
            let role_str: String = spec.get("role").unwrap_or_default();
            let role = MachineRole::from_str(&role_str);
            let fluid_role = spec
                .get::<String>("fluid_role")
                .map(|s| MachineRole::from_str(&s))
                .unwrap_or_default();
            let item_role = spec
                .get::<String>("item_role")
                .map(|s| MachineRole::from_str(&s))
                .unwrap_or_default();
            let item_transfer_rate: i32 = spec.get("item_rate").unwrap_or(1).max(1);
            let default_channel: Option<String> = spec.get("channel").ok();
            let chunk_load: bool = spec
                .get("chunk_load")
                .unwrap_or(role == MachineRole::Transmitter || default_channel.is_some());

            let energy = if let Ok(et) = spec.get::<Table>("energy") {
                let capacity: i32 = et.get("capacity").unwrap_or(0).max(0);
                let max_io: i32 = et.get("max_io").unwrap_or(100).max(0);
                let max_insert: i32 = et
                    .get::<i32>("max_eu_in")
                    .or_else(|_| et.get::<i32>("max_insert"))
                    .unwrap_or(max_io)
                    .max(0);
                let max_extract: i32 = et
                    .get::<i32>("max_eu_out")
                    .or_else(|_| et.get::<i32>("max_extract"))
                    .unwrap_or(max_io)
                    .max(0);
                let generate_per_tick: i32 = et
                    .get::<i32>("generate_eu_per_tick")
                    .or_else(|_| et.get::<i32>("generate_per_tick"))
                    .unwrap_or(0)
                    .max(0);

                let mut fuels = HashMap::new();
                if let Ok(ft) = et.get::<Table>("fuels") {
                    for pair in ft.pairs::<String, Value>() {
                        let (item_id, fval) = pair?;
                        let (burn_ticks, ept) = match fval {
                            Value::Table(fspec) => {
                                let bt = fspec.get::<u32>("burn_ticks").unwrap_or(200).max(1);
                                let ep = fspec
                                    .get::<i32>("eu_per_tick")
                                    .or_else(|_| fspec.get::<i32>("energy_per_tick"))
                                    .unwrap_or(generate_per_tick.max(10))
                                    .max(0);
                                (bt, ep)
                            }
                            Value::Integer(bt) => ((bt.max(1)) as u32, generate_per_tick.max(10)),
                            Value::Number(bt) => ((bt.max(1.0)) as u32, generate_per_tick.max(10)),
                            _ => continue,
                        };
                        fuels.insert(
                            item_id,
                            FuelSpec {
                                burn_ticks,
                                energy_per_tick: ept,
                            },
                        );
                    }
                }
                Some(EnergySpec {
                    capacity,
                    max_insert,
                    max_extract,
                    generate_per_tick,
                    fuels,
                })
            } else {
                None
            };

            let fluids = if let Ok(ft) = spec.get::<Table>("fluids") {
                let mut tanks = Vec::new();
                if let Ok(tt) = ft.get::<Table>("tanks") {
                    for cap in tt.sequence_values::<i32>() {
                        tanks.push(cap?.max(1));
                    }
                }
                let transfer_rate: i32 = ft.get("transfer_rate").unwrap_or(250).max(1);
                if tanks.is_empty() && !fluid_role.is_active() {
                    None
                } else {
                    Some(FluidSpec {
                        tanks,
                        transfer_rate,
                    })
                }
            } else {
                None
            };

            let input_slots: Vec<usize> = if let Ok(t) = spec.get::<Table>("inputs") {
                t.sequence_values::<usize>()
                    .collect::<mlua::Result<Vec<_>>>()?
            } else {
                (0..slots as usize).collect()
            };

            let output_slots: Vec<usize> = if let Ok(t) = spec.get::<Table>("outputs") {
                t.sequence_values::<usize>()
                    .collect::<mlua::Result<Vec<_>>>()?
            } else {
                (0..slots as usize).collect()
            };

            if let Ok(rt) = spec.get::<Table>("recipes") {
                let parsed = parse_recipes_table(&rt)?;
                crate::recipe::register_recipes(&id, parsed);
            }

            crate::machine::queue_machine(MachineSpec {
                id,
                slots,
                display_name,
                role,
                fluid_role,
                item_role,
                item_transfer_rate,
                default_channel,
                chunk_load,
                energy,
                fluids,
                input_slots,
                output_slots,
            })
            .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    machine.set("declare", declare).map_err(|e| e.to_string())?;

    // Lumen.machine.register_recipes(block_id, recipes_table)
    let register_recipes = lua
        .create_function(|_, (block_id, rt): (String, Table)| {
            let parsed = parse_recipes_table(&rt)?;
            crate::recipe::register_recipes(&block_id, parsed);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    machine
        .set("register_recipes", register_recipes)
        .map_err(|e| e.to_string())?;

    // Lumen.machine.get_slot(x, y, z, slot [, dim]) -> item_id | nil
    // Reads Sunrise's persistent BlockEntity slot when live; falls back to in-memory store.
    let get_slot = lua
        .create_function(
            |_, (x, y, z, slot, dim): (i32, i32, i32, usize, Option<String>)| {
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                if let Some(live) = try_with_host(|host| {
                    let level = host.level(&dim)?;
                    let be = host.block_entity(level, [x, y, z])?;
                    let stack_opt = be.item_slot(host, slot as u32).ok()?;
                    Some(stack_opt.and_then(|s| s.item().id(host).map(str::to_string)))
                })
                .flatten()
                {
                    return Ok(live);
                }
                let key = crate::machine::pos_key(x, y, z);
                let inv = crate::machine::get_inventory(&key, slot + 1);
                Ok(inv.get(slot).cloned().flatten())
            },
        )
        .map_err(|e| e.to_string())?;
    machine
        .set("get_slot", get_slot)
        .map_err(|e| e.to_string())?;

    // Lumen.machine.set_slot(x, y, z, slot, item_id_or_nil [, count, dim])
    // Writes Sunrise's persistent BlockEntity slot when live; falls back to in-memory store.
    let set_slot = lua
        .create_function(
            |_,
             (x, y, z, slot, item, count, dim): (
                i32,
                i32,
                i32,
                usize,
                Option<String>,
                Option<u32>,
                Option<String>,
            )| {
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                let cnt = count.unwrap_or(1).max(1);
                let wrote_live = try_with_host(|host| {
                    let level = host.level(&dim)?;
                    let be = host.block_entity(level, [x, y, z])?;
                    let stack = match &item {
                        Some(id_str) => {
                            let ident = Identifier::parse(id_str).ok()?;
                            let key = host.item_key(&ident)?;
                            ItemStack::new(key, cnt)
                        }
                        None => None,
                    };
                    let ok = host
                        .transaction(|host, tx| {
                            be.set_item_slot(host, tx, slot as u32, stack.clone())
                        })
                        .is_ok();
                    if ok {
                        let _ = be.set_changed(host);
                    }
                    Some(ok)
                })
                .flatten()
                .unwrap_or(false);

                if !wrote_live {
                    let key = crate::machine::pos_key(x, y, z);
                    crate::machine::set_slot(&key, slot, item);
                }
                Ok(())
            },
        )
        .map_err(|e| e.to_string())?;
    machine
        .set("set_slot", set_slot)
        .map_err(|e| e.to_string())?;

    lumen.set("machine", machine).map_err(|e| e.to_string())?;

    // --- Lumen.layout ---
    let layout_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let declare_layout = lua
        .create_function(|_, spec: Table| {
            let block_id: String = spec
                .get("block_id")
                .or_else(|_| spec.get("id"))
                .unwrap_or_default();
            let title: String = spec.get("title").unwrap_or_else(|_| "Machine".into());
            let width: f32 = spec.get("width").unwrap_or(176.0);
            let height: f32 = spec.get("height").unwrap_or(166.0);
            let inventory_x: f32 = spec.get("inventory_x").unwrap_or(8.0);
            let inventory_y: f32 = spec.get("inventory_y").unwrap_or(84.0);
            let background: Option<String> = spec.get("background").ok();
            let mut slots = Vec::new();
            if let Ok(slot_tbl) = spec.get::<Table>("slots") {
                for pair in slot_tbl.sequence_values::<Table>() {
                    let s = pair?;
                    slots.push(crate::layout::SlotPos {
                        slot: s.get("slot").unwrap_or(0),
                        x: s.get("x").unwrap_or(0),
                        y: s.get("y").unwrap_or(0),
                    });
                }
            }
            let mut bars = Vec::new();
            if let Ok(bar_tbl) = spec.get::<Table>("bars") {
                for pair in bar_tbl.sequence_values::<Table>() {
                    let b = pair?;
                    bars.push(crate::layout::BarSpec {
                        id: b.get("id").unwrap_or_else(|_| "bar".into()),
                        kind: b.get("kind").unwrap_or_else(|_| "horizontal".into()),
                        x: b.get("x").unwrap_or(0),
                        y: b.get("y").unwrap_or(0),
                        w: b.get("w").unwrap_or(16),
                        h: b.get("h").unwrap_or(16),
                        value_slot: b.get("value_slot").unwrap_or(0),
                        max_slot: b.get("max_slot").ok(),
                        max_value: b.get("max_value").ok(),
                        bg_color: b.get("bg_color").unwrap_or(0xFF2B2B2B),
                        fg_color: b.get("fg_color").unwrap_or(0xFF33CC55),
                        background: b.get("background").ok(),
                        foreground: b.get("foreground").ok(),
                        overlay: b.get("overlay").ok(),
                        tooltip: b.get("tooltip").ok(),
                    });
                }
            }
            let mut buttons = Vec::new();
            if let Ok(btn_tbl) = spec.get::<Table>("buttons") {
                for pair in btn_tbl.sequence_values::<Table>() {
                    let btn = pair?;
                    buttons.push(crate::layout::ButtonSpec {
                        id: btn.get("id").unwrap_or(0),
                        x: btn.get("x").unwrap_or(0),
                        y: btn.get("y").unwrap_or(0),
                        w: btn.get("w").unwrap_or(18),
                        h: btn.get("h").unwrap_or(18),
                        label: btn.get("label").ok(),
                        tooltip: btn.get("tooltip").ok(),
                        bg_color: btn.get("bg_color").unwrap_or(0xFF555555),
                        hover_color: btn.get("hover_color").unwrap_or(0xFF777777),
                    });
                }
            }
            crate::layout::register_layout(crate::layout::MenuLayout {
                block_id,
                title,
                width,
                height,
                inventory_x,
                inventory_y,
                background,
                slots,
                bars,
                buttons,
            })
            .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    layout_tbl
        .set("declare", declare_layout)
        .map_err(|e| e.to_string())?;
    lumen.set("layout", layout_tbl).map_err(|e| e.to_string())?;

    // --- Lumen.io ---
    let io_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let set_side = lua
        .create_function(|_, (x, y, z, face, mode): (i32, i32, i32, String, String)| {
            let f = crate::io::Face::from_str(&face)
                .ok_or_else(|| mlua::Error::external("bad face"))?;
            let m = crate::io::SideMode::from_str(&mode);
            crate::io::set_face(x, y, z, f, m);
            crate::network::invalidate_around(DEFAULT_DIM, crate::network::Pos(x, y, z));
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let get_side = lua
        .create_function(|_, (x, y, z, face): (i32, i32, i32, String)| {
            let f = crate::io::Face::from_str(&face)
                .ok_or_else(|| mlua::Error::external("bad face"))?;
            let cfg = crate::io::get(x, y, z);
            Ok(cfg.get(f).as_str().to_string())
        })
        .map_err(|e| e.to_string())?;
    io_tbl.set("set", set_side).map_err(|e| e.to_string())?;
    io_tbl.set("get", get_side).map_err(|e| e.to_string())?;
    lumen.set("io", io_tbl).map_err(|e| e.to_string())?;

    // --- Lumen.energy ---
    let energy_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let e_get = lua
        .create_function(|_, (x, y, z, dim): (i32, i32, i32, Option<String>)| {
            let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
            if let Some(amt) = try_with_host(|host| {
                let level = host.level(&dim)?;
                let cap = level.capability(host, &ENERGY, [x, y, z], None)?;
                Some(cap.amount(host) as i64)
            })
            .flatten()
            {
                return Ok(amt);
            }
            Ok(crate::energy::get_in(&dim, x, y, z))
        })
        .map_err(|e| e.to_string())?;

    let e_capacity = lua
        .create_function(|_, (x, y, z, dim): (i32, i32, i32, Option<String>)| {
            let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
            if let Some(cap_val) = try_with_host(|host| {
                let level = host.level(&dim)?;
                let cap = level.capability(host, &ENERGY, [x, y, z], None)?;
                Some(cap.capacity(host) as i64)
            })
            .flatten()
            {
                return Ok(cap_val);
            }
            Ok(crate::energy::capacity_in(&dim, x, y, z))
        })
        .map_err(|e| e.to_string())?;

    let e_set = lua
        .create_function(|_, (x, y, z, v, dim): (i32, i32, i32, i64, Option<String>)| {
            let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
            let target = v.max(0);
            let applied = try_with_host(|host| {
                let level = host.level(&dim)?;
                let cap = level.capability(host, &ENERGY, [x, y, z], None)?;
                let cur = cap.amount(host) as i64;
                if target > cur {
                    let delta = (target - cur).min(u32::MAX as i64) as u32;
                    let _ = host.transaction(|host, tx| Ok::<_, ()>(cap.insert(host, tx, delta)));
                } else if target < cur {
                    let delta = (cur - target).min(u32::MAX as i64) as u32;
                    let _ = host.transaction(|host, tx| Ok::<_, ()>(cap.extract(host, tx, delta)));
                }
                Some(true)
            })
            .flatten()
            .unwrap_or(false);
            if !applied {
                crate::energy::set_in(&dim, x, y, z, target);
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;

    let e_add = lua
        .create_function(|_, (x, y, z, d, dim): (i32, i32, i32, i64, Option<String>)| {
            let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
            if let Some(after) = try_with_host(|host| {
                let level = host.level(&dim)?;
                let cap = level.capability(host, &ENERGY, [x, y, z], None)?;
                if d > 0 {
                    let amt = d.min(u32::MAX as i64) as u32;
                    let _ = host.transaction(|host, tx| Ok::<_, ()>(cap.insert(host, tx, amt)));
                } else if d < 0 {
                    let amt = (-d).min(u32::MAX as i64) as u32;
                    let _ = host.transaction(|host, tx| Ok::<_, ()>(cap.extract(host, tx, amt)));
                }
                Some(cap.amount(host) as i64)
            })
            .flatten()
            {
                return Ok(after);
            }
            Ok(crate::energy::add_in(&dim, x, y, z, d))
        })
        .map_err(|e| e.to_string())?;

    let e_network = lua
        .create_function(|lua, (x, y, z, dim): (i32, i32, i32, Option<String>)| {
            let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
            let Some(net_id) = crate::network::network_for_node(&dim, crate::network::Pos(x, y, z))
            else {
                return Ok(Value::Nil);
            };
            let Some(net) = crate::network::get_network(net_id) else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table()?;
            t.set("id", net.id)?;
            t.set("cables", net.cables.len())?;
            t.set("producers", net.producers.len())?;
            t.set("buffers", net.buffers.len())?;
            t.set("consumers", net.consumers.len())?;
            Ok(Value::Table(t))
        })
        .map_err(|e| e.to_string())?;

    energy_tbl.set("get", e_get).map_err(|e| e.to_string())?;
    energy_tbl
        .set("capacity", e_capacity)
        .map_err(|e| e.to_string())?;
    energy_tbl.set("set", e_set).map_err(|e| e.to_string())?;
    energy_tbl.set("add", e_add).map_err(|e| e.to_string())?;
    energy_tbl
        .set("network_info", e_network)
        .map_err(|e| e.to_string())?;
    lumen.set("energy", energy_tbl).map_err(|e| e.to_string())?;

    // --- Lumen.fluid ---
    let fluid_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let f_get = lua
        .create_function(
            |lua, (x, y, z, tank, dim): (i32, i32, i32, Option<usize>, Option<String>)| {
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                let tank_idx = tank.unwrap_or(0);
                let cell = crate::fluid::get_tank(&dim, x, y, z, tank_idx);
                let t = lua.create_table()?;
                t.set("fluid", cell.fluid)?;
                t.set("amount", cell.amount)?;
                t.set("capacity", cell.capacity)?;
                Ok(t)
            },
        )
        .map_err(|e| e.to_string())?;
    let f_set = lua
        .create_function(
            |_,
             (x, y, z, fluid_id, amount, tank, dim): (
                i32,
                i32,
                i32,
                Option<String>,
                i64,
                Option<usize>,
                Option<String>,
            )| {
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                crate::fluid::set_tank(&dim, x, y, z, tank.unwrap_or(0), fluid_id, amount);
                Ok(())
            },
        )
        .map_err(|e| e.to_string())?;
    let f_insert = lua
        .create_function(
            |_,
             (x, y, z, fluid_id, amount, tank, dim): (
                i32,
                i32,
                i32,
                String,
                i64,
                Option<usize>,
                Option<String>,
            )| {
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                Ok(crate::fluid::insert_tank(
                    &dim,
                    x,
                    y,
                    z,
                    tank.unwrap_or(0),
                    &fluid_id,
                    amount,
                    4000,
                ))
            },
        )
        .map_err(|e| e.to_string())?;
    let f_extract = lua
        .create_function(
            |lua, (x, y, z, amount, tank, dim): (i32, i32, i32, i64, Option<usize>, Option<String>)| {
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                let Some((fid, taken)) =
                    crate::fluid::extract_tank(&dim, x, y, z, tank.unwrap_or(0), amount)
                else {
                    return Ok(Value::Nil);
                };
                let t = lua.create_table()?;
                t.set("fluid", fid)?;
                t.set("amount", taken)?;
                Ok(Value::Table(t))
            },
        )
        .map_err(|e| e.to_string())?;
    fluid_tbl.set("get", f_get).map_err(|e| e.to_string())?;
    fluid_tbl.set("set", f_set).map_err(|e| e.to_string())?;
    fluid_tbl
        .set("insert", f_insert)
        .map_err(|e| e.to_string())?;
    fluid_tbl
        .set("extract", f_extract)
        .map_err(|e| e.to_string())?;
    lumen.set("fluid", fluid_tbl).map_err(|e| e.to_string())?;

    // --- Lumen.network (hidden cached networks + visible wireless wormhole channels) ---
    let net_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let set_channel = lua
        .create_function(
            |_,
             (x, y, z, medium_s, channel, mode_s, chunk_load, dim): (
                i32,
                i32,
                i32,
                String,
                Option<String>,
                Option<String>,
                Option<bool>,
                Option<String>,
            )| {
                let medium = crate::network::Medium::from_str(&medium_s)
                    .ok_or_else(|| mlua::Error::RuntimeError(format!("unknown medium '{}'", medium_s)))?;
                let mode = crate::network::ChannelMode::from_str(mode_s.as_deref().unwrap_or("both"));
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                crate::network::set_channel(
                    medium,
                    &dim,
                    crate::network::Pos(x, y, z),
                    channel,
                    mode,
                    chunk_load.unwrap_or(true),
                )
                .map_err(mlua::Error::RuntimeError)?;
                Ok(())
            },
        )
        .map_err(|e| e.to_string())?;
    let list_channels = lua
        .create_function(|lua, medium_opt: Option<String>| {
            let filter = medium_opt.as_deref().and_then(crate::network::Medium::from_str);
            let out = lua.create_table()?;
            for (idx, info) in crate::network::list_visible_channels(filter)
                .into_iter()
                .enumerate()
            {
                let row = lua.create_table()?;
                row.set("medium", info.medium.as_str())?;
                row.set("channel", info.channel)?;
                let eps = lua.create_table()?;
                for (ei, (d, pos, mode, loaded)) in info.endpoints.into_iter().enumerate() {
                    let e = lua.create_table()?;
                    e.set("dim", d)?;
                    e.set("x", pos.0)?;
                    e.set("y", pos.1)?;
                    e.set("z", pos.2)?;
                    e.set("mode", mode.as_str())?;
                    e.set("chunk_loaded", loaded)?;
                    eps.set(ei + 1, e)?;
                }
                row.set("endpoints", eps)?;
                out.set(idx + 1, row)?;
            }
            Ok(out)
        })
        .map_err(|e| e.to_string())?;
    let net_info = lua
        .create_function(
            |lua, (x, y, z, medium_opt, dim): (i32, i32, i32, Option<String>, Option<String>)| {
                let medium = medium_opt
                    .as_deref()
                    .and_then(crate::network::Medium::from_str)
                    .unwrap_or(crate::network::Medium::Energy);
                let dim = dim.unwrap_or_else(|| DEFAULT_DIM.to_string());
                let Some(id) =
                    crate::network::network_for_medium_node(medium, &dim, crate::network::Pos(x, y, z))
                else {
                    return Ok(Value::Nil);
                };
                let Some(net) = crate::network::get_network(id) else {
                    return Ok(Value::Nil);
                };
                let t = lua.create_table()?;
                t.set("id", net.id)?;
                t.set("medium", net.medium.as_str())?;
                t.set("cables", net.cables.len())?;
                t.set("producers", net.producers.len())?;
                t.set("buffers", net.buffers.len())?;
                t.set("consumers", net.consumers.len())?;
                t.set("transmitters", net.transmitters.len())?;
                Ok(Value::Table(t))
            },
        )
        .map_err(|e| e.to_string())?;
    net_tbl
        .set("set_channel", set_channel)
        .map_err(|e| e.to_string())?;
    net_tbl
        .set("list_channels", list_channels)
        .map_err(|e| e.to_string())?;
    net_tbl.set("info", net_info).map_err(|e| e.to_string())?;
    lumen.set("network", net_tbl).map_err(|e| e.to_string())?;

    // --- Lumen.recipes (vanilla crafting & smelting datapack recipes) ---
    let recipes_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let add_shaped = lua
        .create_function(|_, spec: Table| {
            let id: String = spec.get("id")?;
            let pattern: Vec<String> = spec
                .get::<Table>("pattern")?
                .sequence_values::<String>()
                .collect::<mlua::Result<Vec<_>>>()?;
            let mut key = std::collections::BTreeMap::new();
            for pair in spec.get::<Table>("key")?.pairs::<String, String>() {
                let (k, v) = pair?;
                key.insert(k, v);
            }
            let result: String = spec.get("result")?;
            let count: u32 = spec.get("count").unwrap_or(1).max(1);
            crate::datapack::add_shaped(crate::datapack::ShapedRecipeDecl {
                id,
                pattern,
                key,
                result,
                count,
            })
            .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let add_shapeless = lua
        .create_function(|_, spec: Table| {
            let id: String = spec.get("id")?;
            let ingredients: Vec<String> = spec
                .get::<Table>("ingredients")?
                .sequence_values::<String>()
                .collect::<mlua::Result<Vec<_>>>()?;
            let result: String = spec.get("result")?;
            let count: u32 = spec.get("count").unwrap_or(1).max(1);
            crate::datapack::add_shapeless(crate::datapack::ShapelessRecipeDecl {
                id,
                ingredients,
                result,
                count,
            })
            .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let add_smelting = lua
        .create_function(|_, spec: Table| {
            let id: String = spec.get("id")?;
            let ingredient: String = spec.get("ingredient")?;
            let result: String = spec.get("result")?;
            let experience: f32 = spec.get("experience").unwrap_or(0.1);
            let cooking_time: u32 = spec.get("cooking_time").unwrap_or(200).max(1);
            crate::datapack::add_smelting(crate::datapack::SmeltingRecipeDecl {
                id,
                ingredient,
                result,
                experience,
                cooking_time,
            })
            .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    recipes_tbl
        .set("add_shaped", add_shaped)
        .map_err(|e| e.to_string())?;
    recipes_tbl
        .set("add_shapeless", add_shapeless)
        .map_err(|e| e.to_string())?;
    recipes_tbl
        .set("add_smelting", add_smelting)
        .map_err(|e| e.to_string())?;
    lumen
        .set("recipes", recipes_tbl)
        .map_err(|e| e.to_string())?;

    // --- Lumen.tags ---
    let tags_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let add_block_tag = lua
        .create_function(|_, (tag, block): (String, String)| {
            crate::datapack::add_tag(crate::datapack::TagKind::Block, &tag, &block)
                .map_err(mlua::Error::RuntimeError)
        })
        .map_err(|e| e.to_string())?;
    let add_item_tag = lua
        .create_function(|_, (tag, item): (String, String)| {
            crate::datapack::add_tag(crate::datapack::TagKind::Item, &tag, &item)
                .map_err(mlua::Error::RuntimeError)
        })
        .map_err(|e| e.to_string())?;
    let add_fluid_tag = lua
        .create_function(|_, (tag, fluid): (String, String)| {
            crate::datapack::add_tag(crate::datapack::TagKind::Fluid, &tag, &fluid)
                .map_err(mlua::Error::RuntimeError)
        })
        .map_err(|e| e.to_string())?;
    tags_tbl
        .set("add_block", add_block_tag)
        .map_err(|e| e.to_string())?;
    tags_tbl
        .set("add_item", add_item_tag)
        .map_err(|e| e.to_string())?;
    tags_tbl
        .set("add_fluid", add_fluid_tag)
        .map_err(|e| e.to_string())?;
    lumen.set("tags", tags_tbl).map_err(|e| e.to_string())?;

    // --- Lumen.loot ---
    let loot_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let set_block_drop = lua
        .create_function(
            |_, (block_id, item_id, min, max): (String, String, Option<u32>, Option<u32>)| {
                let min_v = min.unwrap_or(1);
                let max_v = max.unwrap_or(min_v).max(min_v);
                crate::datapack::set_block_drop(crate::datapack::BlockDropDecl {
                    block_id,
                    item_id,
                    min: min_v,
                    max: max_v,
                })
                .map_err(mlua::Error::RuntimeError)
            },
        )
        .map_err(|e| e.to_string())?;
    loot_tbl
        .set("set_block_drop", set_block_drop)
        .map_err(|e| e.to_string())?;
    lumen.set("loot", loot_tbl).map_err(|e| e.to_string())?;

    // --- Lumen.storage (persistent per-mod KV store) ---
    let storage_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let sid_get = mod_id.to_string();
    let s_get = lua
        .create_function(move |lua, key: String| {
            let v = crate::storage::get(&sid_get, &key).map_err(mlua::Error::RuntimeError)?;
            json_to_lua(lua, &v)
        })
        .map_err(|e| e.to_string())?;
    let sid_set = mod_id.to_string();
    let s_set = lua
        .create_function(move |_, (key, val): (String, Value)| {
            let j = lua_to_json(val, 0)?;
            crate::storage::set(&sid_set, &key, j).map_err(mlua::Error::RuntimeError)
        })
        .map_err(|e| e.to_string())?;
    let sid_del = mod_id.to_string();
    let s_del = lua
        .create_function(move |_, key: String| {
            crate::storage::delete(&sid_del, &key).map_err(mlua::Error::RuntimeError)
        })
        .map_err(|e| e.to_string())?;
    let sid_keys = mod_id.to_string();
    let s_keys = lua
        .create_function(move |lua, ()| {
            let ks = crate::storage::keys(&sid_keys).map_err(mlua::Error::RuntimeError)?;
            let out = lua.create_table()?;
            for (i, k) in ks.into_iter().enumerate() {
                out.set(i + 1, k)?;
            }
            Ok(out)
        })
        .map_err(|e| e.to_string())?;
    storage_tbl.set("get", s_get).map_err(|e| e.to_string())?;
    storage_tbl.set("set", s_set).map_err(|e| e.to_string())?;
    storage_tbl
        .set("delete", s_del)
        .map_err(|e| e.to_string())?;
    storage_tbl.set("keys", s_keys).map_err(|e| e.to_string())?;
    lumen
        .set("storage", storage_tbl)
        .map_err(|e| e.to_string())?;

    // --- Lumen.redstone ---
    let rs_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let rs_set = lua
        .create_function(|_, (x, y, z, power, dim): (i32, i32, i32, i32, Option<String>)| {
            crate::redstone::set_signal(dim.as_deref().unwrap_or(DEFAULT_DIM), x, y, z, power);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let rs_get = lua
        .create_function(|_, (x, y, z, dim): (i32, i32, i32, Option<String>)| {
            Ok(crate::redstone::get_signal(
                dim.as_deref().unwrap_or(DEFAULT_DIM),
                x,
                y,
                z,
            ))
        })
        .map_err(|e| e.to_string())?;
    let rs_comp = lua
        .create_function(|_, (x, y, z, power, dim): (i32, i32, i32, i32, Option<String>)| {
            crate::redstone::set_comparator(dim.as_deref().unwrap_or(DEFAULT_DIM), x, y, z, power);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    rs_tbl
        .set("set_signal", rs_set)
        .map_err(|e| e.to_string())?;
    rs_tbl
        .set("get_signal", rs_get)
        .map_err(|e| e.to_string())?;
    rs_tbl
        .set("set_comparator", rs_comp)
        .map_err(|e| e.to_string())?;
    lumen.set("redstone", rs_tbl).map_err(|e| e.to_string())?;

    // --- Lumen.camera ---
    let camera = lua.create_table().map_err(|e| e.to_string())?;

    let id_set = mod_id.to_string();
    let set_fov = lua
        .create_function(move |_, factor: f32| {
            client_state::set_fov(&id_set, factor);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    camera.set("set_fov", set_fov).map_err(|e| e.to_string())?;

    let get_fov = lua
        .create_function(|_, ()| Ok(client_state::combined_fov_multiplier()))
        .map_err(|e| e.to_string())?;
    camera.set("get_fov", get_fov).map_err(|e| e.to_string())?;

    let id_reset = mod_id.to_string();
    let reset_fov = lua
        .create_function(move |_, ()| {
            client_state::reset_fov(&id_reset);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    camera
        .set("reset_fov", reset_fov)
        .map_err(|e| e.to_string())?;

    let set_offset = lua
        .create_function(|_, (x, y, z): (f64, f64, f64)| {
            if x == 0.0 && y == 0.0 && z == 0.0 {
                client_state::set_camera_offset(None);
            } else {
                client_state::set_camera_offset(Some([x, y, z]));
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    camera
        .set("set_camera_offset", set_offset)
        .map_err(|e| e.to_string())?;

    let set_rot = lua
        .create_function(|_, (yaw, pitch): (f32, f32)| {
            client_state::set_camera_rot(Some([yaw, pitch]));
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    camera
        .set("set_camera_rot", set_rot)
        .map_err(|e| e.to_string())?;

    let reset_cam = lua
        .create_function(|_, ()| {
            client_state::set_camera_offset(None);
            client_state::set_camera_rot(None);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    camera
        .set("reset_camera", reset_cam)
        .map_err(|e| e.to_string())?;

    lumen.set("camera", camera).map_err(|e| e.to_string())?;

    // --- Lumen.input ---
    let input = lua.create_table().map_err(|e| e.to_string())?;

    let id_input = mod_id.to_string();
    let is_key_down = lua
        .create_function(move |_, key: String| {
            let clean_id = client_state::sanitize_keybind_id(&id_input, &key);
            Ok(client_state::is_mapping_down(&clean_id)
                || client_state::is_mapping_down(&key)
                || client_state::is_key_down(&key))
        })
        .map_err(|e| e.to_string())?;
    input
        .set("is_key_down", is_key_down)
        .map_err(|e| e.to_string())?;

    let id_get = mod_id.to_string();
    let get_key = lua
        .create_function(move |_, key_id: String| {
            let clean_id = client_state::sanitize_keybind_id(&id_get, &key_id);
            Ok(client_state::get_cached_keybind_key(&clean_id))
        })
        .map_err(|e| e.to_string())?;
    input.set("get_key", get_key).map_err(|e| e.to_string())?;

    let id_set_key = mod_id.to_string();
    let set_key = lua
        .create_function(move |_, (key_id, key): (String, String)| {
            let clean_id = client_state::sanitize_keybind_id(&id_set_key, &key_id);
            client_state::push_action(ClientAction::SetModKey {
                id: clean_id,
                key: client_state::normalize_key_name(&key),
            });
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    input.set("set_key", set_key).map_err(|e| e.to_string())?;

    let id_reset_key = mod_id.to_string();
    let reset_key = lua
        .create_function(move |_, key_id: String| {
            let clean_id = client_state::sanitize_keybind_id(&id_reset_key, &key_id);
            client_state::push_action(ClientAction::ResetModKey { id: clean_id });
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    input
        .set("reset_key", reset_key)
        .map_err(|e| e.to_string())?;

    lumen.set("input", input).map_err(|e| e.to_string())?;

    // =========================================================================
    // Lumen.audio — Tier 2 Audio Engine (WAV streams, horror/tech synths,
    // raw PCM streams, local sound handles, OpenAL muffling & sound rules)
    // =========================================================================
    let audio = lua.create_table().map_err(|e| e.to_string())?;

    let m_wav = mod_id.to_string();
    let play_wav = lua
        .create_function(move |_, (path, opts): (String, Option<Table>)| {
            let (category, volume, position, range, looping) = if let Some(t) = opts {
                let cat = t
                    .get::<Option<String>>("category")?
                    .or(t.get::<Option<String>>("source")?)
                    .map(|s| crate::audio::parse_sound_source(&s))
                    .unwrap_or(SoundSource::Ambient);
                let vol = t.get::<Option<f32>>("volume")?.unwrap_or(1.0);
                let pos = match (
                    t.get::<Option<f64>>("x")?,
                    t.get::<Option<f64>>("y")?,
                    t.get::<Option<f64>>("z")?,
                ) {
                    (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                    _ => None,
                };
                let range = t.get::<Option<f32>>("range")?.unwrap_or(24.0);
                let looping = t.get::<Option<bool>>("looping")?.unwrap_or(false);
                (cat, vol, pos, range, looping)
            } else {
                (SoundSource::Ambient, 1.0, None, 24.0, false)
            };
            crate::audio::play_wav(&m_wav, &path, category, volume, position, range, looping)
                .map_err(mlua::Error::external)
        })
        .map_err(|e| e.to_string())?;
    audio.set("play_wav", play_wav).map_err(|e| e.to_string())?;

    let m_synth = mod_id.to_string();
    let play_synth = lua
        .create_function(move |_, opts: Table| {
            let kind_str = opts
                .get::<Option<String>>("kind")?
                .or(opts.get::<Option<String>>("type")?)
                .unwrap_or_else(|| "drone".into());
            let kind = crate::audio::SynthKind::from_str(&kind_str)
                .ok_or_else(|| mlua::Error::external(format!("unknown synth kind '{}'", kind_str)))?;
            let pos = match (
                opts.get::<Option<f64>>("x")?,
                opts.get::<Option<f64>>("y")?,
                opts.get::<Option<f64>>("z")?,
            ) {
                (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                _ => None,
            };
            let spec = crate::audio::SynthSpec {
                kind,
                frequency: opts.get::<Option<f32>>("frequency")?.unwrap_or(55.0),
                frequency_end: opts.get::<Option<f32>>("frequency_end")?,
                duration_ms: opts.get::<Option<u32>>("duration_ms")?.unwrap_or(2000),
                looping: opts.get::<Option<bool>>("looping")?.unwrap_or(false),
                bpm: opts.get::<Option<f32>>("bpm")?.unwrap_or(72.0),
                sample_rate: opts.get::<Option<u32>>("sample_rate")?.unwrap_or(22_050),
                volume: opts.get::<Option<f32>>("volume")?.unwrap_or(0.7),
                category: opts
                    .get::<Option<String>>("category")?
                    .or(opts.get::<Option<String>>("source")?)
                    .map(|s| crate::audio::parse_sound_source(&s))
                    .unwrap_or(SoundSource::Ambient),
                position: pos,
                range: opts.get::<Option<f32>>("range")?.unwrap_or(24.0),
            };
            Ok(crate::audio::play_synth(&m_synth, spec))
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("play_synth", play_synth)
        .map_err(|e| e.to_string())?;

    let m_raw = mod_id.to_string();
    let open_stream = lua
        .create_function(move |_, opts: Option<Table>| {
            let t = opts;
            let category = t
                .as_ref()
                .and_then(|tb| tb.get::<Option<String>>("category").ok().flatten())
                .map(|s| crate::audio::parse_sound_source(&s))
                .unwrap_or(SoundSource::Ambient);
            let channels = t
                .as_ref()
                .and_then(|tb| tb.get::<Option<u8>>("channels").ok().flatten())
                .unwrap_or(1);
            let rate = t
                .as_ref()
                .and_then(|tb| tb.get::<Option<u32>>("rate").ok().flatten())
                .unwrap_or(22_050);
            let volume = t
                .as_ref()
                .and_then(|tb| tb.get::<Option<f32>>("volume").ok().flatten())
                .unwrap_or(1.0);
            let position = t.as_ref().and_then(|tb| {
                match (
                    tb.get::<Option<f64>>("x").ok().flatten(),
                    tb.get::<Option<f64>>("y").ok().flatten(),
                    tb.get::<Option<f64>>("z").ok().flatten(),
                ) {
                    (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                    _ => None,
                }
            });
            let range = t
                .as_ref()
                .and_then(|tb| tb.get::<Option<f32>>("range").ok().flatten())
                .unwrap_or(24.0);
            let prebuffer_ms = t
                .as_ref()
                .and_then(|tb| tb.get::<Option<u32>>("prebuffer_ms").ok().flatten())
                .unwrap_or(120);
            Ok(crate::audio::open_raw_stream(
                &m_raw,
                category,
                channels,
                rate,
                volume,
                position,
                range,
                prebuffer_ms,
            ))
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("open_stream", open_stream)
        .map_err(|e| e.to_string())?;

    let push_pcm = lua
        .create_function(|_, (handle_id, samples): (u64, Vec<i32>)| {
            let pcm: Vec<i16> = samples
                .into_iter()
                .map(|s| s.clamp(i16::MIN as i32, i16::MAX as i32) as i16)
                .collect();
            crate::audio::push_raw_pcm(handle_id, pcm);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio.set("push_pcm", push_pcm).map_err(|e| e.to_string())?;

    let set_stream_volume = lua
        .create_function(|_, (handle_id, volume): (u64, f32)| {
            crate::audio::set_stream_volume(handle_id, volume);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("set_stream_volume", set_stream_volume)
        .map_err(|e| e.to_string())?;

    let set_stream_pos = lua
        .create_function(|_, (handle_id, x, y, z): (u64, Option<f64>, Option<f64>, Option<f64>)| {
            let pos = match (x, y, z) {
                (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                _ => None,
            };
            crate::audio::set_stream_pos(handle_id, pos);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("set_stream_pos", set_stream_pos)
        .map_err(|e| e.to_string())?;

    let stop_stream = lua
        .create_function(|_, handle_id: u64| {
            crate::audio::stop_stream(handle_id);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("stop_stream", stop_stream)
        .map_err(|e| e.to_string())?;

    let m_stop_all = mod_id.to_string();
    let stop_all = lua
        .create_function(move |_, ()| {
            crate::audio::stop_mod_streams(&m_stop_all);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio.set("stop_all", stop_all).map_err(|e| e.to_string())?;

    let m_local = mod_id.to_string();
    let play_local = lua
        .create_function(move |_, (sound_id, opts): (String, Option<Table>)| {
            let spec = if let Some(t) = opts {
                let pos = match (
                    t.get::<Option<f64>>("x")?,
                    t.get::<Option<f64>>("y")?,
                    t.get::<Option<f64>>("z")?,
                ) {
                    (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                    _ => None,
                };
                crate::audio::LocalSoundSpec {
                    sound_id,
                    source: t
                        .get::<Option<String>>("category")?
                        .or(t.get::<Option<String>>("source")?)
                        .map(|s| crate::audio::parse_sound_source(&s))
                        .unwrap_or(if pos.is_some() {
                            SoundSource::Ambient
                        } else {
                            SoundSource::Ui
                        }),
                    volume: t.get::<Option<f32>>("volume")?.unwrap_or(1.0),
                    pitch: t.get::<Option<f32>>("pitch")?.unwrap_or(1.0),
                    position: pos,
                    looping: t.get::<Option<bool>>("looping")?.unwrap_or(false),
                    loop_delay: t.get::<Option<i32>>("loop_delay")?.unwrap_or(0),
                    delay_ticks: t.get::<Option<u32>>("delay_ticks")?.unwrap_or(0),
                }
            } else {
                crate::audio::LocalSoundSpec {
                    sound_id,
                    source: SoundSource::Ui,
                    volume: 1.0,
                    pitch: 1.0,
                    position: None,
                    looping: false,
                    loop_delay: 0,
                    delay_ticks: 0,
                }
            };
            Ok(crate::audio::play_local_sound(&m_local, spec))
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("play_local", play_local)
        .map_err(|e| e.to_string())?;

    let stop_sound = lua
        .create_function(|_, handle_id: u64| {
            crate::audio::stop_local_sound(handle_id);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("stop_sound", stop_sound)
        .map_err(|e| e.to_string())?;

    let fade_sound = lua
        .create_function(|_, (handle_id, volume, ticks): (u64, f32, u32)| {
            crate::audio::fade_local_sound(handle_id, volume, ticks);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("fade_sound", fade_sound)
        .map_err(|e| e.to_string())?;

    let move_sound = lua
        .create_function(|_, (handle_id, x, y, z): (u64, f64, f64, f64)| {
            crate::audio::move_local_sound(handle_id, [x, y, z]);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("move_sound", move_sound)
        .map_err(|e| e.to_string())?;

    let set_sound_pitch = lua
        .create_function(|_, (handle_id, pitch): (u64, f32)| {
            crate::audio::set_local_sound_pitch(handle_id, pitch);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("set_sound_pitch", set_sound_pitch)
        .map_err(|e| e.to_string())?;

    let muffle = lua
        .create_function(
            |_, (amount, lowpass, ticks, exempt): (f32, f32, u32, Option<Vec<String>>)| {
                crate::audio::muffle_sounds(amount, lowpass, ticks, exempt.unwrap_or_default());
                Ok(())
            },
        )
        .map_err(|e| e.to_string())?;
    audio.set("muffle", muffle).map_err(|e| e.to_string())?;

    let unmuffle = lua
        .create_function(|_, ()| {
            crate::audio::unmuffle_sounds();
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio.set("unmuffle", unmuffle).map_err(|e| e.to_string())?;

    let m_music = mod_id.to_string();
    let mute_music = lua
        .create_function(move |_, muted: bool| {
            crate::audio::set_mute_music(&m_music, muted);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("mute_music", mute_music)
        .map_err(|e| e.to_string())?;

    let m_cat = mod_id.to_string();
    let mute_category = lua
        .create_function(move |_, (category, muted): (String, bool)| {
            let src = crate::audio::parse_sound_source(&category);
            crate::audio::set_mute_category(&m_cat, src, muted);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("mute_category", mute_category)
        .map_err(|e| e.to_string())?;

    let m_rule = mod_id.to_string();
    let add_rule = lua
        .create_function(move |_, (rule_id, spec): (String, Table)| {
            let rule = crate::audio::AudioRule {
                id: rule_id,
                mod_id: m_rule.clone(),
                match_sound: spec
                    .get::<Option<String>>("sound")?
                    .or(spec.get::<Option<String>>("match_sound")?),
                match_category: spec
                    .get::<Option<String>>("category")?
                    .or(spec.get::<Option<String>>("match_category")?)
                    .and_then(|s| crate::audio::parse_sound_source_opt(&s)),
                cancel: spec.get::<Option<bool>>("cancel")?.unwrap_or(false),
                replace_with: spec
                    .get::<Option<String>>("replace_with")?
                    .or(spec.get::<Option<String>>("replace")?),
                volume_mul: spec.get::<Option<f32>>("volume_mul")?,
                pitch_mul: spec.get::<Option<f32>>("pitch_mul")?,
                volume_override: spec.get::<Option<f32>>("volume")?,
                pitch_override: spec.get::<Option<f32>>("pitch")?,
            };
            crate::audio::add_rule(rule);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio.set("add_rule", add_rule).map_err(|e| e.to_string())?;

    let m_rm_rule = mod_id.to_string();
    let remove_rule = lua
        .create_function(move |_, rule_id: String| {
            Ok(crate::audio::remove_rule(&m_rm_rule, &rule_id))
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("remove_rule", remove_rule)
        .map_err(|e| e.to_string())?;

    let m_clr = mod_id.to_string();
    let clear_rules = lua
        .create_function(move |_, ()| {
            crate::audio::clear_mod_rules(&m_clr);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    audio
        .set("clear_rules", clear_rules)
        .map_err(|e| e.to_string())?;

    lumen.set("audio", audio).map_err(|e| e.to_string())?;

    // Tier 2 Horror / ARG / Dweller & Carpet Fake Player APIs
    crate::api_tier2::install_tier2(lua, &lumen, mod_id)?;

    // Tier 3 Worldgen, Dimensions, Networking & Security APIs
    crate::api_tier3::install_tier3(lua, &lumen, mod_id)?;

    // Global `JSON` (`stringify`/`parse`) & `console` (`log`/`info`/`warn`/`error`) shims
    // so AI/TypeScript-transpiled mods can use standard TS idioms safely inside the Luau sandbox.
    const MAX_JSON_BYTES: usize = 64 * 1024;
    let json_tbl = lua.create_table().map_err(|e| e.to_string())?;
    let json_stringify = lua
        .create_function(|_, val: Value| {
            let j = lua_to_json(val, 0)?;
            let s = serde_json::to_string(&j)
                .map_err(|e| mlua::Error::RuntimeError(format!("JSON.stringify: {}", e)))?;
            if s.len() > MAX_JSON_BYTES {
                return Err(mlua::Error::RuntimeError(
                    "JSON.stringify output exceeds 64 KB cap".into(),
                ));
            }
            Ok(s)
        })
        .map_err(|e| e.to_string())?;
    let json_parse = lua
        .create_function(|lua, text: String| {
            if text.len() > MAX_JSON_BYTES {
                return Err(mlua::Error::RuntimeError(
                    "JSON.parse input exceeds 64 KB cap".into(),
                ));
            }
            let j: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| mlua::Error::RuntimeError(format!("JSON.parse: {}", e)))?;
            json_to_lua(lua, &j)
        })
        .map_err(|e| e.to_string())?;
    json_tbl
        .set("stringify", json_stringify)
        .map_err(|e| e.to_string())?;
    json_tbl.set("parse", json_parse).map_err(|e| e.to_string())?;
    lua.globals().set("JSON", json_tbl).map_err(|e| e.to_string())?;

    let console_tbl = lua.create_table().map_err(|e| e.to_string())?;
    for method in ["log", "info", "warn", "error"] {
        let log_fn = lua
            .create_function(|lua, args: mlua::MultiValue| {
                if let Ok(print_fn) = lua.globals().get::<mlua::Function>("print") {
                    print_fn.call::<()>(args)?;
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        console_tbl.set(method, log_fn).map_err(|e| e.to_string())?;
    }
    lua.globals()
        .set("console", console_tbl)
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::ModArchive;
    use std::sync::Arc;

    #[test]
    fn lumen_machine_has_declare_and_slot_methods_simultaneously() {
        let vm = LumenVm::new(Arc::new(ModArchive::new("test_api"))).unwrap();
        let lumen = vm.lua.create_table().unwrap();
        vm.lua.globals().set("Lumen", lumen).unwrap();
        install_all(&vm, "test_api").unwrap();

        let ok: bool = vm
            .lua
            .load(
                r#"
                assert(type(Lumen.machine.declare) == "function", "missing declare")
                assert(type(Lumen.machine.register_recipes) == "function", "missing register_recipes")
                assert(type(Lumen.machine.get_slot) == "function", "missing get_slot")
                assert(type(Lumen.machine.set_slot) == "function", "missing set_slot")
                Lumen.machine.declare({
                    id = "lumen:test_api/crusher",
                    slots = 2,
                    display_name = "Test Crusher",
                    role = "machine",
                    energy = { capacity = 5000, max_insert = 100, max_extract = 0 },
                    recipes = {
                        { input = "minecraft:cobblestone", output = "minecraft:sand", ticks = 20, energy_per_tick = 10 }
                    }
                })
                Lumen.machine.set_slot(10, 64, 10, 0, "minecraft:cobblestone")
                return Lumen.machine.get_slot(10, 64, 10, 0) == "minecraft:cobblestone"
                "#,
            )
            .eval()
            .unwrap();
        assert!(ok);
        let spec = crate::machine::get_spec("lumen:test_api/crusher").unwrap();
        assert_eq!(spec.display_name, "Test Crusher");
        assert_eq!(spec.role, MachineRole::Machine);
        assert_eq!(spec.energy.as_ref().unwrap().capacity, 5000);
        assert_eq!(crate::recipe::recipes_for("lumen:test_api/crusher").len(), 1);
    }

    #[test]
    fn lumen_commands_and_net_preserve_event_registrars_after_install_all() {
        let vm = LumenVm::new(Arc::new(ModArchive::new("test_cmd_net"))).unwrap();
        let lumen = vm.lua.create_table().unwrap();
        vm.lua.globals().set("Lumen", lumen).unwrap();
        let events = crate::events::ModEvents::new(Arc::new(std::sync::Mutex::new(Vec::new())));
        events.install(&vm).unwrap();
        install_all(&vm, "test_cmd_net").unwrap();

        let ok: bool = vm
            .lua
            .load(
                r#"
                assert(type(Lumen.commands.register) == "function", "missing commands.register")
                assert(type(Lumen.commands.run) == "function", "missing commands.run")
                assert(type(Lumen.net.on_client) == "function", "missing net.on_client")
                assert(type(Lumen.net.on_server) == "function", "missing net.on_server")
                assert(type(Lumen.net.send_to_client) == "function", "missing net.send_to_client")
                assert(type(Lumen.net.send_to_server) == "function", "missing net.send_to_server")
                return true
                "#,
            )
            .eval()
            .unwrap();
        assert!(ok);
    }

    #[test]
    fn sandbox_blocks_os_and_io() {
        let vm = LumenVm::new(Arc::new(ModArchive::new("sandbox_test"))).unwrap();
        let blocked: bool = vm
            .lua
            .load(r#"return os == nil and io == nil and package == nil and debug == nil"#)
            .eval()
            .unwrap();
        assert!(blocked);
    }
}
