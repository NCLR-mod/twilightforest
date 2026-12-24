//! Twilight Forest's enforced boss progression (`twilightforest_enforced_progression`).
//!
//! The Java mod gates each boss arena behind the previous boss's advancement
//! (`progress_naga`, `progress_lich`, ...). The carried 557 advancement files
//! are present, but their custom `twilightforest:hurt_boss` trigger is not
//! available to the engine, so this module keeps the kill/completion keys in
//! `tf_progress_v1.txt` and enforces the same order at boss spawners, while
//! also granting the vanilla kill criterion when a boss dies.

use mod_api::{
    ConfigPath, Host, LivingDeathEvent, PlayerAdvancementDoneEvent, PlayerRef, ServerHost, Text,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

const PROGRESS_FILE: &str = "tf_progress_v1.txt";

/// `(boss entity id, advancement key required before it, advancement key it unlocks)`.
const CHAIN: &[(&str, Option<&str>, &str)] = &[
    ("twilightforest:naga", None, "twilightforest:progress_naga"),
    ("twilightforest:lich", Some("twilightforest:progress_naga"), "twilightforest:progress_lich"),
    ("twilightforest:hydra", Some("twilightforest:progress_lich"), "twilightforest:progress_hydra"),
    ("twilightforest:ur_ghast", Some("twilightforest:progress_hydra"), "twilightforest:progress_ur_ghast"),
    ("twilightforest:snow_queen", Some("twilightforest:progress_ur_ghast"), "twilightforest:progress_glacier"),
    ("twilightforest:alpha_yeti", Some("twilightforest:progress_ur_ghast"), "twilightforest:progress_yeti"),
    ("twilightforest:minoshroom", Some("twilightforest:progress_naga"), "twilightforest:progress_troll"),
    ("twilightforest:knight_phantom", Some("twilightforest:progress_glacier"), "twilightforest:progress_knights"),
];

static EARNED: OnceLock<Mutex<HashMap<u128, HashSet<String>>>> = OnceLock::new();
static DIRTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn earned() -> &'static Mutex<HashMap<u128, HashSet<String>>> {
    EARNED.get_or_init(Default::default)
}

pub(crate) fn load(host: &dyn ServerHost) {
    let Ok(path) = ConfigPath::new(PROGRESS_FILE) else { return };
    let Ok(bytes) = host.world_data_files().read(&path) else { return };
    let Ok(text) = std::str::from_utf8(&bytes) else { return };
    let mut map = earned().lock().unwrap_or_else(|e| e.into_inner());
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(uuid), Some(key)) = (parts.next(), parts.next()) else { continue };
        let Ok(uuid) = uuid.parse::<u128>() else { continue };
        map.entry(uuid).or_default().insert(key.to_owned());
    }
}

fn save(host: &dyn ServerHost) {
    if !DIRTY.swap(false, std::sync::atomic::Ordering::Relaxed) { return; }
    let Ok(path) = ConfigPath::new(PROGRESS_FILE) else { return };
    let map = earned().lock().unwrap_or_else(|e| e.into_inner());
    let mut out = String::new();
    for (uuid, keys) in map.iter() {
        for key in keys {
            out.push_str(&format!("{uuid} {key}\n"));
        }
    }
    let _ = host.world_data_files().write(&path, out.as_bytes());
}

fn record(uuid: u128, key: &str) {
    if earned().lock().unwrap_or_else(|e| e.into_inner())
        .entry(uuid).or_default().insert(key.to_owned())
    {
        DIRTY.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

pub(crate) fn on_advancement(host: &mut dyn ServerHost, event: &mut PlayerAdvancementDoneEvent<'_>) {
    // The event carries the player's uuid and the advancement's id; record both
    // the bare id and the namespaced id so lookups match the carried files.
    let id = event.advancement.to_string();
    let bare = id.rsplit(':').next().unwrap_or(&id).to_owned();
    let uuid = event.player;
    record(uuid, &id);
    record(uuid, &bare);
    save(host);
}

/// Whether `player` has reached the prerequisite for `boss`.
pub(crate) fn unlocked(_host: &dyn ServerHost, player: PlayerRef, boss: &str) -> bool {
    if !crate::tf_commands::config().enforced_progression {
        return true;
    }
    let Some((_, Some(req), _)) = CHAIN.iter().find(|(id, _, _)| *id == boss) else {
        return true;
    };
    let bare = req.rsplit(':').next().unwrap_or(req);
    let map = earned().lock().unwrap_or_else(|e| e.into_inner());
    map.get(&player.uuid()).is_some_and(|keys| keys.contains(*req) || keys.contains(bare))
}

/// Announces that a boss spawner refused to activate.
pub(crate) fn blocked(host: &mut dyn ServerHost, player: PlayerRef, boss: &str) {
    let name = player.name(host).unwrap_or_default();
    let _ = host.commands().run_command(&format!(
        "tellraw {name} {{\"text\":\"[TF] 需要先击败前置 Boss 才能唤醒 {boss}\",\"color\":\"red\"}}"
    ));
}

/// Grants the kill criterion and records the boss's progression key when a
/// player kills a Twilight Forest boss.
pub(crate) fn on_boss_death(host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) {
    let Some((_, _, unlocks)) = CHAIN.iter().find(|(id, _, _)| *id == event.kind) else {
        return;
    };
    let Some(entity) = host.entity(event.entity) else { return };
    let Some(pos) = entity.position(host) else { return };
    let Some(level) = entity.level(host) else { return };
    let Some(players) = level.online_players(host) else { return };
    let Some(killer) = players.into_iter().filter(|p| {
        p.entity().position(host).is_some_and(|pp| {
            (pp[0] - pos[0]).powi(2) + (pp[1] - pos[1]).powi(2) + (pp[2] - pos[2]).powi(2) < 64.0 * 64.0
        })
    }).min_by_key(|p| {
        p.entity().position(host).map_or(i64::MAX, |pp| {
            ((pp[0] - pos[0]).powi(2) + (pp[1] - pos[1]).powi(2) + (pp[2] - pos[2]).powi(2)) as i64
        })
    }) else { return };
    let uuid = killer.uuid();
    record(uuid, unlocks);
    let bare = unlocks.rsplit(':').next().unwrap_or(unlocks);
    record(uuid, bare);
    let criterion = event.kind.rsplit(':').next().unwrap_or(event.kind);
    if let Ok(id) = mod_api::Identifier::parse(unlocks) {
        let _ = host.grant_advancement_criterion(killer, &id, criterion);
    }
    let _ = host.messages().broadcast(Text::literal(format!(
        "[TF] {} 已解锁 {bare}", killer.name(host).unwrap_or_default()
    )));
    save(host);
}
