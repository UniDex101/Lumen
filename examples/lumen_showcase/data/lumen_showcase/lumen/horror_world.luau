-- Luau Half (Horror, Custom Entities, Fake Players, Audio, HUD, Fog, Worldgen, Coroutines & Commands)
-- Required directly from TypeScript (`ts/init.ts`) and preserved untouched across `lumen transpile`!

local M = {}

local active_null_id: number? = nil

local function clear_horror_effects()
    if active_null_id ~= nil then
        Lumen.fake_player.despawn(active_null_id, { announce_leave = true, poof = true })
        active_null_id = nil
    end
    Lumen.atmosphere.reset_fog()
    Lumen.camera.stop_shake()
    Lumen.hud.clear()
    Lumen.audio.stop_all()
    Lumen.audio.mute_music(false)
    Lumen.boss_bar.remove("lumen_showcase:presence")
end

function M.init_horror_and_world(mod_id: string)
    -- 1. Custom 3-block-tall Dweller entity with glowing eyes & Weeping-Angel AI
    Lumen.registry.register_entity({
        id = mod_id .. ":void_watcher",
        display_name = "Void Watcher",
        preset = "tall_dweller",
        texture = "minecraft:block/black_concrete",
        tint = 0x101018,
        eye_color = 0x22eeff,
        ai = "freeze_on_sight",
        speed = 0.28,
        damage = 6.0,
    })

    -- 2. Worldgen: Multi-layer `#stone` ore, custom Biome + Region, & Backrooms Dimension
    Lumen.worldgen.add_ore({
        id = mod_id .. ":prism_ore",
        display_name = "Prism Ore",
        overlay_texture = "minecraft:block/diamond_ore",
        overlay_tint = "#44eeff",
        target_tag = "#stone",
        vein_size = 7,
        veins_per_chunk = 8,
        min_y = -32,
        max_y = 64,
        distribution = "triangle",
        drop_item = mod_id .. ":prism_shard",
    })

    Lumen.worldgen.add_biome({
        id = mod_id .. ":prism_hollow",
        temperature = 0.35,
        downfall = 0.2,
        has_precipitation = false,
        sky_color = "#0d1322",
        fog_color = "#0a101d",
        water_color = "#1f4d66",
        water_fog_color = "#081420",
        grass_color = "#32666b",
        ambient_particle = { particle = "minecraft:ash", probability = 0.01 },
        mood_sound = "minecraft:ambient.cave",
        region = {
            dimension = "minecraft:overworld",
            weight = 1,
            temperature = { -0.5, 0.0 },
            humidity = { -0.4, 0.2 },
        },
    })

    Lumen.worldgen.register_dimension({
        id = mod_id .. ":prism_backrooms",
        preset = "backrooms",
        has_skylight = false,
        has_ceiling = true,
        ambient_light = 0.14,
        skybox = "none",
        day_cycle = "none",
        fog_color = "#161c24",
        floor_block = "minecraft:yellow_wool",
        wall_block = "minecraft:stripped_birch_wood",
        ceiling_block = "minecraft:smooth_stone",
        light_block = "minecraft:ochre_froglight",
        floor_y = 64,
        room_height = 4,
    })

    -- 3. Player join welcome + Event Bus listener
    Lumen.events.on_player_join(function(ev)
        Lumen.player.action_bar(ev.player, "Prism Showcase active — run /showcase help", {
            color = "#55eeff",
            bold = true,
        })
    end)

    Lumen.events.on("lumen_showcase:bus_ping", function(payload)
        print("[Showcase Luau] Bus received:", JSON.stringify(payload))
    end)

    -- 4. Master interactive `/showcase` slash command exercising Tier 1, 2 & 3 runtime APIs
    Lumen.commands.register("showcase", function(player: string, args: { string })
        local sub = string.lower(args[1] or "status")

        if sub == "help" then
            Lumen.player.tell(player, "Subcommands: /showcase status | horror | world | spawn | async | clear")
            return
        end

        if sub == "clear" or sub == "stop" then
            clear_horror_effects()
            Lumen.player.tell(player, "[Showcase] Cleared horror effects & fake players.")
            return
        end

        local p = Lumen.player.get_pos(player)
        if not p then
            return
        end

        if sub == "horror" then
            Lumen.audio.mute_music(true)
            Lumen.audio.play_synth({ kind = "drone", frequency = 48, looping = true, volume = 0.4 })
            Lumen.audio.play_synth({ kind = "heartbeat", bpm = 100, duration_ms = 6000, volume = 0.65 })
            Lumen.atmosphere.set_fog({ r = 0.02, g = 0.03, b = 0.07, start = 3, ["end"] = 20, sky_end = 18 })
            Lumen.camera.shake(1.5, 25, { roll = 1.5 })
            Lumen.hud.set_overlay("sc_scan", { kind = "scanlines", spacing = 3, alpha = 0.25, jitter = true })
            Lumen.hud.set_overlay("sc_vig", { kind = "vignette", color = 0x0a1a2e, thickness = 0.22, alpha = 0.8 })
            Lumen.boss_bar.create("lumen_showcase:presence", "§k000§r  VOID WATCHER  §k000", {
                color = "blue",
                value = 100,
                max = 100,
                darken_screen = true,
                create_world_fog = true,
            })

            active_null_id = Lumen.fake_player.spawn({
                name = "PrismNull",
                x = p.x + 14,
                y = p.y,
                z = p.z + 14,
                dim = p.dimension,
                announce_join = true,
                show_in_tab = true,
            })
            if active_null_id ~= nil then
                Lumen.fake_player.set_behavior(active_null_id, "freeze_on_sight", {
                    target = player,
                    sprint = true,
                    fov_cos = 0.78,
                })
                Lumen.fake_player.chat(active_null_id, "the prism is watching.", {
                    color = "aqua",
                    italic = true,
                })
            end

            Lumen.chat.broadcast_styled({
                { text = "[SHOWCASE] ", color = "#55eeff", bold = true },
                { text = "ANOMALY ", color = "red", obfuscated = true },
                { text = "entered the grid.", color = "gray", italic = true },
            })
            return
        end

        if sub == "world" then
            local bx = math.floor(p.x) + 3
            local by = math.floor(p.y)
            local bz = math.floor(p.z)
            Lumen.world.spawn_particles("minecraft:end_rod", bx + 0.5, by + 1.5, bz + 0.5, { count = 24, speed = 0.08 })
            Lumen.worldgen.place_schematic({
                x = bx,
                y = by,
                z = bz,
                dim = p.dimension,
                palette = {
                    P = mod_id .. ":prism_stone",
                    L = mod_id .. ":signal_lamp",
                },
                layers = {
                    { "PPP", "PLP", "PPP" },
                    { "P P", "   ", "P P" },
                },
            })
            Lumen.redstone.set_signal(bx + 1, by, bz + 1, 15, p.dimension)
            Lumen.player.tell(player, "[Showcase] Placed mini prism shrine at " .. bx .. "," .. by .. "," .. bz)
            return
        end

        if sub == "spawn" then
            local eid = Lumen.entity.summon(mod_id .. ":void_watcher", p.x + 4, p.y, p.z + 4, p.dimension)
            if eid then
                Lumen.entity.set_name(eid, "Void Watcher", true)
            end
            local nearby = Lumen.entity.find_nearby(p.x, p.y, p.z, 12, nil, p.dimension)
            Lumen.player.tell(player, "[Showcase] Spawned Void Watcher (nearby entities=" .. #nearby .. ")")
            return
        end

        if sub == "async" then
            Lumen.events.emit("lumen_showcase:bus_ping", { who = player })
            Lumen.net.send_to_client(player, "lumen_showcase:ping_fx", { power = 0.6 })
            Lumen.spawn(function()
                Lumen.player.tell(player, "[Showcase] Coroutine step 1/2...")
                Lumen.sleep(20)
                Lumen.player.tell(player, "[Showcase] Coroutine step 2/2 done!")
            end)
            return
        end

        -- Default: `status` (tests Security, Light, Time, Raycast, Channels, Interop & Inventory)
        local api = Lumen.interop.import(mod_id, "showcase_api")
        local summary = if api then api.get_summary() else "unavailable"
        local fp = Lumen.security.fingerprint(mod_id) or "dev"
        local time_info = Lumen.world.get_time(p.dimension)
        local ray = Lumen.world.raycast(p.x, p.y + 1.6, p.z, p.x, p.y - 4.0, p.z, p.dimension)
        local inv = Lumen.player.get_inventory(player)
        Lumen.player.tell(
            player,
            string.format(
                "[Showcase] sp=%s night=%s hit=%s inv_slots=%d fp=%s api=%s",
                tostring(Lumen.is_singleplayer()),
                tostring(time_info and time_info.is_night or false),
                tostring(ray and ray.hit or false),
                #inv,
                string.sub(fp, 1, 12),
                tostring(summary)
            )
        )
    end)

    print("[lumen_showcase] Luau half ready (void_watcher, prism_ore, prism_hollow, prism_backrooms, /showcase)")
end

return M
