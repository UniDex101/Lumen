// TypeScript Half (Part 1/2): Registry, Tech Machines, Custom GUI Layout, Recipes, Tags & Loot.

export const IDS = {
  block: "lumen_showcase:prism_stone",
  lamp: "lumen_showcase:signal_lamp",
  crystal: "lumen_showcase:prism_shard",
  wrench: "lumen_showcase:omni_wrench",
  steam: "lumen_showcase:super_steam",
  generator: "lumen_showcase:coal_gen",
  cable: "lumen_showcase:hv_cable",
  pipe: "lumen_showcase:steam_pipe",
  transmitter: "lumen_showcase:quantum_tx",
  smelter: "lumen_showcase:electric_smelter",
  enchant: "lumen_showcase:prism_touch",
} as const;

export function registerTechAndGui(): void {
  // 1. Custom Fluid (tank-only steam)
  Lumen.registry.register_fluid({
    id: IDS.steam,
    display_name: "Superheated Steam",
    world: false,
    tick_delay: 3,
    bucket: true,
  });

  // 2. Blocks (plain, light-emitting, tinted/multi-layer, chorus conduit) & Items & Enchantment
  Lumen.registry.register_block({
    id: IDS.block,
    display_name: "Prism Stone",
    template: "minecraft:stone",
    hardness: 2.0,
    resistance: 6.0,
    requires_tool: true,
    texture: "minecraft:block/stone",
    tint: "#77ddff",
    tags: ["#lumen:stone", "#minecraft:base_stone_overworld"],
  });

  Lumen.registry.register_block({
    id: IDS.lamp,
    display_name: "Signal Lamp",
    template: "minecraft:glowstone",
    light: 15,
    hardness: 0.8,
  });

  Lumen.registry.register_block({
    id: IDS.generator,
    display_name: "Showcase Coal Generator",
    template: "minecraft:iron_block",
    hardness: 3.5,
    resistance: 6.0,
    requires_tool: true,
  });

  Lumen.registry.register_block({
    id: IDS.cable,
    display_name: "HV Showcase Cable",
    template: "minecraft:chorus_plant",
    hardness: 1.0,
    connects_to: "lumen_showcase:eu_cables",
    thickness: 6,
  });

  Lumen.registry.register_block({
    id: IDS.pipe,
    display_name: "Showcase Fluid Pipe",
    template: "minecraft:chorus_plant",
    hardness: 1.0,
    connects_to: "lumen_showcase:fluid_pipes",
    thickness: 6,
  });

  Lumen.registry.register_block({
    id: IDS.transmitter,
    display_name: "Quantum Wormhole Node",
    template: "minecraft:iron_block",
    hardness: 4.0,
    light: 9,
  });

  Lumen.registry.register_block({
    id: IDS.smelter,
    display_name: "Electric Prism Smelter",
    template: "minecraft:iron_block",
    hardness: 3.5,
    resistance: 6.0,
    requires_tool: true,
  });

  Lumen.registry.register_item({
    id: IDS.crystal,
    display_name: "Prism Shard",
    template: "minecraft:amethyst_shard",
    max_stack: 64,
  });

  Lumen.registry.register_item({
    id: IDS.wrench,
    display_name: "Omni Wrench",
    template: "minecraft:blaze_rod",
    max_stack: 1,
  });

  Lumen.registry.register_enchantment({
    id: IDS.enchant,
    display_name: "Prism Touch",
    max_level: 3,
  });

  // 3. Machines & 3-Medium Isolated Networks
  Lumen.machine.declare({
    id: IDS.generator,
    role: "generator",
    slots: 1,
    inputs: [0],
    energy: {
      capacity: 32000,
      max_eu_in: 0,
      max_eu_out: 256,
      generate_eu_per_tick: 64,
      fuels: {
        "minecraft:coal": { burn_ticks: 1600, eu_per_tick: 64 },
        "minecraft:charcoal": 1600,
      },
    },
  });

  Lumen.machine.declare({
    id: IDS.cable,
    role: "cable",
    energy: { capacity: 0, max_eu_in: 512, max_eu_out: 512 },
  });

  Lumen.machine.declare({
    id: IDS.pipe,
    role: "none",
    fluid_role: "cable",
    fluids: { tanks: [], transfer_rate: 1000 },
  });

  Lumen.machine.declare({
    id: IDS.transmitter,
    role: "transmitter",
    channel: "showcase_grid",
    chunk_load: true,
    energy: { capacity: 64000, max_eu_in: 1024, max_eu_out: 1024 },
  });

  Lumen.machine.declare({
    id: IDS.smelter,
    role: "machine",
    fluid_role: "machine",
    slots: 2,
    inputs: [0],
    outputs: [1],
    energy: { capacity: 16000, max_eu_in: 256, max_eu_out: 0 },
    fluids: { tanks: [8000], transfer_rate: 500 },
    recipes: [
      {
        input: "minecraft:iron_ore",
        output: "minecraft:iron_ingot",
        output_count: 2,
        ticks: 60,
        eu_per_tick: 24,
      },
    ],
  });

  Lumen.machine.register_recipes(IDS.smelter, [
    {
      input: "minecraft:raw_gold",
      output: "minecraft:gold_ingot",
      output_count: 2,
      ticks: 60,
      eu_per_tick: 24,
    },
  ]);

  // 4. Custom GUI Layout (rendered via Sunrise MenuScreenFactory -> lumen:machine_2)
  Lumen.layout.declare({
    block_id: IDS.smelter,
    title: "Electric Prism Smelter",
    width: 176,
    height: 166,
    inventory_y: 84,
    slots: [
      { slot: 0, x: 56, y: 35 },
      { slot: 1, x: 116, y: 35 },
    ],
    bars: [
      {
        id: "eu_bar",
        kind: "vertical",
        x: 152,
        y: 16,
        w: 12,
        h: 52,
        value_slot: 0,
        max_slot: 1,
        bg_color: 0xff1e1e1e,
        fg_color: 0xff33dd66,
        tooltip: "Energy",
      },
      {
        id: "progress_bar",
        kind: "horizontal",
        x: 80,
        y: 39,
        w: 28,
        h: 8,
        value_slot: 2,
        max_value: 60,
        bg_color: 0xff2b2b2b,
        fg_color: 0xff44aaff,
        tooltip: "Progress",
      },
    ],
    buttons: [
      {
        id: 1,
        x: 12,
        y: 34,
        w: 34,
        h: 18,
        label: "Boost",
        tooltip: "Toggle showcase overdrive",
      },
    ],
  });

  // 5. Vanilla Crafting Recipes, Tags & Loot
  Lumen.recipes.add_shaped({
    id: "lumen_showcase:wrench_recipe",
    pattern: [" I ", " BI", "B  "],
    key: { I: "minecraft:iron_ingot", B: "minecraft:blaze_rod" },
    result: IDS.wrench,
    count: 1,
  });
  Lumen.recipes.add_shapeless({
    id: "lumen_showcase:crystal_recipe",
    ingredients: ["minecraft:amethyst_shard", "minecraft:redstone"],
    result: IDS.crystal,
    count: 2,
  });
  Lumen.recipes.add_smelting({
    id: "lumen_showcase:prism_smelt",
    ingredient: IDS.block,
    result: IDS.lamp,
    experience: 0.5,
    cooking_time: 100,
  });

  Lumen.tags.add_block("lumen_showcase:eu_cables", IDS.cable);
  Lumen.tags.add_block("lumen_showcase:eu_cables", IDS.transmitter);
  Lumen.tags.add_block("lumen_showcase:fluid_pipes", IDS.pipe);
  Lumen.tags.add_item("lumen_showcase:shards", IDS.crystal);
  Lumen.tags.add_fluid("lumen_showcase:steam", IDS.steam);
  Lumen.loot.set_block_drop(IDS.block, IDS.crystal, 1, 3);
}
