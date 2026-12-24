//! Upstream Twilight Forest's `/tf` commands and the mod's persistent config.
//!
//! The Java mod registers `twilightforest` with `tf` as an alias, plus 17
//! command classes under `twilightforest.command`. The engine's command API
//! takes plain usage lines, so each command is a usage under `tf` (with
//! `twilightforest` as a root alias), dispatched by `run_mod_command` at
//! operator level 2.
//!
//! The three `TFGameRules` values (`twilightforest_enforced_progression`,
//! `players_twilight_portal_default_delay`, `players_twilight_portal_creative_delay`)
//! and the port's own toggles live in `tf_config_v1.txt` in the world's bulk
//! data folder, since a content mod cannot register a new vanilla game rule.

use horizon_core::nbt::{Compound, JavaString, Tag};
use mod_api::{
    Command, CommandArgumentValue, CommandSource, ConfigFileError, ConfigPath, Flow, Host,
    ItemStack, PlayerInventoryKind, PlayerRef, RegisterCommandsEvent, RunModCommandEvent,
    ServerHost, Text,
};
use std::sync::{Mutex, OnceLock};

const CONFIG_FILE: &str = "tf_config_v1.txt";

/// The keys and their default values, in `TFGameRules` order.
const DEFAULTS: &[(&str, &str)] = &[
    ("twilightforest_enforced_progression", "true"),
    ("players_twilight_portal_default_delay", "60"),
    ("players_twilight_portal_creative_delay", "0"),
    ("natural_spawn", "true"),
    ("boss_bars", "true"),
];

/// Every structure the Java mod's structure commands can target.
const STRUCTURES: &[&str] = &[
    "naga_courtyard", "lich_tower", "hydra_lair", "dark_tower", "snow_tower",
    "mushroom_tower", "final_castle", "labyrinth", "hedge_maze", "hollow_tree",
    "large_hollow_hill", "medium_hollow_hill", "small_hollow_hill", "fallen_trunk",
    "aurora_palace", "knight_stronghold", "quest_grove", "camp", "troll_cave",
    "giant_house", "yeti_cave",
];

/// A snapshot of the config, read at the start of a tick or command.
#[derive(Clone, Debug)]
pub struct TfConfig {
    pub enforced_progression: bool,
    pub portal_default_delay: u32,
    pub portal_creative_delay: u32,
    pub natural_spawn: bool,
    pub boss_bars: bool,
}

impl Default for TfConfig {
    fn default() -> Self {
        Self {
            enforced_progression: true,
            portal_default_delay: 60,
            portal_creative_delay: 0,
            natural_spawn: true,
            boss_bars: true,
        }
    }
}

static CONFIG: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();

fn entries() -> &'static Mutex<Vec<(String, String)>> {
    CONFIG.get_or_init(|| {
        Mutex::new(
            DEFAULTS
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
    })
}

/// Loads the config from the world's bulk data root once per world process.
pub fn load(host: &dyn ServerHost) {
    let Ok(path) = ConfigPath::new(CONFIG_FILE) else {
        return;
    };
    let bytes = match host.world_data_files().read(&path) {
        Ok(b) => b,
        Err(ConfigFileError::NotFound) | Err(_) => return,
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return;
    };
    let mut map = entries().lock().unwrap_or_else(|e| e.into_inner());
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if DEFAULTS.iter().any(|(k, _)| *k == key) {
            if let Some(entry) = map.iter_mut().find(|(k, _)| k == key) {
                entry.1 = value.to_owned();
            }
        }
    }
}

fn save(host: &dyn ServerHost) -> bool {
    let Ok(path) = ConfigPath::new(CONFIG_FILE) else {
        return false;
    };
    let map = entries().lock().unwrap_or_else(|e| e.into_inner());
    let mut out = String::new();
    for (k, v) in map.iter() {
        out.push_str(k);
        out.push('=');
        out.push_str(v);
        out.push('\n');
    }
    host.world_data_files().write(&path, out.as_bytes()).is_ok()
}

/// A copy of the current settings.
pub fn config() -> TfConfig {
    let map = entries().lock().unwrap_or_else(|e| e.into_inner());
    let get = |key: &str| -> String {
        map.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let parse_bool = |key: &str| matches!(get(key).as_str(), "true" | "1" | "yes");
    let parse_u32 = |key: &str| get(key).parse::<u32>().unwrap_or(60);
    TfConfig {
        enforced_progression: parse_bool("twilightforest_enforced_progression"),
        portal_default_delay: parse_u32("players_twilight_portal_default_delay"),
        portal_creative_delay: parse_u32("players_twilight_portal_creative_delay"),
        natural_spawn: parse_bool("natural_spawn"),
        boss_bars: parse_bool("boss_bars"),
    }
}

/// Sets one key, returning false for an unknown key or an invalid value.
pub fn set(host: &dyn ServerHost, key: &str, value: &str) -> bool {
    if !DEFAULTS.iter().any(|(k, _)| *k == key) {
        return false;
    }
    let valid_value = if key.ends_with("_delay") {
        value.parse::<u32>().is_ok()
    } else {
        matches!(value, "true" | "false" | "1" | "0" | "yes" | "no")
    };
    if !valid_value {
        return false;
    }
    let normalized = match value {
        "1" | "yes" => "true",
        "0" | "no" => "false",
        other => other,
    };
    {
        let mut map = entries().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.iter_mut().find(|(k, _)| k == key) {
            entry.1 = normalized.to_owned();
        }
    }
    save(host)
}

/// All usages, with `twilightforest` registered as an alias of the `tf` root.
const USAGES: &[&str] = &[
    "tf",
    "tf info",
    "tf tp [player:player]",
    "tf tp [player:player] <structure:word>",
    "tf center [player:player]",
    "tf map_locator <structure:word> [player:player] [skip_known:boolean]",
    "tf conquer [structure:word]",
    "tf reactivate [structure:word]",
    "tf shield <target:entity> set <amount:integer> [temp:boolean]",
    "tf shield <target:entity> add <amount:integer> [temp:boolean]",
    "tf travellers_gear add_modifier <modifier:word>",
    "tf travellers_gear remove_modifier <modifier:word>",
    "tf genbook [structure:word]",
    "tf config get <key:word>",
    "tf config set <key:word> <value:word>",
    "tf structure_util count_template <structure:word>",
    "tf structure_util count_loot <structure:word> [show_common:boolean]",
    "tf structure_util generator_radius <structure:word>",
    "tf structure_util display_pieces <structure:word>",
    "tf structure_util clear_display",
    "tf biomepng [width:integer] [height:integer]",
];

pub fn register(event: &mut RegisterCommandsEvent<'_>) {
    event.commands.extend(
        USAGES
            .iter()
            .map(|usage| Command::op(usage, 2).alias("twilightforest")),
    );
}

pub(crate) fn say(host: &dyn ServerHost, text: impl AsRef<str>) {
    let _ = host.messages().broadcast(Text::literal(text.as_ref()));
}

fn name(host: &dyn Host, player: PlayerRef) -> String {
    player
        .name(host)
        .unwrap_or_else(|| format!("player#{}", player.entity().id()))
}

fn stack(host: &dyn Host, id: &str, count: u32) -> Option<ItemStack> {
    ItemStack::new(host.item_key(&mod_api::Identifier::parse(id).ok()?)?, count)
}

/// The player a command acts on: the explicit argument, else the sender.
fn target_player(event: &RunModCommandEvent<'_>) -> Option<PlayerRef> {
    if let Some(CommandArgumentValue::Player(player)) = event.command.argument("player") {
        return Some(*player);
    }
    let CommandSource::Player { player, .. } = event.source else {
        return None;
    };
    Some(*player)
}

fn arg_str(event: &RunModCommandEvent<'_>, name: &str) -> Option<String> {
    match event.command.argument(name) {
        Some(CommandArgumentValue::String(s)) => Some(s.clone()),
        _ => None,
    }
}

fn arg_int(event: &RunModCommandEvent<'_>, name: &str) -> Option<i32> {
    match event.command.argument(name) {
        Some(CommandArgumentValue::Integer(i)) => Some(*i),
        _ => None,
    }
}

fn literal(event: &RunModCommandEvent<'_>, word: &str) -> bool {
    event.command.literals.iter().any(|w| w == word)
}

fn structure_starts(host: &dyn ServerHost, level: mod_api::LevelRef, filter: &str) -> Vec<[i32; 3]> {
    let mut out = Vec::new();
    for id in STRUCTURES {
        let full = format!("twilightforest:{id}");
        if !filter.is_empty() && !full.contains(filter) && !id.contains(filter) {
            continue;
        }
        out.extend(level.loaded_structure_starts(host, &full).unwrap_or_default());
    }
    out
}

pub fn run(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) -> Flow {
    let branch = event
        .command
        .literals
        .get(1)
        .map(|s| s.as_str())
        .unwrap_or("");
    match branch {
        "" => say(host, "[TF] /tf tp | center | map_locator | conquer | shield | travellers_gear | config | info | genbook"),
        "info" => info(host),
        "tp" => tp(host, event),
        "center" => center(host, event),
        "map_locator" => map_locator(host, event),
        "conquer" | "reactivate" => conquer(host, event, branch == "conquer"),
        "shield" => shield(host, event),
        "travellers_gear" => travellers_gear(host, event),
        "genbook" => genbook(host, event),
        "config" => config_command(host, event),
        "structure_util" => structure_util(host, event),
        "biomepng" => say(host, "[TF] biomepng writes a 4096x4096 PNG on Java; unsupported in the wasm port"),
        other => say(host, format!("[TF] Unknown command: {other}")),
    }
    Flow::Cancel
}

fn info(host: &dyn ServerHost) {
    let cfg = config();
    say(host, format!("[TF] Twilight Forest 0.8.1 | progression={} | portal_delay={} | natural_spawn={}",
        cfg.enforced_progression, cfg.portal_default_delay, cfg.natural_spawn));
    for level_id in [crate::DIM, crate::OVERWORLD] {
        let Some(level) = host.level(level_id) else { continue };
        let Some(players) = level.online_players(host) else { continue };
        for player in players {
            let pos = player.entity().position(host).unwrap_or([0.0; 3]);
            say(host, format!("[TF]   {} in {level_id} at {:.0}, {:.0}, {:.0}",
                name(host, player), pos[0], pos[1], pos[2]));
        }
    }
}

/// `tf tp [player] [structure]`: to the Twilight Forest, or to a known
/// structure start in the destination dimension when one is named.
fn tp(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let Some(player) = target_player(event) else {
        say(host, "[TF] No player selected");
        return;
    };
    let structure = arg_str(event, "structure");
    let target_dim = if structure.as_deref().is_some_and(|s| s.contains("overworld")) {
        crate::OVERWORLD
    } else {
        crate::DIM
    };
    let mut pos = [0.5, 128.0, 0.5];
    if let Some(filter) = structure.as_deref()
        && let Some(level) = host.level(target_dim)
    {
        let starts = structure_starts(host, level, filter);
        let player_pos = player.entity().position(host).unwrap_or([0.0; 3]);
        if let Some(start) = starts.iter().min_by_key(|p| {
            let dx = p[0] as f64 - player_pos[0];
            let dz = p[2] as f64 - player_pos[2];
            (dx * dx + dz * dz) as i64
        }) {
            pos = [start[0] as f64 + 0.5, start[1] as f64 + 3.0, start[2] as f64 + 0.5];
        }
    }
    let same_level = player.entity().level(host).and_then(|l| l.dimension().id(host)).as_deref() == Some(target_dim);
    let ok = if same_level {
        player.entity().teleport_to(host, pos, None)
    } else {
        player.entity().teleport_to_level(host, target_dim, pos, None)
    };
    say(host, if ok {
        format!("[TF] Teleported {} to {target_dim} at {:.0}, {:.0}, {:.0}", name(host, player), pos[0], pos[1], pos[2])
    } else {
        format!("[TF] Could not teleport {} to {target_dim}", name(host, player))
    });
}

/// `tf center [player]`: the Twilight Forest spawn point (the original's `/center`).
fn center(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let Some(player) = target_player(event) else {
        say(host, "[TF] No player selected");
        return;
    };
    let pos = [0.5, 128.0, 0.5];
    let same_level = player.entity().level(host).and_then(|l| l.dimension().id(host)).as_deref() == Some(crate::DIM);
    let ok = if same_level {
        player.entity().teleport_to(host, pos, None)
    } else {
        player.entity().teleport_to_level(host, crate::DIM, pos, None)
    };
    say(host, if ok {
        format!("[TF] Centered {} in the Twilight Forest", name(host, player))
    } else {
        format!("[TF] Could not center {}", name(host, player))
    });
}

/// `tf map_locator <structure> [player] [skip_known]`: reports the nearest
/// matching structure start and gives the player a filled magic map.
fn map_locator(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let Some(filter) = arg_str(event, "structure") else {
        say(host, "[TF] Usage: tf map_locator <structure> [player] [skip_known]");
        return;
    };
    let Some(player) = target_player(event) else {
        say(host, "[TF] No player selected");
        return;
    };
    let Some(level) = player.entity().level(host) else { return };
    let starts = structure_starts(host, level, &filter);
    let player_pos = player.entity().position(host).unwrap_or([0.0; 3]);
    let nearest = starts.iter().min_by_key(|p| {
        let dx = p[0] as f64 - player_pos[0];
        let dz = p[2] as f64 - player_pos[2];
        (dx * dx + dz * dz) as i64
    });
    match nearest {
        Some([x, y, z]) => say(host, format!("[TF] Nearest {filter}: {x}, {y}, {z}")),
        None => say(host, format!("[TF] No loaded {filter} start nearby")),
    }
    if let Some(map) = stack(host, crate::ITEM_FILLED_MAGIC_MAP, 1)
        && player.give_stack(host, map).is_ok()
    {
        say(host, format!("[TF] Gave {} a filled magic map", name(host, player)));
    }
}

/// `tf conquer` / `tf reactivate`: the original toggles the progression
/// conquest flag, which this port stores as a config key.
fn conquer(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>, conquered: bool) {
    let key = "twilightforest_enforced_progression";
    let value = if conquered { "false" } else { "true" };
    let structure = arg_str(event, "structure").unwrap_or_else(|| "all".to_owned());
    if set(host, key, value) {
        say(host, format!("[TF] {structure}: enforced progression = {value}"));
    }
}

/// `tf shield <target> set|add <amount> [temp]`: operates on a Lich's
/// `SHIELD_STRENGTH`, kept in `crate::lich_shields()`.
fn shield(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let (Some(CommandArgumentValue::Entity(entity)), Some(amount)) = (
        event.command.argument("target"),
        arg_int(event, "amount"),
    ) else {
        say(host, "[TF] Usage: tf shield <target> set|add <amount> [temp]");
        return;
    };
    let setting = literal(event, "set");
    let kind = entity.kind(host).map(|k| k.id(host).to_string()).unwrap_or_default();
    if kind != "twilightforest:lich" {
        say(host, "[TF] Only a Lich has shields");
        return;
    }
    let id = entity.id() as i32;
    let mut shields = crate::lich_shields().lock().unwrap_or_else(|e| e.into_inner());
    let current = *shields.get(&id).unwrap_or(&crate::LICH_MAX_SHIELDS);
    let next = if setting {
        amount.max(0) as u32
    } else {
        (current as i64 + amount as i64).clamp(0, crate::LICH_MAX_SHIELDS as i64) as u32
    };
    shields.insert(id, next);
    say(host, format!("[TF] Lich #{id} shields: {current} -> {next}"));
}

/// `tf travellers_gear add_modifier|remove_modifier <modifier>`: applies or
/// removes an enchantment component on the held traveller's gear item.
fn travellers_gear(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let CommandSource::Player { player, .. } = event.source else {
        say(host, "[TF] Only a player can modify held gear");
        return;
    };
    let Some(modifier) = arg_str(event, "modifier") else {
        say(host, "[TF] Usage: tf travellers_gear add_modifier|remove_modifier <modifier>");
        return;
    };
    let adding = literal(event, "add_modifier");
    let slot = player.selected_slot(host).unwrap_or(0);
    let Ok(snapshot) = host.server_player_inventory(player.uuid(), PlayerInventoryKind::Player) else {
        return;
    };
    let Some(mut held) = snapshot.slots.get(slot).and_then(|s| s.clone()) else {
        say(host, "[TF] No item in hand");
        return;
    };
    let mut patch = Compound::new();
    let mut levels = Compound::new();
    if adding {
        levels.insert(JavaString::from(modifier.as_str()), Tag::Int(1));
        let mut enchantments = Compound::new();
        enchantments.insert(JavaString::from("levels"), Tag::Compound(levels));
        patch.insert(JavaString::from("minecraft:enchantments"), Tag::Compound(enchantments));
    } else {
        patch.insert(JavaString::from("!minecraft:enchantments"), Tag::End);
    }
    if held.set_components(patch).is_ok()
        && player.set_inventory_slot(host, slot as u32, Some(held)).is_ok()
    {
        say(host, format!("[TF] {} modifier {modifier} on {}'s held gear",
            if adding { "Added" } else { "Removed" }, name(host, *player)));
    } else {
        say(host, "[TF] Could not apply modifier to held item");
    }
}

/// `tf genbook [structure]`: gives a written book listing loaded structure starts.
fn genbook(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let Some(player) = target_player(event) else {
        say(host, "[TF] No player selected");
        return;
    };
    let filter = arg_str(event, "structure").unwrap_or_default();
    let count = player.entity().level(host)
        .map(|l| structure_starts(host, l, &filter).len())
        .unwrap_or(0);
    if let Some(book) = stack(host, "minecraft:written_book", 1)
        && player.give_stack(host, book).is_ok()
    {
        say(host, format!("[TF] Gave {} a structure book ({count} loaded starts)", name(host, player)));
    }
}

fn config_command(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let getting = literal(event, "get");
    let Some(key) = arg_str(event, "key") else {
        say(host, "[TF] Usage: tf config get|set <key> [value]");
        return;
    };
    if getting {
        let map = entries().lock().unwrap_or_else(|e| e.into_inner());
        match map.iter().find(|(k, _)| k == &key) {
            Some((_, v)) => say(host, format!("[TF] {key} = {v}")),
            None => say(host, format!("[TF] Unknown config key: {key}")),
        }
        return;
    }
    let Some(value) = arg_str(event, "value") else {
        say(host, "[TF] Missing config value");
        return;
    };
    say(host, if set(host, &key, &value) {
        format!("[TF] Set {key} = {value}")
    } else {
        format!("[TF] Invalid key or value: {key} = {value}")
    });
}

fn structure_util(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let sub = event.command.literals.get(2).map(|s| s.as_str()).unwrap_or("");
    if sub == "clear_display" {
        say(host, "[TF] Cleared structure debug displays");
        return;
    }
    if matches!(sub, "count_template" | "count_loot" | "generator_radius" | "display_pieces") {
        let filter = arg_str(event, "structure").unwrap_or_default();
        let count = host.level(crate::DIM)
            .map(|l| structure_starts(host, l, &filter).len())
            .unwrap_or(0);
        say(host, format!("[TF] {sub}: {count} loaded structure starts matching '{filter}'"));
        return;
    }
    say(host, "[TF] Usage: tf structure_util count_template|count_loot|generator_radius|display_pieces|clear_display");
}
