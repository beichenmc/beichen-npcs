#![forbid(unsafe_code)]
//! `npcs` — Independent Rust/WASM lightweight click-command NPC plugin for BeichenMC.
//!
//! Spawns zero-AI, invulnerable, persistent entities with optional floating `text_display`
//! nameplates, amortized look-at-nearest-player tracking, click-action execution with
//! per-player cooldowns, and clean zero-orphan despawn on disable.

use std::collections::HashMap;
use std::sync::LazyLock;

use beichen_plugin_bindings::Guest;
use beichen_plugin_bindings::bindings;
use beichen_plugin_bindings::bindings::arena;
use beichen_plugin_bindings::bindings::beichenmc::plugin::commands::{CommandSender, SenderKind};
use beichen_plugin_bindings::bindings::beichenmc::plugin::entity::{
    self, Billboard, DisplayContent, DisplaySpec, DisplayText, TextAlignment,
};
use beichen_plugin_bindings::bindings::beichenmc::plugin::events::{
    self, EntityRef, Event, EventKind, Hand,
};
use beichen_plugin_bindings::bindings::beichenmc::plugin::types::{
    ChatTarget, Location, Priority, Vec3,
};
use beichen_plugin_bindings::bindings::beichenmc::plugin::{
    clock, log, player, scheduler, server, storage,
};
use beichen_plugin_fmt::minimessage_to_json;
use npcs_core::action::{ClickAction, expand_actor_placeholders};
use npcs_core::format::{PREFIX, escape_mm, format_help, format_npc_info};
use npcs_core::model::{Npc, NpcManager, angle_diff_deg, look_angles};
use npcs_core::storage::{deserialize_npcs, serialize_npcs};
use parking_lot::Mutex;

const NPCS_FILE: &str = "npcs.yml";
const LOOK_PERIOD_TICKS: u32 = 5;
const MIN_LOOK_DELTA_DEG: f32 = 2.0;

struct SpawnedNpc {
    body_eid: i32,
    nameplate_eid: Option<i32>,
    last_yaw: f32,
    last_pitch: f32,
}

struct Runtime {
    manager: NpcManager,
    spawned: HashMap<String, SpawnedNpc>,
    eid_to_npc: HashMap<i32, String>,
    cooldowns: HashMap<(String, String), i64>,
    look_task: Option<u32>,
    dirty: bool,
}

impl Runtime {
    fn new() -> Self {
        Self {
            manager: NpcManager::new(),
            spawned: HashMap::new(),
            eid_to_npc: HashMap::new(),
            cooldowns: HashMap::new(),
            look_task: None,
            dirty: false,
        }
    }

    fn load_and_spawn(&mut self) {
        self.despawn_all();
        if let Some(bytes) = storage::read_file(NPCS_FILE) {
            if let Ok(raw) = std::str::from_utf8(&bytes) {
                match deserialize_npcs(raw) {
                    Ok(mgr) => self.manager = mgr,
                    Err(e) => log::log(log::Level::Warn, &format!("npcs: {e}")),
                }
            }
        }
        self.dirty = false;
        let names: Vec<String> = self.manager.all().keys().cloned().collect();
        for name in names {
            self.respawn_one(&name);
        }
        self.sync_listeners_and_tasks();
    }

    fn save(&mut self) {
        match serialize_npcs(&self.manager) {
            Ok(yaml) => {
                if let Err(e) = storage::write_file(NPCS_FILE, yaml.as_bytes()) {
                    log::log(log::Level::Error, &format!("npcs: save failed: {e}"));
                } else {
                    self.dirty = false;
                }
            }
            Err(e) => log::log(log::Level::Error, &format!("npcs: {e}")),
        }
    }

    fn despawn_one(&mut self, name: &str) {
        if let Some(sn) = self.spawned.remove(name) {
            self.eid_to_npc.remove(&sn.body_eid);
            entity::remove(sn.body_eid);
            if let Some(np_eid) = sn.nameplate_eid {
                entity::remove(np_eid);
            }
        }
    }

    fn despawn_all(&mut self) {
        for (_, sn) in self.spawned.drain() {
            entity::remove(sn.body_eid);
            if let Some(np_eid) = sn.nameplate_eid {
                entity::remove(np_eid);
            }
        }
        self.eid_to_npc.clear();
    }

    fn respawn_one(&mut self, name: &str) {
        self.despawn_one(name);
        let Some(npc) = self.manager.get(name).cloned() else {
            return;
        };

        let pos = Vec3 {
            x: npc.x,
            y: npc.y,
            z: npc.z,
        };
        let Some(body_eid) = entity::summon(&npc.world, &npc.entity_type, pos) else {
            log::log(
                log::Level::Warn,
                &format!(
                    "npcs: failed to summon '{}' (type={}) in {}",
                    npc.name, npc.entity_type, npc.world
                ),
            );
            return;
        };

        // Zero-AI, invulnerable, gravity-less, non-collidable, persistent entity.
        entity::set_ai(body_eid, false);
        entity::set_invulnerable(body_eid, true);
        entity::set_gravity(body_eid, false);
        entity::set_collidable(body_eid, false);
        entity::set_custom_name(body_eid, None, false);
        entity::set_attribute(body_eid, "minecraft:scale", npc.scale.clamp(0.1, 16.0));
        arena::set_mob_persistent(body_eid, true);
        arena::set_glowing(body_eid, npc.glowing);
        entity::teleport(
            body_eid,
            &Location {
                world: npc.world.clone(),
                pos,
                yaw: npc.yaw,
                pitch: npc.pitch,
            },
        );

        // Floating TextDisplay nameplate if display_name is non-empty.
        let nameplate_eid = if !npc.display_name.trim().is_empty() {
            let spec = DisplaySpec {
                content: Some(DisplayContent::Text(DisplayText {
                    text: minimessage_to_json(&npc.display_name),
                    line_width: 200,
                    background: 0x4000_0000,
                    text_opacity: -1,
                    shadow: true,
                    see_through: false,
                    default_background: false,
                    alignment: TextAlignment::Center,
                })),
                transform: None,
                billboard: Some(Billboard::Center),
                brightness: None,
                view_range: Some(1.0),
                shadow_radius: None,
                shadow_strength: None,
                width: None,
                height: None,
                glow_color: None,
                teleport_duration: None,
                interpolation_delay: None,
                interpolation_duration: None,
            };
            entity::spawn_display(
                &npc.world,
                Vec3 {
                    x: npc.x,
                    y: npc.nameplate_y(),
                    z: npc.z,
                },
                &spec,
            )
        } else {
            None
        };

        self.eid_to_npc.insert(body_eid, npc.name.clone());
        self.spawned.insert(
            npc.name,
            SpawnedNpc {
                body_eid,
                nameplate_eid,
                last_yaw: npc.yaw,
                last_pitch: npc.pitch,
            },
        );
    }

    fn sync_listeners_and_tasks(&mut self) {
        let has_npcs = !self.spawned.is_empty();
        events::set_listening(EventKind::EntityInteract, has_npcs);
        events::set_listening(EventKind::VillagerInteract, has_npcs);
        events::set_listening(EventKind::EntityDamage, has_npcs);

        let need_look = has_npcs && self.manager.any_look_at();
        if need_look && self.look_task.is_none() {
            self.look_task = Some(scheduler::run_task_timer(LOOK_PERIOD_TICKS, LOOK_PERIOD_TICKS));
        } else if !need_look {
            if let Some(tid) = self.look_task.take() {
                scheduler::cancel_task(tid);
            }
        }
    }

    fn tick_look_at(&mut self) {
        let players = server::online_players();
        if players.is_empty() {
            return;
        }
        for (name, sn) in &mut self.spawned {
            let Some(npc) = self.manager.get(name) else {
                continue;
            };
            if !npc.look_at {
                continue;
            }
            let max_dist_sq = npc.look_radius * npc.look_radius;
            let mut best: Option<(f64, f64, f64, f64)> = None;
            for p in &players {
                if p.world != npc.world {
                    continue;
                }
                let dx = p.x - npc.x;
                let dy = p.y - npc.y;
                let dz = p.z - npc.z;
                let d2 = dx * dx + dy * dy + dz * dz;
                if d2 <= max_dist_sq && best.is_none_or(|(bd2, _, _, _)| d2 < bd2) {
                    best = Some((d2, p.x, p.y, p.z));
                }
            }
            if let Some((_, px, py, pz)) = best {
                let (yaw, pitch) = look_angles(npc.x, npc.y + 1.6, npc.z, px, py + 1.6, pz);
                if angle_diff_deg(yaw, sn.last_yaw) >= MIN_LOOK_DELTA_DEG
                    || (pitch - sn.last_pitch).abs() >= MIN_LOOK_DELTA_DEG
                {
                    entity::teleport(
                        sn.body_eid,
                        &Location {
                            world: npc.world.clone(),
                            pos: Vec3 {
                                x: npc.x,
                                y: npc.y,
                                z: npc.z,
                            },
                            yaw,
                            pitch,
                        },
                    );
                    sn.last_yaw = yaw;
                    sn.last_pitch = pitch;
                }
            }
        }
    }
}

static RUNTIME: LazyLock<Mutex<Option<Runtime>>> = LazyLock::new(|| Mutex::new(None));

struct NpcsPlugin;

fn send_mm(target: ChatTarget, mm: &str) {
    server::send_chat(&target, &minimessage_to_json(mm));
}

fn reply_mm(sender: &CommandSender, mm: &str) {
    match sender.kind {
        SenderKind::Console => send_mm(ChatTarget::Console, mm),
        SenderKind::Player => {
            if let Some(ref pid) = sender.player {
                send_mm(ChatTarget::Player(pid.clone()), mm);
            }
        }
    }
}

fn has_perm(sender: &CommandSender, node: &str) -> bool {
    match sender.kind {
        SenderKind::Console => true,
        SenderKind::Player => sender.player.as_deref().is_some_and(|p| {
            player::has_permission(p, node)
                || player::has_permission(p, "npcs.*")
                || player::has_permission(p, "npcs.admin")
        }),
    }
}

fn require_player(sender: &CommandSender) -> Option<String> {
    if sender.kind != SenderKind::Player {
        reply_mm(sender, &format!("{PREFIX}<red>This command must be run by a player.</red>"));
        return None;
    }
    sender.player.clone()
}

fn execute_actions(player_id: &str, player_name: &str, actions: &[ClickAction]) {
    for action in actions {
        match action {
            ClickAction::PlayerCommand { command } => {
                let cmd = expand_actor_placeholders(command, player_name, player_id);
                let _ = player::perform_command(player_id, &cmd);
            }
            ClickAction::ConsoleCommand { command } => {
                let cmd = expand_actor_placeholders(command, player_name, player_id);
                server::run_command_as_console(&cmd);
            }
            ClickAction::Message { text } => {
                let msg = expand_actor_placeholders(text, player_name, player_id);
                send_mm(ChatTarget::Player(player_id.to_string()), &msg);
            }
            ClickAction::Sound {
                sound,
                volume,
                pitch,
            } => {
                server::play_sound(
                    &ChatTarget::Player(player_id.to_string()),
                    sound,
                    *volume,
                    *pitch,
                );
            }
            ClickAction::Teleport {
                world,
                x,
                y,
                z,
                yaw,
                pitch,
            } => {
                player::teleport_in(
                    player_id,
                    &Location {
                        world: world.clone(),
                        pos: Vec3 {
                            x: *x,
                            y: *y,
                            z: *z,
                        },
                        yaw: *yaw,
                        pitch: *pitch,
                    },
                );
            }
        }
    }
}

impl Guest for NpcsPlugin {
    fn on_enable() {
        let mut rt = Runtime::new();
        events::register(EventKind::EntityInteract, Priority::Low, true);
        events::register(EventKind::VillagerInteract, Priority::Low, true);
        events::register(EventKind::EntityDamage, Priority::Low, true);
        events::register(EventKind::WorldLoad, Priority::Monitor, false);
        events::register(EventKind::PlayerQuit, Priority::Monitor, false);
        rt.load_and_spawn();
        *RUNTIME.lock() = Some(rt);
        log::log(log::Level::Info, "beichen-npcs enabled.");
    }

    fn on_disable() {
        let mut guard = RUNTIME.lock();
        if let Some(rt) = guard.as_mut() {
            if let Some(tid) = rt.look_task.take() {
                scheduler::cancel_task(tid);
            }
            rt.despawn_all();
            if rt.dirty {
                rt.save();
            }
        }
        *guard = None;
    }

    fn on_event(_handler: u32, mut event: Event) -> Event {
        let mut actions_to_run: Option<(String, String, Vec<ClickAction>)> = None;

        {
            let mut guard = RUNTIME.lock();
            let Some(rt) = guard.as_mut() else {
                return event;
            };

            match &mut event {
                Event::PlayerQuit(ev) => {
                    rt.cooldowns.retain(|(p, _), _| p != &ev.player);
                }
                Event::WorldLoad(ev) => {
                    let names: Vec<String> = rt
                        .manager
                        .all()
                        .values()
                        .filter(|n| n.world == ev.world)
                        .map(|n| n.name.clone())
                        .collect();
                    for name in names {
                        rt.respawn_one(&name);
                    }
                    rt.sync_listeners_and_tasks();
                }
                Event::EntityDamage(ev) => {
                    if let EntityRef::Entity(eid) = ev.victim {
                        if rt.eid_to_npc.contains_key(&eid) {
                            ev.cancelled = true;
                        }
                    }
                }
                Event::VillagerInteract(ev) => {
                    if rt.eid_to_npc.contains_key(&ev.villager) {
                        ev.cancelled = true;
                    }
                }
                Event::EntityInteract(ev) => {
                    if let Some(npc_name) = rt.eid_to_npc.get(&ev.entity).cloned() {
                        ev.cancelled = true;
                        if ev.hand != Hand::MainHand {
                            return event;
                        }
                        if let Some(npc) = rt.manager.get(&npc_name).cloned() {
                            let now = clock::now_millis();
                            let cd_key = (ev.player.clone(), npc.name.clone());
                            if let Some(&until) = rt.cooldowns.get(&cd_key) {
                                if now < until {
                                    return event;
                                }
                            }
                            if let Some(ref perm) = npc.permission {
                                if !player::has_permission(&ev.player, perm) {
                                    send_mm(
                                        ChatTarget::Player(ev.player.clone()),
                                        &format!("{PREFIX}<red>You don't have permission to interact with this NPC.</red>"),
                                    );
                                    rt.cooldowns.insert(cd_key, now + npc.cooldown_ms as i64);
                                    return event;
                                }
                            }
                            rt.cooldowns.insert(cd_key, now + npc.cooldown_ms as i64);
                            if !npc.actions.is_empty() {
                                let pname = server::get_player_info(&ev.player)
                                    .map(|i| i.name)
                                    .unwrap_or_default();
                                actions_to_run = Some((ev.player.clone(), pname, npc.actions));
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // Execute click actions outside the mutex lock so commands can re-enter safely.
        if let Some((pid, pname, actions)) = actions_to_run {
            execute_actions(&pid, &pname, &actions);
        }

        event
    }

    fn on_command(sender: CommandSender, label: String, args: Vec<String>) -> bool {
        if !label.eq_ignore_ascii_case("npc") {
            return false;
        }
        handle_command(&sender, &args);
        true
    }

    fn on_tab_complete(sender: CommandSender, label: String, args: Vec<String>) -> Vec<String> {
        if !label.eq_ignore_ascii_case("npc") {
            return Vec::new();
        }
        let cur = args.last().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
        if args.len() <= 1 {
            let subs = [
                ("create", "npcs.admin"),
                ("remove", "npcs.admin"),
                ("list", "npcs.list"),
                ("info", "npcs.info"),
                ("movehere", "npcs.admin"),
                ("tp", "npcs.admin"),
                ("displayname", "npcs.admin"),
                ("type", "npcs.admin"),
                ("lookat", "npcs.admin"),
                ("scale", "npcs.admin"),
                ("glowing", "npcs.admin"),
                ("action", "npcs.admin"),
                ("cooldown", "npcs.admin"),
                ("permission", "npcs.admin"),
                ("reload", "npcs.admin"),
                ("help", "npcs.info"),
            ];
            return subs
                .into_iter()
                .filter(|(s, p)| s.starts_with(&cur) && has_perm(&sender, p))
                .map(|(s, _)| s.to_string())
                .collect();
        }

        let sub = args[0].to_ascii_lowercase();
        let guard = RUNTIME.lock();
        let Some(rt) = guard.as_ref() else {
            return Vec::new();
        };

        if sub == "action" {
            if args.len() == 2 {
                return ["add", "remove", "list", "clear"]
                    .into_iter()
                    .filter(|s| s.starts_with(&cur))
                    .map(str::to_string)
                    .collect();
            }
            if args.len() == 3 {
                return rt
                    .manager
                    .all()
                    .keys()
                    .filter(|k| k.starts_with(&cur))
                    .cloned()
                    .collect();
            }
            return Vec::new();
        }

        if args.len() == 2 && !matches!(sub.as_str(), "create" | "list" | "reload" | "help") {
            return rt
                .manager
                .all()
                .keys()
                .filter(|k| k.starts_with(&cur))
                .cloned()
                .collect();
        }

        if args.len() == 3 && matches!(sub.as_str(), "lookat" | "glowing") {
            return ["true", "false"]
                .into_iter()
                .filter(|b| b.starts_with(&cur))
                .map(str::to_string)
                .collect();
        }

        Vec::new()
    }

    fn on_task(task: u32) {
        let mut guard = RUNTIME.lock();
        if let Some(rt) = guard.as_mut() {
            if rt.look_task == Some(task) {
                rt.tick_look_at();
            }
        }
    }
}

fn handle_command(sender: &CommandSender, args: &[String]) {
    if args.is_empty() || args[0].eq_ignore_ascii_case("help") {
        for line in format_help() {
            reply_mm(sender, &line);
        }
        return;
    }

    let mut guard = RUNTIME.lock();
    let Some(rt) = guard.as_mut() else {
        return;
    };

    let sub = args[0].to_ascii_lowercase();
    match sub.as_str() {
        "list" => {
            if !has_perm(sender, "npcs.list") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if rt.manager.all().is_empty() {
                reply_mm(sender, &format!("{PREFIX}<gray>No NPCs defined.</gray>"));
            } else {
                let list: Vec<String> = rt
                    .manager
                    .all()
                    .values()
                    .map(|n| format!("<white>{}</white><gray>({})</gray>", escape_mm(&n.name), escape_mm(&n.entity_type)))
                    .collect();
                reply_mm(
                    sender,
                    &format!("{PREFIX}<green>NPCs ({}):</green> {}", list.len(), list.join("<gray>, </gray>")),
                );
            }
        }
        "info" => {
            if !has_perm(sender, "npcs.info") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc info <name></red>"));
                return;
            };
            if let Some(n) = rt.manager.get(name) {
                for line in format_npc_info(n) {
                    reply_mm(sender, &line);
                }
            } else {
                reply_mm(sender, &format!("{PREFIX}<red>NPC '{}' not found.</red>", escape_mm(name)));
            }
        }
        "create" => {
            if !has_perm(sender, "npcs.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(pid) = require_player(sender) else { return };
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc create <name> [type]</red>"));
                return;
            };
            let entity_type = args
                .get(2)
                .cloned()
                .unwrap_or_else(|| "minecraft:villager".to_string());
            let Some(loc) = player::position(&pid) else { return };
            let npc = Npc::new(
                name.clone(),
                entity_type,
                loc.world,
                loc.pos.x,
                loc.pos.y,
                loc.pos.z,
                loc.yaw,
                loc.pitch,
            );
            match rt.manager.create(npc) {
                Ok(norm) => {
                    rt.dirty = true;
                    rt.save();
                    rt.respawn_one(&norm);
                    rt.sync_listeners_and_tasks();
                    reply_mm(sender, &format!("{PREFIX}<green>Created NPC <white>{}</white>.</green>", escape_mm(&norm)));
                }
                Err(e) => reply_mm(sender, &format!("{PREFIX}<red>{}</red>", escape_mm(&e))),
            }
        }
        "remove" | "delete" => {
            if !has_perm(sender, "npcs.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc remove <name></red>"));
                return;
            };
            let key = name.trim().to_ascii_lowercase();
            rt.despawn_one(&key);
            if rt.manager.remove(&key).is_some() {
                rt.dirty = true;
                rt.save();
                rt.sync_listeners_and_tasks();
                reply_mm(sender, &format!("{PREFIX}<green>Removed NPC <white>{}</white>.</green>", escape_mm(&key)));
            } else {
                reply_mm(sender, &format!("{PREFIX}<red>NPC '{}' not found.</red>", escape_mm(name)));
            }
        }
        "movehere" => {
            if !has_perm(sender, "npcs.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(pid) = require_player(sender) else { return };
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc movehere <name></red>"));
                return;
            };
            let Some(loc) = player::position(&pid) else { return };
            let key = name.trim().to_ascii_lowercase();
            let Some(n) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>NPC '{}' not found.</red>", escape_mm(name)));
                return;
            };
            n.world = loc.world;
            n.x = loc.pos.x;
            n.y = loc.pos.y;
            n.z = loc.pos.z;
            n.yaw = loc.yaw;
            n.pitch = loc.pitch;
            rt.dirty = true;
            rt.save();
            rt.respawn_one(&key);
            reply_mm(sender, &format!("{PREFIX}<green>Moved NPC <white>{}</white> to your position.</green>", escape_mm(&key)));
        }
        "tp" | "teleport" => {
            if !has_perm(sender, "npcs.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(pid) = require_player(sender) else { return };
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc tp <name></red>"));
                return;
            };
            let Some(n) = rt.manager.get(name) else {
                reply_mm(sender, &format!("{PREFIX}<red>NPC '{}' not found.</red>", escape_mm(name)));
                return;
            };
            player::teleport_in(
                &pid,
                &Location {
                    world: n.world.clone(),
                    pos: Vec3 {
                        x: n.x,
                        y: n.y,
                        z: n.z,
                    },
                    yaw: n.yaw,
                    pitch: n.pitch,
                },
            );
            reply_mm(sender, &format!("{PREFIX}<green>Teleported to NPC <white>{}</white>.</green>", escape_mm(&n.name)));
        }
        "displayname" => {
            if !has_perm(sender, "npcs.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 3 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc displayname <name> <text...></red>"));
                return;
            }
            let key = args[1].trim().to_ascii_lowercase();
            let text = args[2..].join(" ");
            let Some(n) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>NPC '{}' not found.</red>", escape_mm(&args[1])));
                return;
            };
            n.display_name = if text.eq_ignore_ascii_case("none") {
                String::new()
            } else {
                text
            };
            rt.dirty = true;
            rt.save();
            rt.respawn_one(&key);
            reply_mm(sender, &format!("{PREFIX}<green>Updated display name of <white>{}</white>.</green>", escape_mm(&key)));
        }
        "type" => {
            if !has_perm(sender, "npcs.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 3 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc type <name> <entity_type></red>"));
                return;
            }
            let key = args[1].trim().to_ascii_lowercase();
            let ty = if args[2].contains(':') {
                args[2].to_ascii_lowercase()
            } else {
                format!("minecraft:{}", args[2].to_ascii_lowercase())
            };
            let Some(n) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>NPC '{}' not found.</red>", escape_mm(&args[1])));
                return;
            };
            n.entity_type = ty;
            rt.dirty = true;
            rt.save();
            rt.respawn_one(&key);
            reply_mm(sender, &format!("{PREFIX}<green>Updated type of <white>{}</white>.</green>", escape_mm(&key)));
        }
        "lookat" | "scale" | "glowing" | "cooldown" | "permission" => {
            if !has_perm(sender, "npcs.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 3 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc {sub} <name> <value></red>"));
                return;
            }
            let key = args[1].trim().to_ascii_lowercase();
            let val = &args[2];
            let Some(n) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>NPC '{}' not found.</red>", escape_mm(&args[1])));
                return;
            };
            let parse_bool = |s: &str| match s.to_ascii_lowercase().as_str() {
                "true" | "on" | "yes" => Some(true),
                "false" | "off" | "no" => Some(false),
                _ => None,
            };
            let mut need_respawn = false;
            let res: Result<(), String> = match sub.as_str() {
                "lookat" => match parse_bool(val) {
                    Some(b) => {
                        n.look_at = b;
                        Ok(())
                    }
                    None => Err("Expected true|false.".to_string()),
                },
                "glowing" => match parse_bool(val) {
                    Some(b) => {
                        n.glowing = b;
                        need_respawn = true;
                        Ok(())
                    }
                    None => Err("Expected true|false.".to_string()),
                },
                "scale" => match val.parse::<f64>() {
                    Ok(s) if s.is_finite() && s > 0.0 => {
                        n.scale = s.clamp(0.1, 16.0);
                        need_respawn = true;
                        Ok(())
                    }
                    _ => Err("Scale must be a positive number.".to_string()),
                },
                "cooldown" => match val.parse::<u64>() {
                    Ok(ms) => {
                        n.cooldown_ms = ms;
                        Ok(())
                    }
                    Err(_) => Err("Cooldown must be milliseconds (unsigned integer).".to_string()),
                },
                "permission" => {
                    n.permission = if val.eq_ignore_ascii_case("none") {
                        None
                    } else {
                        Some(val.clone())
                    };
                    Ok(())
                }
                _ => Ok(()),
            };
            match res {
                Ok(()) => {
                    rt.dirty = true;
                    rt.save();
                    if need_respawn {
                        rt.respawn_one(&key);
                    }
                    rt.sync_listeners_and_tasks();
                    reply_mm(sender, &format!("{PREFIX}<green>Updated <yellow>{sub}</yellow> on <white>{}</white>.</green>", escape_mm(&key)));
                }
                Err(e) => reply_mm(sender, &format!("{PREFIX}<red>{}</red>", escape_mm(&e))),
            }
        }
        "action" => {
            if !has_perm(sender, "npcs.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 3 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc action <add|remove|list|clear> <name> [...]</red>"));
                return;
            }
            let op = args[1].to_ascii_lowercase();
            let key = args[2].trim().to_ascii_lowercase();
            let Some(n) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>NPC '{}' not found.</red>", escape_mm(&args[2])));
                return;
            };
            match op.as_str() {
                "add" => {
                    if args.len() < 4 {
                        reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc action add <name> <[player]|[console]|[message]|[sound]|[teleport] ...></red>"));
                        return;
                    }
                    let raw = args[3..].join(" ");
                    match ClickAction::parse(&raw) {
                        Ok(act) => {
                            n.actions.push(act);
                            rt.dirty = true;
                            rt.save();
                            reply_mm(sender, &format!("{PREFIX}<green>Added action to <white>{}</white>.</green>", escape_mm(&key)));
                        }
                        Err(e) => reply_mm(sender, &format!("{PREFIX}<red>{}</red>", escape_mm(&e))),
                    }
                }
                "remove" => {
                    let Ok(idx) = args.get(3).and_then(|s| s.parse::<usize>().ok()).ok_or(()) else {
                        reply_mm(sender, &format!("{PREFIX}<red>Usage: /npc action remove <name> <index></red>"));
                        return;
                    };
                    if idx == 0 || idx > n.actions.len() {
                        reply_mm(sender, &format!("{PREFIX}<red>Index out of range (1..={}).</red>", n.actions.len()));
                        return;
                    }
                    n.actions.remove(idx - 1);
                    rt.dirty = true;
                    rt.save();
                    reply_mm(sender, &format!("{PREFIX}<green>Removed action {idx} from <white>{}</white>.</green>", escape_mm(&key)));
                }
                "list" => {
                    if n.actions.is_empty() {
                        reply_mm(sender, &format!("{PREFIX}<gray>NPC '{}' has no actions.</gray>", escape_mm(&key)));
                    } else {
                        reply_mm(sender, &format!("{PREFIX}<green>Actions for <white>{}</white>:</green>", escape_mm(&key)));
                        for (i, a) in n.actions.iter().enumerate() {
                            reply_mm(sender, &format!(" <gray>{}.</gray> <white>{}</white>", i + 1, escape_mm(&a.describe())));
                        }
                    }
                }
                "clear" => {
                    n.actions.clear();
                    rt.dirty = true;
                    rt.save();
                    reply_mm(sender, &format!("{PREFIX}<green>Cleared all actions on <white>{}</white>.</green>", escape_mm(&key)));
                }
                _ => reply_mm(sender, &format!("{PREFIX}<red>Expected add|remove|list|clear.</red>")),
            }
        }
        "reload" => {
            if !has_perm(sender, "npcs.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            rt.load_and_spawn();
            reply_mm(sender, &format!("{PREFIX}<green>Reloaded npcs.yml and respawned NPCs.</green>"));
        }
        _ => reply_mm(sender, &format!("{PREFIX}<red>Unknown subcommand. Use /npc help.</red>")),
    }
}

bindings::export!(NpcsPlugin with_types_in bindings);
