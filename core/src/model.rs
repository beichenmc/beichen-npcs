use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::action::ClickAction;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Npc {
    pub name: String,
    pub display_name: String,
    pub entity_type: String,
    pub world: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    #[serde(default)]
    pub yaw: f32,
    #[serde(default)]
    pub pitch: f32,
    #[serde(default = "default_true")]
    pub look_at: bool,
    #[serde(default = "default_look_radius")]
    pub look_radius: f64,
    #[serde(default = "default_scale")]
    pub scale: f64,
    #[serde(default)]
    pub glowing: bool,
    #[serde(default = "default_cooldown_ms")]
    pub cooldown_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ClickAction>,
}

fn default_true() -> bool {
    true
}

fn default_look_radius() -> f64 {
    8.0
}

fn default_scale() -> f64 {
    1.0
}

fn default_cooldown_ms() -> u64 {
    500
}

impl Npc {
    pub fn new(
        name: String,
        entity_type: String,
        world: String,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
    ) -> Self {
        let canonical_type = if entity_type.contains(':') {
            entity_type.to_ascii_lowercase()
        } else {
            format!("minecraft:{}", entity_type.to_ascii_lowercase())
        };
        let display_name = format!("<gold>{name}</gold>");
        Self {
            name,
            display_name,
            entity_type: canonical_type,
            world,
            x,
            y,
            z,
            yaw,
            pitch,
            look_at: true,
            look_radius: default_look_radius(),
            scale: default_scale(),
            glowing: false,
            cooldown_ms: default_cooldown_ms(),
            permission: None,
            actions: Vec::new(),
        }
    }

    /// Approximate nameplate anchor height above feet, scaled by `self.scale`.
    pub fn nameplate_y(&self) -> f64 {
        self.y + 2.15 * self.scale.clamp(0.1, 16.0)
    }
}

pub fn normalize_npc_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 48 {
        return Err("NPC name must be 1..=48 characters.".to_string());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("NPC name may only contain letters, digits, '_' and '-'.".to_string());
    }
    Ok(trimmed)
}

/// Compute Minecraft `(yaw, pitch)` in degrees for an NPC at `(nx, ny, nz)` looking at `(tx, ty, tz)`.
pub fn look_angles(nx: f64, ny: f64, nz: f64, tx: f64, ty: f64, tz: f64) -> (f32, f32) {
    let dx = tx - nx;
    let dy = ty - ny;
    let dz = tz - nz;
    let horiz = (dx * dx + dz * dz).sqrt().max(1e-6);
    let yaw = (-dx.atan2(dz).to_degrees()) as f32;
    let pitch = (-dy.atan2(horiz).to_degrees()).clamp(-89.0, 89.0) as f32;
    (yaw, pitch)
}

/// Shortest angular difference in degrees between two angles.
pub fn angle_diff_deg(a: f32, b: f32) -> f32 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d.abs()
}

#[derive(Debug, Default, Clone)]
pub struct NpcManager {
    npcs: BTreeMap<String, Npc>,
}

impl NpcManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_map(npcs: BTreeMap<String, Npc>) -> Self {
        Self { npcs }
    }

    pub fn all(&self) -> &BTreeMap<String, Npc> {
        &self.npcs
    }

    pub fn get(&self, name: &str) -> Option<&Npc> {
        self.npcs.get(&name.trim().to_ascii_lowercase())
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Npc> {
        self.npcs.get_mut(&name.trim().to_ascii_lowercase())
    }

    pub fn create(&mut self, mut npc: Npc) -> Result<String, String> {
        let norm = normalize_npc_name(&npc.name)?;
        if self.npcs.contains_key(&norm) {
            return Err(format!("NPC '{norm}' already exists."));
        }
        npc.name = norm.clone();
        self.npcs.insert(norm.clone(), npc);
        Ok(norm)
    }

    pub fn remove(&mut self, name: &str) -> Option<Npc> {
        self.npcs.remove(&name.trim().to_ascii_lowercase())
    }

    pub fn any_look_at(&self) -> bool {
        self.npcs.values().any(|n| n.look_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_angles_cardinal_directions() {
        // Looking along +Z => yaw 0
        let (yaw_s, pitch_s) = look_angles(0.0, 64.0, 0.0, 0.0, 64.0, 5.0);
        assert!(angle_diff_deg(yaw_s, 0.0) < 0.01);
        assert!(pitch_s.abs() < 0.01);

        // Looking along +X => yaw -90
        let (yaw_e, _) = look_angles(0.0, 64.0, 0.0, 5.0, 64.0, 0.0);
        assert!(angle_diff_deg(yaw_e, -90.0) < 0.01);

        // Looking straight up => negative pitch
        let (_, pitch_up) = look_angles(0.0, 64.0, 0.0, 0.0, 74.0, 1.0);
        assert!(pitch_up < -45.0);
    }
}
