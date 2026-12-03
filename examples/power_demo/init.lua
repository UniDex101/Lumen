-- Complete Generator -> Cable -> Powered Crusher example
-- Demonstrates declarative blocks, persistent inventories & energy buffers,
-- automatic BFS power network transfer, native recipe ticking, and events.

print("Power Demo loading...")

-- 1. Coal Generator
Lumen.registry.register_block({
    id = "lumen:power_demo/generator",
    template = "minecraft:furnace",
    hardness = 3.5,
    resistance = 3.5,
    display_name = "Coal Generator",
})

Lumen.machine.declare({
    id = "lumen:power_demo/generator",
    slots = 1,
    display_name = "Coal Generator",
    role = "generator",
    inputs = { 0 },
    outputs = {},
    energy = {
        capacity = 10000,
        max_insert = 0,
        max_extract = 100,
        fuels = {
            ["minecraft:coal"] = { burn_ticks = 200, energy_per_tick = 40 },
            ["minecraft:charcoal"] = { burn_ticks = 200, energy_per_tick = 40 },
            ["minecraft:oak_planks"] = { burn_ticks = 60, energy_per_tick = 20 },
        },
    },
})

-- 2. Power Cable (uses chorus_plant connecting-pipe template!)
Lumen.registry.register_block({
    id = "lumen:power_demo/cable",
    template = "minecraft:chorus_plant",
    hardness = 1.0,
    resistance = 1.0,
    thickness = 6.0,
    occludes = false,
    display_name = "Basic Power Cable",
})

Lumen.machine.declare({
    id = "lumen:power_demo/cable",
    slots = 0,
    display_name = "Basic Power Cable",
    role = "cable",
    energy = {
        capacity = 0,
        max_insert = 120,
        max_extract = 120,
    },
})

-- 3. Powered Crusher (ore doubling!)
Lumen.registry.register_block({
    id = "lumen:power_demo/crusher",
    template = "minecraft:iron_block",
    hardness = 4.0,
    resistance = 6.0,
    display_name = "Electric Crusher",
})

Lumen.machine.declare({
    id = "lumen:power_demo/crusher",
    slots = 2,
    display_name = "Electric Crusher",
    role = "machine",
    inputs = { 0 },
    outputs = { 1 },
    energy = {
        capacity = 8000,
        max_insert = 100,
        max_extract = 0,
    },
    recipes = {
        {
            input = "minecraft:iron_ore",
            output = "minecraft:raw_iron",
            output_count = 2,
            ticks = 80,
            energy_per_tick = 20,
        },
        {
            input = "minecraft:cobblestone",
            output = "minecraft:gravel",
            output_count = 1,
            ticks = 40,
            energy_per_tick = 15,
        },
        {
            input = "minecraft:gravel",
            output = "minecraft:sand",
            output_count = 1,
            ticks = 40,
            energy_per_tick = 15,
        },
    },
})

-- React to craft completions with a sound effect (runs only on state transition!)
Lumen.events.on("lumen:craft_complete", function(evt)
    if evt.machine == "lumen:power_demo/crusher" then
        Lumen.world.play_sound("minecraft:block.anvil.use", evt.x + 0.5, evt.y + 0.5, evt.z + 0.5, 0.4, 1.4, "blocks")
    end
end)

print("Power Demo ready: place Coal Generator -> Basic Power Cable -> Electric Crusher.")
