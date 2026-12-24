//! Twilight Forest signature behaviours that Java expresses in custom goals
//! (Quest Ram wool rewards, Troll cobblestone throws, Kobold bread theft, ...).
//! Driven per entity by `entity_tick_each` alongside the WASM goal sets in
//! `ai.rs`; cooldowns are keyed by `(entity id, species)` in server ticks.

use mod_api::{EntityRef, LevelRef, PlayerRef, ServerHost};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Signature-behaviour cooldowns, keyed by `(entity id, species)`, in the
/// mod's server tick counter. Every creature acts on its own cadence.
static COOLDOWNS: OnceLock<Mutex<HashMap<(u32, &'static str), u64>>> = OnceLock::new();

fn cooldowns() -> &'static Mutex<HashMap<(u32, &'static str), u64>> {
    COOLDOWNS.get_or_init(Default::default)
}

fn ready(id: u32, kind: &'static str, ticks: u64, period: u64) -> bool {
    let mut map = cooldowns().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, at| ticks.saturating_sub(*at) < 20_000);
    match map.get(&(id, kind)) {
        Some(at) if ticks.saturating_sub(*at) < period => false,
        _ => {
            map.insert((id, kind), ticks);
            true
        }
    }
}

/// Runs a command at `pos` inside the Twilight Forest, since the console's
/// own dimension is the Overworld.
fn run_at(host: &mut dyn ServerHost, pos: [f64; 3], command: &str) {
    let line = format!(
        "execute in {} positioned {:.2} {:.2} {:.2} run {}",
        crate::DIM, pos[0], pos[1], pos[2], command
    );
    let _ = host.commands().run_command(&line);
}

fn nearest_player(host: &dyn mod_api::Host, level: LevelRef, pos: [f64; 3], range: f64) -> Option<PlayerRef> {
    let mut best: Option<(f64, PlayerRef)> = None;
    for player in level.online_players(host)? {
        let Some(p) = player.entity().position(host) else { continue };
        let d = (p[0] - pos[0]).powi(2) + (p[1] - pos[1]).powi(2) + (p[2] - pos[2]).powi(2);
        if d <= range * range && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, player));
        }
    }
    best.map(|(_, p)| p)
}

/// The mod-specific goals Java expresses in code, approximated on the server
/// tick with the same triggers and cadences. Called every 20 ticks.
pub(crate) fn signature_tick(host: &mut dyn ServerHost, entity: EntityRef, kind: &str) {
    if !kind.starts_with("twilightforest:") { return };
    let Some(pos) = entity.position(host) else { return };
    let Some(level) = entity.level(host) else { return };
    let tick = crate::HYDRA_TICKS.load(std::sync::atomic::Ordering::Relaxed);
    let id = entity.id();
    let mob = host.mob(entity);
    let nearest = nearest_player(host, level, pos, 24.0);
    {
        match kind {
            "twilightforest:quest_ram" => {
                // QuestRamEatWoolGoal: eight coloured wools around the ram.
                if ready(id, "quest_ram", tick, 200) {
                    quest_ram(host, level, pos);
                }
            }
            "twilightforest:troll" => {
                // Troll's aiArrowAttack: hurls a cobblestone at a player.
                if let Some(player) = nearest
                    && ready(id, "troll", tick, 100)
                    && let Some(target) = player.entity().position(host)
                {
                    let [vx, vy, vz] = ballistic(pos, [target[0], target[1] + 1.0, target[2]], 0.9);
                    run_at(host, [pos[0], pos[1] + 2.2, pos[2]], &format!(
                        "summon minecraft:falling_block ~ ~ ~ {{BlockState:{{Name:\"minecraft:cobblestone\"}},Motion:[{vx:.3},{vy:.3},{vz:.3}],Time:1}}"
                    ));
                }
            }
            "twilightforest:kobold" => {
                // SeekBreadGoal: steals bread from a nearby player and runs.
                if let Some(player) = nearest
                    && ready(id, "kobold", tick, 300)
                    && steal_bread(host, player)
                {
                    if let Some(mob) = mob {
                        let _ = mob.set_navigation_speed(host, 1.4);
                    }
                    run_at(host, pos, "playsound minecraft:entity.item.pickup neutral @a ~ ~ ~ 1.0 1.0");
                }
            }
            "twilightforest:wraith" => {
                // Wraith's teleport: blinks near its target and hisses.
                if let Some(player) = nearest
                    && ready(id, "wraith", tick, 160)
                    && let Some(target) = player.entity().position(host)
                {
                    let dest = [target[0] + 2.0, target[1] + 1.0, target[2] - 2.0];
                    let _ = entity.teleport_to(host, dest, None);
                    run_at(host, dest, "playsound minecraft:entity.enderman.teleport hostile @a ~ ~ ~ 1.0 0.8");
                }
            }
            "twilightforest:death_tome" => {
                // DeathTome's curse: flies at the player and inflicts wither.
                if let Some(player) = nearest
                    && ready(id, "death_tome", tick, 240)
                    && let Some(mob) = mob
                    && let Some(target) = player.entity().position(host)
                {
                    let _ = mob.move_to(host, [target[0], target[1] + 1.0, target[2]], 1.1);
                    let line = format!("effect give {} minecraft:wither 8 0", player_name(host, player));
                    let _ = host.commands().run_command(&line);
                }
            }
            "twilightforest:minotaur" => {
                // Minotaur's ChargeAttackGoal: a burst of speed toward the target.
                if let Some(player) = nearest
                    && ready(id, "minotaur", tick, 140)
                    && let Some(mob) = mob
                    && let Some(target) = player.entity().position(host)
                {
                    let _ = mob.move_to(host, target, 1.8);
                    run_at(host, pos, "playsound minecraft:entity.ravager.attack hostile @a ~ ~ ~ 1.0 1.0");
                }
            }
            "twilightforest:yeti" => {
                // Yeti's snowball throw (the Alpha Yeti's is in boss_skills).
                if let Some(player) = nearest
                    && ready(id, "yeti", tick, 120)
                    && let Some(target) = player.entity().position(host)
                {
                    let [vx, vy, vz] = ballistic(pos, [target[0], target[1] + 1.0, target[2]], 1.2);
                    run_at(host, [pos[0], pos[1] + 1.5, pos[2]], &format!(
                        "summon minecraft:snowball ~ ~ ~ {{Motion:[{vx:.3},{vy:.3},{vz:.3}]}}"
                    ));
                }
            }
            "twilightforest:skeleton_druid" => {
                if ready(id, "skeleton_druid", tick, 600) {
                    run_at(host, pos, "summon minecraft:wolf ~2 ~ ~ {Tags:[\"nclrf_tf_summon\"]}");
                }
            }
            "twilightforest:mosquito_swarm" => {
                if let Some(player) = nearest
                    && ready(id, "mosquito_swarm", tick, 120)
                {
                    let line = format!("effect give {} minecraft:hunger 4 0", player_name(host, player));
                    let _ = host.commands().run_command(&line);
                }
            }
            "twilightforest:redcap" | "twilightforest:redcap_sapper" => {
                // RedcapShyGoal: backs away from a player looking at it.
                if let Some(player) = nearest
                    && ready(id, "redcap", tick, 60)
                    && let Some(mob) = mob
                    && let Some(target) = player.entity().position(host)
                {
                    let away = [pos[0] + (pos[0] - target[0]) * 0.5, pos[1], pos[2] + (pos[2] - target[2]) * 0.5];
                    let _ = mob.move_to(host, away, 1.1);
                }
            }
            _ => {}
        }
    }
}

fn ballistic(from: [f64; 3], to: [f64; 3], speed: f64) -> [f64; 3] {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1] - 1.5;
    let dz = to[2] - from[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
    [dx / len * speed, dy / len * speed + 0.15, dz / len * speed]
}

fn player_name(host: &dyn mod_api::Host, player: PlayerRef) -> String {
    player.name(host).unwrap_or_default()
}

/// Takes one bread out of the player's inventory, if any.
fn steal_bread(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let Ok(snap) = host.server_player_inventory(player.uuid(), mod_api::PlayerInventoryKind::Player) else {
        return false;
    };
    for (slot, stack) in snap.slots.iter().enumerate() {
        let Some(stack) = stack.as_ref() else { continue };
        if stack.item().id(host) == "minecraft:bread" {
            let next = match stack.count() {
                n if n > 1 => mod_api::ItemStack::new(stack.item(), n - 1),
                _ => None,
            };
            return player.set_inventory_slot(host, slot as u32, next).is_ok();
        }
    }
    false
}

/// The Quest Ram's eight-colour wool reward (QuestRamEatWoolGoal).
fn quest_ram(host: &mut dyn ServerHost, level: LevelRef, pos: [f64; 3]) {
    let [x, y, z] = [pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32];
    const WOOLS: [&str; 8] = [
        "minecraft:white_wool", "minecraft:orange_wool", "minecraft:magenta_wool", "minecraft:light_blue_wool",
        "minecraft:yellow_wool", "minecraft:lime_wool", "minecraft:pink_wool", "minecraft:gray_wool",
    ];
    let mut found = 0;
    for dx in -1..=1 {
        for dz in -1..=1 {
            if dx == 0 && dz == 0 { continue; }
            let Some(state) = level.block_state(host, [x + dx, y, z + dz]) else { continue };
            let id = state.block().id(host);
            if WOOLS.iter().any(|w| *w == id.as_str()) {
                found += 1;
            }
        }
    }
    if found >= 8 {
        run_at(host, pos, "give @p minecraft:diamond 3");
    }
}
