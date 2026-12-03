//! Cross-mod, cross-language API interop (`Lumen.interop`).
//!
//! Mediates function calls between isolated VMs — whether Lua <-> Lua,
//! TS <-> TS, Lua <-> TS, or TS <-> Lua. No VM ever shares memory, globals,
//! or metatables with another: every argument and return value is serialized
//! through `serde_json::Value` and executed under the target VM's interrupt budget.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use mlua::{Function, MultiValue, RegistryKey, Table, Value};
use serde_json::Value as JsonValue;

use crate::events::{json_to_lua, lua_to_json};
use crate::vm::LumenVm;

const INTEROP_BUDGET_MS: u64 = 5;

/// Trait implemented by each runtime (Luau, TypeScript) to handle incoming cross-VM calls.
pub trait InteropHandler: Send + Sync {
    fn call(&self, method: &str, args: Vec<JsonValue>) -> Result<JsonValue, String>;
}

#[derive(Clone)]
pub struct ExportEntry {
    pub owner: String,
    pub api_name: String,
    pub methods: Vec<String>,
    pub handler: Arc<dyn InteropHandler>,
}

static EXPORTS: LazyLock<Mutex<HashMap<(String, String), ExportEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Register an exported API surface for `owner`.
/// Enforces that `api_name` is declared in `allowed_exports` (from `mod.toml`).
pub fn register_export(
    owner: &str,
    allowed_exports: &[String],
    api_name: &str,
    methods: Vec<String>,
    handler: Arc<dyn InteropHandler>,
) -> Result<(), String> {
    if !allowed_exports.iter().any(|e| e == api_name) {
        return Err(format!(
            "mod '{}' cannot export '{}': not listed in mod.toml `exports`",
            owner, api_name
        ));
    }
    let key = (owner.to_string(), api_name.to_string());
    let entry = ExportEntry {
        owner: owner.to_string(),
        api_name: api_name.to_string(),
        methods,
        handler,
    };
    EXPORTS
        .lock()
        .map_err(|e| e.to_string())?
        .insert(key, entry);
    Ok(())
}

/// Look up an exported API by `(mod_id, api_name)`.
pub fn get_export(mod_id: &str, api_name: &str) -> Option<ExportEntry> {
    EXPORTS
        .lock()
        .ok()?
        .get(&(mod_id.to_string(), api_name.to_string()))
        .cloned()
}

/// List all currently registered exports as `(mod_id, api_name, methods)`.
pub fn list_exports() -> Vec<(String, String, Vec<String>)> {
    EXPORTS
        .lock()
        .map(|map| {
            map.values()
                .map(|e| (e.owner.clone(), e.api_name.clone(), e.methods.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// Remove all exports belonging to a specific mod (e.g. before hot-reload).
#[allow(dead_code)]
pub fn clear_mod_exports(mod_id: &str) {
    if let Ok(mut map) = EXPORTS.lock() {
        map.retain(|(owner, _), _| owner != mod_id);
    }
}

/// Clear all registered exports (used on full `/lumen reload`).
pub fn clear_all_exports() {
    if let Ok(mut map) = EXPORTS.lock() {
        map.clear();
    }
}

/// Luau-backed handler that invokes exported Lua functions inside the owner's sandbox.
struct LuaInteropHandler {
    vm: Arc<LumenVm>,
    functions: Mutex<HashMap<String, RegistryKey>>,
}

impl InteropHandler for LuaInteropHandler {
    fn call(&self, method: &str, args: Vec<JsonValue>) -> Result<JsonValue, String> {
        let guard = self.functions.lock().map_err(|e| e.to_string())?;
        let Some(key) = guard.get(method) else {
            return Ok(JsonValue::Null);
        };
        let func: Function = self
            .vm
            .lua
            .registry_value(key)
            .map_err(|e| e.to_string())?;

        self.vm.set_tick_budget(INTEROP_BUDGET_MS);
        let mut lua_args = MultiValue::new();
        for a in &args {
            match json_to_lua(&self.vm.lua, a) {
                Ok(v) => lua_args.push_back(v),
                Err(e) => {
                    self.vm.clear_interrupt();
                    return Err(e.to_string());
                }
            }
        }

        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            func.call::<Value>(lua_args)
        }));
        self.vm.clear_interrupt();

        match res {
            Ok(Ok(val)) => lua_to_json(val, 0).map_err(|e| e.to_string()),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err(format!("interop call '{}' panicked", method)),
        }
    }
}

/// Install `Lumen.interop` (`export`, `import`, `list_exports`) into a Luau VM.
pub fn install_lua_interop(
    vm: Arc<LumenVm>,
    mod_id: &str,
    allowed_exports: Vec<String>,
) -> Result<(), String> {
    let lua = &vm.lua;
    let lumen: Table = lua.globals().get("Lumen").map_err(|e| e.to_string())?;
    let interop = lua.create_table().map_err(|e| e.to_string())?;

    // Lumen.interop.export(api_name, table)
    let vm_for_export = vm.clone();
    let owner = mod_id.to_string();
    let export_fn = lua
        .create_function(move |lua, (api_name, api_tbl): (String, Table)| {
            let mut fns = HashMap::new();
            let mut methods = Vec::new();
            for pair in api_tbl.pairs::<String, Value>() {
                let (name, val) = pair?;
                if let Value::Function(f) = val {
                    let key = lua.create_registry_value(f)?;
                    methods.push(name.clone());
                    fns.insert(name, key);
                }
            }
            let handler = Arc::new(LuaInteropHandler {
                vm: vm_for_export.clone(),
                functions: Mutex::new(fns),
            });
            register_export(&owner, &allowed_exports, &api_name, methods, handler)
                .map_err(mlua::Error::RuntimeError)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    interop.set("export", export_fn).map_err(|e| e.to_string())?;

    // Lumen.interop.import(mod_id, api_name) -> proxy_table | nil
    let import_fn = lua
        .create_function(|lua, (target_mod, api_name): (String, String)| {
            let Some(entry) = get_export(&target_mod, &api_name) else {
                return Ok(Value::Nil);
            };
            let proxy = lua.create_table()?;
            for method_name in entry.methods {
                let handler = entry.handler.clone();
                let m_name = method_name.clone();
                let call_fn = lua.create_function(move |lua, args: MultiValue| {
                    let mut json_args = Vec::with_capacity(args.len());
                    for v in args {
                        json_args.push(lua_to_json(v, 0)?);
                    }
                    let result = handler
                        .call(&m_name, json_args)
                        .map_err(mlua::Error::RuntimeError)?;
                    json_to_lua(lua, &result)
                })?;
                proxy.set(method_name, call_fn)?;
            }
            Ok(Value::Table(proxy))
        })
        .map_err(|e| e.to_string())?;
    interop.set("import", import_fn).map_err(|e| e.to_string())?;

    // Lumen.interop.list_exports() -> { { mod_id, api, methods = {...} }, ... }
    let list_fn = lua
        .create_function(|lua, ()| {
            let out = lua.create_table()?;
            for (idx, (m, api, methods)) in list_exports().into_iter().enumerate() {
                let row = lua.create_table()?;
                row.set("mod_id", m)?;
                row.set("api", api)?;
                let mt = lua.create_table()?;
                for (mi, name) in methods.into_iter().enumerate() {
                    mt.set(mi + 1, name)?;
                }
                row.set("methods", mt)?;
                out.set(idx + 1, row)?;
            }
            Ok(out)
        })
        .map_err(|e| e.to_string())?;
    interop
        .set("list_exports", list_fn)
        .map_err(|e| e.to_string())?;

    lumen.set("interop", interop).map_err(|e| e.to_string())?;
    Ok(())
}
