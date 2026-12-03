-- GregTech-style Tier 1 Tech Demo (Luau)
-- Showcases:
-- - EU/t energy units (eu_per_tick / generate_eu_per_tick / max_eu_in / max_eu_out)
-- - Custom fluid registration (lumen:gt_wireless/steam)
-- - Strictly isolated 3-medium cached networks (EU cables, fluid pipes, item conduits)
-- - Visible wireless wormhole channels ("gt_main_eu", "gt_main_steam") with automatic chunk loading
-- - Configurator Wrench item via on_item_use_on
-- - Vanilla shaped crafting recipes, tags, custom block drops, and persistent Lumen.storage

local STEAM_ID = "lumen:gt_wireless/steam"
local BOILER_ID = "lumen:gt_wireless/steam_boiler"
local HV_CABLE_ID = "lumen:gt_wireless/hv_cable"
local FLUID_PIPE_ID = "lumen:gt_wireless/steel_fluid_pipe"
local EU_TX_ID = "lumen:gt_wireless/wireless_eu_tx"
local STEAM_TX_ID = "lumen:gt_wireless/wireless_steam_tx"
local TURBINE_ID = "lumen:gt_wireless/steam_turbine"
local WRENCH_ID = "lumen:gt_wireless/wrench"

-- 1. Custom Fluid
Lumen.registry.register_fluid({
    id = STEAM_ID,
    display_name = "High-Pressure Steam",
    world = false,
    tick_delay = 3,
    bucket = true,
})

-- 2. Blocks & Items
Lumen.registry.register_block({
    id = BOILER_ID,
    display_name = "HV Steam Boiler",
    template = "minecraft:iron_block",
    hardness = 3.5,
    resistance = 6.0,
    requires_tool = true,
})

Lumen.registry.register_block({
    id = HV_CABLE_ID,
    display_name = "HV Copper Cable",
    template = "minecraft:iron_block",
    hardness = 1.5,
    resistance = 3.0,
    thickness = 0.375,
})

Lumen.registry.register_block({
    id = FLUID_PIPE_ID,
    display_name = "Steel Fluid Pipe",
    template = "minecraft:iron_block",
    hardness = 1.5,
    resistance = 3.0,
    thickness = 0.375,
})

Lumen.registry.register_block({
    id = EU_TX_ID,
    display_name = "Wireless EU Wormhole Transmitter",
    template = "minecraft:iron_block",
    hardness = 4.0,
    resistance = 8.0,
    light = 7,
})

Lumen.registry.register_block({
    id = STEAM_TX_ID,
    display_name = "Wireless Fluid Wormhole Transmitter",
    template = "minecraft:iron_block",
    hardness = 4.0,
    resistance = 8.0,
    light = 5,
})

Lumen.registry.register_block({
    id = TURBINE_ID,
    display_name = "HV Steam Turbine",
    template = "minecraft:iron_block",
    hardness = 3.5,
    resistance = 6.0,
})

Lumen.registry.register_item({
    id = WRENCH_ID,
    display_name = "GregTech Configurator Wrench",
    template = "minecraft:iron_ingot",
    max_stack = 1,
})

-- 3. Machine & Network Declarations
Lumen.machine.declare({
    id = BOILER_ID,
    role = "generator",
    fluid_role = "generator",
    slots = 2,
    inputs = { 0 },
    outputs = { 1 },
    energy = {
        capacity = 64000,
        max_eu_in = 0,
        max_eu_out = 512,
        generate_eu_per_tick = 128,
        fuels = {
            ["minecraft:coal"] = { burn_ticks = 1600 },
            ["minecraft:blaze_rod"] = { burn_ticks = 2400 },
        },
    },
    fluids = {
        tanks = { 16000 },
        transfer_rate = 1000,
    },
})

Lumen.machine.declare({
    id = HV_CABLE_ID,
    role = "cable",
    energy = {
        capacity = 0,
        max_eu_in = 512,
        max_eu_out = 512,
    },
})

Lumen.machine.declare({
    id = FLUID_PIPE_ID,
    role = "none",
    fluid_role = "cable",
    fluids = {
        tanks = {},
        transfer_rate = 1000,
    },
})

-- Visible Wireless EU Wormhole Transmitter (forces chunk loaded!)
Lumen.machine.declare({
    id = EU_TX_ID,
    role = "transmitter",
    channel = "gt_main_eu",
    chunk_load = true,
    energy = {
        capacity = 128000,
        max_eu_in = 2048,
        max_eu_out = 2048,
    },
})

-- Visible Wireless Steam Wormhole Transmitter (forces chunk loaded!)
Lumen.machine.declare({
    id = STEAM_TX_ID,
    role = "none",
    fluid_role = "transmitter",
    channel = "gt_main_steam",
    chunk_load = true,
    fluids = {
        tanks = { 32000 },
        transfer_rate = 2000,
    },
})

Lumen.machine.declare({
    id = TURBINE_ID,
    role = "machine",
    fluid_role = "machine",
    slots = 2,
    inputs = { 0 },
    outputs = { 1 },
    energy = {
        capacity = 32000,
        max_eu_in = 512,
        max_eu_out = 0,
    },
    fluids = {
        tanks = { 16000 },
        transfer_rate = 1000,
    },
    recipes = {
        {
            input = "minecraft:iron_ingot",
            output = "minecraft:gold_ingot",
            output_count = 1,
            eu_per_tick = 64,
            ticks = 80,
        },
    },
})

-- 4. Vanilla Crafting Recipes, Tags & Loot Tables (compiled to datapacks/Lumen_Data/)
Lumen.recipes.add_shaped({
    id = "lumen:gt_wireless/wrench",
    pattern = { "I I", " I ", " I " },
    key = { I = "minecraft:iron_ingot" },
    result = WRENCH_ID,
    count = 1,
})

Lumen.recipes.add_shaped({
    id = "lumen:gt_wireless/wireless_eu_tx",
    pattern = { "EIE", "IRI", "EIE" },
    key = {
        E = "minecraft:ender_pearl",
        I = "minecraft:iron_ingot",
        R = "minecraft:redstone_block",
    },
    result = EU_TX_ID,
    count = 1,
})

Lumen.tags.add_block("lumen:eu_cables", HV_CABLE_ID)
Lumen.tags.add_block("lumen:eu_cables", EU_TX_ID)
Lumen.tags.add_block("lumen:fluid_pipes", FLUID_PIPE_ID)
Lumen.tags.add_block("lumen:fluid_pipes", STEAM_TX_ID)
Lumen.loot.set_block_drop(EU_TX_ID, EU_TX_ID)

-- 5. Persistent storage & Configurator Wrench callback
local boots = (tonumber(Lumen.storage.get("boot_count")) or 0) + 1
Lumen.storage.set("boot_count", boots)

Lumen.events.on_item_use_on(function(ev)
    if ev.item ~= WRENCH_ID then
        return
    end
    local net = Lumen.network.info(ev.x, ev.y, ev.z, "energy", ev.dimension)
    if net then
        Lumen.chat.echo(string.format(
            "[GT Wrench] EU Net #%d: %d cables, %d gen, %d mach, %d tx",
            net.id, net.cables, net.producers, net.consumers, net.transmitters
        ))
        ev.cancel()
    end
end)

-- 6. Export cross-language API for other Luau mods
Lumen.interop.export("gt_grid", {
    get_channels = function()
        return {
            eu = "gt_main_eu",
            steam = "gt_main_steam",
            voltage_tier = "HV (512 EU/t)",
        }
    end,
})

return "gt_wireless ready"
