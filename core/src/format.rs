use crate::model::Npc;

pub const PREFIX: &str = "<dark_gray>[<green>NPCs</green>]</dark_gray> ";

pub fn escape_mm(input: &str) -> String {
    input.replace('<', "\\<")
}

pub fn format_npc_info(n: &Npc) -> Vec<String> {
    let mut lines = vec![
        format!(
            "{PREFIX}<green>NPC <white>{}</white></green> <gray>({})</gray>",
            escape_mm(&n.name),
            escape_mm(&n.entity_type)
        ),
        format!(
            "<gray>Display:</gray> <white>{}</white>",
            escape_mm(&n.display_name)
        ),
        format!(
            "<gray>Location:</gray> <white>{} ({:.2}, {:.2}, {:.2})</white>",
            escape_mm(&n.world),
            n.x,
            n.y,
            n.z
        ),
        format!(
            "<gray>Settings:</gray> <white>lookat={} (r={:.1}), scale={:.2}, glowing={}, cooldown={}ms, perm={}</white>",
            n.look_at,
            n.look_radius,
            n.scale,
            n.glowing,
            n.cooldown_ms,
            n.permission.as_deref().unwrap_or("(none)")
        ),
    ];
    if n.actions.is_empty() {
        lines.push("<gray>Actions:</gray> <white>(none)</white>".to_string());
    } else {
        lines.push(format!("<gray>Actions ({}):</gray>", n.actions.len()));
        for (i, a) in n.actions.iter().enumerate() {
            lines.push(format!(" <gray>{}.</gray> <white>{}</white>", i + 1, escape_mm(&a.describe())));
        }
    }
    lines
}

pub fn format_help() -> Vec<String> {
    vec![
        format!("{PREFIX}<green>Commands:</green>"),
        "<yellow>/npc create <name> [type]</yellow> <gray>- Spawn an NPC at your position</gray>".to_string(),
        "<yellow>/npc remove <name></yellow> <gray>- Delete an NPC</gray>".to_string(),
        "<yellow>/npc list | info <name></yellow> <gray>- List or inspect NPCs</gray>".to_string(),
        "<yellow>/npc movehere <name> | tp <name></yellow>".to_string(),
        "<yellow>/npc displayname <name> <text...></yellow>".to_string(),
        "<yellow>/npc type <name> <entity_type></yellow>".to_string(),
        "<yellow>/npc lookat <name> <true|false> | scale <name> <num> | glowing <name> <true|false></yellow>".to_string(),
        "<yellow>/npc action add <name> <[player]|[console]|[message]|[sound]|[teleport] ...></yellow>".to_string(),
        "<yellow>/npc action remove <name> <index> | list <name> | clear <name></yellow>".to_string(),
        "<yellow>/npc cooldown <name> <ms> | permission <name> <node|none></yellow>".to_string(),
        "<yellow>/npc reload</yellow> <gray>- Reload npcs.yml and respawn NPCs</gray>".to_string(),
    ]
}
