//! Unified 3-medium cached logistics & visible wireless wormhole network engine.
//!
//! Supports three strictly isolated transport mediums:
//! - **Energy (`EU/t`)** — cables, generators, batteries, machines, energy transmitters
//! - **Fluid (`mB/t`)** — fluid pipes, pumps/generators, tanks, machines, fluid transmitters
//! - **Item (`items/t`)** — item conduits, chests/outputs, buffers, machines, item transmitters
//!
//! Two network visibility modes:
//! 1. **Hidden Networks (Cached Physical Graphs)**:
//!    Any number of twisted cables/pipes (e.g. 32 pipes in a 3x3 spiral) plus all
//!    adjacent producers, buffers, and consumers collapse into ONE cached network.
//!    Zero per-tick 6-neighbor world scanning! Rebuilt lazily ONLY on topology changes
//!    (`block_changed`, `break_block`, `explosion_detonate`, or `io.set`).
//!    Adjacent conduits of different mediums (e.g. fluid pipe next to item pipe next
//!    to energy cable) NEVER connect.
//! 2. **Visible Networks (Named Wireless Wormhole Channels + Auto Chunk Loading)**:
//!    Transmitters bound to a named channel (e.g. `"main_eu_grid"`) bridge producers,
//!    buffers, and consumers across ANY distance and ANY dimension (thousands of chunks
//!    apart), automatically forcing their chunks loaded via Sunrise `TicketController`.
//!
//! All node topology and visible channel bindings persist to
//! `<instance_dir>/config/Lumen/_networks.json` so factories survive restarts.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use mod_api::{
    ChunkRef, HostTransaction, ServerHost, TicketController, TicketOwner, ENERGY, FLUIDS, ITEMS,
};
use serde::{Deserialize, Serialize};

use crate::io::{self, Face, SideMode};
use crate::machine::{MachineRole, MachineSpec};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Medium {
    Energy,
    Fluid,
    Item,
}

impl Medium {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "energy" | "eu" | "power" | "fe" => Some(Self::Energy),
            "fluid" | "liquid" | "gas" | "mb" => Some(Self::Fluid),
            "item" | "items" => Some(Self::Item),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Energy => "energy",
            Self::Fluid => "fluid",
            Self::Item => "item",
        }
    }

    pub const ALL: [Self; 3] = [Self::Energy, Self::Fluid, Self::Item];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelMode {
    Send,
    Receive,
    #[default]
    Both,
}

impl ChannelMode {
    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "send" | "tx" | "out" | "output" => Self::Send,
            "receive" | "recv" | "rx" | "in" | "input" => Self::Receive,
            _ => Self::Both,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::Receive => "receive",
            Self::Both => "both",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Pos(pub i32, pub i32, pub i32);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NodeKey {
    pub medium: Medium,
    pub dim: String,
    pub pos: Pos,
}

impl NodeKey {
    pub fn new(medium: Medium, dim: impl Into<String>, pos: Pos) -> Self {
        Self {
            medium,
            dim: dim.into(),
            pos,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransportNode {
    pub block_id: String,
    pub role: MachineRole,
    pub capacity: i64,
    pub max_insert: i64,
    pub max_extract: i64,
    /// Optional visible wireless wormhole channel name.
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub channel_mode: ChannelMode,
    /// Whether this wireless node should force-load its chunk.
    #[serde(default)]
    pub chunk_load: bool,
}

/// Backward-compatible alias for energy-only callers.
#[cfg_attr(not(test), allow(dead_code))]
pub type PowerNode = TransportNode;

const DIRS: [(i32, i32, i32, Face, Face); 6] = [
    (1, 0, 0, Face::East, Face::West),
    (-1, 0, 0, Face::West, Face::East),
    (0, 1, 0, Face::Up, Face::Down),
    (0, -1, 0, Face::Down, Face::Up),
    (0, 0, 1, Face::South, Face::North),
    (0, 0, -1, Face::North, Face::South),
];

/// A single cached hidden physical network (32 cables/pipes collapsed into one object).
#[derive(Debug, Clone)]
pub struct Network {
    pub id: u64,
    pub medium: Medium,
    pub dim: String,
    pub cables: HashSet<Pos>,
    pub producers: HashSet<Pos>,
    pub buffers: HashSet<Pos>,
    pub consumers: HashSet<Pos>,
    pub transmitters: HashSet<Pos>,
    /// Bottleneck throughput rate across conduits in this network (if any conduits exist).
    pub cable_throughput: Option<i64>,
}

/// Summary of a visible wireless wormhole channel (for `Lumen.network.list_channels`).
#[derive(Debug, Clone)]
pub struct VisibleChannelInfo {
    pub medium: Medium,
    pub channel: String,
    pub endpoints: Vec<(String, Pos, ChannelMode, bool)>, // (dim, pos, mode, chunk_loaded)
}

static NODES: LazyLock<Mutex<HashMap<NodeKey, TransportNode>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NETWORKS: LazyLock<Mutex<HashMap<u64, Network>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static POS_TO_NET: LazyLock<Mutex<HashMap<NodeKey, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_ID: LazyLock<Mutex<u64>> = LazyLock::new(|| Mutex::new(1));

static TICKET_CONTROLLER: LazyLock<Mutex<Option<TicketController>>> =
    LazyLock::new(|| Mutex::new(None));
static FORCED_CHUNKS: LazyLock<Mutex<HashSet<(String, Pos)>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
static PERSIST_PATH: LazyLock<Mutex<Option<PathBuf>>> = LazyLock::new(|| Mutex::new(None));

pub fn set_ticket_controller(ctrl: TicketController) {
    if let Ok(mut g) = TICKET_CONTROLLER.lock() {
        *g = Some(ctrl);
    }
}

pub fn set_instance_dir(dir: &Path) {
    if let Ok(mut g) = PERSIST_PATH.lock() {
        *g = Some(dir.join("config").join("Lumen").join("_networks.json"));
    }
}

#[derive(Serialize, Deserialize)]
struct PersistedNetworkState {
    entries: Vec<(NodeKey, TransportNode)>,
}

/// Save all network nodes and visible wireless channel bindings to disk.
pub fn save_to_disk() {
    let Some(path) = PERSIST_PATH.lock().ok().and_then(|g| g.clone()) else {
        return;
    };
    let entries: Vec<(NodeKey, TransportNode)> = NODES
        .lock()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let payload = PersistedNetworkState { entries };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(&payload) {
        let _ = fs::write(path, json);
    }
}

/// Restore persisted network nodes & wireless channels on server startup.
pub fn load_from_disk() {
    let Some(path) = PERSIST_PATH.lock().ok().and_then(|g| g.clone()) else {
        return;
    };
    if !path.exists() {
        return;
    }
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    let Ok(state) = serde_json::from_str::<PersistedNetworkState>(&text) else {
        return;
    };
    if let Ok(mut nodes) = NODES.lock() {
        for (k, v) in state.entries {
            nodes.insert(k, v);
        }
    }
    // Clear any cached networks so they rebuild cleanly on first tick
    if let Ok(mut nets) = NETWORKS.lock() {
        nets.clear();
    }
    if let Ok(mut p2n) = POS_TO_NET.lock() {
        p2n.clear();
    }
}

/// Register a node in a specific medium (`Energy`, `Fluid`, or `Item`) and invalidate adjacent hidden networks.
pub fn register_transport_node(medium: Medium, dim: &str, pos: Pos, node: TransportNode) {
    let key = NodeKey::new(medium, dim, pos);
    let changed = if let Ok(mut nodes) = NODES.lock() {
        let same = nodes.get(&key).is_some_and(|e| {
            e.block_id == node.block_id
                && e.role == node.role
                && e.capacity == node.capacity
                && e.max_insert == node.max_insert
                && e.max_extract == node.max_extract
                && e.channel == node.channel
                && e.channel_mode == node.channel_mode
                && e.chunk_load == node.chunk_load
        });
        if !same {
            nodes.insert(key, node);
            true
        } else {
            false
        }
    } else {
        false
    };
    if changed {
        invalidate_around_medium(medium, dim, pos);
    }
}

/// Register all applicable mediums for a placed/loaded `MachineSpec` at `(dim, pos)`.
pub fn register_machine_nodes(dim: &str, pos: Pos, spec: &MachineSpec) {
    let is_wireless = spec.default_channel.is_some();

    if spec.role.is_active() {
        let (cap, max_in, max_out) = spec
            .energy
            .as_ref()
            .map(|e| (e.capacity as i64, e.max_insert as i64, e.max_extract as i64))
            .unwrap_or((0, 128, 128));
        register_transport_node(
            Medium::Energy,
            dim,
            pos,
            TransportNode {
                block_id: spec.id.clone(),
                role: spec.role,
                capacity: cap,
                max_insert: max_in,
                max_extract: max_out,
                channel: if spec.role == MachineRole::Transmitter || is_wireless {
                    spec.default_channel.clone()
                } else {
                    None
                },
                channel_mode: ChannelMode::Both,
                chunk_load: spec.chunk_load || spec.role == MachineRole::Transmitter,
            },
        );
    }

    if spec.fluid_role.is_active() {
        let (cap, rate) = spec
            .fluids
            .as_ref()
            .map(|f| (f.tanks.first().copied().unwrap_or(0) as i64, f.transfer_rate as i64))
            .unwrap_or((0, 250));
        register_transport_node(
            Medium::Fluid,
            dim,
            pos,
            TransportNode {
                block_id: spec.id.clone(),
                role: spec.fluid_role,
                capacity: cap,
                max_insert: rate,
                max_extract: rate,
                channel: if spec.fluid_role == MachineRole::Transmitter || is_wireless {
                    spec.default_channel.clone()
                } else {
                    None
                },
                channel_mode: ChannelMode::Both,
                chunk_load: spec.chunk_load || spec.fluid_role == MachineRole::Transmitter,
            },
        );
    }

    if spec.item_role.is_active() {
        let rate = spec.item_transfer_rate.max(1) as i64;
        register_transport_node(
            Medium::Item,
            dim,
            pos,
            TransportNode {
                block_id: spec.id.clone(),
                role: spec.item_role,
                capacity: spec.slots as i64,
                max_insert: rate,
                max_extract: rate,
                channel: if spec.item_role == MachineRole::Transmitter || is_wireless {
                    spec.default_channel.clone()
                } else {
                    None
                },
                channel_mode: ChannelMode::Both,
                chunk_load: spec.chunk_load || spec.item_role == MachineRole::Transmitter,
            },
        );
    }
}

/// Convenience wrapper for registering an Energy (`EU`) node.
#[cfg_attr(not(test), allow(dead_code))]
pub fn register_node(dim: &str, pos: Pos, node: PowerNode) {
    register_transport_node(Medium::Energy, dim, pos, node);
}

/// Remove a block across ALL 3 mediums (e.g. broken by player, wither, creeper, or TNT)
/// and release any wireless chunk-loading ticket held by it.
pub fn unregister_all_mediums(dim: &str, pos: Pos, mut host: Option<&mut (dyn ServerHost + '_)>) {
    for medium in Medium::ALL {
        let key = NodeKey::new(medium, dim, pos);
        let existed = NODES
            .lock()
            .map(|mut n| n.remove(&key).is_some())
            .unwrap_or(false);
        if existed {
            invalidate_around_medium(medium, dim, pos);
        }
    }
    release_chunk_ticket(host.as_deref_mut(), dim, pos);
}

/// Remove an Energy node (backward-compatible helper).
#[cfg_attr(not(test), allow(dead_code))]
pub fn unregister_node(dim: &str, pos: Pos) {
    unregister_all_mediums(dim, pos, None);
}

/// Bind or unbind a node to a **visible wireless wormhole channel**.
pub fn set_channel(
    medium: Medium,
    dim: &str,
    pos: Pos,
    channel: Option<String>,
    mode: ChannelMode,
    chunk_load: bool,
) -> Result<(), String> {
    let key = NodeKey::new(medium, dim, pos);
    let mut nodes = NODES.lock().map_err(|e| e.to_string())?;
    let entry = nodes.entry(key).or_insert_with(|| TransportNode {
        block_id: "lumen:wireless_node".into(),
        role: MachineRole::Transmitter,
        capacity: 0,
        max_insert: 256,
        max_extract: 256,
        channel: None,
        channel_mode: mode,
        chunk_load,
    });
    entry.channel = channel.filter(|c| !c.trim().is_empty());
    entry.channel_mode = mode;
    entry.chunk_load = chunk_load;
    drop(nodes);
    invalidate_around_medium(medium, dim, pos);
    Ok(())
}

/// List all visible wireless channels (optionally filtered by medium).
pub fn list_visible_channels(filter: Option<Medium>) -> Vec<VisibleChannelInfo> {
    let Ok(nodes) = NODES.lock() else {
        return Vec::new();
    };
    let forced = FORCED_CHUNKS.lock().ok();
    let mut grouped: HashMap<(Medium, String), Vec<(String, Pos, ChannelMode, bool)>> =
        HashMap::new();
    for (k, node) in nodes.iter() {
        if let Some(m) = filter {
            if k.medium != m {
                continue;
            }
        }
        if let Some(ch) = &node.channel {
            let is_loaded = forced
                .as_ref()
                .is_some_and(|f| f.contains(&(k.dim.clone(), k.pos)));
            grouped
                .entry((k.medium, ch.clone()))
                .or_default()
                .push((k.dim.clone(), k.pos, node.channel_mode, is_loaded));
        }
    }
    grouped
        .into_iter()
        .map(|((medium, channel), endpoints)| VisibleChannelInfo {
            medium,
            channel,
            endpoints,
        })
        .collect()
}

/// Invalidate cached hidden networks for ALL 3 mediums around `(dim, pos)`.
pub fn invalidate_around(dim: &str, pos: Pos) {
    for medium in Medium::ALL {
        invalidate_around_medium(medium, dim, pos);
    }
}

pub fn invalidate_around_medium(medium: Medium, dim: &str, pos: Pos) {
    let mut to_drop = Vec::new();
    if let Ok(mut map) = POS_TO_NET.lock() {
        let check = [
            pos,
            Pos(pos.0 + 1, pos.1, pos.2),
            Pos(pos.0 - 1, pos.1, pos.2),
            Pos(pos.0, pos.1 + 1, pos.2),
            Pos(pos.0, pos.1 - 1, pos.2),
            Pos(pos.0, pos.1, pos.2 + 1),
            Pos(pos.0, pos.1, pos.2 - 1),
        ];
        for p in check {
            let k = NodeKey::new(medium, dim, p);
            if let Some(id) = map.get(&k).copied() {
                to_drop.push(id);
            }
        }
        if !to_drop.is_empty() {
            map.retain(|_, n| !to_drop.contains(n));
        }
    }
    if !to_drop.is_empty() {
        if let Ok(mut nets) = NETWORKS.lock() {
            for id in to_drop {
                nets.remove(&id);
            }
        }
    }
}

fn io_has_any_side(cfg: &io::SideConfig) -> bool {
    cfg.north != SideMode::None
        || cfg.south != SideMode::None
        || cfg.east != SideMode::None
        || cfg.west != SideMode::None
        || cfg.up != SideMode::None
        || cfg.down != SideMode::None
}

fn faces_can_connect(a: Pos, face_a: Face, b: Pos, face_b: Face) -> bool {
    let cfg_a = io::get(a.0, a.1, a.2);
    let cfg_b = io::get(b.0, b.1, b.2);
    let a_ok = !io_has_any_side(&cfg_a) || cfg_a.get(face_a) != SideMode::None;
    let b_ok = !io_has_any_side(&cfg_b) || cfg_b.get(face_b) != SideMode::None;
    a_ok && b_ok
}

/// Build (or fetch cached) hidden physical network for `(medium, dim, pos)`.
///
/// Strict medium isolation: BFS only walks `NODES` belonging to the SAME `medium`,
/// so Energy cables, Fluid pipes, and Item conduits never cross-connect even when adjacent.
pub fn network_for_medium_node(medium: Medium, dim: &str, pos: Pos) -> Option<u64> {
    let start_key = NodeKey::new(medium, dim, pos);
    if let Ok(map) = POS_TO_NET.lock() {
        if let Some(id) = map.get(&start_key) {
            return Some(*id);
        }
    }

    let nodes_snapshot: HashMap<Pos, TransportNode> = {
        let guard = NODES.lock().ok()?;
        if !guard.contains_key(&start_key) {
            return None;
        }
        guard
            .iter()
            .filter(|(k, _)| k.medium == medium && k.dim == dim)
            .map(|(k, v)| (k.pos, v.clone()))
            .collect()
    };

    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back(pos);
    visited.insert(pos);

    let mut net = Network {
        id: 0,
        medium,
        dim: dim.to_string(),
        cables: HashSet::new(),
        producers: HashSet::new(),
        buffers: HashSet::new(),
        consumers: HashSet::new(),
        transmitters: HashSet::new(),
        cable_throughput: None,
    };

    while let Some(p) = queue.pop_front() {
        if let Some(node) = nodes_snapshot.get(&p) {
            match node.role {
                MachineRole::Cable => {
                    net.cables.insert(p);
                    let rate = node.max_extract.max(node.max_insert);
                    if rate > 0 {
                        net.cable_throughput = Some(match net.cable_throughput {
                            Some(cur) => cur.min(rate),
                            None => rate,
                        });
                    }
                }
                MachineRole::Generator => {
                    net.producers.insert(p);
                }
                MachineRole::Battery => {
                    net.buffers.insert(p);
                }
                MachineRole::Consumer | MachineRole::Machine => {
                    net.consumers.insert(p);
                }
                MachineRole::Transmitter => {
                    net.transmitters.insert(p);
                }
                MachineRole::None => {}
            }
        }

        for (dx, dy, dz, face_a, face_b) in DIRS {
            let n = Pos(p.0 + dx, p.1 + dy, p.2 + dz);
            if visited.contains(&n) {
                continue;
            }
            if nodes_snapshot.contains_key(&n) && faces_can_connect(p, face_a, n, face_b) {
                visited.insert(n);
                queue.push_back(n);
            }
        }
    }

    let id = {
        let mut next = NEXT_ID.lock().unwrap();
        let id = *next;
        *next += 1;
        id
    };
    net.id = id;

    if let Ok(mut nets) = NETWORKS.lock() {
        nets.insert(id, net);
    }
    if let Ok(mut map) = POS_TO_NET.lock() {
        for p in visited {
            map.insert(NodeKey::new(medium, dim, p), id);
        }
    }
    Some(id)
}

/// Backward-compatible lookup for Energy networks.
pub fn network_for_node(dim: &str, pos: Pos) -> Option<u64> {
    network_for_medium_node(Medium::Energy, dim, pos)
}

pub fn get_network(id: u64) -> Option<Network> {
    NETWORKS.lock().ok()?.get(&id).cloned()
}

/// Ensure Sunrise chunk tickets are active for all chunk-loading wireless transmitters.
fn sync_wireless_chunk_tickets(host: &mut (dyn ServerHost + '_), nodes_map: &HashMap<NodeKey, TransportNode>) {
    let Some(ctrl) = TICKET_CONTROLLER.lock().ok().and_then(|g| *g) else {
        return;
    };
    let mut desired: HashSet<(String, Pos)> = HashSet::new();
    for (k, node) in nodes_map {
        if node.chunk_load && node.channel.is_some() {
            desired.insert((k.dim.clone(), k.pos));
        }
    }
    let Ok(mut active) = FORCED_CHUNKS.lock() else {
        return;
    };
    for (dim, pos) in &desired {
        if !active.contains(&(dim.clone(), *pos)) {
            if let Some(level) = host.level(dim) {
                let chunk = ChunkRef::new(level, [pos.0 >> 4, pos.2 >> 4]);
                let owner = TicketOwner::Block([pos.0, pos.1, pos.2]);
                if chunk.set_mod_forced(host, ctrl, owner, true, false) {
                    active.insert((dim.clone(), *pos));
                }
            }
        }
    }
    let stale: Vec<(String, Pos)> = active.difference(&desired).cloned().collect();
    for (dim, pos) in stale {
        if let Some(level) = host.level(&dim) {
            let chunk = ChunkRef::new(level, [pos.0 >> 4, pos.2 >> 4]);
            let owner = TicketOwner::Block([pos.0, pos.1, pos.2]);
            let _ = chunk.set_mod_forced(host, ctrl, owner, false, false);
        }
        active.remove(&(dim, pos));
    }
}

fn release_chunk_ticket(host: Option<&mut (dyn ServerHost + '_)>, dim: &str, pos: Pos) {
    let was_forced = FORCED_CHUNKS
        .lock()
        .map(|mut s| s.remove(&(dim.to_string(), pos)))
        .unwrap_or(false);
    if !was_forced {
        return;
    }
    if let (Some(h), Some(ctrl)) = (host, TICKET_CONTROLLER.lock().ok().and_then(|g| *g)) {
        if let Some(level) = h.level(dim) {
            let chunk = ChunkRef::new(level, [pos.0 >> 4, pos.2 >> 4]);
            let _ = chunk.set_mod_forced(h, ctrl, TicketOwner::Block([pos.0, pos.1, pos.2]), false, false);
        }
    }
}

fn ensure_all_networks() -> Vec<Network> {
    let keys: Vec<NodeKey> = NODES
        .lock()
        .map(|n| n.keys().cloned().collect())
        .unwrap_or_default();

    let mut net_ids = HashSet::new();
    for k in keys {
        if let Some(id) = network_for_medium_node(k.medium, &k.dim, k.pos) {
            net_ids.insert(id);
        }
    }

    let Ok(nets) = NETWORKS.lock() else {
        return Vec::new();
    };
    net_ids
        .into_iter()
        .filter_map(|id| nets.get(&id).cloned())
        .collect()
}

/// Transfer up to `max_move` units of `medium` from `(src_dim, src)` to `(dst_dim, dst)`.
/// Supports cross-dimension wormhole transfers!
fn transfer_medium(
    host: Option<&mut (dyn ServerHost + '_)>,
    medium: Medium,
    src_dim: &str,
    src: Pos,
    dst_dim: &str,
    dst: Pos,
    max_move: i64,
    dst_cap: i64,
) -> i64 {
    if max_move <= 0 || (src_dim == dst_dim && src == dst) {
        return 0;
    }

    match medium {
        Medium::Energy => {
            if let Some(h) = host {
                if let (Some(src_lvl), Some(dst_lvl)) = (h.level(src_dim), h.level(dst_dim)) {
                    let src_cap = src_lvl.capability(h, &ENERGY, [src.0, src.1, src.2], None);
                    let dst_cap_h = dst_lvl.capability(h, &ENERGY, [dst.0, dst.1, dst.2], None);
                    if let (Some(src_h), Some(dst_h)) = (src_cap, dst_cap_h) {
                        let want = max_move.min(u32::MAX as i64) as u32;
                        let moved = h
                            .transaction(|h, tx| mod_api::move_energy(h, &src_h, &dst_h, want, tx))
                            .unwrap_or(0);
                        return moved as i64;
                    }
                }
            }
            let available = crate::energy::get_in(src_dim, src.0, src.1, src.2);
            let attempt = max_move.min(available);
            if attempt <= 0 {
                return 0;
            }
            let accepted = crate::energy::insert_in(dst_dim, dst.0, dst.1, dst.2, attempt, dst_cap);
            if accepted > 0 {
                let _ = crate::energy::extract_in(src_dim, src.0, src.1, src.2, accepted);
            }
            accepted
        }

        Medium::Fluid => {
            if let Some(h) = host {
                if let (Some(src_lvl), Some(dst_lvl)) = (h.level(src_dim), h.level(dst_dim)) {
                    let src_cap = src_lvl.capability(h, &FLUIDS, [src.0, src.1, src.2], None);
                    let dst_cap_h = dst_lvl.capability(h, &FLUIDS, [dst.0, dst.1, dst.2], None);
                    if let (Some(src_h), Some(dst_h)) = (src_cap, dst_cap_h) {
                        let want = max_move.min(u32::MAX as i64) as u32;
                        let moved = h
                            .transaction(|h, tx| {
                                mod_api::resource_util::move_resources(h, &src_h, &dst_h, |_| true, want, Some(tx))
                            })
                            .unwrap_or(0);
                        return moved as i64;
                    }
                }
            }
            let src_cell = crate::fluid::get_tank(src_dim, src.0, src.1, src.2, 0);
            let Some(fluid_id) = src_cell.fluid else {
                return 0;
            };
            let attempt = max_move.min(src_cell.amount);
            if attempt <= 0 {
                return 0;
            }
            let accepted =
                crate::fluid::insert_tank(dst_dim, dst.0, dst.1, dst.2, 0, &fluid_id, attempt, dst_cap);
            if accepted > 0 {
                let _ = crate::fluid::extract_tank(src_dim, src.0, src.1, src.2, 0, accepted);
            }
            accepted
        }

        Medium::Item => {
            if let Some(h) = host {
                if let (Some(src_lvl), Some(dst_lvl)) = (h.level(src_dim), h.level(dst_dim)) {
                    let src_cap = src_lvl.capability(h, &ITEMS, [src.0, src.1, src.2], None);
                    let dst_cap_h = dst_lvl.capability(h, &ITEMS, [dst.0, dst.1, dst.2], None);
                    if let (Some(src_h), Some(dst_h)) = (src_cap, dst_cap_h) {
                        let want = max_move.min(u32::MAX as i64) as u32;
                        let moved = h
                            .transaction(|h, tx| {
                                mod_api::resource_util::move_resources(h, &src_h, &dst_h, |_| true, want, Some(tx))
                            })
                            .unwrap_or(0);
                        return moved as i64;
                    }
                }
            }
            let src_k = crate::machine::pos_key(src.0, src.1, src.2);
            let dst_k = crate::machine::pos_key(dst.0, dst.1, dst.2);
            let mut moved = 0i64;
            for _ in 0..max_move.min(64) {
                if crate::machine::move_fallback_item(&src_k, &dst_k, dst_cap.max(1) as usize) {
                    moved += 1;
                } else {
                    break;
                }
            }
            moved
        }
    }
}

/// Run one server tick across ALL cached hidden physical networks AND ALL visible wireless
/// wormhole channels (Energy EU/t, Fluid mB/t, Item items/t).
pub fn tick_networks(mut host: Option<&mut (dyn ServerHost + '_)>) -> i64 {
    let nets = ensure_all_networks();
    let nodes_map: HashMap<NodeKey, TransportNode> =
        NODES.lock().map(|n| n.clone()).unwrap_or_default();

    if let Some(h) = host.as_deref_mut() {
        sync_wireless_chunk_tickets(h, &nodes_map);
    }

    let mut total_moved = 0i64;

    // --- Part A: Hidden Cached Physical Networks (per medium, per dimension) ---
    for net in &nets {
        let cable_cap = net.cable_throughput.unwrap_or(i64::MAX);
        let mut remaining_extract: HashMap<Pos, i64> = HashMap::new();
        let mut remaining_insert: HashMap<Pos, i64> = HashMap::new();

        for &p in net.producers.iter().chain(net.buffers.iter()) {
            let k = NodeKey::new(net.medium, &net.dim, p);
            if let Some(node) = nodes_map.get(&k) {
                let rate = if node.max_extract > 0 {
                    node.max_extract
                } else {
                    100
                };
                remaining_extract.insert(p, rate.min(cable_cap));
            }
        }
        for &p in net.consumers.iter().chain(net.buffers.iter()) {
            let k = NodeKey::new(net.medium, &net.dim, p);
            if let Some(node) = nodes_map.get(&k) {
                let rate = if node.max_insert > 0 {
                    node.max_insert
                } else {
                    100
                };
                remaining_insert.insert(p, rate.min(cable_cap));
            }
        }

        let pairs: [(&HashSet<Pos>, &HashSet<Pos>); 3] = [
            (&net.producers, &net.consumers),
            (&net.producers, &net.buffers),
            (&net.buffers, &net.consumers),
        ];

        for (sources, sinks) in pairs {
            for &src in sources {
                for &dst in sinks {
                    if src == dst {
                        continue;
                    }
                    let limit = remaining_extract
                        .get(&src)
                        .copied()
                        .unwrap_or(0)
                        .min(remaining_insert.get(&dst).copied().unwrap_or(0));
                    if limit <= 0 {
                        continue;
                    }
                    let dst_cap = nodes_map
                        .get(&NodeKey::new(net.medium, &net.dim, dst))
                        .map(|n| n.capacity)
                        .unwrap_or(0);
                    let moved = transfer_medium(
                        host.as_deref_mut(),
                        net.medium,
                        &net.dim,
                        src,
                        &net.dim,
                        dst,
                        limit,
                        dst_cap,
                    );
                    if moved > 0 {
                        *remaining_extract.entry(src).or_insert(0) -= moved;
                        *remaining_insert.entry(dst).or_insert(0) -= moved;
                        total_moved += moved;
                    }
                }
            }
        }
    }

    // --- Part B: Visible Wireless Wormhole Channels (cross-chunk & cross-dimension!) ---
    // Any hidden physical network containing a Transmitter on channel C automatically
    // shares its producers/buffers with receivers on channel C anywhere in the world!
    let mut channel_sources: HashMap<(Medium, String), Vec<(String, Pos, i64)>> = HashMap::new();
    let mut channel_sinks: HashMap<(Medium, String), Vec<(String, Pos, i64, i64)>> = HashMap::new();

    for net in &nets {
        for &tx_pos in &net.transmitters {
            let Some(tx_node) = nodes_map.get(&NodeKey::new(net.medium, &net.dim, tx_pos)) else {
                continue;
            };
            let Some(ch) = &tx_node.channel else { continue };
            let tx_out_cap = tx_node.max_extract.max(1);
            let tx_in_cap = tx_node.max_insert.max(1);

            if matches!(tx_node.channel_mode, ChannelMode::Send | ChannelMode::Both) {
                // If the transmitter itself has capacity/storage, include it; plus all producers/buffers in its hidden network!
                if tx_node.capacity > 0 {
                    channel_sources
                        .entry((net.medium, ch.clone()))
                        .or_default()
                        .push((net.dim.clone(), tx_pos, tx_out_cap));
                }
                for &p in net.producers.iter().chain(net.buffers.iter()) {
                    let rate = nodes_map
                        .get(&NodeKey::new(net.medium, &net.dim, p))
                        .map(|n| n.max_extract.max(1))
                        .unwrap_or(100)
                        .min(tx_out_cap);
                    channel_sources
                        .entry((net.medium, ch.clone()))
                        .or_default()
                        .push((net.dim.clone(), p, rate));
                }
            }

            if matches!(tx_node.channel_mode, ChannelMode::Receive | ChannelMode::Both) {
                if tx_node.capacity > 0 {
                    channel_sinks
                        .entry((net.medium, ch.clone()))
                        .or_default()
                        .push((net.dim.clone(), tx_pos, tx_in_cap, tx_node.capacity));
                }
                for &p in net.consumers.iter().chain(net.buffers.iter()) {
                    let (rate, cap) = nodes_map
                        .get(&NodeKey::new(net.medium, &net.dim, p))
                        .map(|n| (n.max_insert.max(1), n.capacity))
                        .unwrap_or((100, 0));
                    channel_sinks
                        .entry((net.medium, ch.clone()))
                        .or_default()
                        .push((net.dim.clone(), p, rate.min(tx_in_cap), cap));
                }
            }
        }
    }

    for ((medium, channel), sources) in channel_sources {
        let Some(sinks) = channel_sinks.get(&(medium, channel)) else {
            continue;
        };
        for (src_dim, src_pos, src_rate) in &sources {
            let mut rem_src = *src_rate;
            for (dst_dim, dst_pos, dst_rate, dst_cap) in sinks {
                if rem_src <= 0 {
                    break;
                }
                if src_dim == dst_dim && src_pos == dst_pos {
                    continue;
                }
                let limit = rem_src.min(*dst_rate);
                let moved = transfer_medium(
                    host.as_deref_mut(),
                    medium,
                    src_dim,
                    *src_pos,
                    dst_dim,
                    *dst_pos,
                    limit,
                    *dst_cap,
                );
                if moved > 0 {
                    rem_src -= moved;
                    total_moved += moved;
                }
            }
        }
    }

    total_moved
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

    #[test]
    fn thirty_two_twisted_cables_collapse_into_one_hidden_network() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dim = "test:spiral_32";
        // Build a 32-block twisted 3x3 spiral of pipes!
        let ring = [
            (0, 0),
            (1, 0),
            (2, 0),
            (2, 1),
            (2, 2),
            (1, 2),
            (0, 2),
            (0, 1),
        ];
        let mut coords = Vec::with_capacity(32);
        for layer in 0..4 {
            let y = 64 + layer;
            // Connect upward at index 0 of each layer so all 32 pipes form one connected spiral
            for &(dx, dz) in &ring {
                coords.push(Pos(100 + dx, y, 100 + dz));
            }
        }
        assert_eq!(coords.len(), 32);

        for &p in &coords {
            register_transport_node(
                Medium::Energy,
                dim,
                p,
                TransportNode {
                    block_id: "lumen:t/hv_cable".into(),
                    role: MachineRole::Cable,
                    capacity: 0,
                    max_insert: 512,
                    max_extract: 512,
                    channel: None,
                    channel_mode: ChannelMode::Both,
                    chunk_load: false,
                },
            );
        }

        // All 32 cables must share ONE single cached hidden network ID!
        let first_id = network_for_medium_node(Medium::Energy, dim, coords[0]).unwrap();
        for &p in &coords {
            assert_eq!(
                network_for_medium_node(Medium::Energy, dim, p),
                Some(first_id)
            );
        }
        let net = get_network(first_id).unwrap();
        assert_eq!(net.cables.len(), 32);

        for &p in &coords {
            unregister_all_mediums(dim, p, None);
        }
    }

    #[test]
    fn three_mediums_stay_strictly_isolated_even_when_adjacent() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dim = "test:isolation";
        let e_pos = Pos(10, 64, 10);
        let f_pos = Pos(11, 64, 10); // directly adjacent to energy cable!
        let i_pos = Pos(12, 64, 10); // directly adjacent to fluid pipe!

        register_transport_node(
            Medium::Energy,
            dim,
            e_pos,
            TransportNode {
                block_id: "lumen:t/eu_cable".into(),
                role: MachineRole::Cable,
                capacity: 0,
                max_insert: 128,
                max_extract: 128,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );
        register_transport_node(
            Medium::Fluid,
            dim,
            f_pos,
            TransportNode {
                block_id: "lumen:t/fluid_pipe".into(),
                role: MachineRole::Cable,
                capacity: 0,
                max_insert: 500,
                max_extract: 500,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );
        register_transport_node(
            Medium::Item,
            dim,
            i_pos,
            TransportNode {
                block_id: "lumen:t/item_pipe".into(),
                role: MachineRole::Cable,
                capacity: 0,
                max_insert: 4,
                max_extract: 4,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );

        let e_net = get_network(network_for_medium_node(Medium::Energy, dim, e_pos).unwrap()).unwrap();
        let f_net = get_network(network_for_medium_node(Medium::Fluid, dim, f_pos).unwrap()).unwrap();
        let i_net = get_network(network_for_medium_node(Medium::Item, dim, i_pos).unwrap()).unwrap();

        assert_eq!(e_net.cables.len(), 1);
        assert_eq!(f_net.cables.len(), 1);
        assert_eq!(i_net.cables.len(), 1);
        assert_ne!(e_net.id, f_net.id);
        assert_ne!(f_net.id, i_net.id);

        unregister_all_mediums(dim, e_pos, None);
        unregister_all_mediums(dim, f_pos, None);
        unregister_all_mediums(dim, i_pos, None);
    }

    #[test]
    fn generator_cable_machine_transfers_eu_and_stops_when_cable_breaks() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dim = "test:power_net_1";
        let gen_pos = Pos(0, 64, 0);
        let cable_pos = Pos(1, 64, 0);
        let mac_pos = Pos(2, 64, 0);

        register_node(
            dim,
            gen_pos,
            PowerNode {
                block_id: "lumen:t/gen".into(),
                role: MachineRole::Generator,
                capacity: 1000,
                max_insert: 0,
                max_extract: 100,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );
        register_node(
            dim,
            cable_pos,
            PowerNode {
                block_id: "lumen:t/cable".into(),
                role: MachineRole::Cable,
                capacity: 0,
                max_insert: 60,
                max_extract: 60,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );
        register_node(
            dim,
            mac_pos,
            PowerNode {
                block_id: "lumen:t/crusher".into(),
                role: MachineRole::Machine,
                capacity: 500,
                max_insert: 100,
                max_extract: 0,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );

        crate::energy::set_capacity_in(dim, 0, 64, 0, 1000);
        crate::energy::set_capacity_in(dim, 2, 64, 0, 500);
        crate::energy::set_in(dim, 0, 64, 0, 200);
        crate::energy::set_in(dim, 2, 64, 0, 0);

        let moved1 = tick_networks(None);
        assert!(moved1 >= 60);
        assert_eq!(crate::energy::get_in(dim, 0, 64, 0), 140);
        assert_eq!(crate::energy::get_in(dim, 2, 64, 0), 60);

        unregister_node(dim, cable_pos);
        let _ = tick_networks(None);
        assert_eq!(crate::energy::get_in(dim, 0, 64, 0), 140);
        assert_eq!(crate::energy::get_in(dim, 2, 64, 0), 60);

        unregister_node(dim, gen_pos);
        unregister_node(dim, mac_pos);
    }

    #[test]
    fn wireless_wormhole_bridges_eu_and_fluids_across_thousands_of_chunks_and_dimensions() {
        let _guard = TEST_LOCK.lock().unwrap();
        let overworld = "test:wormhole_overworld";
        let nether = "test:wormhole_nether";

        // Generator + Energy Transmitter at (0, 64, 0) in Overworld
        let gen_pos = Pos(0, 64, 0);
        let tx_pos = Pos(1, 64, 0);
        // Receiver + Machine 50,000 blocks away in the Nether!
        let rx_pos = Pos(50_000, 64, -30_000);
        let dst_pos = Pos(50_001, 64, -30_000);

        register_node(
            overworld,
            gen_pos,
            TransportNode {
                block_id: "lumen:gt/gen".into(),
                role: MachineRole::Generator,
                capacity: 10_000,
                max_insert: 0,
                max_extract: 512,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );
        register_node(
            overworld,
            tx_pos,
            TransportNode {
                block_id: "lumen:gt/eu_tx".into(),
                role: MachineRole::Transmitter,
                capacity: 0,
                max_insert: 256,
                max_extract: 256,
                channel: Some("gt_hv_grid".into()),
                channel_mode: ChannelMode::Send,
                chunk_load: true,
            },
        );
        register_node(
            nether,
            rx_pos,
            TransportNode {
                block_id: "lumen:gt/eu_rx".into(),
                role: MachineRole::Transmitter,
                capacity: 0,
                max_insert: 256,
                max_extract: 256,
                channel: Some("gt_hv_grid".into()),
                channel_mode: ChannelMode::Receive,
                chunk_load: true,
            },
        );
        register_node(
            nether,
            dst_pos,
            TransportNode {
                block_id: "lumen:gt/e_blast_furnace".into(),
                role: MachineRole::Machine,
                capacity: 10_000,
                max_insert: 512,
                max_extract: 0,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );

        crate::energy::set_capacity_in(overworld, 0, 64, 0, 10_000);
        crate::energy::set_in(overworld, 0, 64, 0, 1000);
        crate::energy::set_capacity_in(nether, 50_001, 64, -30_000, 10_000);
        crate::energy::set_in(nether, 50_001, 64, -30_000, 0);

        // Fluid pipe + wireless wormhole on channel "steam_main"
        let boiler = Pos(0, 70, 0);
        let f_tx = Pos(1, 70, 0);
        let f_rx = Pos(50_000, 70, -30_000);
        let turbine = Pos(50_001, 70, -30_000);

        register_transport_node(
            Medium::Fluid,
            overworld,
            boiler,
            TransportNode {
                block_id: "lumen:gt/boiler".into(),
                role: MachineRole::Generator,
                capacity: 8000,
                max_insert: 0,
                max_extract: 400,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );
        register_transport_node(
            Medium::Fluid,
            overworld,
            f_tx,
            TransportNode {
                block_id: "lumen:gt/fluid_tx".into(),
                role: MachineRole::Transmitter,
                capacity: 0,
                max_insert: 300,
                max_extract: 300,
                channel: Some("steam_main".into()),
                channel_mode: ChannelMode::Send,
                chunk_load: true,
            },
        );
        register_transport_node(
            Medium::Fluid,
            nether,
            f_rx,
            TransportNode {
                block_id: "lumen:gt/fluid_rx".into(),
                role: MachineRole::Transmitter,
                capacity: 0,
                max_insert: 300,
                max_extract: 300,
                channel: Some("steam_main".into()),
                channel_mode: ChannelMode::Receive,
                chunk_load: true,
            },
        );
        register_transport_node(
            Medium::Fluid,
            nether,
            turbine,
            TransportNode {
                block_id: "lumen:gt/turbine".into(),
                role: MachineRole::Machine,
                capacity: 8000,
                max_insert: 400,
                max_extract: 0,
                channel: None,
                channel_mode: ChannelMode::Both,
                chunk_load: false,
            },
        );
        crate::fluid::set_tank_capacity(overworld, 0, 70, 0, 0, 8000);
        crate::fluid::set_tank(overworld, 0, 70, 0, 0, Some("lumen:gt/steam".into()), 2000);
        crate::fluid::set_tank_capacity(nether, 50_001, 70, -30_000, 0, 8000);

        let _ = tick_networks(None);

        // 256 EU/t teleported across dimensions!
        assert_eq!(crate::energy::get_in(overworld, 0, 64, 0), 744);
        assert_eq!(crate::energy::get_in(nether, 50_001, 64, -30_000), 256);

        // 300 mB/t steam teleported across dimensions!
        assert_eq!(crate::fluid::get_tank(overworld, 0, 70, 0, 0).amount, 1700);
        let t_cell = crate::fluid::get_tank(nether, 50_001, 70, -30_000, 0);
        assert_eq!(t_cell.fluid.as_deref(), Some("lumen:gt/steam"));
        assert_eq!(t_cell.amount, 300);

        // Visible channels list reports both channels
        let channels = list_visible_channels(None);
        assert!(channels.iter().any(|c| c.medium == Medium::Energy && c.channel == "gt_hv_grid"));
        assert!(channels.iter().any(|c| c.medium == Medium::Fluid && c.channel == "steam_main"));

        for (d, p) in [
            (overworld, gen_pos),
            (overworld, tx_pos),
            (nether, rx_pos),
            (nether, dst_pos),
            (overworld, boiler),
            (overworld, f_tx),
            (nether, f_rx),
            (nether, turbine),
        ] {
            unregister_all_mediums(d, p, None);
        }
    }
}
