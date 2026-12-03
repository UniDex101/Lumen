//! Sandboxed Luau VM setup for Lumen mods.
//! Strict stdlib whitelist, sandbox mode, memory/interrupt limits,
//! text-only compilation, and custom require() backed by the mod's VFS.

use mlua::{ChunkMode, Lua, LuaOptions, StdLib, Value, VmState};
use std::sync::Arc;
use std::time::Instant;

use crate::vfs::ModArchive;

const MEMORY_LIMIT: usize = 64 * 1024 * 1024; // 64 MB
const HARD_LOAD_LIMIT_MS: u128 = 10_000; // 10s hard limit for load-time execution

pub struct LumenVm {
    pub lua: Lua,
    pub archive: Arc<ModArchive>,
}

impl LumenVm {
    /// Install a per-tick wall-clock interrupt budget (in milliseconds).
    pub fn set_tick_budget(&self, budget_ms: u64) {
        let start = Instant::now();
        self.lua.set_interrupt(move |_| {
            if start.elapsed().as_millis() > budget_ms as u128 {
                Err(mlua::Error::RuntimeError(
                    "per-tick execution time limit exceeded".into(),
                ))
            } else {
                Ok(VmState::Continue)
            }
        });
    }

    /// Clear the active interrupt hook after a tick completes.
    pub fn clear_interrupt(&self) {
        self.lua.remove_interrupt();
    }

    pub fn new(archive: Arc<ModArchive>) -> mlua::Result<Self> {
        let libs = StdLib::MATH
            | StdLib::TABLE
            | StdLib::STRING
            | StdLib::UTF8
            | StdLib::COROUTINE
            | StdLib::BIT
            | StdLib::BUFFER;

        let lua = Lua::new_with(libs, LuaOptions::default())?;
        lua.sandbox(true)?;
        lua.set_memory_limit(MEMORY_LIMIT)?;

        // Hard wall-clock interrupt for load / one-shot scripts.
        // Per-tick budgets will be installed by the scheduler.
        let start = Instant::now();
        lua.set_interrupt(move |_| {
            if start.elapsed().as_millis() > HARD_LOAD_LIMIT_MS {
                Err(mlua::Error::RuntimeError(
                    "execution time limit exceeded".into(),
                ))
            } else {
                Ok(VmState::Continue)
            }
        });

        let vm = Self { lua, archive };
        vm.install_require()?;
        // Optional: ensure bit32 / buffer are visible (Luau names them bit32)
        // They should already be present via StdLib; this is a no-op if they exist.
        vm.ensure_stdlibs()?;
        Ok(vm)
    }

    fn ensure_stdlibs(&self) -> mlua::Result<()> {
        let globals = self.lua.globals();
        // Luau exposes the bit library as `bit32`
        if globals.get::<Value>("bit32")?.is_nil() {
            // Leave as-is; document that BIT may not surface under sandbox in this mlua version
        }
        if globals.get::<Value>("buffer")?.is_nil() {
            // same
        }
        Ok(())
    }

    fn install_require(&self) -> mlua::Result<()> {
        // Per-VM module cache stored in the Lua registry (isolated from globals)
        let loaded = self.lua.create_table()?;
        self.lua
            .set_named_registry_value("__lumen_loaded", loaded)?;

        let archive = self.archive.clone();
        let require_fn = self.lua.create_function(move |lua, module: String| {
            let base = module.replace('.', "/");
            let loaded: mlua::Table = lua.named_registry_value("__lumen_loaded")?;

            // Support both `.luau` and `.lua` modules cleanly inside the mod's VFS.
            let luau_path = format!("{}.luau", base);
            let lua_path = format!("{}.lua", base);
            let path = if archive.contains(&luau_path) {
                luau_path
            } else {
                lua_path
            };

            // Return cached module if already loaded
            if let Ok(cached) = loaded.get::<Value>(path.as_str()) {
                if !cached.is_nil() {
                    return Ok(cached);
                }
            }

            let source = archive.get(&path).ok_or_else(|| {
                mlua::Error::RuntimeError(format!("module not found: {}", module))
            })?;

            let source_str = std::str::from_utf8(source).map_err(|_| {
                mlua::Error::RuntimeError(format!("module is not valid UTF-8: {}", module))
            })?;

            let result = lua
                .load(source_str)
                .set_mode(ChunkMode::Text)
                .set_name(&path)
                .eval::<Value>()?;

            // Cache `true` if the module returned nil (standard Lua behavior)
            let to_cache = if result.is_nil() {
                Value::Boolean(true)
            } else {
                result.clone()
            };
            loaded.set(path.as_str(), to_cache)?;

            Ok(result)
        })?;

        self.lua.globals().set("require", require_fn)?;
        Ok(())
    }

    /// Load and execute the mod's entrypoint. Returns the script's return value (or Nil).
    pub fn load_entrypoint(&self, entry: &str) -> mlua::Result<Value> {
        let source = self
            .archive
            .get(entry)
            .ok_or_else(|| mlua::Error::RuntimeError(format!("entrypoint not found: {}", entry)))?;

        let source_str = std::str::from_utf8(source).map_err(|_| {
            mlua::Error::RuntimeError(format!("entrypoint is not valid UTF-8: {}", entry))
        })?;

        self.lua
            .load(source_str)
            .set_mode(ChunkMode::Text)
            .set_name(entry)
            .eval()
    }

    /// Convenience: execute and convert a string return (or stringify the value).
    pub fn load_entrypoint_string(&self, entry: &str) -> mlua::Result<String> {
        let val = self.load_entrypoint(entry)?;
        match val {
            Value::String(s) => Ok(s.to_str()?.to_string()),
            Value::Nil => Ok("nil".to_string()),
            other => Ok(format!("{:?}", other)),
        }
    }
}
