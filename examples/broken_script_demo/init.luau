-- Broken Script / Dweller Tier 2 Horror Demo (Luau)
-- Showcases:
-- - Custom 3-block-tall Dweller entity with glowing eyes & Weeping-Angel AI
-- - Carpet-style Fake Player ("Null") with real physics, freeze_on_sight, chat & block building
-- - VHS scanlines, glitch static bars, crimson fog, camera shake & boss bar
-- - Procedural heartbeat/drone horror synth & vanilla music muting
-- - Styled obfuscated (§k) ARG chat & custom `/null` slash command

local DWELLER_ID = "lumen:broken_script_demo/void_dweller"

-- 1. Register a custom 3-block-tall elongated Dweller entity with glowing red eyes
Lumen.registry.register_entity({
    id = DWELLER_ID,
    display_name = "Void Dweller",
    preset = "tall_dweller",
    texture = "minecraft:block/black_concrete",
    tint = 0x101012,
    eye_color = 0xff1122,
    ai = "freeze_on_sight",
    speed = 0.3,
    damage = 8.0,
})

-- 2. Register custom `/null` command to trigger a live Broken Script encounter!
local activeNullId: number? = nil

Lumen.commands.register("null", function(playerName: string, args: { string })
    local sub = string.lower(args[1] or "spawn")
    if sub == "clear" or sub == "stop" then
        if activeNullId ~= nil then
            Lumen.fake_player.despawn(activeNullId, { announce_leave = true, poof = true })
            activeNullId = nil
        end
        Lumen.atmosphere.reset_fog()
        Lumen.hud.clear()
        Lumen.audio.stop_all()
        Lumen.audio.mute_music(false)
        Lumen.boss_bar.remove("broken_script:presence")
        return
    end

    local p = Lumen.player.get_pos(playerName)
    if not p then
        return
    end

    -- Silence vanilla music & start sub-bass horror drone + heartbeat
    Lumen.audio.mute_music(true)
    Lumen.audio.play_synth({ kind = "drone", frequency = 44, looping = true, volume = 0.45 })
    Lumen.audio.play_synth({ kind = "heartbeat", bpm = 105, duration_ms = 8000, volume = 0.7 })

    -- Thick pitch-black horror fog + camera shake + VHS scanlines + glitch flash
    Lumen.atmosphere.set_fog({ r = 0.03, g = 0.0, b = 0.02, start = 2, ["end"] = 18, sky_end = 16 })
    Lumen.camera.shake(4.5, 30, { roll = 2.0 })
    Lumen.hud.set_overlay("vhs", { kind = "scanlines", spacing = 3, alpha = 0.28, jitter = true })
    Lumen.hud.set_overlay("vignette", { kind = "vignette", color = 0x220000, thickness = 0.25, alpha = 0.85 })
    Lumen.hud.set_overlay("glitch_burst", { kind = "glitch", intensity = 0.8, bars = 18, ttl_ticks = 25 })

    -- Create dark-fog boss bar
    Lumen.boss_bar.create("broken_script:presence", "§k000§r  NULL  §k000", {
        color = "red",
        value = 100,
        max = 100,
        darken_screen = true,
        create_world_fog = true,
    })

    -- Spawn Carpet-style Fake Player "Null" 18 blocks away, stalking & freezing on sight!
    activeNullId = Lumen.fake_player.spawn({
        name = "Null",
        x = p.x + 18,
        y = p.y,
        z = p.z + 18,
        dim = p.dimension,
        announce_join = true,
        show_in_tab = true,
    })
    if activeNullId ~= nil then
        Lumen.fake_player.set_behavior(activeNullId, "freeze_on_sight", {
            target = playerName,
            sprint = true,
            fov_cos = 0.78,
        })
        Lumen.fake_player.chat(activeNullId, "why did you turn around?", {
            color = "dark_red",
            italic = true,
        })
    end

    -- Send creepy obfuscated ARG text
    Lumen.chat.broadcast_styled({
        { text = "[ERR] ", color = "dark_red", bold = true },
        { text = "ENTITY_0 ", color = "red", obfuscated = true },
        { text = "is watching you.", color = "gray", italic = true },
    })
end)

return "broken_script_demo ready"
