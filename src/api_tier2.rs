//! Luau bindings for all Tier 2 Horror / ARG / Dweller & Carpet Fake Player APIs.
//!
//! Delegates directly to `crate::tier2_ops::handle_tier2_op` so Luau and TypeScript
//! share 100% identical behavior across every single Tier 2 method.

use mlua::{Lua, Table, Value};
use serde_json::{json, Value as JsonValue};

use crate::events::{json_to_lua, lua_to_json};
use crate::tier2_ops::handle_tier2_op;

fn call_op(lua: &Lua, mod_id: &str, op: &str, args: JsonValue) -> mlua::Result<Value> {
    let res = handle_tier2_op(mod_id, op, &args)
        .ok_or_else(|| mlua::Error::RuntimeError(format!("unknown Tier 2 op: {}", op)))?
        .map_err(mlua::Error::RuntimeError)?;
    json_to_lua(lua, &res)
}

fn get_or_create_table(lua: &Lua, parent: &Table, name: &str) -> Result<Table, String> {
    match parent.get::<Value>(name).map_err(|e| e.to_string())? {
        Value::Table(t) => Ok(t),
        _ => {
            let t = lua.create_table().map_err(|e| e.to_string())?;
            parent.set(name, t.clone()).map_err(|e| e.to_string())?;
            Ok(t)
        }
    }
}

fn opt_tbl_to_json(v: Option<Value>) -> mlua::Result<JsonValue> {
    match v {
        Some(val) => lua_to_json(val, 0),
        None => Ok(JsonValue::Object(Default::default())),
    }
}

pub fn install_tier2(lua: &Lua, lumen: &Table, mod_id: &str) -> Result<(), String> {
    let m = mod_id.to_string();

    // =========================================================================
    // 1. Lumen.fake_player — Carpet-style Fake Players with full horror control
    // =========================================================================
    let fp = get_or_create_table(lua, lumen, "fake_player")?;

    macro_rules! bind_fp_json {
        ($name:literal, $op:literal) => {{
            let mid = m.clone();
            let f = lua
                .create_function(move |lua, opts: Option<Value>| {
                    let payload = opt_tbl_to_json(opts)?;
                    call_op(lua, &mid, $op, payload)
                })
                .map_err(|e| e.to_string())?;
            fp.set($name, f).map_err(|e| e.to_string())?;
        }};
    }

    bind_fp_json!("spawn", "fake_player.spawn");
    bind_fp_json!("list", "fake_player.list");

    {
        let mid = m.clone();
        fp.set(
            "despawn",
            lua.create_function(move |lua, (id, opts): (u64, Option<Value>)| {
                call_op(lua, &mid, "fake_player.despawn", json!({ "id": id, "opts": opt_tbl_to_json(opts)? }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "set_input",
            lua.create_function(move |lua, (id, input): (u64, Value)| {
                call_op(lua, &mid, "fake_player.set_input", json!({ "id": id, "input": lua_to_json(input, 0)? }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "set_behavior",
            lua.create_function(move |lua, (id, mode, opts): (u64, String, Option<Value>)| {
                call_op(
                    lua,
                    &mid,
                    "fake_player.set_behavior",
                    json!({ "id": id, "mode": mode, "opts": opt_tbl_to_json(opts)? }),
                )
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "teleport",
            lua.create_function(
                move |lua, (id, x, y, z, yaw, pitch): (u64, f64, f64, f64, Option<f64>, Option<f64>)| {
                    call_op(
                        lua,
                        &mid,
                        "fake_player.teleport",
                        json!({ "id": id, "x": x, "y": y, "z": z, "yaw": yaw, "pitch": pitch }),
                    )
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "look_at",
            lua.create_function(move |lua, (id, x, y, z): (u64, f64, f64, f64)| {
                call_op(lua, &mid, "fake_player.look_at", json!({ "id": id, "x": x, "y": y, "z": z }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "swing",
            lua.create_function(move |lua, (id, hand): (u64, Option<String>)| {
                call_op(lua, &mid, "fake_player.swing", json!({ "id": id, "hand": hand }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "chat",
            lua.create_function(move |lua, (id, message, style): (u64, String, Option<Value>)| {
                let st = match style {
                    Some(v) => lua_to_json(v, 0)?,
                    None => JsonValue::Null,
                };
                call_op(lua, &mid, "fake_player.chat", json!({ "id": id, "message": message, "style": st }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "give_item",
            lua.create_function(move |lua, (id, item, count): (u64, String, Option<u32>)| {
                call_op(lua, &mid, "fake_player.give_item", json!({ "id": id, "item": item, "count": count.unwrap_or(1) }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "attack",
            lua.create_function(move |lua, (id, target): (u64, Value)| {
                let payload = match target {
                    Value::Integer(eid) => json!({ "id": id, "entity_id": eid }),
                    Value::Number(eid) => json!({ "id": id, "entity_id": eid as u64 }),
                    Value::String(s) => json!({ "id": id, "player": s.to_str()?.to_string() }),
                    _ => json!({ "id": id }),
                };
                call_op(lua, &mid, "fake_player.attack", payload)
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "use_item",
            lua.create_function(move |lua, (id, hand): (u64, Option<String>)| {
                call_op(lua, &mid, "fake_player.use_item", json!({ "id": id, "hand": hand }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "use_on",
            lua.create_function(
                move |lua, (id, x, y, z, face, hand): (u64, i32, i32, i32, Option<String>, Option<String>)| {
                    call_op(
                        lua,
                        &mid,
                        "fake_player.use_on",
                        json!({ "id": id, "x": x, "y": y, "z": z, "face": face, "hand": hand }),
                    )
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "break_block",
            lua.create_function(move |lua, (id, x, y, z): (u64, i32, i32, i32)| {
                call_op(lua, &mid, "fake_player.break_block", json!({ "id": id, "x": x, "y": y, "z": z }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "place_block",
            lua.create_function(move |lua, (id, x, y, z, block): (u64, i32, i32, i32, String)| {
                call_op(lua, &mid, "fake_player.place_block", json!({ "id": id, "x": x, "y": y, "z": z, "block": block }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "set_health",
            lua.create_function(move |lua, (id, health): (u64, f64)| {
                call_op(lua, &mid, "fake_player.set_health", json!({ "id": id, "health": health }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "set_gamemode",
            lua.create_function(move |lua, (id, mode): (u64, String)| {
                call_op(lua, &mid, "fake_player.set_gamemode", json!({ "id": id, "mode": mode }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        fp.set(
            "get",
            lua.create_function(move |lua, id: u64| {
                call_op(lua, &mid, "fake_player.get", json!({ "id": id }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }

    // =========================================================================
    // 2. Lumen.atmosphere, Lumen.camera.shake, Lumen.hud, Lumen.boss_bar
    // =========================================================================
    let atmo = get_or_create_table(lua, lumen, "atmosphere")?;
    {
        let mid = m.clone();
        atmo.set(
            "set_fog",
            lua.create_function(move |lua, opts: Value| {
                call_op(lua, &mid, "atmosphere.set_fog", lua_to_json(opts, 0)?)
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        atmo.set(
            "reset_fog",
            lua.create_function(move |lua, ()| call_op(lua, &mid, "atmosphere.reset_fog", JsonValue::Null))
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }

    let camera = get_or_create_table(lua, lumen, "camera")?;
    {
        let mid = m.clone();
        camera
            .set(
                "shake",
                lua.create_function(move |lua, (intensity, duration, opts): (f64, u32, Option<Value>)| {
                    call_op(
                        lua,
                        &mid,
                        "camera.shake",
                        json!({ "intensity": intensity, "duration": duration, "opts": opt_tbl_to_json(opts)? }),
                    )
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        camera
            .set(
                "stop_shake",
                lua.create_function(move |lua, ()| call_op(lua, &mid, "camera.stop_shake", JsonValue::Null))
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }

    let hud = get_or_create_table(lua, lumen, "hud")?;
    {
        let mid = m.clone();
        hud.set(
            "hide_layer",
            lua.create_function(move |lua, (layer, hidden): (String, Option<bool>)| {
                call_op(lua, &mid, "hud.hide_layer", json!({ "layer": layer, "hidden": hidden.unwrap_or(true) }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        hud.set(
            "set_overlay",
            lua.create_function(move |lua, (id, spec): (String, Value)| {
                call_op(lua, &mid, "hud.set_overlay", json!({ "id": id, "spec": lua_to_json(spec, 0)? }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        hud.set(
            "remove_overlay",
            lua.create_function(move |lua, id: String| {
                call_op(lua, &mid, "hud.remove_overlay", json!({ "id": id }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        hud.set(
            "clear",
            lua.create_function(move |lua, ()| call_op(lua, &mid, "hud.clear", JsonValue::Null))
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }

    let boss = get_or_create_table(lua, lumen, "boss_bar")?;
    {
        let mid = m.clone();
        boss.set(
            "create",
            lua.create_function(move |lua, (id, title, opts): (String, String, Option<Value>)| {
                call_op(lua, &mid, "boss_bar.create", json!({ "id": id, "title": title, "opts": opt_tbl_to_json(opts)? }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        boss.set(
            "update",
            lua.create_function(move |lua, (id, opts): (String, Value)| {
                call_op(lua, &mid, "boss_bar.update", json!({ "id": id, "opts": lua_to_json(opts, 0)? }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        boss.set(
            "add_player",
            lua.create_function(move |lua, (id, player): (String, Option<String>)| {
                call_op(lua, &mid, "boss_bar.add_player", json!({ "id": id, "player": player }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        boss.set(
            "remove_player",
            lua.create_function(move |lua, (id, player): (String, Option<String>)| {
                call_op(lua, &mid, "boss_bar.remove_player", json!({ "id": id, "player": player }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        boss.set(
            "remove",
            lua.create_function(move |lua, id: String| {
                call_op(lua, &mid, "boss_bar.remove", json!({ "id": id }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }

    // =========================================================================
    // 3. Lumen.registry.register_entity & Lumen.chat styled helpers
    // =========================================================================
    let reg = get_or_create_table(lua, lumen, "registry")?;
    {
        let mid = m.clone();
        reg.set(
            "register_entity",
            lua.create_function(move |lua, spec: Value| {
                call_op(lua, &mid, "registry.register_entity", lua_to_json(spec, 0)?)
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }

    let chat = get_or_create_table(lua, lumen, "chat")?;
    {
        let mid = m.clone();
        chat.set(
            "send_styled",
            lua.create_function(move |lua, (text, style, player): (String, Option<Value>, Option<String>)| {
                let mut obj = match opt_tbl_to_json(style)? {
                    JsonValue::Object(map) => map,
                    _ => Default::default(),
                };
                obj.insert("text".into(), JsonValue::String(text));
                if let Some(p) = player {
                    obj.insert("player".into(), JsonValue::String(p));
                }
                call_op(lua, &mid, "chat.send_styled", JsonValue::Object(obj))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        chat.set(
            "broadcast_styled",
            lua.create_function(move |lua, (parts, player): (Value, Option<String>)| {
                call_op(lua, &mid, "chat.broadcast_styled", json!({ "parts": lua_to_json(parts, 0)?, "player": player }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }

    // =========================================================================
    // 4. Lumen.world Tier 2 extensions (particles, time, weather, lightning, explode, raycast)
    // =========================================================================
    let world = get_or_create_table(lua, lumen, "world")?;
    {
        let mid = m.clone();
        world
            .set(
                "spawn_particles",
                lua.create_function(
                    move |lua, (particle, x, y, z, opts): (String, f64, f64, f64, Option<Value>)| {
                        call_op(
                            lua,
                            &mid,
                            "world.spawn_particles",
                            json!({ "particle": particle, "x": x, "y": y, "z": z, "opts": opt_tbl_to_json(opts)? }),
                        )
                    },
                )
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        world
            .set(
                "set_time",
                lua.create_function(move |lua, (time, dim): (i64, Option<String>)| {
                    call_op(lua, &mid, "world.set_time", json!({ "time": time, "dim": dim }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        world
            .set(
                "set_weather",
                lua.create_function(move |lua, (mode, duration, dim): (String, Option<i32>, Option<String>)| {
                    call_op(lua, &mid, "world.set_weather", json!({ "mode": mode, "duration": duration, "dim": dim }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        world
            .set(
                "set_weather_levels",
                lua.create_function(move |lua, (rain, thunder, dim): (f64, f64, Option<String>)| {
                    call_op(lua, &mid, "world.set_weather_levels", json!({ "rain": rain, "thunder": thunder, "dim": dim }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        world
            .set(
                "strike_lightning",
                lua.create_function(move |lua, (x, y, z, visual_only, dim): (f64, f64, f64, Option<bool>, Option<String>)| {
                    call_op(lua, &mid, "world.strike_lightning", json!({ "x": x, "y": y, "z": z, "visual_only": visual_only.unwrap_or(false), "dim": dim }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        world
            .set(
                "explode",
                lua.create_function(move |lua, (x, y, z, radius, opts): (f64, f64, f64, f64, Option<Value>)| {
                    call_op(lua, &mid, "world.explode", json!({ "x": x, "y": y, "z": z, "radius": radius, "opts": opt_tbl_to_json(opts)? }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        world
            .set(
                "raycast",
                lua.create_function(move |lua, (x1, y1, z1, x2, y2, z2, dim): (f64, f64, f64, f64, f64, f64, Option<String>)| {
                    call_op(lua, &mid, "world.raycast", json!({ "x1": x1, "y1": y1, "z1": z1, "x2": x2, "y2": y2, "z2": z2, "dim": dim }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }

    // =========================================================================
    // 5. Lumen.entity Tier 2 extensions
    // =========================================================================
    let entity = get_or_create_table(lua, lumen, "entity")?;
    {
        let mid = m.clone();
        entity
            .set(
                "find_nearby",
                lua.create_function(move |lua, (x, y, z, radius, kind, dim): (f64, f64, f64, f64, Option<String>, Option<String>)| {
                    call_op(lua, &mid, "entity.find_nearby", json!({ "x": x, "y": y, "z": z, "radius": radius, "kind": kind, "dim": dim }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "teleport",
                lua.create_function(move |lua, (id, x, y, z, yaw, pitch): (u32, f64, f64, f64, Option<f64>, Option<f64>)| {
                    call_op(lua, &mid, "entity.teleport", json!({ "id": id, "x": x, "y": y, "z": z, "yaw": yaw, "pitch": pitch }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "set_velocity",
                lua.create_function(move |lua, (id, vx, vy, vz): (u32, f64, f64, f64)| {
                    call_op(lua, &mid, "entity.set_velocity", json!({ "id": id, "vx": vx, "vy": vy, "vz": vz }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "set_rotation",
                lua.create_function(move |lua, (id, yaw, pitch): (u32, f64, f64)| {
                    call_op(lua, &mid, "entity.set_rotation", json!({ "id": id, "yaw": yaw, "pitch": pitch }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "hurt",
                lua.create_function(move |lua, (id, amount, damage_type): (u32, f64, Option<String>)| {
                    call_op(lua, &mid, "entity.hurt", json!({ "id": id, "amount": amount, "damage_type": damage_type }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "get_health",
                lua.create_function(move |lua, id: u32| call_op(lua, &mid, "entity.get_health", json!({ "id": id })))
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "set_health",
                lua.create_function(move |lua, (id, health): (u32, f64)| {
                    call_op(lua, &mid, "entity.set_health", json!({ "id": id, "health": health }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "add_effect",
                lua.create_function(move |lua, (id, effect, duration, amplifier, visible): (u32, String, i32, Option<i32>, Option<bool>)| {
                    call_op(lua, &mid, "entity.add_effect", json!({ "id": id, "effect": effect, "duration": duration, "amplifier": amplifier.unwrap_or(0), "visible": visible.unwrap_or(true) }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "set_name",
                lua.create_function(move |lua, (id, name, visible): (u32, Option<String>, Option<bool>)| {
                    call_op(lua, &mid, "entity.set_name", json!({ "id": id, "name": name, "visible": visible.unwrap_or(true) }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "remove",
                lua.create_function(move |lua, id: u32| call_op(lua, &mid, "entity.remove", json!({ "id": id })))
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        entity
            .set(
                "is_looking_at",
                lua.create_function(move |lua, (id, x, y, z, max_distance, fov_cos, dim): (u32, f64, f64, f64, Option<f64>, Option<f64>, Option<String>)| {
                    call_op(lua, &mid, "entity.is_looking_at", json!({ "id": id, "x": x, "y": y, "z": z, "max_distance": max_distance, "fov_cos": fov_cos, "dim": dim }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }

    // =========================================================================
    // 6. Lumen.player Tier 2 extensions
    // =========================================================================
    let player = get_or_create_table(lua, lumen, "player")?;
    {
        let mid = m.clone();
        player
            .set(
                "get_health",
                lua.create_function(move |lua, name: Option<String>| {
                    call_op(lua, &mid, "player.get_health", json!({ "name": name }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "set_health",
                lua.create_function(move |lua, (name, health): (Option<String>, f64)| {
                    call_op(lua, &mid, "player.set_health", json!({ "name": name, "health": health }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "hurt",
                lua.create_function(move |lua, (name, amount, damage_type): (Option<String>, f64, Option<String>)| {
                    call_op(lua, &mid, "player.hurt", json!({ "name": name, "amount": amount, "damage_type": damage_type }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "teleport",
                lua.create_function(move |lua, (name, x, y, z, yaw, pitch, dim): (Option<String>, f64, f64, f64, Option<f64>, Option<f64>, Option<String>)| {
                    call_op(lua, &mid, "player.teleport", json!({ "name": name, "x": x, "y": y, "z": z, "yaw": yaw, "pitch": pitch, "dim": dim }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "add_effect",
                lua.create_function(move |lua, (name, effect, duration, amplifier, visible): (Option<String>, String, i32, Option<i32>, Option<bool>)| {
                    call_op(lua, &mid, "player.add_effect", json!({ "name": name, "effect": effect, "duration": duration, "amplifier": amplifier.unwrap_or(0), "visible": visible.unwrap_or(true) }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "give_item",
                lua.create_function(move |lua, (name, item, count): (Option<String>, String, Option<u32>)| {
                    call_op(lua, &mid, "player.give_item", json!({ "name": name, "item": item, "count": count.unwrap_or(1) }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "get_inventory",
                lua.create_function(move |lua, name: Option<String>| {
                    call_op(lua, &mid, "player.get_inventory", json!({ "name": name }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "kick",
                lua.create_function(move |lua, (name, reason): (Option<String>, Option<String>)| {
                    call_op(lua, &mid, "player.kick", json!({ "name": name, "reason": reason }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "action_bar",
                lua.create_function(move |lua, (name, message, style): (Option<String>, String, Option<Value>)| {
                    let st = match style {
                        Some(v) => lua_to_json(v, 0)?,
                        None => JsonValue::Null,
                    };
                    call_op(lua, &mid, "player.action_bar", json!({ "name": name, "message": message, "style": st }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "tab_list",
                lua.create_function(move |lua, (name, header, footer): (Option<String>, String, String)| {
                    call_op(lua, &mid, "player.tab_list", json!({ "name": name, "header": header, "footer": footer }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        player
            .set(
                "is_looking_at",
                lua.create_function(move |lua, (name, x, y, z, max_distance, fov_cos, dim): (Option<String>, f64, f64, f64, Option<f64>, Option<f64>, Option<String>)| {
                    call_op(lua, &mid, "player.is_looking_at", json!({ "name": name, "x": x, "y": y, "z": z, "max_distance": max_distance, "fov_cos": fov_cos, "dim": dim }))
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }

    Ok(())
}
