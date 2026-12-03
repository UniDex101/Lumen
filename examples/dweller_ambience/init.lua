-- Minimal atmospheric horror / dweller foundation example.
-- Monitors player light level at night/underground, plays eerie directional
-- sounds behind the player, subtly tightens FOV in deep darkness, and emits
-- a custom cross-mod event ("dweller:stalk_trigger") other mods can listen to.

print("Dweller Ambience loading...")

local tick_counter = 0

Lumen.events.on_tick(function(_dt)
    tick_counter = tick_counter + 1
    -- Check once per second (20 ticks)
    if tick_counter % 20 ~= 0 then
        return
    end

    local players = Lumen.player.get_all()
    if #players == 0 then
        return
    end

    local p = players[1]
    local bx = math.floor(p.x)
    local by = math.floor(p.y)
    local bz = math.floor(p.z)

    local light = Lumen.world.get_light(bx, by, bz, p.dimension)
    local time = Lumen.world.get_time(p.dimension)
    if not light or not time then
        return
    end

    local in_darkness = light.block <= 2 and (not light.can_see_sky or time.is_night)
    if in_darkness then
        -- Subtle dread tunnel-vision effect
        Lumen.camera.set_fov(0.94)

        -- Every ~15 seconds in darkness, play a quiet cave sound behind the player
        if tick_counter % 300 == 0 then
            local yaw_rad = math.rad(p.yaw)
            local behind_x = p.x + math.sin(yaw_rad) * 6.0
            local behind_z = p.z - math.cos(yaw_rad) * 6.0
            Lumen.world.play_sound("minecraft:ambient.cave", behind_x, p.y, behind_z, 0.7, 0.6, "ambient", p.dimension)
            Lumen.events.emit("dweller:stalk_trigger", {
                player = p.name,
                x = behind_x,
                y = p.y,
                z = behind_z,
                dimension = p.dimension,
            })
        end
    else
        Lumen.camera.reset_fov()
    end
end)

print("Dweller Ambience active.")
