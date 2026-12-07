# beichen-npcs

Independent Rust/WASM lightweight click-command NPC plugin for BeichenMC with `/npc` management commands, floating `text_display` nameplates, look-at tracking, and YAML persistence.

Target runtime: **BeichenMC `v0.2.0-mc26.3`** (`beichenmc:plugin@0.14.0` + `beichenmc:arena@0.1.0` WIT / `wasm32-wasip2`).

## Features

- **Zero-AI lightweight entities**: spawns persistent, invulnerable, gravity-less, non-collidable entities (`entity.summon`, `entity.set-ai(false)`, `arena.set-mob-persistent(true)`) with optional floating `minecraft:text_display` nameplates.
- **Amortized look-at tracking**: rotates NPCs toward the nearest player within radius on a 5-tick (4 Hz) timer only when `lookat` is enabled and players are online, skipping updates smaller than 2 degrees.
- **Click actions**: `[player] <cmd>`, `[console] <cmd>`, `[message] <minimessage>`, `[sound] <id> <vol> <pitch>`, and `[teleport] <world> <x> <y> <z> [yaw] [pitch]` with `{player}`/`{uuid}` placeholders, per-player click cooldowns, and optional permission gates.
- **Zero-orphan lifecycle**: despawns both body and nameplate entities on `on-disable`, `remove`, and `reload`, and dynamically mutes interaction/damage listeners when 0 NPCs are active.

## Commands & Permissions

| Command | Permission | Description |
|---|---|---|
| `/npc create <name> [type]` | `npcs.admin` | Create an NPC at your position |
| `/npc remove <name>` | `npcs.admin` | Delete an NPC |
| `/npc list` / `/npc info <name>` | `npcs.list` / `npcs.info` | List or inspect NPCs |
| `/npc movehere <name>` / `/npc tp <name>` | `npcs.admin` | Move or teleport to an NPC |
| `/npc displayname\|type\|lookat\|scale\|glowing <name> <val>` | `npcs.admin` | Configure NPC appearance & behavior |
| `/npc action add\|remove\|list\|clear <name> [...]` | `npcs.admin` | Manage click actions |
| `/npc cooldown\|permission <name> <val>` | `npcs.admin` | Configure cooldown (ms) or permission gate |
| `/npc reload` | `npcs.admin` | Reload `npcs.yml` |

## Build & Test

```bash
rustup target add wasm32-wasip2
cargo build --release -p npcs --target wasm32-wasip2
```

Output component: `target/wasm32-wasip2/release/npcs.wasm` (deploy alongside `npcs/plugin.toml` renamed to `npcs.toml`).

### Host unit tests (`npcs-core`)

```bash
cargo test --target x86_64-pc-windows-gnu -p npcs-core
```

## Interoperability Notice

This is an independent Rust implementation built for BeichenMC. No upstream source code is copied or bundled. Not affiliated with or endorsed by FancyNpcs, Citizens, or their authors.

## License

MIT License (see `LICENSE`).
