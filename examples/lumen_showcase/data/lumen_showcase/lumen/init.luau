local ____lualib = require("lualib_bundle")
local __TS__Class = ____lualib.__TS__Class
local Map = ____lualib.Map
local __TS__New = ____lualib.__TS__New
local __TS__StringIncludes = ____lualib.__TS__StringIncludes
local __TS__ArrayMap = ____lualib.__TS__ArrayMap
local __TS__ArrayFilter = ____lualib.__TS__ArrayFilter
local ____exports = {}
local ____tech_gui = require("tech_gui")
local IDS = ____tech_gui.IDS
local registerTechAndGui = ____tech_gui.registerTechAndGui
local ShowcaseTracker = __TS__Class()
ShowcaseTracker.name = "ShowcaseTracker"
function ShowcaseTracker.prototype.____constructor(self)
    self.counters = __TS__New(Map)
end
function ShowcaseTracker.prototype.bump(self, key, delta)
    if delta == nil then
        delta = 1
    end
    local next = (self.counters:get(key) or 0) + delta
    self.counters:set(key, next)
    return next
end
function ShowcaseTracker.prototype.get(self, key)
    return self.counters:get(key) or 0
end
local tracker = __TS__New(ShowcaseTracker)
registerTechAndGui()
local horrorWorld = require("horror_world")
horrorWorld.init_horror_and_world("lumen_showcase")
local prevRaw = Lumen.storage.get("metrics")
local metrics = {crafted = 0, boosted = false, loads = 0}
if type(prevRaw) == "string" then
    do
        pcall(function()
            metrics = JSON.parse(prevRaw)
        end)
    end
end
metrics.loads = metrics.loads + 1
Lumen.storage.set(
    "metrics",
    JSON.stringify(metrics)
)
local cfg = Lumen.config.load()
if cfg.welcome == nil then
    Lumen.config.save({welcome = true, showcase_tier = "v1.0"})
end
local tagSummary = table.concat(
    __TS__ArrayFilter(
        __TS__ArrayMap(
            {"prism", "signal"},
            function(____, name) return "lumen_showcase:" .. name end
        ),
        function(____, id) return __TS__StringIncludes(id, "prism") end
    ),
    ","
)
Lumen.events.on(
    "lumen:menu_button",
    function(payload)
        local evt = payload
        if evt and evt.block == IDS.smelter and evt.button == 1 then
            metrics.boosted = not metrics.boosted
            Lumen.storage.set(
                "metrics",
                JSON.stringify(metrics)
            )
            print("[Showcase TS] Smelter boost:", if metrics.boosted then "ON" else "OFF")
        end
    end
)
Lumen.events.on(
    "lumen:craft_complete",
    function(payload)
        local evt = payload
        if evt and evt.machine == IDS.smelter then
            metrics.crafted = metrics.crafted + (evt.count or 1)
            tracker:bump("crafted", evt.count or 1)
        end
    end
)
Lumen.events.on_item_use_on(function(ev)
    if ev.item ~= IDS.wrench then
        return
    end
    local info = Lumen.network.info(
        ev.x,
        ev.y,
        ev.z,
        "energy",
        ev.dimension
    )
    if info then
        Lumen.chat.echo(((((((((("[Showcase Wrench] EU Net #" .. tostring(info.id)) .. ": ") .. tostring(info.cables)) .. " cables, ") .. tostring(info.producers)) .. " gen, ") .. tostring(info.consumers)) .. " mach, ") .. tostring(info.transmitters)) .. " tx")
        return true
    end
end)
Lumen.events.on_block_break(function(ev)
    if ev.block == IDS.lamp then
        Lumen.chat.echo((((("[Showcase] Signal Lamp broken at " .. tostring(ev.x)) .. ",") .. tostring(ev.y)) .. ",") .. tostring(ev.z))
    end
end)
Lumen.net.on_client(
    "lumen_showcase:ping_fx",
    function(payload)
        local data = payload
        Lumen.camera.shake(data.power or 0.5, 12)
    end
)
Lumen.net.on_server(
    "lumen_showcase:echo",
    function(player, payload)
        Lumen.player.tell(
            player,
            "[Showcase Net] Server received: " .. JSON.stringify(payload)
        )
    end
)
Lumen.interop.export(
    "showcase_api",
    {get_summary = function() return JSON.stringify({
        crafted = metrics.crafted,
        boosted = metrics.boosted,
        loads = metrics.loads,
        live_crafts = tracker:get("crafted"),
        tag_sample = tagSummary
    }) end}
)
print(((("[lumen_showcase] TS half ready (loads=" .. tostring(metrics.loads)) .. ", tags=") .. tagSummary) .. ")")
return ____exports
