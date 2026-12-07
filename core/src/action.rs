use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClickAction {
    PlayerCommand { command: String },
    ConsoleCommand { command: String },
    Message { text: String },
    Sound {
        sound: String,
        volume: f32,
        pitch: f32,
    },
    Teleport {
        world: String,
        x: f64,
        y: f64,
        z: f64,
        #[serde(default)]
        yaw: f32,
        #[serde(default)]
        pitch: f32,
    },
}

impl ClickAction {
    /// Parse click-action strings:
    /// - `[player] <cmd>`
    /// - `[console] <cmd>`
    /// - `[message] <minimessage>`
    /// - `[sound] <id> <vol> <pitch>`
    /// - `[teleport] <world> <x> <y> <z> [yaw] [pitch]`
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if let Some(rest) = strip_tag(trimmed, "[player]") {
            let cmd = rest.trim().trim_start_matches('/').to_string();
            if cmd.is_empty() {
                return Err("Expected command after [player].".to_string());
            }
            return Ok(Self::PlayerCommand { command: cmd });
        }
        if let Some(rest) = strip_tag(trimmed, "[console]") {
            let cmd = rest.trim().trim_start_matches('/').to_string();
            if cmd.is_empty() {
                return Err("Expected command after [console].".to_string());
            }
            return Ok(Self::ConsoleCommand { command: cmd });
        }
        if let Some(rest) = strip_tag(trimmed, "[message]") {
            let text = rest.trim().to_string();
            if text.is_empty() {
                return Err("Expected message text after [message].".to_string());
            }
            return Ok(Self::Message { text });
        }
        if let Some(rest) = strip_tag(trimmed, "[sound]") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() != 3 {
                return Err("Format: [sound] <sound_id> <volume> <pitch>".to_string());
            }
            let vol = parts[1].parse::<f32>().map_err(|_| "Invalid sound volume.")?;
            let pitch = parts[2].parse::<f32>().map_err(|_| "Invalid sound pitch.")?;
            return Ok(Self::Sound {
                sound: parts[0].to_string(),
                volume: vol,
                pitch,
            });
        }
        if let Some(rest) = strip_tag(trimmed, "[teleport]") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() != 4 && parts.len() != 6 {
                return Err("Format: [teleport] <world> <x> <y> <z> [yaw] [pitch]".to_string());
            }
            let x = parts[1].parse::<f64>().map_err(|_| "Invalid x coordinate.")?;
            let y = parts[2].parse::<f64>().map_err(|_| "Invalid y coordinate.")?;
            let z = parts[3].parse::<f64>().map_err(|_| "Invalid z coordinate.")?;
            let (yaw, pitch) = if parts.len() == 6 {
                (
                    parts[4].parse::<f32>().map_err(|_| "Invalid yaw.")?,
                    parts[5].parse::<f32>().map_err(|_| "Invalid pitch.")?,
                )
            } else {
                (0.0, 0.0)
            };
            return Ok(Self::Teleport {
                world: parts[0].to_string(),
                x,
                y,
                z,
                yaw,
                pitch,
            });
        }

        Err("Action must start with [player], [console], [message], [sound], or [teleport].".to_string())
    }

    pub fn describe(&self) -> String {
        match self {
            Self::PlayerCommand { command } => format!("[player] {command}"),
            Self::ConsoleCommand { command } => format!("[console] {command}"),
            Self::Message { text } => format!("[message] {text}"),
            Self::Sound {
                sound,
                volume,
                pitch,
            } => format!("[sound] {sound} {volume} {pitch}"),
            Self::Teleport {
                world,
                x,
                y,
                z,
                yaw,
                pitch,
            } => format!("[teleport] {world} {x:.1} {y:.1} {z:.1} {yaw:.0} {pitch:.0}"),
        }
    }
}

fn strip_tag<'a>(input: &'a str, tag: &str) -> Option<&'a str> {
    if input.len() >= tag.len() && input[..tag.len()].eq_ignore_ascii_case(tag) {
        Some(&input[tag.len()..])
    } else {
        None
    }
}

pub fn expand_actor_placeholders(raw: &str, player_name: &str, player_uuid: &str) -> String {
    raw.replace("{player}", player_name)
        .replace("{uuid}", player_uuid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_all_click_actions() {
        assert_eq!(
            ClickAction::parse("[player] /spawn").unwrap(),
            ClickAction::PlayerCommand {
                command: "spawn".to_string()
            }
        );
        assert_eq!(
            ClickAction::parse("[CONSOLE] give {player} apple 1").unwrap(),
            ClickAction::ConsoleCommand {
                command: "give {player} apple 1".to_string()
            }
        );
        assert_eq!(
            ClickAction::parse("[message] <gold>Hello {player}!</gold>").unwrap(),
            ClickAction::Message {
                text: "<gold>Hello {player}!</gold>".to_string()
            }
        );
        assert_eq!(
            ClickAction::parse("[sound] minecraft:entity.experience_orb.pickup 1.0 1.2").unwrap(),
            ClickAction::Sound {
                sound: "minecraft:entity.experience_orb.pickup".to_string(),
                volume: 1.0,
                pitch: 1.2
            }
        );
        assert_eq!(
            ClickAction::parse("[teleport] minecraft:overworld 0.5 64 0.5 90 0").unwrap(),
            ClickAction::Teleport {
                world: "minecraft:overworld".to_string(),
                x: 0.5,
                y: 64.0,
                z: 0.5,
                yaw: 90.0,
                pitch: 0.0
            }
        );
        assert!(ClickAction::parse("invalid action").is_err());
    }
}
