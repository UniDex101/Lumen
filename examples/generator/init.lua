print("Generator loading...")

Lumen.registry.register_block({
    id = "lumen:generator/generator",
    template = "minecraft:furnace",
    hardness = 3.5,
    resistance = 3.5,
    display_name = "Lumen Generator",
})

-- Item is created automatically by the block registration (with_item = true by default).
-- Texture lives at assets/textures/block/generator.png inside this mod folder.

Lumen.machine.declare({
    id = "lumen:generator/generator",
    slots = 1,
    display_name = "Lumen Generator",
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
        },
    },
})

print("Generator registered. Place it next to cables/machines and insert coal.")
