/** @noSelfInFile */
/**
 * Official TypeScript type definitions for Project Lumen (Sunrise).
 *
 * Place `lumen.d.ts` in your TypeScript project (or reference it from `tsconfig.json`)
 * for full static type-checking (`tsc --noEmit`) and IDE / AI autocomplete.
 *
 * Lumen runs 100% sandboxed Luau (`.luau` / `.lua`) in-game (raw `.ts` / `.js` files
 * are rejected at runtime for kid-safety & sandbox simplicity). Transpile your `.ts`
 * source to `.luau` offline with the Lumen SDK CLI before packaging into a `.smod`.
 */

interface BlockPos {
  x: number;
  y: number;
  z: number;
}

interface PlayerInfo {
  name: string;
  uuid: string;
  x: number;
  y: number;
  z: number;
  yaw: number;
  pitch: number;
  dimension: string;
}

interface EntityPos {
  x: number;
  y: number;
  z: number;
  yaw: number;
  pitch: number;
}

interface WorldTime {
  game_time: number;
  day_time: number;
  time_of_day: number;
  is_night: boolean;
}

interface WorldLight {
  block: number;
  sky: number;
  can_see_sky: boolean;
}

type SoundSource =
  | "master"
  | "music"
  | "records"
  | "weather"
  | "blocks"
  | "hostile"
  | "neutral"
  | "players"
  | "ambient";

type Face = "north" | "south" | "east" | "west" | "up" | "down";
type SideMode = "none" | "input" | "output" | "both";
type TransportMedium = "energy" | "fluid" | "item";
type ChannelMode = "send" | "receive" | "both";
type MachineRole =
  | "none"
  | "generator"
  | "cable"
  | "battery"
  | "consumer"
  | "machine"
  | "transmitter";

interface BlockTextureLayerSpec {
  /** Texture ref (e.g. `"minecraft:block/stone"`, `"minecraft:stone"`, `"lumen:block/my_mod/cooc_ore"`, or shorthand `"cooc_ore"`). */
  texture: string;
  /** Optional constant 24-bit RGB tint (`0xFF0000` or `"#ff0000"`). */
  tint?: number | string;
  /** Optional vanilla biome/state tint source (`"grass"`, `"foliage"`, `"dry_foliage"`, `"water"`, `"redstone"`). */
  tint_source?: "grass" | "grass_block" | "foliage" | "dry_foliage" | "water" | "redstone" | "stem";
}

interface BlockSpec {
  id: string;
  template?: string;
  hardness?: number;
  resistance?: number;
  display_name?: string;
  name?: string;
  light?: number;
  requires_tool?: boolean;
  occludes?: boolean;
  replaceable?: boolean;
  sounds?: string;
  connects_to?: string;
  thickness?: number;
  item?: boolean;
  /** Multi-layer texture stack (layer 0 = base, layer 1+ = cutout overlays with independent tints). */
  layers?: Array<string | BlockTextureLayerSpec>;
  /** Shorthand single texture reference (e.g. `"minecraft:block/stone"`). */
  texture?: string;
  /** Shorthand 2-layer base texture (e.g. `"minecraft:block/stone"` — adapts to any user resource pack!). */
  base_texture?: string;
  /** Shorthand 2-layer cutout overlay texture (e.g. `"lumen:block/my_mod/cooc_ore"`). */
  overlay_texture?: string;
  base_tint?: number | string;
  overlay_tint?: number | string;
  /** Constant 24-bit RGB tint (`0xFF0000` or `"#ff0000"`). */
  tint?: number | string;
  tint_source?: "grass" | "grass_block" | "foliage" | "dry_foliage" | "water" | "redstone" | "stem";
  /** Model render type (`"cutout"`, `"translucent"`, `"solid"`). Auto-defaults to `"minecraft:cutout"` for multi-layer blocks. */
  render_type?: string;
  /** Optional block tags to immediately add this block to (e.g. `["#stone", "#minecraft:base_stone_overworld"]`). */
  tags?: string[];
}

interface ItemSpec {
  id: string;
  template?: string;
  max_stack?: number;
  display_name?: string;
  name?: string;
}

interface EnchantmentSpec {
  id: string;
  max_level?: number;
  display_name?: string;
  name?: string;
}

interface FluidDeclSpec {
  id: string;
  display_name?: string;
  name?: string;
  /** true = placeable world fluid; false (default) = tank-only industrial fluid (steam, gas, acid). */
  world?: boolean;
  bucket?: boolean;
  tick_delay?: number;
  drop_off?: number;
  slope_find_distance?: number;
  source_conversion?: boolean;
}

interface FuelSpec {
  burn_ticks: number;
  /** Energy Unit per tick (EU/t) produced while burning. */
  eu_per_tick?: number;
  /** Alias for `eu_per_tick`. */
  energy_per_tick?: number;
}

interface EnergySpec {
  capacity: number;
  max_io?: number;
  max_eu_in?: number;
  max_eu_out?: number;
  max_insert?: number;
  max_extract?: number;
  /** Passive EU/t generation (e.g. solar / geothermal). */
  generate_eu_per_tick?: number;
  /** Alias for `generate_eu_per_tick`. */
  generate_per_tick?: number;
  fuels?: Record<string, FuelSpec | number>;
}

interface FluidSpec {
  tanks: number[];
  /** Max mB/t for fluid pipes, tanks, or fluid transmitters. */
  transfer_rate?: number;
}

interface RecipeSpec {
  input: string;
  input_count?: number;
  output: string;
  output_count?: number;
  ticks?: number;
  /** EU consumed per tick. */
  eu_per_tick?: number;
  /** Alias for `eu_per_tick`. */
  energy_per_tick?: number;
  input_slot?: number;
  output_slot?: number;
}

interface MachineSpec {
  id: string;
  slots?: number;
  display_name?: string;
  name?: string;
  /** Energy (EU) network role. */
  role?: MachineRole;
  /** Fluid (mB) network role (strictly isolated from Energy & Item pipes). */
  fluid_role?: MachineRole;
  /** Item conduit network role (strictly isolated from Energy & Fluid pipes). */
  item_role?: MachineRole;
  /** Max items/tick for item conduits or transmitters. */
  item_rate?: number;
  /** Default visible wireless wormhole channel name (for GregTech-style transmitters). */
  channel?: string;
  /** Auto chunk-load this wireless transmitter across thousands of chunks. */
  chunk_load?: boolean;
  inputs?: number[];
  outputs?: number[];
  energy?: EnergySpec;
  fluids?: FluidSpec;
  recipes?: RecipeSpec[];
}

interface LayoutSlotSpec {
  slot: number;
  x: number;
  y: number;
}

interface LayoutBarSpec {
  id: string;
  kind?: "horizontal" | "vertical";
  x: number;
  y: number;
  w: number;
  h: number;
  /** Data slot index for current value (default: 0 = energy, 2 = progress, 3 = burn_time). */
  value_slot?: number;
  /** Data slot index for max value (default: 1 = capacity) or static max value. */
  max_slot?: number;
  max_value?: number;
  /** ARGB hex or integer background color (e.g. 0xFF222222). */
  bg_color?: number;
  /** ARGB hex or integer foreground fill color (e.g. 0xFF33DD66). */
  fg_color?: number;
  background?: string;
  foreground?: string;
  overlay?: string;
  /** Tooltip label prefix (e.g. "Energy" -> "Energy: 4200 / 10000"). */
  tooltip?: string;
}

interface LayoutButtonSpec {
  id: number;
  x: number;
  y: number;
  w: number;
  h: number;
  label?: string;
  tooltip?: string;
  bg_color?: number;
  hover_color?: number;
}

interface MenuLayoutSpec {
  /** Machine block ID this layout applies to (e.g. "lumen:power_demo/crusher"). */
  block_id: string;
  title?: string;
  width?: number;
  height?: number;
  inventory_y?: number;
  background?: string;
  slots?: LayoutSlotSpec[];
  bars?: LayoutBarSpec[];
  buttons?: LayoutButtonSpec[];
}

interface EnergyNetworkInfo {
  id: number;
  cables: number;
  producers: number;
  buffers: number;
  consumers: number;
  transmitters: number;
  wireless_channels?: string[];
}

interface BlockBreakEvent {
  x: number;
  y: number;
  z: number;
  block: string;
  dimension: string;
  cancelled: boolean;
  cancel(): void;
}

interface BlockChangedEvent {
  x: number;
  y: number;
  z: number;
  old_block: string;
  new_block: string;
  block: string;
  dimension: string;
}

interface InteractEvent {
  x: number;
  y: number;
  z: number;
  block: string;
  player: string;
  hand: "main" | "off";
  face: Face;
  dimension: string;
  cancelled: boolean;
  cancel(): void;
}

interface ChatEvent {
  sender: string;
  username: string;
  message: string;
  cancelled: boolean;
  cancel(): void;
}

interface PlayerJoinEvent {
  name: string;
  uuid: string;
}

interface MenuButtonEvent {
  block: string;
  x: number;
  y: number;
  z: number;
  button: number;
}

interface ItemUseEvent {
  item: string;
  player: string;
  hand: "main" | "off";
  cancelled: boolean;
  cancel(): void;
}

interface ItemUseOnEvent {
  item: string;
  x: number;
  y: number;
  z: number;
  face: Face;
  player: string;
  hand: "main" | "off";
  dimension?: string;
  cancelled: boolean;
  cancel(): void;
}

interface TankState {
  fluid: string | null;
  amount: number;
  capacity: number;
}

interface VisibleChannelInfo {
  medium: TransportMedium;
  channel: string;
  endpoints: Array<{
    dim: string;
    x: number;
    y: number;
    z: number;
    mode: ChannelMode;
    chunk_loaded: boolean;
  }>;
}

interface ShapedRecipeSpec {
  id: string;
  pattern: string[];
  key: Record<string, string>;
  result: string;
  count?: number;
}

interface ShapelessRecipeSpec {
  id: string;
  ingredients: string[];
  result: string;
  count?: number;
}

interface SmeltingRecipeSpec {
  id: string;
  ingredient: string;
  result: string;
  experience?: number;
  cooking_time?: number;
}

type JsonValue =
  | null
  | boolean
  | number
  | string
  | JsonValue[]
  | { [key: string]: JsonValue };

interface RichTextStyle {
  color?: string;
  bold?: boolean;
  italic?: boolean;
  underlined?: boolean;
  strikethrough?: boolean;
  obfuscated?: boolean;
}

interface SightCheckResult {
  looking: boolean;
  occluded: boolean;
  dot: number;
  distance: number;
}

interface BossBarOptions {
  title?: string;
  value?: number;
  max?: number;
  color?: "pink" | "blue" | "red" | "green" | "yellow" | "purple" | "white";
  overlay?: "progress" | "notched_6" | "notched_10" | "notched_12" | "notched_20";
  darken_screen?: boolean;
  play_music?: boolean;
  create_world_fog?: boolean;
  visible?: boolean;
  add_all?: boolean;
}

interface HudOverlaySpec {
  kind: "rect" | "gradient" | "text" | "sprite" | "vignette" | "scanlines" | "glitch" | "flash";
  z_order?: number;
  ttl_ticks?: number;
  normalized?: boolean;
  x?: number;
  y?: number;
  w?: number;
  h?: number;
  color?: number | string;
  top_color?: number | string;
  bottom_color?: number | string;
  text?: string;
  scale?: number;
  shadow?: boolean;
  centered?: boolean;
  sprite?: string;
  src_x?: number;
  src_y?: number;
  src_w?: number;
  src_h?: number;
  tint?: number | string;
  thickness?: number;
  alpha?: number;
  spacing?: number;
  jitter?: boolean;
  intensity?: number;
  bars?: number;
  duration_ticks?: number;
}

interface CustomEntitySpec {
  id: string;
  display_name?: string;
  preset?: "humanoid" | "tall_dweller";
  texture?: string;
  tint?: number | string;
  eye_color?: number | string;
  width?: number;
  height?: number;
  pickable?: boolean;
  summonable?: boolean;
  save?: boolean;
  tracking_chunks?: number;
  scale?: number;
  ai?: "idle" | "stalk" | "freeze_on_sight" | "chase";
  speed?: number;
  damage?: number;
  cubes?: Array<{
    from: [number, number, number];
    to: [number, number, number];
    pivot?: [number, number, number];
    texture?: string;
    tint?: number | string;
    part?: "body" | "head" | "left_arm" | "right_arm" | "left_leg" | "right_leg" | "glow";
    emissive?: boolean;
  }>;
}

interface FakePlayerSnapshot {
  id: number;
  name: string;
  uuid: string;
  dim: string;
  x: number;
  y: number;
  z: number;
  yaw: number;
  pitch: number;
  health: number;
  on_ground: boolean;
  sprinting: boolean;
  sneaking: boolean;
  is_watched: boolean;
  behavior: string;
}

/** @noSelf */
interface LumenChatAPI {
  echo(message: string): void;
  send(message: string): void;
  send_styled(text: string, style?: RichTextStyle, player?: string): boolean;
  broadcast_styled(parts: Array<RichTextStyle & { text: string }>, player?: string): boolean;
}

/** @noSelf */
interface LumenEventsAPI {
  on_tick(callback: (dt: number) => void): void;
  on_block_break(callback: (event: BlockBreakEvent) => boolean | void): void;
  on_block_changed(callback: (event: BlockChangedEvent) => void): void;
  on_block_place(callback: (event: BlockChangedEvent) => void): void;
  on_interact(callback: (event: InteractEvent) => boolean | void): void;
  on_right_click(callback: (event: InteractEvent) => boolean | void): void;
  on_chat(callback: (event: ChatEvent) => boolean | void): void;
  on_player_join(callback: (event: PlayerJoinEvent) => void): void;
  on_item_use(callback: (event: ItemUseEvent) => boolean | void): void;
  on_item_use_on(callback: (event: ItemUseOnEvent) => boolean | void): void;
  on(event_name: string, callback: (payload: JsonValue) => void): void;
  emit(event_name: string, payload?: JsonValue): void;
}

/**
 * Cross-mod, cross-language API interop (works seamlessly between Lua and TypeScript mods).
 * All arguments and return values are deep-serialized across VM boundaries.
 */
/** @noSelf */
interface LumenInteropAPI {
  /** Export an object of functions under `api_name` (must be declared in `mod.toml` `exports`). */
  export(api_name: string, api: Record<string, (...args: JsonValue[]) => JsonValue | void>): void;
  /** Import a proxy object for another mod's exported API, or `null` if not loaded. */
  import<T = Record<string, (...args: JsonValue[]) => JsonValue>>(
    mod_id: string,
    api_name: string
  ): T | null;
  /** List all currently exported `(mod_id, api_name)` pairs. */
  list_exports(): Array<{ mod_id: string; api: string; methods: string[] }>;
}

/** @noSelf */
interface LumenRegistryAPI {
  register_block(spec: BlockSpec): void;
  register_item(spec: ItemSpec): void;
  register_fluid(spec: FluidDeclSpec): void;
  register_enchantment(spec: EnchantmentSpec): void;
  register_entity(spec: CustomEntitySpec): void;
}

/** @noSelf */
interface LumenFluidAPI {
  get(x: number, y: number, z: number, tank?: number, dim?: string): TankState;
  set(x: number, y: number, z: number, fluid: string | null, amount: number, tank?: number, dim?: string): void;
  insert(x: number, y: number, z: number, fluid: string, amount: number, tank?: number, dim?: string): number;
  extract(x: number, y: number, z: number, amount: number, tank?: number, dim?: string): { fluid: string; amount: number } | null;
}

/** @noSelf */
interface LumenNetworkAPI {
  set_channel(
    x: number,
    y: number,
    z: number,
    medium: TransportMedium,
    channel: string | null,
    mode?: ChannelMode,
    chunk_load?: boolean,
    dim?: string
  ): void;
  list_channels(medium?: TransportMedium): VisibleChannelInfo[];
  info(x: number, y: number, z: number, medium?: TransportMedium, dim?: string): EnergyNetworkInfo | null;
}

/** @noSelf */
interface LumenRecipesAPI {
  add_shaped(spec: ShapedRecipeSpec): void;
  add_shapeless(spec: ShapelessRecipeSpec): void;
  add_smelting(spec: SmeltingRecipeSpec): void;
}

/** @noSelf */
interface LumenTagsAPI {
  add_block(tag_id: string, block_id: string | string[]): void;
  add_item(tag_id: string, item_id: string | string[]): void;
  add_fluid(tag_id: string, fluid_id: string | string[]): void;
}

/** @noSelf */
interface LumenLootAPI {
  set_block_drop(block_id: string, item_id: string, min?: number, max?: number): void;
}

/** @noSelf */
interface LumenStorageAPI {
  get(key: string): JsonValue;
  set(key: string, value: JsonValue): void;
  delete(key: string): boolean;
  keys(): string[];
}

/** @noSelf */
interface LumenRedstoneAPI {
  set_signal(x: number, y: number, z: number, power: number, dim?: string): void;
  get_signal(x: number, y: number, z: number, dim?: string): number;
  set_comparator(x: number, y: number, z: number, power: number, dim?: string): void;
}

/** @noSelf */
interface LumenMachineAPI {
  declare(spec: MachineSpec): void;
  register_recipes(block_id: string, recipes: RecipeSpec[]): void;
  get_slot(x: number, y: number, z: number, slot: number, dim?: string): string | null;
  set_slot(
    x: number,
    y: number,
    z: number,
    slot: number,
    item: string | null,
    count?: number,
    dim?: string
  ): void;
}

/** @noSelf */
interface LumenLayoutAPI {
  declare(spec: MenuLayoutSpec): void;
}

/** @noSelf */
interface LumenEnergyAPI {
  get(x: number, y: number, z: number, dim?: string): number;
  capacity(x: number, y: number, z: number, dim?: string): number;
  set(x: number, y: number, z: number, value: number, dim?: string): void;
  add(x: number, y: number, z: number, delta: number, dim?: string): number;
  network_info(x: number, y: number, z: number, dim?: string): EnergyNetworkInfo | null;
}

/** @noSelf */
interface LumenIoAPI {
  set(x: number, y: number, z: number, face: Face, mode: SideMode): void;
  get(x: number, y: number, z: number, face: Face): SideMode;
}

/** @noSelf */
interface LumenWorldAPI {
  get_block(x: number, y: number, z: number, dim?: string): string | null;
  set_block(x: number, y: number, z: number, state: string, dim?: string): boolean;
  find_blocks(min_pos: BlockPos, max_pos: BlockPos, block_id: string, dim?: string): BlockPos[];
  play_sound(
    sound_id: string,
    x: number,
    y: number,
    z: number,
    volume?: number,
    pitch?: number,
    source?: SoundSource,
    dim?: string
  ): boolean;
  get_time(dim?: string): WorldTime | null;
  set_time(time: number, dim?: string): boolean;
  get_light(x: number, y: number, z: number, dim?: string): WorldLight | null;
  spawn_particles(
    particle: string,
    x: number,
    y: number,
    z: number,
    opts?: { count?: number; dx?: number; dy?: number; dz?: number; speed?: number; scale?: number; r?: number; g?: number; b?: number; dim?: string }
  ): boolean;
  set_weather(mode: "clear" | "rain" | "thunder", duration?: number, dim?: string): boolean;
  set_weather_levels(rain: number, thunder: number, dim?: string): boolean;
  strike_lightning(x: number, y: number, z: number, visual_only?: boolean, dim?: string): boolean;
  explode(
    x: number,
    y: number,
    z: number,
    radius: number,
    opts?: { fire?: boolean; interaction?: "none" | "block" | "mob" | "tnt" | "trigger"; dim?: string }
  ): boolean;
  raycast(
    x1: number,
    y1: number,
    z1: number,
    x2: number,
    y2: number,
    z2: number,
    dim?: string
  ): { hit: boolean; x: number; y: number; z: number; bx: number; by: number; bz: number } | null;
}

/** @noSelf */
interface LumenPlayerAPI {
  count(): number;
  get_all(): PlayerInfo[];
  get_pos(player_name?: string): PlayerInfo | null;
  play_sound(
    player_name: string | null,
    sound_id: string,
    volume?: number,
    pitch?: number,
    source?: SoundSource
  ): boolean;
  tell(player_name: string | null, message: string): boolean;
  select_slot(slot: number): void;
  push(vx: number, vy: number, vz: number): void;
  get_health(player_name?: string): number | null;
  set_health(player_name: string | null, health: number): boolean;
  hurt(player_name: string | null, amount: number, damage_type?: string): boolean;
  teleport(
    player_name: string | null,
    x: number,
    y: number,
    z: number,
    yaw?: number,
    pitch?: number,
    dim?: string
  ): boolean;
  add_effect(
    player_name: string | null,
    effect: string,
    duration: number,
    amplifier?: number,
    visible?: boolean
  ): boolean;
  give_item(player_name: string | null, item: string, count?: number): boolean;
  get_inventory(player_name?: string): Array<{ slot: number; item: string; count: number }>;
  kick(player_name: string | null, reason?: string): boolean;
  action_bar(player_name: string | null, message: string, style?: RichTextStyle): boolean;
  tab_list(player_name: string | null, header: string, footer: string): boolean;
  is_looking_at(
    player_name: string | null,
    x: number,
    y: number,
    z: number,
    max_distance?: number,
    fov_cos?: number,
    dim?: string
  ): SightCheckResult | null;
}

/** @noSelf */
interface LumenEntityAPI {
  summon(kind: string, x: number, y: number, z: number, dim?: string): number | null;
  get_pos(entity_id: number): EntityPos | null;
  play_sound(entity_id: number, sound_id: string, volume?: number, pitch?: number): boolean;
  find_nearby(
    x: number,
    y: number,
    z: number,
    radius: number,
    kind?: string,
    dim?: string
  ): Array<{ id: number; kind: string; x: number; y: number; z: number; distance: number }>;
  teleport(entity_id: number, x: number, y: number, z: number, yaw?: number, pitch?: number): boolean;
  set_velocity(entity_id: number, vx: number, vy: number, vz: number): boolean;
  set_rotation(entity_id: number, yaw: number, pitch: number): boolean;
  hurt(entity_id: number, amount: number, damage_type?: string): boolean;
  get_health(entity_id: number): number | null;
  set_health(entity_id: number, health: number): boolean;
  add_effect(
    entity_id: number,
    effect: string,
    duration: number,
    amplifier?: number,
    visible?: boolean
  ): boolean;
  set_name(entity_id: number, name: string | null, visible?: boolean): boolean;
  remove(entity_id: number): boolean;
  is_looking_at(
    entity_id: number,
    x: number,
    y: number,
    z: number,
    max_distance?: number,
    fov_cos?: number,
    dim?: string
  ): SightCheckResult | null;
}

/** @noSelf */
interface LumenCommandsAPI {
  run(command: string): boolean;
  register(name: string, callback: (player: string, args: string[], raw: string) => void): void;
}

/** @noSelf */
interface LumenConfigAPI {
  load(): Record<string, JsonValue>;
  save(data: Record<string, JsonValue>): void;
}

/** @noSelf */
interface LumenCameraAPI {
  set_fov(factor: number): void;
  get_fov(): number;
  reset_fov(): void;
  set_camera_offset(x: number, y: number, z: number): void;
  set_camera_rot(yaw: number, pitch: number): void;
  reset_camera(): void;
  shake(
    intensity: number,
    duration_ticks: number,
    opts?: { pitch?: number; yaw?: number; roll?: number; offset?: number; frequency?: number }
  ): void;
  stop_shake(): void;
}

/** @noSelf */
interface LumenAtmosphereAPI {
  set_fog(opts: {
    r?: number;
    g?: number;
    b?: number;
    start?: number;
    end?: number;
    sky_end?: number;
    cloud_end?: number;
    fog_type?: "atmospheric" | "water" | "lava" | "powder_snow" | "all";
  }): void;
  reset_fog(): void;
}

/** @noSelf */
interface LumenHudAPI {
  hide_layer(layer: string, hidden?: boolean): void;
  set_overlay(id: string, spec: HudOverlaySpec): void;
  remove_overlay(id: string): boolean;
  clear(): void;
}

/** @noSelf */
interface LumenBossBarAPI {
  create(id: string, title: string, opts?: BossBarOptions): boolean;
  update(id: string, opts: BossBarOptions): boolean;
  add_player(id: string, player_name?: string): boolean;
  remove_player(id: string, player_name?: string): boolean;
  remove(id: string): boolean;
}

/** Carpet-style Fake Players with real Minecraft physics, actions & built-in horror autopilot behaviors. */
/** @noSelf */
interface LumenFakePlayerAPI {
  spawn(opts: {
    name: string;
    x: number;
    y: number;
    z: number;
    dim?: string;
    yaw?: number;
    pitch?: number;
    uuid?: string;
    gamemode?: "survival" | "creative" | "adventure" | "spectator";
    health?: number;
    announce_join?: boolean;
    show_in_tab?: boolean;
  }): number;
  despawn(id: number, opts?: { announce_leave?: boolean; reason?: string; poof?: boolean }): boolean;
  set_input(id: number, input: {
    forward?: number;
    strafe?: number;
    jump?: boolean;
    sneak?: boolean;
    sprint?: boolean;
    yaw?: number;
    pitch?: number;
  }): boolean;
  set_behavior(
    id: number,
    mode: "manual" | "walk_to" | "follow" | "stalk" | "freeze_on_sight" | "flee_on_sight" | "chase" | "mimic",
    opts?: Record<string, JsonValue>
  ): boolean;
  teleport(id: number, x: number, y: number, z: number, yaw?: number, pitch?: number): boolean;
  look_at(id: number, x: number, y: number, z: number): boolean;
  swing(id: number, hand?: "main" | "off"): boolean;
  chat(id: number, message: string, style?: RichTextStyle): boolean;
  give_item(id: number, item: string, count?: number): boolean;
  attack(id: number, target_entity_id_or_player_name: number | string): boolean;
  use_item(id: number, hand?: "main" | "off"): boolean;
  use_on(id: number, x: number, y: number, z: number, face?: Face, hand?: "main" | "off"): boolean;
  break_block(id: number, x: number, y: number, z: number): boolean;
  place_block(id: number, x: number, y: number, z: number, block_state: string): boolean;
  set_health(id: number, health: number): boolean;
  set_gamemode(id: number, mode: "survival" | "creative" | "adventure" | "spectator"): boolean;
  get(id: number): FakePlayerSnapshot | null;
  list(): FakePlayerSnapshot[];
}

/** @noSelf */
interface LumenInputAPI {
  is_key_down(key: string): boolean;
  get_key(key_id: string): string | null;
  set_key(key_id: string, key: string): void;
  reset_key(key_id: string): void;
}

/** Tier 2 Audio Engine: WAV & procedural PCM streams, local sound handles, OpenAL muffling & sound interception. */
/** @noSelf */
interface LumenAudioAPI {
  play_wav(path: string, opts?: {
    category?: SoundSource;
    volume?: number;
    x?: number;
    y?: number;
    z?: number;
    range?: number;
    looping?: boolean;
  }): number;
  play_synth(opts: {
    kind: "sine" | "square" | "saw" | "triangle" | "white_noise" | "pink_noise" | "static" | "drone" | "heartbeat" | "screech" | "hum";
    frequency?: number;
    frequency_end?: number;
    duration_ms?: number;
    looping?: boolean;
    bpm?: number;
    sample_rate?: number;
    volume?: number;
    category?: SoundSource;
    x?: number;
    y?: number;
    z?: number;
    range?: number;
  }): number;
  open_stream(opts?: {
    category?: SoundSource;
    channels?: 1 | 2;
    rate?: number;
    volume?: number;
    x?: number;
    y?: number;
    z?: number;
    range?: number;
    prebuffer_ms?: number;
  }): number;
  push_pcm(handle_id: number, samples: number[]): void;
  set_stream_volume(handle_id: number, volume: number): void;
  set_stream_pos(handle_id: number, x?: number | null, y?: number | null, z?: number | null): void;
  stop_stream(handle_id: number): void;
  stop_all(): void;
  play_local(sound_id: string, opts?: {
    category?: SoundSource;
    volume?: number;
    pitch?: number;
    x?: number;
    y?: number;
    z?: number;
    looping?: boolean;
    loop_delay?: number;
    delay_ticks?: number;
  }): number;
  stop_sound(handle_id: number): void;
  fade_sound(handle_id: number, volume: number, ticks: number): void;
  move_sound(handle_id: number, x: number, y: number, z: number): void;
  set_sound_pitch(handle_id: number, pitch: number): void;
  muffle(amount: number, lowpass: number, ticks: number, exempt?: string[]): void;
  unmuffle(): void;
  mute_music(muted: boolean): void;
  mute_category(category: SoundSource, muted: boolean): void;
  add_rule(rule_id: string, spec: {
    sound?: string;
    category?: SoundSource;
    cancel?: boolean;
    replace_with?: string;
    volume_mul?: number;
    pitch_mul?: number;
    volume?: number;
    pitch?: number;
  }): void;
  remove_rule(rule_id: string): boolean;
  clear_rules(): void;
}

/** Tier 3 Worldgen: Ores (including dynamic multi-layer `#stone` tag ores), Biomes, Regions, Dimensions & Schematics. */
/** @noSelf */
interface LumenWorldgenAPI {
  add_ore(spec: {
    id: string;
    display_name?: string;
    name?: string;
    /** Explicit ore block ID (use this OR `overlay_texture`). */
    block?: string;
    deepslate_block?: string;
    /** Overlay PNG texture to auto-generate multi-layer resource-pack-compatible ore variants on every block in `target_tag` (including other mods' `#stone` blocks!). */
    overlay_texture?: string;
    overlay_tint?: number | string;
    tint?: number | string;
    /** Block tag to replace (default `"#minecraft:base_stone_overworld"`; `"#stone"` matches vanilla stones + all Lumen `#stone` blocks). */
    target_tag?: string;
    targets?: string[];
    vein_size?: number;
    veins_per_chunk?: number;
    min_y?: number;
    max_y?: number;
    distribution?: "uniform" | "triangle" | "trapezoid";
    biomes?: string[];
    hardness?: number;
    resistance?: number;
    requires_tool?: boolean;
    drop_item?: string;
  }): void;
  add_biome(spec: {
    id: string;
    temperature?: number;
    downfall?: number;
    has_precipitation?: boolean;
    sky_color?: number | string;
    fog_color?: number | string;
    water_color?: number | string;
    water_fog_color?: number | string;
    grass_color?: number | string;
    foliage_color?: number | string;
    ambient_particle?: { particle: string; probability?: number };
    ambient_sound?: string;
    mood_sound?: string;
    region?: {
      dimension?: "minecraft:overworld" | "minecraft:nether";
      weight?: number;
      temperature?: number | [number, number];
      humidity?: number | [number, number];
      continentalness?: number | [number, number];
      erosion?: number | [number, number];
      depth?: number | [number, number];
      weirdness?: number | [number, number];
      offset?: number;
    };
  }): void;
  add_biome_region(spec: {
    id: string;
    dimension?: "minecraft:overworld" | "minecraft:nether";
    weight?: number;
    points: Array<{
      biome: string;
      temperature?: number | [number, number];
      humidity?: number | [number, number];
      continentalness?: number | [number, number];
      erosion?: number | [number, number];
      depth?: number | [number, number];
      weirdness?: number | [number, number];
      offset?: number;
    }>;
  }): void;
  add_mob_spawn(spec: {
    id: string;
    entity: string;
    biomes?: string[];
    weight?: number;
    min_count?: number;
    max_count?: number;
  }): void;
  remove_mob_spawn(spec: {
    id: string;
    biomes: string[];
    entities: string[];
  }): void;
  modify_biome(spec: {
    id: string;
    biomes: string[];
    sky_color?: number | string;
    fog_color?: number | string;
    water_color?: number | string;
    water_fog_color?: number | string;
    grass_color?: number | string;
    foliage_color?: number | string;
  }): void;
  register_dimension(spec: {
    id: string;
    preset?: "void" | "flat" | "backrooms" | "islands" | "noise" | string;
    min_y?: number;
    height?: number;
    has_skylight?: boolean;
    has_ceiling?: boolean;
    has_fixed_time?: boolean;
    ambient_light?: number;
    biome?: string;
    noise_settings?: string;
    skybox?: "overworld" | "end" | "none";
    day_cycle?: "overworld" | "nether" | "end" | "none";
    sky_color?: string;
    fog_color?: string;
    sea_level?: number;
    coordinate_scale?: number;
    floor_block?: string;
    wall_block?: string;
    ceiling_block?: string;
    light_block?: string;
    floor_y?: number;
    room_height?: number;
  }): void;
  place_schematic(spec: {
    x: number;
    y: number;
    z: number;
    dim?: string;
    palette: Record<string, string>;
    layers: string[][];
  }): number;
}

/** Tier 3 Multiplayer Networking backed by Sunrise's bidirectional `lumen:script_msg` payload. */
/** @noSelf */
interface LumenNetAPI {
  send_to_client(player_name: string | null, channel: string, payload?: JsonValue): number;
  send_to_server(channel: string, payload?: JsonValue): boolean;
  on_client(channel: string, callback: (payload: JsonValue) => void): void;
  on_server(channel: string, callback: (player: string, payload: JsonValue) => void): void;
}

/** Tier 3 Security: Canonical Mod Archive SHA-256 Fingerprints & Server-Pushed Consent Status. */
/** @noSelf */
interface LumenSecurityAPI {
  fingerprint(mod_id?: string): string | null;
  list_fingerprints(): Array<{ mod_id: string; sha256: string; file_count: number; total_bytes: number }>;
  server_status(server_id: string): "approved" | "pending" | "denied" | "unknown";
}

/** @noSelf */
interface LumenAPI {
  is_singleplayer(): boolean;

  chat: LumenChatAPI;

  events: LumenEventsAPI;

  interop: LumenInteropAPI;

  registry: LumenRegistryAPI;

  fluid: LumenFluidAPI;

  network: LumenNetworkAPI;

  recipes: LumenRecipesAPI;

  tags: LumenTagsAPI;

  loot: LumenLootAPI;

  storage: LumenStorageAPI;

  redstone: LumenRedstoneAPI;

  machine: LumenMachineAPI;

  layout: LumenLayoutAPI;

  energy: LumenEnergyAPI;

  io: LumenIoAPI;

  world: LumenWorldAPI;

  player: LumenPlayerAPI;

  entity: LumenEntityAPI;

  commands: LumenCommandsAPI;

  config: LumenConfigAPI;

  camera: LumenCameraAPI;

  atmosphere: LumenAtmosphereAPI;

  hud: LumenHudAPI;

  boss_bar: LumenBossBarAPI;

  fake_player: LumenFakePlayerAPI;

  input: LumenInputAPI;

  audio: LumenAudioAPI;

  worldgen: LumenWorldgenAPI;

  net: LumenNetAPI;

  security: LumenSecurityAPI;
}

declare const Lumen: LumenAPI;
declare function print(this: void, ...args: unknown[]): void;
declare function require(this: void, module_name: string): unknown;

/** @noSelf */
interface Console {
  log(...args: unknown[]): void;
  info(...args: unknown[]): void;
  warn(...args: unknown[]): void;
  error(...args: unknown[]): void;
}
declare const console: Console;

/** @noSelf */
interface JSON {
  parse(text: string): JsonValue;
  stringify(value: unknown): string;
}
