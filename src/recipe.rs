//! Declarative recipe registry and native Rust machine tick processor.
//!
//! Modders register recipes once in Lua (`Lumen.machine.register_recipes(block_id, recipes)`
//! or inline in `Lumen.machine.declare`); Rust ticks fuel generation and crafting
//! natively on every `block_entity_tick` without per-tick Lua overhead, emitting
//! `lumen:craft_complete` on the event bus only when a craft finishes.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use crate::machine::{MachineRole, MachineSpec};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeSpec {
    pub input: String,
    pub input_count: u32,
    pub output: String,
    pub output_count: u32,
    pub ticks: u32,
    pub energy_per_tick: i32,
    pub input_slot: usize,
    pub output_slot: usize,
}

static RECIPES: LazyLock<Mutex<HashMap<String, Vec<RecipeSpec>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn register_recipes(block_id: &str, recipes: Vec<RecipeSpec>) {
    if let Ok(mut map) = RECIPES.lock() {
        map.insert(block_id.to_string(), recipes);
    }
}

pub fn recipes_for(block_id: &str) -> Vec<RecipeSpec> {
    RECIPES
        .lock()
        .ok()
        .and_then(|m| m.get(block_id).cloned())
        .unwrap_or_default()
}

/// Abstract item stack for engine-agnostic machine tick logic (testable without Minecraft).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleStack {
    pub item: String,
    pub count: u32,
}

/// Mutable state of a single ticking machine for one server tick.
#[derive(Debug, Clone)]
pub struct MachineTickState {
    pub energy: i32,
    pub progress: i32,
    pub burn_time: i32,
    pub burn_energy_per_tick: i32,
    pub slots: Vec<Option<SimpleStack>>,
}

/// Outcome of a single machine tick.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MachineTickOutcome {
    pub changed: bool,
    pub crafted_output: Option<(String, u32)>,
}

/// Advance one tick of a machine's generator and/or recipe logic.
pub fn step_machine(
    spec: &MachineSpec,
    recipes: &[RecipeSpec],
    state: &mut MachineTickState,
) -> MachineTickOutcome {
    let mut out = MachineTickOutcome::default();
    let capacity = spec.energy.as_ref().map(|e| e.capacity).unwrap_or(0);

    // 1. Energy generation (passive or fuel-burning)
    if let Some(es) = &spec.energy {
        if spec.role == MachineRole::Generator && capacity > 0 {
            if !es.fuels.is_empty() {
                // Fuel-burning generator
                if state.burn_time <= 0 && state.energy < capacity {
                    if let Some(Some(stack)) = state.slots.get_mut(0) {
                        if let Some(fuel) = es.fuels.get(&stack.item) {
                            state.burn_time = fuel.burn_ticks as i32;
                            state.burn_energy_per_tick = fuel.energy_per_tick;
                            if stack.count <= 1 {
                                state.slots[0] = None;
                            } else {
                                stack.count -= 1;
                            }
                            out.changed = true;
                        }
                    }
                }
                if state.burn_time > 0 {
                    state.burn_time -= 1;
                    let added = state
                        .burn_energy_per_tick
                        .max(0)
                        .min((capacity - state.energy).max(0));
                    state.energy += added;
                    out.changed = true;
                }
            } else if es.generate_per_tick > 0 && state.energy < capacity {
                // Passive generator (e.g. solar / geothermal / creative)
                let added = es.generate_per_tick.min(capacity - state.energy);
                if added > 0 {
                    state.energy += added;
                    out.changed = true;
                }
            }
        }
    }

    // 2. Declarative recipe processing
    if recipes.is_empty() {
        return out;
    }

    let matched = recipes.iter().find(|r| {
        let Some(Some(in_stack)) = state.slots.get(r.input_slot) else {
            return false;
        };
        if in_stack.item != r.input || in_stack.count < r.input_count {
            return false;
        }
        // Check output slot can fit result (cap 64 by default)
        match state.slots.get(r.output_slot) {
            Some(None) => true,
            Some(Some(out_stack)) => {
                out_stack.item == r.output && out_stack.count + r.output_count <= 64
            }
            None => false,
        }
    });

    let Some(recipe) = matched else {
        if state.progress != 0 {
            state.progress = 0;
            out.changed = true;
        }
        return out;
    };

    if state.energy < recipe.energy_per_tick {
        // Not enough energy this tick; pause without losing progress.
        return out;
    }

    if recipe.energy_per_tick > 0 {
        state.energy -= recipe.energy_per_tick;
        out.changed = true;
    }

    state.progress += 1;
    out.changed = true;

    if state.progress >= recipe.ticks.max(1) as i32 {
        // Consume input
        if let Some(Some(in_stack)) = state.slots.get_mut(recipe.input_slot) {
            if in_stack.count <= recipe.input_count {
                state.slots[recipe.input_slot] = None;
            } else {
                in_stack.count -= recipe.input_count;
            }
        }
        // Produce output
        if let Some(slot_ref) = state.slots.get_mut(recipe.output_slot) {
            match slot_ref {
                Some(existing) => existing.count += recipe.output_count,
                None => {
                    *slot_ref = Some(SimpleStack {
                        item: recipe.output.clone(),
                        count: recipe.output_count,
                    });
                }
            }
        }
        state.progress = 0;
        out.crafted_output = Some((recipe.output.clone(), recipe.output_count));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{EnergySpec, FuelSpec, MachineRole, MachineSpec};

    #[test]
    fn fuel_generator_burns_coal_and_fills_energy() {
        let mut fuels = HashMap::new();
        fuels.insert(
            "minecraft:coal".into(),
            FuelSpec {
                burn_ticks: 10,
                energy_per_tick: 50,
            },
        );
        let spec = MachineSpec {
            id: "lumen:test/gen".into(),
            slots: 1,
            display_name: "Gen".into(),
            role: MachineRole::Generator,
            fluid_role: MachineRole::None,
            item_role: MachineRole::None,
            item_transfer_rate: 1,
            default_channel: None,
            chunk_load: false,
            energy: Some(EnergySpec {
                capacity: 1000,
                max_insert: 0,
                max_extract: 100,
                generate_per_tick: 0,
                fuels,
            }),
            fluids: None,
            input_slots: vec![0],
            output_slots: vec![],
        };

        let mut state = MachineTickState {
            energy: 0,
            progress: 0,
            burn_time: 0,
            burn_energy_per_tick: 0,
            slots: vec![Some(SimpleStack {
                item: "minecraft:coal".into(),
                count: 1,
            })],
        };

        for _ in 0..10 {
            step_machine(&spec, &[], &mut state);
        }
        assert_eq!(state.energy, 500);
        assert_eq!(state.slots[0], None);
        assert_eq!(state.burn_time, 0);
    }

    #[test]
    fn recipe_processor_crafts_when_powered_and_pauses_when_unpowered() {
        let spec = MachineSpec {
            id: "lumen:test/crusher".into(),
            slots: 2,
            display_name: "Crusher".into(),
            role: MachineRole::Machine,
            fluid_role: MachineRole::None,
            item_role: MachineRole::None,
            item_transfer_rate: 1,
            default_channel: None,
            chunk_load: false,
            energy: Some(EnergySpec {
                capacity: 1000,
                max_insert: 100,
                max_extract: 0,
                generate_per_tick: 0,
                fuels: HashMap::new(),
            }),
            fluids: None,
            input_slots: vec![0],
            output_slots: vec![1],
        };
        let recipes = vec![RecipeSpec {
            input: "minecraft:iron_ore".into(),
            input_count: 1,
            output: "minecraft:raw_iron".into(),
            output_count: 2,
            ticks: 4,
            energy_per_tick: 25,
            input_slot: 0,
            output_slot: 1,
        }];

        let mut state = MachineTickState {
            energy: 50, // Only enough for 2 of the 4 ticks
            progress: 0,
            burn_time: 0,
            burn_energy_per_tick: 0,
            slots: vec![
                Some(SimpleStack {
                    item: "minecraft:iron_ore".into(),
                    count: 1,
                }),
                None,
            ],
        };

        for _ in 0..5 {
            step_machine(&spec, &recipes, &mut state);
        }
        // Paused at progress 2 because energy ran out
        assert_eq!(state.energy, 0);
        assert_eq!(state.progress, 2);
        assert_eq!(state.slots[1], None);

        // Supply remaining 50 FE -> finishes on 2nd tick
        state.energy = 50;
        let o1 = step_machine(&spec, &recipes, &mut state);
        assert_eq!(o1.crafted_output, None);
        let o2 = step_machine(&spec, &recipes, &mut state);
        assert_eq!(
            o2.crafted_output,
            Some(("minecraft:raw_iron".into(), 2))
        );
        assert_eq!(state.slots[0], None);
        assert_eq!(
            state.slots[1],
            Some(SimpleStack {
                item: "minecraft:raw_iron".into(),
                count: 2,
            })
        );
    }
}
