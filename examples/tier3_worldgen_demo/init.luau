-- Tier 3 Demo (Luau): Multi-Layer Ores, Cross-Mod #stone Inheritance, Backrooms Dimension & Multiplayer Net!

-- 1. Register a custom red (#ff0000) stone block using vanilla `minecraft:block/stone` tinted red,
--    tagged `#stone` so any resource-pack-compatible ore targeting `#stone` automatically spawns on it!
Lumen.registry.register_block({
    id = "lumen:tier3_worldgen_demo/crimson_stone",
    display_name = "Crimson Stone",
    template = "minecraft:stone",
    hardness = 1.5,
    resistance = 6.0,
    requires_tool = true,
    texture = "minecraft:block/stone",
    tint = "#ff0000",
    tags = { "#lumen:stone", "#minecraft:base_stone_overworld" },
})

-- 2. Register a standalone 2-layer cutout block (vanilla deepslate base + cyan-tinted overlay)
Lumen.registry.register_block({
    id = "lumen:tier3_worldgen_demo/aether_deepslate",
    display_name = "Aether Deepslate",
    template = "minecraft:deepslate",
    hardness = 4.5,
    requires_tool = true,
    base_texture = "minecraft:block/deepslate",
    overlay_texture = "lumen:block/tier3_worldgen_demo/cooc_ore",
    overlay_tint = "#44ddff",
})

-- 3. Register a dynamic multi-layer `#stone` ore!
--    Automatically adapts to any user resource pack's stone/deepslate/granite/diorite/andesite/tuff
--    AND automatically creates a red-tinted variant on `crimson_stone` (and any other mod's `#stone` block)!
Lumen.worldgen.add_ore({
    id = "lumen:tier3_worldgen_demo/cooc_ore",
    display_name = "Cooc Ore",
    overlay_texture = "lumen:block/tier3_worldgen_demo/cooc_ore",
    overlay_tint = "#00ffaa",
    target_tag = "#stone",
    vein_size = 8,
    veins_per_chunk = 10,
    min_y = -48,
    max_y = 64,
    distribution = "triangle",
    drop_item = "minecraft:emerald",
})

-- 4. Register a custom horror biome + Overworld BiomeRegion
Lumen.worldgen.add_biome({
    id = "lumen:tier3_worldgen_demo/ashen_void",
    temperature = 0.2,
    downfall = 0.0,
    has_precipitation = false,
    sky_color = "#0b0b12",
    fog_color = "#08080e",
    water_color = "#1a1a28",
    water_fog_color = "#04040a",
    grass_color = "#2c332e",
    ambient_particle = { particle = "minecraft:ash", probability = 0.015 },
    mood_sound = "minecraft:ambient.cave",
    region = {
        dimension = "minecraft:overworld",
        weight = 2,
        temperature = { -0.4, 0.2 },
        humidity = { -0.5, 0.2 },
    },
})

-- 5. Register a built-in procedural Backrooms liminal horror dimension!
Lumen.worldgen.register_dimension({
    id = "lumen:tier3_worldgen_demo/backrooms",
    preset = "backrooms",
    has_skylight = false,
    has_ceiling = true,
    ambient_light = 0.12,
    skybox = "none",
    day_cycle = "none",
    fog_color = "#1c1a10",
    floor_block = "minecraft:yellow_wool",
    wall_block = "minecraft:stripped_birch_wood",
    ceiling_block = "minecraft:smooth_stone",
    light_block = "minecraft:ochre_froglight",
    floor_y = 64,
    room_height = 4,
})

-- 6. Client <-> Server custom networking (`lumen:script_msg`)
Lumen.net.on_client("tier3:stinger", function(payload: { intensity: number? })
    local power = payload.intensity or 0.6
    Lumen.camera.shake(power, 15)
end)

Lumen.net.on_server("tier3:ping", function(player: string, payload: any)
    Lumen.player.tell(player, "[Tier3 Net] Server received ping: " .. tostring(payload))
end)

-- 7. Slash command to test network broadcast & print this mod's SHA-256 fingerprint
Lumen.commands.register("tier3demo", function(player: string)
    local fp = Lumen.security.fingerprint()
    Lumen.player.tell(player, "[Tier3] Mod SHA-256: " .. (fp or "unknown"))
    Lumen.net.send_to_client(player, "tier3:stinger", { intensity = 0.7 })
end)

return "tier3_worldgen_demo ready"
