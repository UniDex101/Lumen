use mlua::{Function, RegistryKey, Thread, ThreadStatus, Value};
use std::sync::{Arc, Mutex};

use crate::vm::LumenVm;

const TICK_BUDGET_MS: u64 = 5;

struct ScheduledCoroutine {
    key: RegistryKey,
    wait_ticks: u64,
}

pub struct ModScheduler {
    tick_callbacks: Arc<Mutex<Vec<RegistryKey>>>,
    coroutines: Arc<Mutex<Vec<ScheduledCoroutine>>>,
    pub chat_queue: Arc<Mutex<Vec<String>>>,
}

impl ModScheduler {
    pub fn new(chat_queue: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            tick_callbacks: Arc::new(Mutex::new(Vec::new())),
            coroutines: Arc::new(Mutex::new(Vec::new())),
            chat_queue,
        }
    }

    /// Bind `Lumen.events.on_tick`, `Lumen.spawn`, and `Lumen.sleep` into the VM.
    pub fn install(&self, vm: &LumenVm) -> Result<(), String> {
        let lua = &vm.lua;
        let lumen: mlua::Table = lua.globals().get("Lumen").map_err(|e| e.to_string())?;

        // Lumen.events.on_tick(fn) — reuse existing Lumen.events table if already created
        let events: mlua::Table = match lumen.get::<Value>("events").map_err(|e| e.to_string())? {
            Value::Table(t) => t,
            _ => {
                let t = lua.create_table().map_err(|e| e.to_string())?;
                lumen.set("events", t.clone()).map_err(|e| e.to_string())?;
                t
            }
        };
        let callbacks = self.tick_callbacks.clone();
        let on_tick = lua
            .create_function(move |lua, func: Function| {
                let key = lua.create_registry_value(func)?;
                if let Ok(mut list) = callbacks.lock() {
                    list.push(key);
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        events.set("on_tick", on_tick).map_err(|e| e.to_string())?;

        // Lumen.spawn(fn) -> schedules a coroutine to run on the tick loop
        let coros = self.coroutines.clone();
        let spawn = lua
            .create_function(move |lua, func: Function| {
                let thread = lua.create_thread(func)?;
                let key = lua.create_registry_value(thread)?;
                if let Ok(mut list) = coros.lock() {
                    list.push(ScheduledCoroutine { key, wait_ticks: 0 });
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        lumen.set("spawn", spawn).map_err(|e| e.to_string())?;

        // Lumen.sleep(ticks) -> yields the current coroutine for N ticks
        // Implemented in Luau so coroutine.yield() operates on the calling Lua thread cleanly.
        lua.load(
            r#"
            Lumen.sleep = function(ticks)
        local n = tonumber(ticks) or 1
        if n < 1 then n = 1 end
            coroutine.yield(math.floor(n))
        end
        "#,
        )
        .set_mode(mlua::ChunkMode::Text)
        .exec()
        .map_err(|e| e.to_string())?;

        Ok(())
    }

    /// Run one game tick for this mod: fire `on_tick(dt)` callbacks and resume due coroutines.
    pub fn tick(&self, vm: &LumenVm, dt: f64) {
        vm.set_tick_budget(TICK_BUDGET_MS);
        // 1. Dispatch Lumen.events.on_tick(dt) (auto-disable on error)
        if let Ok(mut callbacks) = self.tick_callbacks.lock() {
            let mut failed_indices = Vec::new();
            for (idx, key) in callbacks.iter().enumerate() {
                if let Ok(func) = vm.lua.registry_value::<Function>(key) {
                    // Isolate Lua errors so a bad on_tick never panics the native side.
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        func.call::<()>(dt)
                    })) {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            self.push_error(format!("[Lumen on_tick disabled] {}", e));
                            failed_indices.push(idx);
                        }
                        Err(_) => {
                            self.push_error("[Lumen on_tick panicked — disabled]".into());
                            failed_indices.push(idx);
                        }
                    }
                }
            }

            for idx in failed_indices.into_iter().rev() {
                let key = callbacks.remove(idx);
                let _ = vm.lua.remove_registry_value(key);
            }
        }

        // 2. Step scheduled coroutines
        // Drain into a local vec so a coroutine calling Lumen.spawn() won't deadlock the mutex.
        let mut active = Vec::new();
        if let Ok(mut coros) = self.coroutines.lock() {
            std::mem::swap(&mut *coros, &mut active);
        }

        let mut remaining = Vec::new();
        for mut coro in active {
            if coro.wait_ticks > 0 {
                coro.wait_ticks -= 1;
                remaining.push(coro);
                continue;
            }

            let keep = match vm.lua.registry_value::<Thread>(&coro.key) {
                Ok(thread) => match thread.resume::<Value>(()) {
                    Ok(yielded) => match thread.status() {
                        ThreadStatus::Resumable => {
                            let sleep = match yielded {
                                Value::Integer(n) if n > 0 => n as u64,
                                Value::Number(n) if n >= 1.0 => n as u64,
                                _ => 1,
                            };
                            // Subtract 1 because yielding consumes the rest of the current tick
                            coro.wait_ticks = sleep.saturating_sub(1);
                            true
                        }
                        _ => false,
                    },
                    Err(e) => {
                        self.push_error(format!("[Lumen coroutine error] {}", e));
                        false
                    }
                },
                Err(_) => false,
            };

            if keep {
                remaining.push(coro);
            } else {
                let _ = vm.lua.remove_registry_value(coro.key);
            }
        }

        if let Ok(mut coros) = self.coroutines.lock() {
            remaining.append(&mut *coros);
            *coros = remaining;
        }

        vm.clear_interrupt();
    }

    fn push_error(&self, msg: String) {
        if let Ok(mut q) = self.chat_queue.lock() {
            q.push(msg);
        }
    }
}
