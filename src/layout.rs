//! Declarative machine UI & custom GUI layouts (`Lumen.layout.declare`).
//!
//! Layouts are keyed by machine `block_id` and consumed directly by Sunrise's
//! `MenuPart` (`screen`, `screen_draw`, `screen_click`, `screen_tooltip`) so
//! Lua and TypeScript mods can build Mekanism / Farmer's Delight style GUIs
//! with custom slot placement, energy/progress bars, clickable buttons, and
//! hover tooltips.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use mod_api::{MenuScreenLayout, ScreenSlot};

#[derive(Debug, Clone)]
pub struct SlotPos {
    pub slot: u32,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone)]
pub struct BarSpec {
    #[allow(dead_code)]
    pub id: String,
    pub kind: String, // "horizontal" | "vertical"
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// BlockEntity menu data slot index holding the current value (0 = energy, 2 = progress, 3 = burn).
    pub value_slot: usize,
    /// BlockEntity menu data slot index holding the max value (1 = capacity).
    pub max_slot: Option<usize>,
    /// Optional static max value (overrides `max_slot` when set).
    pub max_value: Option<i32>,
    /// ARGB background fill color (default dark gray).
    pub bg_color: u32,
    /// ARGB foreground fill color (default green).
    pub fg_color: u32,
    pub background: Option<String>,
    pub foreground: Option<String>,
    #[allow(dead_code)]
    pub overlay: Option<String>,
    pub tooltip: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ButtonSpec {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub label: Option<String>,
    pub tooltip: Option<String>,
    pub bg_color: u32,
    pub hover_color: u32,
}

#[derive(Debug, Clone)]
pub struct MenuLayout {
    pub block_id: String,
    #[allow(dead_code)]
    pub title: String,
    pub width: f32,
    pub height: f32,
    pub inventory_x: f32,
    pub inventory_y: f32,
    pub background: Option<String>,
    pub slots: Vec<SlotPos>,
    pub bars: Vec<BarSpec>,
    pub buttons: Vec<ButtonSpec>,
}

impl Default for MenuLayout {
    fn default() -> Self {
        Self {
            block_id: String::new(),
            title: "Machine".into(),
            width: 176.0,
            height: 166.0,
            inventory_x: 8.0,
            inventory_y: 84.0,
            background: None,
            slots: Vec::new(),
            bars: Vec::new(),
            buttons: Vec::new(),
        }
    }
}

impl MenuLayout {
    /// Convert this declarative layout into a Sunrise `MenuScreenLayout` for `menu_slot_count` container slots.
    /// Any container slots not explicitly placed in `self.slots` are hidden (`None`).
    pub fn to_sunrise_screen(&self, menu_slot_count: usize) -> MenuScreenLayout {
        let mut screen = MenuScreenLayout::default();
        screen.width = self.width;
        screen.height = self.height;
        screen.inventory_x = self.inventory_x;
        screen.inventory_y = self.inventory_y;

        let mut slots: Vec<Option<ScreenSlot>> = vec![None; menu_slot_count];
        for sp in &self.slots {
            let idx = sp.slot as usize;
            if idx < slots.len() {
                slots[idx] = Some(ScreenSlot {
                    position: [sp.x as f32, sp.y as f32],
                    ..Default::default()
                });
            }
        }
        screen.slots = slots;
        screen
    }

    /// Fallback chest-grid layout when a machine has container slots but no explicit `Lumen.layout.declare`.
    pub fn default_for_slots(block_id: &str, slot_count: usize) -> Self {
        let count = slot_count.max(1);
        let rows = count.div_ceil(9);
        let extra_rows = rows.saturating_sub(3) as f32;
        let mut slots = Vec::with_capacity(count);
        for idx in 0..count {
            let row = idx / 9;
            let col = idx % 9;
            let cols_in_row = if row == rows - 1 && count < 9 {
                count
            } else {
                9
            };
            let start_x = ((176 - cols_in_row as i32 * 18) / 2).max(8);
            slots.push(SlotPos {
                slot: idx as u32,
                x: start_x + col as i32 * 18,
                y: 18 + row as i32 * 18,
            });
        }
        Self {
            block_id: block_id.to_string(),
            title: String::new(),
            width: 176.0,
            height: 166.0 + extra_rows * 18.0,
            inventory_x: 8.0,
            inventory_y: 84.0 + extra_rows * 18.0,
            background: None,
            slots,
            bars: Vec::new(),
            buttons: Vec::new(),
        }
    }
}

static LAYOUTS_BY_BLOCK: LazyLock<Mutex<HashMap<String, MenuLayout>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn register_layout(layout: MenuLayout) -> Result<(), String> {
    if layout.block_id.is_empty() {
        return Err("Lumen.layout.declare requires 'block_id'".into());
    }
    crate::id::validate_owned_resource_location(&layout.block_id)?;
    if let Ok(mut map) = LAYOUTS_BY_BLOCK.lock() {
        map.insert(layout.block_id.clone(), layout);
    }
    Ok(())
}

pub fn get_layout(block_id: &str) -> Option<MenuLayout> {
    LAYOUTS_BY_BLOCK.lock().ok()?.get(block_id).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_sunrise_screen_places_declared_slots_and_hides_unused_ones() {
        let layout = MenuLayout {
            block_id: "lumen:power_demo/crusher".into(),
            title: "Electric Crusher".into(),
            width: 176.0,
            height: 166.0,
            inventory_x: 8.0,
            inventory_y: 84.0,
            background: None,
            slots: vec![
                SlotPos { slot: 0, x: 56, y: 35 },
                SlotPos { slot: 1, x: 116, y: 35 },
            ],
            bars: vec![],
            buttons: vec![],
        };

        let screen = layout.to_sunrise_screen(9);
        assert_eq!(screen.slots.len(), 9);
        assert_eq!(screen.slots[0].as_ref().unwrap().position, [56.0, 35.0]);
        assert_eq!(screen.slots[1].as_ref().unwrap().position, [116.0, 35.0]);
        assert!(screen.slots[2].is_none());
        assert!(screen.slots[8].is_none());
    }
}
