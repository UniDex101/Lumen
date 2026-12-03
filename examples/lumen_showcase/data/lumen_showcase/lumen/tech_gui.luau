local ____exports = {}
____exports.IDS = {
    block = "lumen_showcase:prism_stone",
    lamp = "lumen_showcase:signal_lamp",
    crystal = "lumen_showcase:prism_shard",
    wrench = "lumen_showcase:omni_wrench",
    steam = "lumen_showcase:super_steam",
    generator = "lumen_showcase:coal_gen",
    cable = "lumen_showcase:hv_cable",
    pipe = "lumen_showcase:steam_pipe",
    transmitter = "lumen_showcase:quantum_tx",
    smelter = "lumen_showcase:electric_smelter",
    enchant = "lumen_showcase:prism_touch"
}
function ____exports.registerTechAndGui()
    Lumen.registry.register_fluid({
        id = ____exports.IDS.steam,
        display_name = "Superheated Steam",
        world = false,
        tick_delay = 3,
        bucket = true
    })
    Lumen.registry.register_block({
        id = ____exports.IDS.block,
        display_name = "Prism Stone",
        template = "minecraft:stone",
        hardness = 2,
        resistance = 6,
        requires_tool = true,
        texture = "minecraft:block/stone",
        tint = "#77ddff",
        tags = {"#lumen:stone", "#minecraft:base_stone_overworld"}
    })
    Lumen.registry.register_block({
        id = ____exports.IDS.lamp,
        display_name = "Signal Lamp",
        template = "minecraft:glowstone",
        light = 15,
        hardness = 0.8
    })
    Lumen.registry.register_block({
        id = ____exports.IDS.generator,
        display_name = "Showcase Coal Generator",
        template = "minecraft:iron_block",
        hardness = 3.5,
        resistance = 6,
        requires_tool = true
    })
    Lumen.registry.register_block({
        id = ____exports.IDS.cable,
        display_name = "HV Showcase Cable",
        template = "minecraft:chorus_plant",
        hardness = 1,
        connects_to = "lumen_showcase:eu_cables",
        thickness = 6
    })
    Lumen.registry.register_block({
        id = ____exports.IDS.pipe,
        display_name = "Showcase Fluid Pipe",
        template = "minecraft:chorus_plant",
        hardness = 1,
        connects_to = "lumen_showcase:fluid_pipes",
        thickness = 6
    })
    Lumen.registry.register_block({
        id = ____exports.IDS.transmitter,
        display_name = "Quantum Wormhole Node",
        template = "minecraft:iron_block",
        hardness = 4,
        light = 9
    })
    Lumen.registry.register_block({
        id = ____exports.IDS.smelter,
        display_name = "Electric Prism Smelter",
        template = "minecraft:iron_block",
        hardness = 3.5,
        resistance = 6,
        requires_tool = true
    })
    Lumen.registry.register_item({id = ____exports.IDS.crystal, display_name = "Prism Shard", template = "minecraft:amethyst_shard", max_stack = 64})
    Lumen.registry.register_item({id = ____exports.IDS.wrench, display_name = "Omni Wrench", template = "minecraft:blaze_rod", max_stack = 1})
    Lumen.registry.register_enchantment({id = ____exports.IDS.enchant, display_name = "Prism Touch", max_level = 3})
    Lumen.machine.declare({
        id = ____exports.IDS.generator,
        role = "generator",
        slots = 1,
        inputs = {0},
        energy = {
            capacity = 32000,
            max_eu_in = 0,
            max_eu_out = 256,
            generate_eu_per_tick = 64,
            fuels = {["minecraft:coal"] = {burn_ticks = 1600, eu_per_tick = 64}, ["minecraft:charcoal"] = 1600}
        }
    })
    Lumen.machine.declare({id = ____exports.IDS.cable, role = "cable", energy = {capacity = 0, max_eu_in = 512, max_eu_out = 512}})
    Lumen.machine.declare({id = ____exports.IDS.pipe, role = "none", fluid_role = "cable", fluids = {tanks = {}, transfer_rate = 1000}})
    Lumen.machine.declare({
        id = ____exports.IDS.transmitter,
        role = "transmitter",
        channel = "showcase_grid",
        chunk_load = true,
        energy = {capacity = 64000, max_eu_in = 1024, max_eu_out = 1024}
    })
    Lumen.machine.declare({
        id = ____exports.IDS.smelter,
        role = "machine",
        fluid_role = "machine",
        slots = 2,
        inputs = {0},
        outputs = {1},
        energy = {capacity = 16000, max_eu_in = 256, max_eu_out = 0},
        fluids = {tanks = {8000}, transfer_rate = 500},
        recipes = {{
            input = "minecraft:iron_ore",
            output = "minecraft:iron_ingot",
            output_count = 2,
            ticks = 60,
            eu_per_tick = 24
        }}
    })
    Lumen.machine.register_recipes(____exports.IDS.smelter, {{
        input = "minecraft:raw_gold",
        output = "minecraft:gold_ingot",
        output_count = 2,
        ticks = 60,
        eu_per_tick = 24
    }})
    Lumen.layout.declare({
        block_id = ____exports.IDS.smelter,
        title = "Electric Prism Smelter",
        width = 176,
        height = 166,
        inventory_y = 84,
        slots = {{slot = 0, x = 56, y = 35}, {slot = 1, x = 116, y = 35}},
        bars = {{
            id = "eu_bar",
            kind = "vertical",
            x = 152,
            y = 16,
            w = 12,
            h = 52,
            value_slot = 0,
            max_slot = 1,
            bg_color = 4280163870,
            fg_color = 4281589094,
            tooltip = "Energy"
        }, {
            id = "progress_bar",
            kind = "horizontal",
            x = 80,
            y = 39,
            w = 28,
            h = 8,
            value_slot = 2,
            max_value = 60,
            bg_color = 4281019179,
            fg_color = 4282690303,
            tooltip = "Progress"
        }},
        buttons = {{
            id = 1,
            x = 12,
            y = 34,
            w = 34,
            h = 18,
            label = "Boost",
            tooltip = "Toggle showcase overdrive"
        }}
    })
    Lumen.recipes.add_shaped({
        id = "lumen_showcase:wrench_recipe",
        pattern = {" I ", " BI", "B  "},
        key = {I = "minecraft:iron_ingot", B = "minecraft:blaze_rod"},
        result = ____exports.IDS.wrench,
        count = 1
    })
    Lumen.recipes.add_shapeless({id = "lumen_showcase:crystal_recipe", ingredients = {"minecraft:amethyst_shard", "minecraft:redstone"}, result = ____exports.IDS.crystal, count = 2})
    Lumen.recipes.add_smelting({
        id = "lumen_showcase:prism_smelt",
        ingredient = ____exports.IDS.block,
        result = ____exports.IDS.lamp,
        experience = 0.5,
        cooking_time = 100
    })
    Lumen.tags.add_block("lumen_showcase:eu_cables", ____exports.IDS.cable)
    Lumen.tags.add_block("lumen_showcase:eu_cables", ____exports.IDS.transmitter)
    Lumen.tags.add_block("lumen_showcase:fluid_pipes", ____exports.IDS.pipe)
    Lumen.tags.add_item("lumen_showcase:shards", ____exports.IDS.crystal)
    Lumen.tags.add_fluid("lumen_showcase:steam", ____exports.IDS.steam)
    Lumen.loot.set_block_drop(____exports.IDS.block, ____exports.IDS.crystal, 1, 3)
end
return ____exports
