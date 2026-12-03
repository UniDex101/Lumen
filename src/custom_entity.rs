//! Tier 2 — Declarative Custom Entities / Dwellers & 3D Articulated Renderers (`Lumen.registry.register_entity`).
//!
//! Backed directly by Sunrise's native entity & renderer pipelines:
//! - `GeneralTypesRegistrar::declare_general_entity` — registers real namespaced entity types
//! - `Hooks::register_entity_renderers` — attaches `LumenEntityRenderer` (`EntityRenderer`)
//!   drawing articulated 3D `BlockEntityDrawContext::cube` parts with head yaw/pitch, limb swing,
//!   breathing/bobbing, glowing eyes, and custom textures (or instant `"humanoid"` / `"tall_dweller"`
//!   presets so modders can spawn terrifying custom Dwellers in 5 lines of Lua/TS!)
//! - `EntityPart::general_entity_tick` — drives optional built-in AI (`stalk`, `freeze_on_sight`,
//!   `chase`, `wander`) natively on the server!

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use mod_api::{
    BlockEntityDrawContext, CubeFace, EntityPart, EntityRenderState, EntityRenderer,
    GeneralEntityTickEvent,
};

use crate::fake_player::{check_entity_looking_at, look_angles};
use crate::id;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelPartRole {
    Body,
    Head,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
    Glow,
}

impl ModelPartRole {
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "head" => Self::Head,
            "left_arm" | "larm" => Self::LeftArm,
            "right_arm" | "rarm" => Self::RightArm,
            "left_leg" | "lleg" => Self::LeftLeg,
            "right_leg" | "rleg" => Self::RightLeg,
            "glow" | "eyes" => Self::Glow,
            _ => Self::Body,
        }
    }
}

#[derive(Debug, Clone)]
pub struct EntityCubeSpec {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub pivot: [f32; 3],
    pub texture: String,
    pub tint: u32,
    pub role: ModelPartRole,
    pub emissive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EntityAiMode {
    #[default]
    Idle,
    Stalk,
    FreezeOnSight,
    Chase,
}

impl EntityAiMode {
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "stalk" => Self::Stalk,
            "freeze_on_sight" | "weeping_angel" | "dweller" => Self::FreezeOnSight,
            "chase" | "hunt" => Self::Chase,
            _ => Self::Idle,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CustomEntitySpec {
    pub id: String,
    #[allow(dead_code)]
    pub display_name: String,
    pub width: f64,
    pub height: f64,
    pub pickable: bool,
    pub summonable: bool,
    pub save: bool,
    pub tracking_chunks: i32,
    pub scale: f32,
    pub cubes: Vec<EntityCubeSpec>,
    pub ai: EntityAiMode,
    pub speed: f64,
    pub attack_damage: f32,
}

/// Build an articulated 1:1 humanoid cube rig (16 texels = 1 block, centered on X/Z = 0).
pub fn preset_humanoid_cubes(texture: &str, tint: u32, eye_tint: Option<u32>) -> Vec<EntityCubeSpec> {
    let mut cubes = vec![
        // Legs (y = 0..12)
        EntityCubeSpec {
            from: [-4.0, 0.0, -2.0],
            to: [0.0, 12.0, 2.0],
            pivot: [-2.0, 12.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::LeftLeg,
            emissive: false,
        },
        EntityCubeSpec {
            from: [0.0, 0.0, -2.0],
            to: [4.0, 12.0, 2.0],
            pivot: [2.0, 12.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::RightLeg,
            emissive: false,
        },
        // Torso (y = 12..24)
        EntityCubeSpec {
            from: [-4.0, 12.0, -2.0],
            to: [4.0, 24.0, 2.0],
            pivot: [0.0, 12.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::Body,
            emissive: false,
        },
        // Arms (y = 12..24)
        EntityCubeSpec {
            from: [-8.0, 12.0, -2.0],
            to: [-4.0, 24.0, 2.0],
            pivot: [-6.0, 22.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::LeftArm,
            emissive: false,
        },
        EntityCubeSpec {
            from: [4.0, 12.0, -2.0],
            to: [8.0, 24.0, 2.0],
            pivot: [6.0, 22.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::RightArm,
            emissive: false,
        },
        // Head (y = 24..32)
        EntityCubeSpec {
            from: [-4.0, 24.0, -4.0],
            to: [4.0, 32.0, 4.0],
            pivot: [0.0, 24.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::Head,
            emissive: false,
        },
    ];
    if let Some(et) = eye_tint {
        // Two glowing eyes on front face (+Z) of the head!
        cubes.push(EntityCubeSpec {
            from: [-3.0, 27.0, 3.8],
            to: [-1.0, 28.5, 4.2],
            pivot: [0.0, 24.0, 0.0],
            texture: "minecraft:block/white_concrete".into(),
            tint: et,
            role: ModelPartRole::Glow,
            emissive: true,
        });
        cubes.push(EntityCubeSpec {
            from: [1.0, 27.0, 3.8],
            to: [3.0, 28.5, 4.2],
            pivot: [0.0, 24.0, 0.0],
            texture: "minecraft:block/white_concrete".into(),
            tint: et,
            role: ModelPartRole::Glow,
            emissive: true,
        });
    }
    cubes
}

/// Build a creepy 3-block-tall elongated Dweller silhouette with long limbs & glowing eyes!
pub fn preset_tall_dweller_cubes(texture: &str, tint: u32, eye_tint: u32) -> Vec<EntityCubeSpec> {
    vec![
        // Elongated thin legs (y = 0..20)
        EntityCubeSpec {
            from: [-3.5, 0.0, -1.5],
            to: [-0.5, 20.0, 1.5],
            pivot: [-2.0, 20.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::LeftLeg,
            emissive: false,
        },
        EntityCubeSpec {
            from: [0.5, 0.0, -1.5],
            to: [3.5, 20.0, 1.5],
            pivot: [2.0, 20.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::RightLeg,
            emissive: false,
        },
        // Gaunt torso (y = 20..38)
        EntityCubeSpec {
            from: [-4.5, 20.0, -2.0],
            to: [4.5, 38.0, 2.0],
            pivot: [0.0, 20.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::Body,
            emissive: false,
        },
        // Unnaturally long arms reaching past knees (y = 14..38)
        EntityCubeSpec {
            from: [-7.5, 14.0, -1.5],
            to: [-4.5, 38.0, 1.5],
            pivot: [-6.0, 36.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::LeftArm,
            emissive: false,
        },
        EntityCubeSpec {
            from: [4.5, 14.0, -1.5],
            to: [7.5, 38.0, 1.5],
            pivot: [6.0, 36.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::RightArm,
            emissive: false,
        },
        // Head (y = 38..47)
        EntityCubeSpec {
            from: [-4.0, 38.0, -4.0],
            to: [4.0, 47.0, 4.0],
            pivot: [0.0, 38.0, 0.0],
            texture: texture.into(),
            tint,
            role: ModelPartRole::Head,
            emissive: false,
        },
        // Full-bright piercing eyes
        EntityCubeSpec {
            from: [-3.0, 41.5, 3.8],
            to: [-1.0, 43.0, 4.3],
            pivot: [0.0, 38.0, 0.0],
            texture: "minecraft:block/white_concrete".into(),
            tint: eye_tint,
            role: ModelPartRole::Glow,
            emissive: true,
        },
        EntityCubeSpec {
            from: [1.0, 41.5, 3.8],
            to: [3.0, 43.0, 4.3],
            pivot: [0.0, 38.0, 0.0],
            texture: "minecraft:block/white_concrete".into(),
            tint: eye_tint,
            role: ModelPartRole::Glow,
            emissive: true,
        },
    ]
}

static ENTITY_QUEUE: LazyLock<Mutex<Vec<CustomEntitySpec>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static ENTITY_IDS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static ENTITY_SPECS: LazyLock<Mutex<HashMap<String, CustomEntitySpec>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn queue_entity(spec: CustomEntitySpec) -> Result<(), String> {
    id::validate_owned_resource_location(&spec.id)?;
    if crate::registration_closed() {
        if is_entity_id(&spec.id) {
            if let Ok(mut map) = ENTITY_SPECS.lock() {
                map.insert(spec.id.clone(), spec);
            }
            return Ok(());
        }
        return Err(format!(
            "register_entity('{}') called after registration closed",
            spec.id
        ));
    }
    if let Ok(mut ids) = ENTITY_IDS.lock() {
        if !ids.insert(spec.id.clone()) {
            if let Ok(mut map) = ENTITY_SPECS.lock() {
                map.insert(spec.id.clone(), spec);
            }
            return Ok(());
        }
    }
    if let Ok(mut map) = ENTITY_SPECS.lock() {
        map.insert(spec.id.clone(), spec.clone());
    }
    ENTITY_QUEUE
        .lock()
        .map_err(|e| e.to_string())?
        .push(spec);
    Ok(())
}

pub fn is_entity_id(id: &str) -> bool {
    ENTITY_IDS
        .lock()
        .map(|s| s.contains(id))
        .unwrap_or(false)
}

pub fn take_entities() -> Vec<CustomEntitySpec> {
    ENTITY_QUEUE
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}

pub fn all_entities() -> Vec<CustomEntitySpec> {
    ENTITY_SPECS
        .lock()
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default()
}

pub fn get_spec(id: &str) -> Option<CustomEntitySpec> {
    ENTITY_SPECS.lock().ok()?.get(id).cloned()
}

// ---------------------------------------------------------------------------
// Sunrise `EntityRenderer` for Custom Lumen Entities / Dwellers
// ---------------------------------------------------------------------------

pub struct LumenEntityRenderer {
    pub entity_id: String,
}

impl LumenEntityRenderer {
    pub fn new(entity_id: String) -> Arc<Self> {
        Arc::new(Self { entity_id })
    }
}

impl EntityRenderer for LumenEntityRenderer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Result<(), String> {
        let Some(spec) = get_spec(&self.entity_id) else {
            return Ok(());
        };
        let saved_light = draw.light();

        draw.push();
        // Turn entity body to match yaw (0 = south)
        draw.rotate_about([0.0, 1.0, 0.0], -entity.yaw, [0.0, 0.0, 0.0]);
        if (spec.scale - 1.0).abs() > 1e-3 {
            draw.scale([spec.scale, spec.scale, spec.scale]);
        }

        // Subtle animated limb swing driven by age
        let swing_deg = (entity.age * 0.25).sin() * 24.0;
        let breathe_deg = (entity.age * 0.08).sin() * 3.0;

        for cube in &spec.cubes {
            draw.push();
            if cube.emissive {
                // Full-bright (sky 15, block 15) for piercing horror eyes in pitch darkness!
                draw.set_light((15 << 4) | (15 << 12));
            } else {
                draw.set_light(saved_light);
            }

            let pivot_blocks = [
                cube.pivot[0] / 16.0,
                cube.pivot[1] / 16.0,
                cube.pivot[2] / 16.0,
            ];
            match cube.role {
                ModelPartRole::Head | ModelPartRole::Glow => {
                    draw.rotate_about([1.0, 0.0, 0.0], entity.pitch, pivot_blocks);
                }
                ModelPartRole::LeftArm => {
                    draw.rotate_about([1.0, 0.0, 0.0], swing_deg + breathe_deg, pivot_blocks);
                }
                ModelPartRole::RightArm => {
                    draw.rotate_about([1.0, 0.0, 0.0], -swing_deg - breathe_deg, pivot_blocks);
                }
                ModelPartRole::LeftLeg => {
                    draw.rotate_about([1.0, 0.0, 0.0], -swing_deg, pivot_blocks);
                }
                ModelPartRole::RightLeg => {
                    draw.rotate_about([1.0, 0.0, 0.0], swing_deg, pivot_blocks);
                }
                ModelPartRole::Body => {}
            }

            let face = Some(CubeFace::new(&cube.texture));
            let faces = [face, face, face, face, face, face];
            let _ = draw.cube(cube.from, cube.to, faces, cube.tint);
            draw.pop();
        }

        draw.set_light(saved_light);
        draw.pop();
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Sunrise `EntityPart` — Server-Side AI Tick for Custom Lumen Entities
// ---------------------------------------------------------------------------

pub struct LumenEntityPart {
    pub entity_id: String,
}

#[mod_api::sunrise_part]
impl EntityPart for LumenEntityPart {
    fn general_entity_tick(&self, event: &mut GeneralEntityTickEvent<'_>) {
        let Some(spec) = get_spec(&self.entity_id) else {
            return;
        };
        if spec.ai == EntityAiMode::Idle {
            return;
        }
        let Some((ent, pos)) = event
            .subject
            .with_view(|view| (view.handle(), view.position()))
        else {
            return;
        };

        let host = event.subject.host();

        // Find closest real player
        let mut nearest: Option<(mod_api::EntityRef, [f64; 3], f64)> = None;
        for p in host.players().server_players() {
            if p.is_fake(host).unwrap_or(false) {
                continue;
            }
            let pe = p.entity();
            if let Some(pp) = pe.position(host) {
                let dx = pp[0] - pos[0];
                let dy = pp[1] - pos[1];
                let dz = pp[2] - pos[2];
                let d = (dx * dx + dy * dy + dz * dz).sqrt();
                if nearest.as_ref().is_none_or(|(_, _, bd)| d < *bd) {
                    nearest = Some((pe, pp, d));
                }
            }
        }

        let Some((target_ent, ppos, dist)) = nearest else {
            return;
        };
        let eye = [pos[0], pos[1] + spec.height * 0.85, pos[2]];
        let (yaw, pitch) = look_angles(eye, [ppos[0], ppos[1] + 1.62, ppos[2]]);
        let _ = ent.set_rotation(host, yaw, pitch);

        let dim = crate::energy::DEFAULT_DIM;
        let watched = check_entity_looking_at(host, dim, target_ent, eye, 64.0, 0.78, true)
            .is_some_and(|r| r.looking);

        let move_toward = match spec.ai {
            EntityAiMode::Idle => false,
            EntityAiMode::Stalk => dist > 14.0 && dist < 64.0,
            EntityAiMode::FreezeOnSight => !watched && dist > 1.8 && dist < 64.0,
            EntityAiMode::Chase => dist > 1.6 && dist < 64.0,
        };

        if move_toward && dist > 0.1 {
            let step = spec.speed.clamp(0.05, 0.65);
            let nx = pos[0] + ((ppos[0] - pos[0]) / dist) * step;
            let nz = pos[2] + ((ppos[2] - pos[2]) / dist) * step;
            let ny = pos[1] + ((ppos[1] - pos[1]).clamp(-0.25, 0.35));
            let _ = ent.teleport_to(host, [nx, ny, nz], Some([yaw, pitch]));
        }

        if spec.ai == EntityAiMode::Chase && dist <= 2.2 && spec.attack_damage > 0.0 {
            let _ = target_ent.hurt(host, "minecraft:mob_attack", spec.attack_damage, Some(ent), Some(ent));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_custom_dweller_entity_with_tall_preset() {
        let cubes = preset_tall_dweller_cubes("minecraft:block/black_concrete", 0x111111, 0xFF2222);
        assert_eq!(cubes.len(), 8);
        assert!(cubes.iter().filter(|c| c.emissive).count() == 2);

        queue_entity(CustomEntitySpec {
            id: "lumen:test_dweller/stalker".into(),
            display_name: "Cave Stalker".into(),
            width: 0.7,
            height: 2.9,
            pickable: true,
            summonable: true,
            save: false,
            tracking_chunks: 8,
            scale: 1.0,
            cubes,
            ai: EntityAiMode::FreezeOnSight,
            speed: 0.28,
            attack_damage: 6.0,
        })
        .expect("queue_entity");

        assert!(is_entity_id("lumen:test_dweller/stalker"));
        let spec = get_spec("lumen:test_dweller/stalker").expect("spec");
        assert_eq!(spec.id, "lumen:test_dweller/stalker");
        assert_eq!(spec.ai, EntityAiMode::FreezeOnSight);
    }
}
