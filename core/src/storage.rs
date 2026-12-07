use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{Npc, NpcManager};

#[derive(Debug, Default, Serialize, Deserialize)]
struct NpcsDiskFile {
    #[serde(default)]
    npcs: BTreeMap<String, Npc>,
}

pub fn serialize_npcs(mgr: &NpcManager) -> Result<String, String> {
    let file = NpcsDiskFile {
        npcs: mgr.all().clone(),
    };
    serde_yaml::to_string(&file).map_err(|e| format!("Failed to serialize npcs.yml: {e}"))
}

pub fn deserialize_npcs(raw: &str) -> Result<NpcManager, String> {
    if raw.trim().is_empty() {
        return Ok(NpcManager::new());
    }
    let file: NpcsDiskFile =
        serde_yaml::from_str(raw).map_err(|e| format!("Invalid npcs.yml: {e}"))?;
    Ok(NpcManager::from_map(file.npcs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::ClickAction;

    #[test]
    fn roundtrip_npcs_yaml() {
        let mut mgr = NpcManager::new();
        let mut npc = Npc::new(
            "guide".to_string(),
            "villager".to_string(),
            "minecraft:overworld".to_string(),
            10.5,
            64.0,
            -5.5,
            180.0,
            0.0,
        );
        npc.glowing = true;
        npc.scale = 1.2;
        npc.actions
            .push(ClickAction::parse("[message] <green>Welcome {player}!</green>").unwrap());
        mgr.create(npc).unwrap();

        let yaml = serialize_npcs(&mgr).unwrap();
        let loaded = deserialize_npcs(&yaml).unwrap();
        let n = loaded.get("guide").unwrap();
        assert_eq!(n.entity_type, "minecraft:villager");
        assert!(n.glowing);
        assert_eq!(n.actions.len(), 1);
    }
}
