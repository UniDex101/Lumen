-- Electric Crusher Demo (Luau) demonstrating:
-- 1. Block & machine declaration
-- 2. Custom Mekanism-style Machine GUI (slot positions, energy bar, progress bar, clickable button, tooltips)
-- 3. Cross-mod Lumen.interop.export

local MACHINE_ID = "lumen:ts_crusher/crusher"

local stats = {
    totalCrafted = 0,
    boostEnabled = false,
}

Lumen.registry.register_block({
    id = MACHINE_ID,
    template = "minecraft:iron_block",
    hardness = 4.0,
    resistance = 6.0,
    display_name = "Electric Crusher",
})

Lumen.machine.declare({
    id = MACHINE_ID,
    slots = 2,
    display_name = "Electric Crusher",
    role = "machine",
    inputs = { 0 },
    outputs = { 1 },
    energy = {
        capacity = 10000,
        max_insert = 120,
        max_extract = 0,
    },
    recipes = {
        {
            input = "minecraft:iron_ore",
            output = "minecraft:raw_iron",
            output_count = 2,
            ticks = 60,
            energy_per_tick = 25,
        },
        {
            input = "minecraft:gold_ore",
            output = "minecraft:raw_gold",
            output_count = 2,
            ticks = 60,
            energy_per_tick = 25,
        },
    },
})

-- Declare custom Mekanism-style machine UI layout (wired to Sunrise MenuScreenFactory!)
Lumen.layout.declare({
    block_id = MACHINE_ID,
    title = "Electric Crusher",
    width = 176,
    height = 166,
    inventory_y = 84,
    slots = {
        { slot = 0, x = 56, y = 35 },  -- Input slot
        { slot = 1, x = 116, y = 35 }, -- Output slot
    },
    bars = {
        {
            id = "energy",
            kind = "vertical",
            x = 152,
            y = 16,
            w = 12,
            h = 52,
            value_slot = 0,
            max_slot = 1,
            bg_color = 0xff1e1e1e,
            fg_color = 0xff33dd66,
            tooltip = "Energy",
        },
        {
            id = "progress",
            kind = "horizontal",
            x = 80,
            y = 39,
            w = 28,
            h = 8,
            value_slot = 2,
            max_value = 60,
            bg_color = 0xff2b2b2b,
            fg_color = 0xff44aaff,
            tooltip = "Progress",
        },
    },
    buttons = {
        {
            id = 1,
            x = 12,
            y = 34,
            w = 32,
            h = 18,
            label = "Boost",
            tooltip = "Toggle overdrive mode",
        },
    },
})

-- Handle custom GUI button clicks
Lumen.events.on("lumen:menu_button", function(evt)
    if evt and evt.block == MACHINE_ID and evt.button == 1 then
        stats.boostEnabled = not stats.boostEnabled
        print("Crusher boost: " .. (if stats.boostEnabled then "ON" else "OFF"))
    end
end)

Lumen.events.on("lumen:craft_complete", function(evt)
    if evt and evt.machine == MACHINE_ID then
        stats.totalCrafted += (evt.count or 1)
    end
end)

Lumen.interop.export("crusher_api", {
    get_total_crafted = function()
        return stats.totalCrafted
    end,
    is_boost_enabled = function()
        return stats.boostEnabled
    end,
})

print("Electric Crusher loaded!")
