//! Side-based I/O for machines.
//!
//! Each face of a block can be Input, Output, Both, or None.
//! Facing is relative to the block's own orientation (like a piston).
//! Stored by position so any mod (Lua or future TS) can read/write it.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideMode {
    None,
    Input,
    Output,
    Both,
}

impl SideMode {
    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "input" | "in" => Self::Input,
            "output" | "out" => Self::Output,
            "both" => Self::Both,
            _ => Self::None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Input => "input",
            Self::Output => "output",
            Self::Both => "both",
        }
    }
}

/// Six faces, relative to the block's facing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    North,
    South,
    East,
    West,
    Up,
    Down,
}

impl Face {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "north" | "n" => Some(Self::North),
            "south" | "s" => Some(Self::South),
            "east" | "e" => Some(Self::East),
            "west" | "w" => Some(Self::West),
            "up" | "u" => Some(Self::Up),
            "down" | "d" => Some(Self::Down),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SideConfig {
    pub north: SideMode,
    pub south: SideMode,
    pub east: SideMode,
    pub west: SideMode,
    pub up: SideMode,
    pub down: SideMode,
}

impl Default for SideConfig {
    fn default() -> Self {
        Self {
            north: SideMode::None,
            south: SideMode::None,
            east: SideMode::None,
            west: SideMode::None,
            up: SideMode::None,
            down: SideMode::None,
        }
    }
}

impl SideConfig {
    pub fn get(&self, face: Face) -> SideMode {
        match face {
            Face::North => self.north,
            Face::South => self.south,
            Face::East => self.east,
            Face::West => self.west,
            Face::Up => self.up,
            Face::Down => self.down,
        }
    }

    pub fn set(&mut self, face: Face, mode: SideMode) {
        match face {
            Face::North => self.north = mode,
            Face::South => self.south = mode,
            Face::East => self.east = mode,
            Face::West => self.west = mode,
            Face::Up => self.up = mode,
            Face::Down => self.down = mode,
        }
    }
}

static IO: LazyLock<Mutex<HashMap<String, SideConfig>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));


fn key(x: i32, y: i32, z: i32) -> String {
    format!("{},{},{}", x, y, z)
}

pub fn get(x: i32, y: i32, z: i32) -> SideConfig {
    IO.lock()
        .ok()
        .and_then(|m| m.get(&key(x, y, z)).cloned())
        .unwrap_or_default()
}

pub fn set_face(x: i32, y: i32, z: i32, face: Face, mode: SideMode) {
    if let Ok(mut m) = IO.lock() {
        let cfg = m.entry(key(x, y, z)).or_default();
        cfg.set(face, mode);
    }
}
