//! Unified event system and cross-mod event bus (`Lumen.events`).
//!
//! Handles both:
//! - Engine hooks (`on_block_break`, `on_block_changed` / `on_block_place`,
//!   `on_interact` / `on_right_click`, `on_chat`, `on_player_join`)
//! - Cross-mod pub/sub (`Lumen.events.on(name, fn)` / `Lumen.events.emit(name, payload)`)
//!
//! All cross-VM payloads are serialized through `serde_json::Value` so no Lua
//! table, closure, or metatable ever crosses VM boundaries.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use mlua::{Function, Lua, RegistryKey, Table, Value};
use serde_json::{Map as JsonMap, Value as JsonValue};

use crate::vm::LumenVm;

const EVENT_BUDGET_MS: u64 = 5;
const MAX_BUS_QUEUE: usize = 2048;

#[derive(Debug, Clone)]
pub struct BusEvent {
    pub name: String,
    pub payload: JsonValue,
}

static BUS_QUEUE: LazyLock<Mutex<Vec<BusEvent>>> = LazyLock::new(|| Mutex::new(Vec::new()));

/// Enqueue a custom event onto the cross-mod event bus.
pub fn emit(name: impl Into<String>, payload: JsonValue) {
    if let Ok(mut q) = BUS_QUEUE.lock() {
        if q.len() < MAX_BUS_QUEUE {
            q.push(BusEvent {
                name: name.into(),
                payload,
            });
        }
    }
}

/// Drain all queued custom bus events for dispatch on the current tick.
pub fn drain_bus_events() -> Vec<BusEvent> {
    BUS_QUEUE
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// Recursively convert a Lua value into an immutable JSON value (with depth cap).
pub fn lua_to_json(val: Value, depth: usize) -> mlua::Result<JsonValue> {
    if depth > 16 {
        return Err(mlua::Error::RuntimeError(
            "value nesting depth exceeds limit (16)".into(),
        ));
    }
    match val {
        Value::Nil => Ok(JsonValue::Null),
        Value::Boolean(b) => Ok(JsonValue::Bool(b)),
        Value::Integer(i) => Ok(JsonValue::Number(serde_json::Number::from(i))),
        Value::Number(n) => Ok(serde_json::Number::from_f64(n)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null)),
        Value::String(s) => Ok(JsonValue::String(s.to_str()?.to_string())),
        Value::Table(t) => {
            // Treat tables with sequential 1..=len integer keys as JSON arrays.
            let len = t.raw_len();
            let mut count = 0usize;
            let mut is_array = len > 0;
            for pair in t.clone().pairs::<Value, Value>() {
                let (k, _) = pair?;
                count += 1;
                match k {
                    Value::Integer(i) if i >= 1 && (i as usize) <= len => {}
                    _ => {
                        is_array = false;
                        break;
                    }
                }
            }
            if is_array && count == len {
                let mut arr = Vec::with_capacity(len);
                for i in 1..=len {
                    let v: Value = t.raw_get(i)?;
                    arr.push(lua_to_json(v, depth + 1)?);
                }
                Ok(JsonValue::Array(arr))
            } else {
                let mut map = JsonMap::new();
                for pair in t.pairs::<Value, Value>() {
                    let (k, v) = pair?;
                    let key_str = match k {
                        Value::String(s) => s.to_str()?.to_string(),
                        Value::Integer(i) => i.to_string(),
                        Value::Number(n) => n.to_string(),
                        Value::Boolean(b) => b.to_string(),
                        _ => continue,
                    };
                    map.insert(key_str, lua_to_json(v, depth + 1)?);
                }
                Ok(JsonValue::Object(map))
            }
        }
        _ => Ok(JsonValue::Null),
    }
}

/// Recursively convert a JSON value into a fresh Lua value inside `lua`.
pub fn json_to_lua(lua: &Lua, val: &JsonValue) -> mlua::Result<Value> {
    match val {
        JsonValue::Null => Ok(Value::Nil),
        JsonValue::Bool(b) => Ok(Value::Boolean(*b)),
        JsonValue::Number(n) => {
            if let Some(i) = n.as_i64() {
                if let Ok(int) = mlua::Integer::try_from(i) {
                    return Ok(Value::Integer(int));
                }
            }
            if let Some(f) = n.as_f64() {
                Ok(Value::Number(f))
            } else {
                Ok(Value::Nil)
            }
        }
        JsonValue::String(s) => Ok(Value::String(lua.create_string(s)?)),
        JsonValue::Array(arr) => {
            let tbl = lua.create_table_with_capacity(arr.len(), 0)?;
            for (i, item) in arr.iter().enumerate() {
                tbl.raw_set(i + 1, json_to_lua(lua, item)?)?;
            }
            Ok(Value::Table(tbl))
        }
        JsonValue::Object(map) => {
            let tbl = lua.create_table_with_capacity(0, map.len())?;
            for (k, v) in map {
                tbl.set(k.as_str(), json_to_lua(lua, v)?)?;
            }
            Ok(Value::Table(tbl))
        }
    }
}

#[derive(Default)]
struct EventListeners {
    block_break: Vec<RegistryKey>,
    block_changed: Vec<RegistryKey>,
    interact: Vec<RegistryKey>,
    chat: Vec<RegistryKey>,
    player_join: Vec<RegistryKey>,
    item_use: Vec<RegistryKey>,
    item_use_on: Vec<RegistryKey>,
    commands: HashMap<String, Vec<RegistryKey>>,
    custom: HashMap<String, Vec<RegistryKey>>,
    net_client: HashMap<String, Vec<RegistryKey>>,
    net_server: HashMap<String, Vec<RegistryKey>>,
}

/// Per-VM event listener registry bound onto `Lumen.events`.
pub struct ModEvents {
    listeners: Arc<Mutex<EventListeners>>,
    chat_queue: Arc<Mutex<Vec<String>>>,
}

impl ModEvents {
    pub fn new(chat_queue: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            listeners: Arc::new(Mutex::new(EventListeners::default())),
            chat_queue,
        }
    }

    /// Install event registration & bus functions into the existing `Lumen.events` table.
    pub fn install(&self, vm: &LumenVm) -> Result<(), String> {
        let lua = &vm.lua;
        let lumen: Table = lua.globals().get("Lumen").map_err(|e| e.to_string())?;
        let events: Table = match lumen.get::<Value>("events").map_err(|e| e.to_string())? {
            Value::Table(t) => t,
            _ => {
                let t = lua.create_table().map_err(|e| e.to_string())?;
                lumen.set("events", t.clone()).map_err(|e| e.to_string())?;
                t
            }
        };

        // Helper to bind a single-list listener registrar.
        let bind = |name: &str,
                    setter: fn(&mut EventListeners, RegistryKey)|
         -> Result<(), String> {
            let listeners = self.listeners.clone();
            let f = lua
                .create_function(move |lua, func: Function| {
                    let key = lua.create_registry_value(func)?;
                    if let Ok(mut guard) = listeners.lock() {
                        setter(&mut guard, key);
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
            events.set(name, f).map_err(|e| e.to_string())
        };

        bind("on_block_break", |l, k| l.block_break.push(k))?;
        bind("on_block_changed", |l, k| l.block_changed.push(k))?;
        bind("on_block_place", |l, k| l.block_changed.push(k))?;
        bind("on_interact", |l, k| l.interact.push(k))?;
        bind("on_right_click", |l, k| l.interact.push(k))?;
        bind("on_chat", |l, k| l.chat.push(k))?;
        bind("on_player_join", |l, k| l.player_join.push(k))?;
        bind("on_item_use", |l, k| l.item_use.push(k))?;
        bind("on_item_use_on", |l, k| l.item_use_on.push(k))?;

        // Lumen.net.on_client(channel, fn(payload)) & Lumen.net.on_server(channel, fn(player, payload))
        let net_tbl: Table = match lumen.get::<Value>("net").map_err(|e| e.to_string())? {
            Value::Table(t) => t,
            _ => {
                let t = lua.create_table().map_err(|e| e.to_string())?;
                lumen.set("net", t.clone()).map_err(|e| e.to_string())?;
                t
            }
        };
        {
            let listeners = self.listeners.clone();
            let on_client = lua
                .create_function(move |lua, (channel, func): (String, Function)| {
                    let key = lua.create_registry_value(func)?;
                    if let Ok(mut guard) = listeners.lock() {
                        guard.net_client.entry(channel).or_default().push(key);
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
            net_tbl
                .set("on_client", on_client)
                .map_err(|e| e.to_string())?;
        }
        {
            let listeners = self.listeners.clone();
            let on_server = lua
                .create_function(move |lua, (channel, func): (String, Function)| {
                    let key = lua.create_registry_value(func)?;
                    if let Ok(mut guard) = listeners.lock() {
                        guard.net_server.entry(channel).or_default().push(key);
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
            net_tbl
                .set("on_server", on_server)
                .map_err(|e| e.to_string())?;
        }

        // Lumen.events.on(event_name, fn(payload))
        let listeners = self.listeners.clone();
        let on_custom = lua
            .create_function(move |lua, (name, func): (String, Function)| {
                let key = lua.create_registry_value(func)?;
                if let Ok(mut guard) = listeners.lock() {
                    guard.custom.entry(name).or_default().push(key);
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        events.set("on", on_custom).map_err(|e| e.to_string())?;

        // Lumen.events.emit(event_name, payload?)
        let emit_fn = lua
            .create_function(|_, (name, payload): (String, Option<Value>)| {
                let json = match payload {
                    Some(v) => lua_to_json(v, 0)?,
                    None => JsonValue::Null,
                };
                emit(name, json);
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        events.set("emit", emit_fn).map_err(|e| e.to_string())?;

        // Lumen.commands.register(name, fn(player, args, raw))
        let cmds_table: Table = match lumen.get::<Value>("commands").map_err(|e| e.to_string())? {
            Value::Table(t) => t,
            _ => {
                let t = lua.create_table().map_err(|e| e.to_string())?;
                lumen
                    .set("commands", t.clone())
                    .map_err(|e| e.to_string())?;
                t
            }
        };
        let cmd_listeners = self.listeners.clone();
        let reg_cmd = lua
            .create_function(move |lua, (name, func): (String, Function)| {
                let clean = crate::commands::register_command_name(&name)
                    .map_err(mlua::Error::external)?;
                let key = lua.create_registry_value(func)?;
                if let Ok(mut guard) = cmd_listeners.lock() {
                    guard.commands.entry(clean).or_default().push(key);
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        cmds_table
            .set("register", reg_cmd)
            .map_err(|e| e.to_string())?;

        Ok(())
    }

    fn push_error(&self, msg: String) {
        if let Ok(mut q) = self.chat_queue.lock() {
            q.push(msg);
        }
    }

    /// Dispatch a cancellable event table to a listener list. Returns `true` if cancelled.
    fn dispatch_cancellable<F>(
        &self,
        vm: &LumenVm,
        label: &str,
        select: fn(&mut EventListeners) -> &mut Vec<RegistryKey>,
        build_table: F,
    ) -> bool
    where
        F: Fn(&Lua, &Table) -> mlua::Result<()>,
    {
        let has_listeners = self
            .listeners
            .lock()
            .map(|mut l| !select(&mut l).is_empty())
            .unwrap_or(false);
        if !has_listeners {
            return false;
        }

        vm.set_tick_budget(EVENT_BUDGET_MS);
        let cancelled = Arc::new(Mutex::new(false));
        let mut failed = Vec::new();

        if let Ok(mut guard) = self.listeners.lock() {
            let list = select(&mut guard);
            for (idx, key) in list.iter().enumerate() {
                let Ok(func) = vm.lua.registry_value::<Function>(key) else {
                    continue;
                };
                let evt_tbl = match vm.lua.create_table() {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                let cancel_flag = cancelled.clone();
                if let Ok(cancel_fn) = vm.lua.create_function(move |_, ()| {
                    if let Ok(mut c) = cancel_flag.lock() {
                        *c = true;
                    }
                    Ok(())
                }) {
                    let _ = evt_tbl.set("cancel", cancel_fn);
                }
                if build_table(&vm.lua, &evt_tbl).is_err() {
                    continue;
                }

                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    func.call::<Value>(evt_tbl.clone())
                })) {
                    Ok(Ok(Value::Boolean(false))) => {
                        if let Ok(mut c) = cancelled.lock() {
                            *c = true;
                        }
                    }
                    Ok(Ok(_)) => {
                        if evt_tbl.get::<bool>("cancelled").unwrap_or(false) {
                            if let Ok(mut c) = cancelled.lock() {
                                *c = true;
                            }
                        }
                    }
                    Ok(Err(e)) => {
                        self.push_error(format!("[Lumen {} disabled] {}", label, e));
                        failed.push(idx);
                    }
                    Err(_) => {
                        self.push_error(format!("[Lumen {} panicked — disabled]", label));
                        failed.push(idx);
                    }
                }
            }
            for idx in failed.into_iter().rev() {
                let key = list.remove(idx);
                let _ = vm.lua.remove_registry_value(key);
            }
        }

        vm.clear_interrupt();
        cancelled.lock().map(|c| *c).unwrap_or(false)
    }

    pub fn dispatch_block_break(
        &self,
        vm: &LumenVm,
        pos: [i32; 3],
        block: &str,
        dimension: &str,
    ) -> bool {
        self.dispatch_cancellable(vm, "on_block_break", |l| &mut l.block_break, |_, t| {
            t.set("x", pos[0])?;
            t.set("y", pos[1])?;
            t.set("z", pos[2])?;
            t.set("block", block)?;
            t.set("dimension", dimension)?;
            t.set("cancelled", false)?;
            Ok(())
        })
    }

    pub fn dispatch_block_changed(
        &self,
        vm: &LumenVm,
        pos: [i32; 3],
        old_block: &str,
        new_block: &str,
        dimension: &str,
    ) {
        self.dispatch_cancellable(vm, "on_block_changed", |l| &mut l.block_changed, |_, t| {
            t.set("x", pos[0])?;
            t.set("y", pos[1])?;
            t.set("z", pos[2])?;
            t.set("old_block", old_block)?;
            t.set("new_block", new_block)?;
            t.set("block", new_block)?;
            t.set("dimension", dimension)?;
            Ok(())
        });
    }

    pub fn dispatch_interact(
        &self,
        vm: &LumenVm,
        pos: [i32; 3],
        block: &str,
        player_name: &str,
        hand: &str,
        face: &str,
        dimension: &str,
    ) -> bool {
        self.dispatch_cancellable(vm, "on_interact", |l| &mut l.interact, |_, t| {
            t.set("x", pos[0])?;
            t.set("y", pos[1])?;
            t.set("z", pos[2])?;
            t.set("block", block)?;
            t.set("player", player_name)?;
            t.set("hand", hand)?;
            t.set("face", face)?;
            t.set("dimension", dimension)?;
            t.set("cancelled", false)?;
            Ok(())
        })
    }

    pub fn dispatch_chat(&self, vm: &LumenVm, username: &str, message: &str) -> bool {
        self.dispatch_cancellable(vm, "on_chat", |l| &mut l.chat, |_, t| {
            t.set("sender", username)?;
            t.set("username", username)?;
            t.set("message", message)?;
            t.set("cancelled", false)?;
            Ok(())
        })
    }

    pub fn dispatch_player_join(&self, vm: &LumenVm, name: &str, uuid: u128) {
        let uuid_hex = format!("{:032x}", uuid);
        self.dispatch_cancellable(vm, "on_player_join", |l| &mut l.player_join, |_, t| {
            t.set("name", name)?;
            t.set("uuid", uuid_hex.as_str())?;
            Ok(())
        });
    }

    pub fn dispatch_item_use(
        &self,
        vm: &LumenVm,
        item: &str,
        player: &str,
        hand: &str,
    ) -> bool {
        self.dispatch_cancellable(vm, "on_item_use", |l| &mut l.item_use, |_, t| {
            t.set("item", item)?;
            t.set("player", player)?;
            t.set("hand", hand)?;
            t.set("cancelled", false)?;
            Ok(())
        })
    }

    pub fn dispatch_item_use_on(
        &self,
        vm: &LumenVm,
        item: &str,
        pos: [i32; 3],
        face: &str,
        player: &str,
        hand: &str,
    ) -> bool {
        self.dispatch_cancellable(vm, "on_item_use_on", |l| &mut l.item_use_on, |_, t| {
            t.set("item", item)?;
            t.set("x", pos[0])?;
            t.set("y", pos[1])?;
            t.set("z", pos[2])?;
            t.set("face", face)?;
            t.set("player", player)?;
            t.set("hand", hand)?;
            t.set("cancelled", false)?;
            Ok(())
        })
    }

    pub fn dispatch_custom(&self, vm: &LumenVm, event: &BusEvent) {
        let has_listeners = self
            .listeners
            .lock()
            .map(|l| l.custom.get(&event.name).is_some_and(|v| !v.is_empty()))
            .unwrap_or(false);
        if !has_listeners {
            return;
        }

        vm.set_tick_budget(EVENT_BUDGET_MS);
        let mut failed = Vec::new();

        if let Ok(mut guard) = self.listeners.lock() {
            if let Some(list) = guard.custom.get_mut(&event.name) {
                for (idx, key) in list.iter().enumerate() {
                    let Ok(func) = vm.lua.registry_value::<Function>(key) else {
                        continue;
                    };
                    let Ok(arg) = json_to_lua(&vm.lua, &event.payload) else {
                        continue;
                    };
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        func.call::<()>(arg)
                    })) {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            self.push_error(format!("[Lumen event '{}' disabled] {}", event.name, e));
                            failed.push(idx);
                        }
                        Err(_) => {
                            self.push_error(format!(
                                "[Lumen event '{}' panicked — disabled]",
                                event.name
                            ));
                            failed.push(idx);
                        }
                    }
                }
                for idx in failed.into_iter().rev() {
                    let key = list.remove(idx);
                    let _ = vm.lua.remove_registry_value(key);
                }
            }
        }

        vm.clear_interrupt();
    }

    /// Dispatch a custom slash command (`/name arg1 arg2`) to Lua handlers.
    /// Returns `true` if at least one handler existed and ran.
    pub fn dispatch_command(
        &self,
        vm: &LumenVm,
        name: &str,
        player: &str,
        args: &[String],
        raw: &str,
    ) -> bool {
        let has = self
            .listeners
            .lock()
            .map(|l| l.commands.get(name).is_some_and(|v| !v.is_empty()))
            .unwrap_or(false);
        if !has {
            return false;
        }
        vm.set_tick_budget(EVENT_BUDGET_MS);
        let mut failed = Vec::new();
        if let Ok(mut guard) = self.listeners.lock() {
            if let Some(list) = guard.commands.get_mut(name) {
                for (idx, key) in list.iter().enumerate() {
                    let Ok(func) = vm.lua.registry_value::<Function>(key) else {
                        continue;
                    };
                    let Ok(args_tbl) = vm.lua.create_table() else {
                        continue;
                    };
                    for (i, a) in args.iter().enumerate() {
                        let _ = args_tbl.set(i + 1, a.as_str());
                    }
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        func.call::<()>((player, args_tbl, raw))
                    })) {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            self.push_error(format!("[Lumen /{} disabled] {}", name, e));
                            failed.push(idx);
                        }
                        Err(_) => {
                            self.push_error(format!("[Lumen /{} panicked — disabled]", name));
                            failed.push(idx);
                        }
                    }
                }
                for idx in failed.into_iter().rev() {
                    let key = list.remove(idx);
                    let _ = vm.lua.remove_registry_value(key);
                }
            }
        }
        vm.clear_interrupt();
        true
    }

    /// Dispatch an inbound `lumen:script_msg` server->client packet to `Lumen.net.on_client` listeners.
    pub fn dispatch_net_client(&self, vm: &LumenVm, channel: &str, payload: &JsonValue) {
        let has_any = self
            .listeners
            .lock()
            .map(|g| g.net_client.get(channel).is_some_and(|v| !v.is_empty()))
            .unwrap_or(false);
        if !has_any {
            return;
        }
        vm.set_tick_budget(EVENT_BUDGET_MS);
        let mut failed = Vec::new();
        if let Ok(mut guard) = self.listeners.lock() {
            if let Some(list) = guard.net_client.get_mut(channel) {
                for (idx, key) in list.iter().enumerate() {
                    let Ok(func) = vm.lua.registry_value::<Function>(key) else {
                        continue;
                    };
                    let Ok(arg) = json_to_lua(&vm.lua, payload) else {
                        continue;
                    };
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        func.call::<()>(arg)
                    })) {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            self.push_error(format!("[Lumen net.on_client '{}' disabled] {}", channel, e));
                            failed.push(idx);
                        }
                        Err(_) => {
                            self.push_error(format!("[Lumen net.on_client '{}' panicked — disabled]", channel));
                            failed.push(idx);
                        }
                    }
                }
                for idx in failed.into_iter().rev() {
                    let key = list.remove(idx);
                    let _ = vm.lua.remove_registry_value(key);
                }
            }
        }
        vm.clear_interrupt();
    }

    /// Dispatch an inbound `lumen:script_msg` client->server packet to `Lumen.net.on_server` listeners.
    pub fn dispatch_net_server(
        &self,
        vm: &LumenVm,
        channel: &str,
        player: &str,
        payload: &JsonValue,
    ) {
        let has_any = self
            .listeners
            .lock()
            .map(|g| g.net_server.get(channel).is_some_and(|v| !v.is_empty()))
            .unwrap_or(false);
        if !has_any {
            return;
        }
        vm.set_tick_budget(EVENT_BUDGET_MS);
        let mut failed = Vec::new();
        if let Ok(mut guard) = self.listeners.lock() {
            if let Some(list) = guard.net_server.get_mut(channel) {
                for (idx, key) in list.iter().enumerate() {
                    let Ok(func) = vm.lua.registry_value::<Function>(key) else {
                        continue;
                    };
                    let Ok(arg) = json_to_lua(&vm.lua, payload) else {
                        continue;
                    };
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        func.call::<()>((player, arg))
                    })) {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            self.push_error(format!("[Lumen net.on_server '{}' disabled] {}", channel, e));
                            failed.push(idx);
                        }
                        Err(_) => {
                            self.push_error(format!("[Lumen net.on_server '{}' panicked — disabled]", channel));
                            failed.push(idx);
                        }
                    }
                }
                for idx in failed.into_iter().rev() {
                    let key = list.remove(idx);
                    let _ = vm.lua.remove_registry_value(key);
                }
            }
        }
        vm.clear_interrupt();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::ModArchive;

    fn make_vm_with_events() -> (LumenVm, ModEvents) {
        let vm = LumenVm::new(Arc::new(ModArchive::new("test"))).unwrap();
        let lumen = vm.lua.create_table().unwrap();
        vm.lua.globals().set("Lumen", lumen).unwrap();
        let events = ModEvents::new(Arc::new(Mutex::new(Vec::new())));
        events.install(&vm).unwrap();
        (vm, events)
    }

    #[test]
    fn cross_vm_event_bus_isolates_tables() {
        // Clear any leftover events from other tests
        let _ = drain_bus_events();

        let (vm_a, _events_a) = make_vm_with_events();
        let (vm_b, events_b) = make_vm_with_events();
        let (vm_c, events_c) = make_vm_with_events();

        vm_b.lua
            .load(
                r#"
                received_b = nil
                Lumen.events.on("test:ping", function(data)
                    data.value = 999 -- mutate our own copy
                    received_b = data.value
                end)
                "#,
            )
            .exec()
            .unwrap();

        vm_c.lua
            .load(
                r#"
                received_c = nil
                Lumen.events.on("test:ping", function(data)
                    received_c = data.value
                end)
                "#,
            )
            .exec()
            .unwrap();

        vm_a.lua
            .load(r#"Lumen.events.emit("test:ping", { value = 42, tags = { "a", "b" } })"#)
            .exec()
            .unwrap();

        let pending = drain_bus_events();
        assert_eq!(pending.len(), 1);
        events_b.dispatch_custom(&vm_b, &pending[0]);
        events_c.dispatch_custom(&vm_c, &pending[0]);

        let rb: i64 = vm_b.lua.globals().get("received_b").unwrap();
        let rc: i64 = vm_c.lua.globals().get("received_c").unwrap();
        assert_eq!(rb, 999);
        assert_eq!(rc, 42); // Mod B's mutation must NOT leak into Mod C
    }

    #[test]
    fn cancellable_block_break_event_honors_cancel() {
        let (vm, events) = make_vm_with_events();
        vm.lua
            .load(
                r#"
                Lumen.events.on_block_break(function(e)
                    if e.block == "minecraft:bedrock" then
                        e.cancel()
                    end
                end)
                "#,
            )
            .exec()
            .unwrap();

        assert!(!events.dispatch_block_break(&vm, [0, 64, 0], "minecraft:stone", "minecraft:overworld"));
        assert!(events.dispatch_block_break(&vm, [0, 0, 0], "minecraft:bedrock", "minecraft:overworld"));
    }
}
