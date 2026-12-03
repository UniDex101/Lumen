//! Luau bindings for all Tier 3 Worldgen, Dimensions, Networking & Security APIs.
//!
//! Delegates directly to `crate::tier3_ops::handle_tier3_op` so Luau and TypeScript
//! share 100% identical behavior across every single Tier 3 method.

use mlua::{Lua, Table, Value};
use serde_json::{json, Value as JsonValue};

use crate::events::{json_to_lua, lua_to_json};
use crate::tier3_ops::handle_tier3_op;

fn call_op(lua: &Lua, mod_id: &str, op: &str, args: JsonValue) -> mlua::Result<Value> {
    let res = handle_tier3_op(mod_id, op, &args)
        .ok_or_else(|| mlua::Error::RuntimeError(format!("unknown Tier 3 op: {}", op)))?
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

pub fn install_tier3(lua: &Lua, lumen: &Table, mod_id: &str) -> Result<(), String> {
    let m = mod_id.to_string();

    // =========================================================================
    // 1. Lumen.worldgen — Ores, Multi-Layer Tag Ores, Biomes, Dimensions, Schematics
    // =========================================================================
    let wg = get_or_create_table(lua, lumen, "worldgen")?;
    for (fn_name, op_name) in [
        ("add_ore", "worldgen.add_ore"),
        ("add_biome", "worldgen.add_biome"),
        ("add_biome_region", "worldgen.add_biome_region"),
        ("add_mob_spawn", "worldgen.add_mob_spawn"),
        ("remove_mob_spawn", "worldgen.remove_mob_spawn"),
        ("modify_biome", "worldgen.modify_biome"),
        ("register_dimension", "worldgen.register_dimension"),
        ("place_schematic", "worldgen.place_schematic"),
    ] {
        let mid = m.clone();
        let f = lua
            .create_function(move |lua, spec: Option<Value>| {
                let payload = opt_tbl_to_json(spec)?;
                call_op(lua, &mid, op_name, payload)
            })
            .map_err(|e| e.to_string())?;
        wg.set(fn_name, f).map_err(|e| e.to_string())?;
    }

    // =========================================================================
    // 2. Lumen.net — Client <-> Server Custom Payloads (send_to_client, send_to_server)
    //    (on_client and on_server listeners are attached on the same table by ModEvents::install)
    // =========================================================================
    let net_tbl = get_or_create_table(lua, lumen, "net")?;
    {
        let mid = m.clone();
        net_tbl
            .set(
                "send_to_client",
                lua.create_function(
                    move |lua, (player, channel, payload): (Option<String>, String, Option<Value>)| {
                        let pjson = match payload {
                            Some(v) => lua_to_json(v, 0)?,
                            None => JsonValue::Null,
                        };
                        call_op(
                            lua,
                            &mid,
                            "net.send_to_client",
                            json!({ "player": player, "channel": channel, "payload": pjson }),
                        )
                    },
                )
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        net_tbl
            .set(
                "send_to_server",
                lua.create_function(move |lua, (channel, payload): (String, Option<Value>)| {
                    let pjson = match payload {
                        Some(v) => lua_to_json(v, 0)?,
                        None => JsonValue::Null,
                    };
                    call_op(
                        lua,
                        &mid,
                        "net.send_to_server",
                        json!({ "channel": channel, "payload": pjson }),
                    )
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
    }

    // =========================================================================
    // 3. Lumen.security — Mod SHA-256 Fingerprints & Server Consent Status
    // =========================================================================
    let sec = get_or_create_table(lua, lumen, "security")?;
    {
        let mid = m.clone();
        sec.set(
            "fingerprint",
            lua.create_function(move |lua, target: Option<String>| {
                call_op(lua, &mid, "security.fingerprint", json!({ "mod_id": target }))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        sec.set(
            "list_fingerprints",
            lua.create_function(move |lua, ()| {
                call_op(lua, &mid, "security.list_fingerprints", json!({}))
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    {
        let mid = m.clone();
        sec.set(
            "server_status",
            lua.create_function(move |lua, server_id: String| {
                call_op(
                    lua,
                    &mid,
                    "security.server_status",
                    json!({ "server_id": server_id }),
                )
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }

    Ok(())
}
