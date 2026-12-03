// TypeScript Half (Part 2/2): Lifecycle, Events, Storage, Config, Net, Interop & Hybrid Luau Bridge.

import { IDS, registerTechAndGui } from "./tech_gui";

interface ShowcaseMetrics {
  crafted: number;
  boosted: boolean;
  loads: number;
}

class ShowcaseTracker {
  private counters = new Map<string, number>();

  bump(key: string, delta = 1): number {
    const next = (this.counters.get(key) ?? 0) + delta;
    this.counters.set(key, next);
    return next;
  }

  get(key: string): number {
    return this.counters.get(key) ?? 0;
  }
}

const tracker = new ShowcaseTracker();

// 1. Register Tech, Machines, Custom GUI, Recipes, Tags & Loot from TS module
registerTechAndGui();

// 2. Load the companion hand-authored Luau half (Horror, Entities, Fake Players, Audio, Worldgen)
const horrorWorld = require("horror_world") as {
  init_horror_and_world: (this: void, modId: string) => void;
};
horrorWorld.init_horror_and_world("lumen_showcase");

// 3. Persistent KV Storage + Config + JSON + TSTL Stdlib stress test
const prevRaw = Lumen.storage.get("metrics");
let metrics: ShowcaseMetrics = { crafted: 0, boosted: false, loads: 0 };
if (typeof prevRaw === "string") {
  try {
    metrics = JSON.parse(prevRaw) as unknown as ShowcaseMetrics;
  } catch {
    // keep defaults if corrupted
  }
}
metrics.loads += 1;
Lumen.storage.set("metrics", JSON.stringify(metrics));

const cfg = Lumen.config.load();
if (cfg["welcome"] === undefined) {
  Lumen.config.save({ welcome: true, showcase_tier: "v1.0" });
}

// 4. Typed Array/Map/Class/Template checks executed at load time
const tagSummary = ["prism", "signal"]
  .map((name) => `lumen_showcase:${name}`)
  .filter((id) => id.includes("prism"))
  .join(",");

// 5. Event Hooks & Cross-Mod Event Bus
Lumen.events.on("lumen:menu_button", (payload) => {
  const evt = payload as { block?: string; button?: number };
  if (evt && evt.block === IDS.smelter && evt.button === 1) {
    metrics.boosted = !metrics.boosted;
    Lumen.storage.set("metrics", JSON.stringify(metrics));
    console.log("[Showcase TS] Smelter boost:", metrics.boosted ? "ON" : "OFF");
  }
});

Lumen.events.on("lumen:craft_complete", (payload) => {
  const evt = payload as { machine?: string; count?: number };
  if (evt && evt.machine === IDS.smelter) {
    metrics.crafted += evt.count ?? 1;
    tracker.bump("crafted", evt.count ?? 1);
  }
});

Lumen.events.on_item_use_on((ev) => {
  if (ev.item !== IDS.wrench) return;
  const info = Lumen.network.info(ev.x, ev.y, ev.z, "energy", ev.dimension);
  if (info) {
    Lumen.chat.echo(
      `[Showcase Wrench] EU Net #${info.id}: ${info.cables} cables, ${info.producers} gen, ${info.consumers} mach, ${info.transmitters} tx`
    );
    return true;
  }
});

Lumen.events.on_block_break((ev) => {
  if (ev.block === IDS.lamp) {
    Lumen.chat.echo(`[Showcase] Signal Lamp broken at ${ev.x},${ev.y},${ev.z}`);
  }
});

// 6. Client <-> Server Custom Payload Networking (`lumen:script_msg`)
Lumen.net.on_client("lumen_showcase:ping_fx", (payload) => {
  const data = payload as { power?: number };
  Lumen.camera.shake(data.power ?? 0.5, 12);
});

Lumen.net.on_server("lumen_showcase:echo", (player, payload) => {
  Lumen.player.tell(player, `[Showcase Net] Server received: ${JSON.stringify(payload)}`);
});

// 7. Interop Export (verified lazily from Luau commands)
Lumen.interop.export("showcase_api", {
  get_summary: () =>
    JSON.stringify({
      crafted: metrics.crafted,
      boosted: metrics.boosted,
      loads: metrics.loads,
      live_crafts: tracker.get("crafted"),
      tag_sample: tagSummary,
    }),
});

console.log(`[lumen_showcase] TS half ready (loads=${metrics.loads}, tags=${tagSummary})`);
