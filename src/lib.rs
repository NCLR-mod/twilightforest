//! The Twilight Forest for Horizon, behaviour side.
//!
//! Content (blocks, items, biomes, structures, recipes, loot) comes from the
//! carried files; this crate adds the Twilight Forest level, its original-style
//! portal (a 2x2 water pool ringed by nature blocks, opened by throwing a
//! diamond in) and the arrival portal. The level's terrain is the vanilla noise
//! generator with a data-driven noise-settings file (`twilightforest:tf_overworld`)
//! and a `Points` biome source over the carried Twilight Forest biomes; the
//! carried dimension type (`data/twilightforest/dimension_type/twilight_forest.json`)
//! supplies the twilight sky, clock and timelines.
//!
//! The portal behaves like the original mod's: neither block has a click
//! interaction. `Hooks::item_toss` notices a diamond thrown near a valid pool,
//! the landing check turns the water into the flat 2x2 portal, calls lightning
//! and plays the whoosh; `Hooks::player_move` notices a player standing in a
//! portal and schedules the trip, and `Hooks::scheduled_task` performs it after
//! the portal delay, landing the player on an existing portal or on a freshly
//! built 2x2 pool.
use mod_api::{self, *};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

mod ai;
mod boss;
mod cubes;
mod mobs;
mod progression;
mod render;
mod stations;
mod tf_commands;
mod uncraft_data;
mod world_data;
mod worldgen;

/// The book identity the recipe-book categories below are declared under,
/// kept from `register` because a hook cannot make one.
static RECIPE_BOOK: OnceLock<mod_api::RecipeBookTypeKey> = OnceLock::new();

const DIM: &str = "twilightforest:twilight_forest";
const OVERWORLD: &str = "minecraft:overworld";
const PORTAL: &str = "twilightforest:twilight_portal";
const PORTAL_STATE: &str = "twilightforest:twilight_portal[is_one_way=false]";
// A second block id with the same model and behaviour. The older client has a
// hard-coded return-to-Overworld check for `twilight_portal` itself, which
// fires before the mod's portal timer; using this id on portals created by the
// mod (and converting legacy portal blocks on first contact) keeps the mod's
// own 60-tick travel path working on old and new clients alike.
const PORTAL_SAFE: &str = "twilightforest:twilight_portal_safe";
const PORTAL_SAFE_STATE: &str = "twilightforest:twilight_portal_safe[is_one_way=false]";
const AIR: &str = "minecraft:air";
const DIAMOND: &str = "minecraft:diamond";
const WHOOSH: &str = "twilightforest:block.twilightforest.portal.whoosh";
const TRAVEL: &str = "minecraft:block.portal.travel";
const AMBIENT: &str = "minecraft:block.portal.ambient";

// The original mod's items with behaviour of their own. The magic maps are
// `minecraft:filled_map` items whose `minecraft:map_id` is one of the ids
// below: the server sends a 128x128 picture of the Twilight Forest around the
// player; the filled map's own screen then draws it in hand.
const ITEM_MAGIC_MAP: &str = "twilightforest:magic_map";
const ITEM_MAZE_MAP: &str = "twilightforest:maze_map";
const ITEM_ORE_MAP: &str = "twilightforest:ore_map";
const ITEM_BOSS_MAP: &str = "twilightforest:boss_map";
const ITEM_FILLED_MAGIC_MAP: &str = "twilightforest:filled_magic_map";
const ITEM_FILLED_MAZE_MAP: &str = "twilightforest:filled_maze_map";
const ITEM_FILLED_ORE_MAP: &str = "twilightforest:filled_ore_map";
const ITEM_FILLED_BOSS_MAP: &str = "twilightforest:filled_boss_map";
const ITEM_MOON_DIAL: &str = "twilightforest:moon_dial";
const ITEM_POCKET_WATCH: &str = "twilightforest:pocket_watch";

const MAP_ID_MAGIC: i32 = 9101;
const MAP_ID_MAZE: i32 = 9102;
const MAP_ID_ORE: i32 = 9103;
const MAP_ID_BOSS: i32 = 9104;

/// Explored 16x16 block cells per player UUID, persisted in
/// `tf_explored_v1.txt`; the magic map only paints cells the player has visited.
static EXPLORED: OnceLock<Mutex<HashMap<(u128, [i32; 2]), ()>>> = OnceLock::new();
static EXPLORED_DIRTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn explored() -> &'static Mutex<HashMap<(u128, [i32; 2]), ()>> {
    EXPLORED.get_or_init(Default::default)
}

fn load_explored(host: &dyn ServerHost) {
    let Ok(path) = ConfigPath::new("tf_explored_v1.txt") else { return };
    let Ok(bytes) = host.world_data_files().read(&path) else { return };
    let Ok(text) = std::str::from_utf8(&bytes) else { return };
    let mut map = explored().lock().unwrap_or_else(|e| e.into_inner());
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(uuid), Some(cx), Some(cz)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let (Ok(uuid), Ok(cx), Ok(cz)) = (uuid.parse::<u128>(), cx.parse::<i32>(), cz.parse::<i32>())
        else { continue };
        map.insert((uuid, [cx, cz]), ());
    }
}

fn save_explored(host: &dyn ServerHost) {
    if !EXPLORED_DIRTY.swap(false, std::sync::atomic::Ordering::Relaxed) { return; }
    let Ok(path) = ConfigPath::new("tf_explored_v1.txt") else { return };
    let map = explored().lock().unwrap_or_else(|e| e.into_inner());
    let mut out = String::new();
    for (uuid, [cx, cz]) in map.keys() {
        out.push_str(&format!("{uuid} {cx} {cz}\n"));
    }
    let _ = host.world_data_files().write(&path, out.as_bytes());
}

fn mark_explored(uuid: u128, pos: [f64; 3]) {
    let cell = [(pos[0].floor() as i32).div_euclid(16), (pos[2].floor() as i32).div_euclid(16)];
    if explored().lock().unwrap_or_else(|e| e.into_inner()).insert((uuid, cell), ()).is_some() {
        return;
    }
    EXPLORED_DIRTY.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Ticks of standing in a portal before the trip (the original's portal timer).
const PORTAL_DELAY: u32 = 60;
/// Ticks after a trip during which portals ignore the player, so the landing
/// portal does not throw them straight back.
const PORTAL_COOLDOWN: i64 = 40;
/// Ticks between a thrown diamond's position checks while it flies or floats
/// toward the pool. Short enough to beat the ten-tick pickup delay when the
/// diamond is dropped from inside the pool, repeated until it lands, despawns
/// or is picked up.
const CATALYST_CHECK_DELAY: u32 = 5;
const CATALYST_CHECKS: u32 = 40;

static PORTAL_PARTICLE: OnceLock<ParticleKey> = OnceLock::new();
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
/// token -> the thrown item entity and how many checks it has had.
static ITEM_TASKS: OnceLock<Mutex<HashMap<u64, (EntityRef, u32)>>> = OnceLock::new();
type Corner = [i32; 3];
type Pair = [Corner; 2]; // Overworld first, Twilight Forest second.
type Contact = (u128, String, Corner);
type Trip = (String, Corner, Option<Corner>, [f64; 3]);
static PLAYER_TASKS: OnceLock<Mutex<HashMap<u64, Contact>>> = OnceLock::new();
static PORTAL_TRIPS: OnceLock<Mutex<HashMap<u128, Trip>>> = OnceLock::new();
static OPEN_TASKS: OnceLock<Mutex<HashMap<u64, (String, Corner, ItemStack)>>> = OnceLock::new();
const OPEN_DELAY: u32 = 10;
static PORTAL_COOLDOWN_UNTIL: OnceLock<Mutex<HashMap<u128, i64>>> = OnceLock::new();

fn item_tasks() -> &'static Mutex<HashMap<u64, (EntityRef, u32)>> {
    ITEM_TASKS.get_or_init(Default::default)
}
fn player_tasks() -> &'static Mutex<HashMap<u64, Contact>> {
    PLAYER_TASKS.get_or_init(Default::default)
}
fn open_tasks() -> &'static Mutex<HashMap<u64, (String, Corner, ItemStack)>> {
    OPEN_TASKS.get_or_init(Default::default)
}
fn cooldowns() -> &'static Mutex<HashMap<u128, i64>> {
    PORTAL_COOLDOWN_UNTIL.get_or_init(Default::default)
}
fn portal_trips() -> &'static Mutex<HashMap<u128, Trip>> {
    PORTAL_TRIPS.get_or_init(Default::default)
}

// Read on travel only. The save owns the pairs, so all players use the same
// reverse mapping, even across relogs and integrated server world switches.
fn read_pairs(host: &dyn ServerHost) -> Option<Vec<Pair>> {
    let path = ConfigPath::new("portal_pairs_v1.txt").ok()?;
    let bytes = match host.world_data_files().read(&path) {
        Ok(b) => b,
        Err(ConfigFileError::NotFound) => return Some(Vec::new()),
        Err(_) => return None,
    };
    std::str::from_utf8(&bytes).ok()?.lines().map(|line| {
        let mut parts = line.split_whitespace();
        let mut pair = [[0i32; 3]; 2];
        for v in pair.iter_mut().flatten() {
            *v = parts.next()?.parse().ok()?;
            if v.unsigned_abs() > 30_000_000 { return None; }
        }
        parts.next().is_none().then_some(pair)
    }).collect()
}

fn save_pair(host: &dyn ServerHost, mut pairs: Vec<Pair>, pair: Pair) -> bool {
    if pairs.contains(&pair) { return true; }
    if pairs.iter().any(|p| p[0] == pair[0] || p[1] == pair[1]) { return false; }
    pairs.push(pair);
    let mut data = String::new();
    for [[x, y, z], [a, b, c]] in pairs {
        data.push_str(&format!("{x} {y} {z} {a} {b} {c}\n"));
    }
    ConfigPath::new("portal_pairs_v1.txt").is_ok_and(|path|
        host.world_data_files().write(&path, data.as_bytes()).is_ok())
}

/// Arrows fired from the Ice Bow and the Ender Bow, by entity id, until their
/// impact decides what they do.
static BOW_ARROWS: OnceLock<Mutex<HashMap<u32, &'static str>>> = OnceLock::new();

fn bow_arrows() -> &'static Mutex<HashMap<u32, &'static str>> {
    BOW_ARROWS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Arrows fired by the Seeker Bow: entity id, dimension and ticks it may home.
static SEEKER_ARROWS: OnceLock<Mutex<Vec<(u32, String, u32)>>> = OnceLock::new();

fn seeker_arrows() -> &'static Mutex<Vec<(u32, String, u32)>> {
    SEEKER_ARROWS.get_or_init(|| Mutex::new(Vec::new()))
}


/// The content chest blocks and the vanilla chest block entity type: the
/// `block_entity_type_add_blocks` hook makes every TF chest a real chest
/// (opening lid, container screen, saved items) instead of a static model.
const CHEST_BLOCK_IDS: &[&str] = &[
    "twilightforest:twilight_oak_chest",
    "twilightforest:canopy_chest",
    "twilightforest:dark_chest",
    "twilightforest:mangrove_chest",
    "twilightforest:mining_chest",
    "twilightforest:sorting_chest",
    "twilightforest:time_chest",
    "twilightforest:transformation_chest",
    "twilightforest:twilight_oak_trapped_chest",
    "twilightforest:canopy_trapped_chest",
    "twilightforest:dark_trapped_chest",
    "twilightforest:mangrove_trapped_chest",
    "twilightforest:mining_trapped_chest",
    "twilightforest:sorting_trapped_chest",
    "twilightforest:time_trapped_chest",
    "twilightforest:transformation_trapped_chest",
];

static CHEST_ENTITY_KEYS: OnceLock<Mutex<Option<(BlockEntityTypeKey, Vec<BlockKey>)>>> = OnceLock::new();

/// The cinder furnace joins `minecraft:furnace`'s block entity type, the way
/// the chests join `minecraft:chest`'s: the block keeps the furnace template's
/// factory, ticking and menu once its membership is declared.
static FURNACE_ENTITY_KEYS: OnceLock<Mutex<Option<(BlockEntityTypeKey, Vec<BlockKey>)>>> =
    OnceLock::new();

fn chest_entity_keys() -> &'static Mutex<Option<(BlockEntityTypeKey, Vec<BlockKey>)>> {
    CHEST_ENTITY_KEYS.get_or_init(|| Mutex::new(None))
}

/// `Lich.MAX_SHIELD_STRENGTH`: the shields a Lich starts with.
const LICH_MAX_SHIELDS: u32 = 6;
/// `TFDamageTypeTags.BREAKS_LICH_SHIELDS`: a hit of one of these takes a shield
/// when it is also stronger than two points, as the original's `hurtServer` asks.
const BREAKS_LICH_SHIELDS: &[&str] = &[
    "twilightforest:lich_bolt",
    "twilightforest:twilight_scepter",
    "minecraft:magic",
    "minecraft:indirect_magic",
    "minecraft:sonic_boom",
];
const LICH_SHIELD_BLOCK_SOUND: &str =
    "twilightforest:entity.twilightforest.fortification_shield.block";
const LICH_SHIELD_BREAK_SOUND: &str =
    "twilightforest:entity.twilightforest.fortification_shield.break";

/// The shields left on each Lich, by entity id (`Lich`'s `SHIELD_STRENGTH`).
static LICH_SHIELDS: OnceLock<Mutex<HashMap<i32, u32>>> = OnceLock::new();
/// Shield sounds the damage hook queued for the boss tick: (entity id, took the last shield).
static LICH_SHIELD_FX: OnceLock<Mutex<Vec<(i32, bool)>>> = OnceLock::new();

fn lich_shields() -> &'static Mutex<HashMap<i32, u32>> {
    LICH_SHIELDS.get_or_init(Default::default)
}

/// `Hydra`: seven heads at most, three at spawn, `HEAD_MAX_DAMAGE` of damage
/// takes one and `HEAD_RESPAWN_TICKS` brings it back.
const HYDRA_MAX_HEADS: u32 = 7;
const HYDRA_START_HEADS: u32 = 3;
const HYDRA_HEAD_DAMAGE: f32 = 120.0;
const HYDRA_HEAD_RESPAWN: u64 = 140;

/// One head's script state (`HydraHeadContainer.State`), in server ticks. The
/// engine has no per-head entity, so the seven heads share the boss body: the
/// first `active` heads live, the rest are severed (`DEAD`).
#[derive(Default, Clone, Copy)]
struct HydraHead {
    /// One of the `HEAD_*` constants below.
    state: u8,
    /// Server ticks spent in the current state.
    ticks: i32,
    /// The breath's aim point, tracking the target at
    /// `FLAME_BREATH_TRACKING_SPEED` per tick.
    aim: [f64; 3],
    /// The attack already struck (flame and bite hit once per state).
    hit: bool,
    /// Damage accumulated on this head (`HydraHeadContainer.damageTaken`).
    damage: f32,
}

#[derive(Default, Clone)]
struct HydraHeads {
    active: u32,
    damage: f32,
    /// Ticks at which a severed head grows back.
    regrow_at: Vec<u64>,
    /// `ticksSinceDamaged`: the idle self-heal starts after 1000.
    last_hurt: u64,
    /// The heads' own state machines, indexed by head number.
    heads: [HydraHead; HYDRA_MAX_HEADS as usize],
    /// Mortars in flight: `(landing tick, x, y, z, mega)`; the lob is a
    /// straight small flame, so the impact is scheduled when it launches.
    impacts: Vec<(u64, f64, f64, f64, bool)>,
}

/// `HydraHeadContainer.State`, as indices into the tables below.
const HEAD_IDLE: u8 = 0;
const HEAD_BITE_BEGINNING: u8 = 1;
const HEAD_BITE_READY: u8 = 2;
const HEAD_BITING: u8 = 3;
const HEAD_BITE_ENDING: u8 = 4;
const HEAD_FLAME_BEGINNING: u8 = 5;
const HEAD_FLAMING: u8 = 6;
const HEAD_FLAME_ENDING: u8 = 7;
const HEAD_MORTAR_BEGINNING: u8 = 8;
const HEAD_MORTAR_SHOOTING: u8 = 9;
const HEAD_MORTAR_ENDING: u8 = 10;
const HEAD_ATTACK_COOLDOWN: u8 = 11;
const HEAD_DEAD: u8 = 13;

/// The automatic chain: bite -> cooldown -> idle, flame -> cooldown -> idle,
/// mortar -> cooldown -> idle.
const HEAD_NEXT: [u8; 12] = [
    HEAD_IDLE,
    HEAD_BITE_READY,
    HEAD_BITING,
    HEAD_BITE_ENDING,
    HEAD_ATTACK_COOLDOWN,
    HEAD_FLAMING,
    HEAD_FLAME_ENDING,
    HEAD_ATTACK_COOLDOWN,
    HEAD_MORTAR_SHOOTING,
    HEAD_MORTAR_ENDING,
    HEAD_ATTACK_COOLDOWN,
    HEAD_IDLE,
];
/// `State.duration` for each state above.
const HEAD_DURATION: [i32; 12] = [10, 40, 80, 7, 40, 40, 100, 30, 40, 25, 30, 80];

/// A head's mouth is open through the flame and mortar attacks
/// (`getCurrentMouthOpen() > 0.5`); closed mouths shed all but 1/8 damage.
fn head_mouth_open(state: u8) -> bool {
    state == HEAD_FLAME_BEGINNING || state == HEAD_FLAMING || state == HEAD_MORTAR_SHOOTING
}

static HYDRA_HEADS: OnceLock<Mutex<HashMap<i32, HydraHeads>>> = OnceLock::new();
/// `(entity id, regrew)` sounds the damage hook queued for the boss tick.
static HYDRA_FX: OnceLock<Mutex<Vec<(i32, bool)>>> = OnceLock::new();
/// The mod's tick count for the head timers.
static HYDRA_TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn hydra_heads() -> &'static Mutex<HashMap<i32, HydraHeads>> {
    HYDRA_HEADS.get_or_init(Default::default)
}

fn hydra_ticks() -> u64 {
    HYDRA_TICKS.load(std::sync::atomic::Ordering::Relaxed)
}

/// `SnowQueen.Phase` (SUMMON, DROP, BEAM) and its timers, by entity id.
#[derive(Default, Clone, Copy)]
struct SnowPhase {
    phase: u8,
    ticks: u32,
    volleys: u32,
    /// Minions the SUMMON phase may still raise: the original summons a fixed
    /// number before it drops shields.
    summons: u32,
}

/// `UrGhast`'s per-boss script state: `UrGhastAttackGoal`'s counter, the
/// tantrum phase switch (`DATA_TANTRUM`, `damageUntilNextPhase`) and the
/// minion cadence, in server ticks.
#[derive(Default, Clone)]
struct UrGhastState {
    attack_timer: i32,
    tantrum: bool,
    damage_until_phase: f32,
    next_cry: i32,
    /// Server ticks since the last tantrum damage pulse.
    tantrum_cadence: u32,
    /// Server ticks since the last ghastling refill check.
    trap_cadence: u32,
    /// Fireballs in flight: `(impact tick, x, y, z)`; the bolt itself is a
    /// small flame and the power-1 blast is applied where it lands.
    impacts: Vec<(u64, f64, f64, f64)>,
}
static UR_GHAST: OnceLock<Mutex<HashMap<i32, UrGhastState>>> = OnceLock::new();
/// Boss ids whose tantrum just started (queued by the damage hook).
static UR_GHAST_FX: OnceLock<Mutex<Vec<i32>>> = OnceLock::new();
/// `damageUntilNextPhase`: 18 damage swings the phase either way.
const UR_GHAST_PHASE_DAMAGE: f32 = 18.0;

fn ur_ghast_states() -> &'static Mutex<HashMap<i32, UrGhastState>> {
    UR_GHAST.get_or_init(Default::default)
}

/// `ghast_trap` activations by block position: every fourth drops the boss.
static GHAST_TRAPS: OnceLock<Mutex<HashMap<(i32, i32, i32), u32>>> = OnceLock::new();

static SNOW_PHASE: OnceLock<Mutex<HashMap<i32, SnowPhase>>> = OnceLock::new();

/// `Lich.hurtServer`'s escape: a Lich hit often enough teleports to its target
/// (`teleportToNewTarget`) — 3 hits before phase 3, 6 in it, in the original.
static LICH_HITS: OnceLock<Mutex<HashMap<i32, u32>>> = OnceLock::new();
/// `(lich entity, attacker entity)` teleports the damage hook queued.
static LICH_TELEPORTS: OnceLock<Mutex<Vec<(i32, i32)>>> = OnceLock::new();

/// Count a hit on a Lich; the third one queues a teleport to the attacker.
fn lich_take_hit(id: i32, attacker: i32) {
    let mut hits = LICH_HITS.get_or_init(Default::default).lock()
        .unwrap_or_else(|e| e.into_inner());
    let count = hits.entry(id).or_insert(0);
    *count += 1;
    if *count >= 3 {
        *count = 0;
        drop(hits);
        LICH_TELEPORTS.get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((id, attacker));
    }
}

/// The live head whose mouth is open (`getCurrentMouthOpen() > 0.5`), if any.
/// The engine has no per-head hitbox, so this is the head the hit is attributed to.
fn hydra_open_head(id: i32) -> Option<usize> {
    let heads = hydra_heads().lock().unwrap_or_else(|e| e.into_inner());
    let state = heads.get(&id)?;
    state.heads[..state.active.min(HYDRA_MAX_HEADS) as usize]
        .iter()
        .position(|h| head_mouth_open(h.state))
}

/// `Hydra.attackEntityFromPart`'s armor check: is any of this boss's heads
/// mid-attack with its mouth open?
fn hydra_mouth_open(id: i32) -> bool {
    hydra_open_head(id).is_some()
}

/// `Hydra.hurt` + `HydraHeadContainer.addDamage`: each live head accumulates
/// its own damage, and one taking more than `HEAD_MAX_DAMAGE` (120) enters
/// `DYING` -> `DEAD`, regrowing after 140 ticks together with another dead head.
fn hydra_take_damage(id: i32, dealt: f32, open_head: Option<usize>) {
    if dealt <= 0.0 {
        return;
    }
    let now = hydra_ticks();
    let mut heads = hydra_heads().lock().unwrap_or_else(|e| e.into_inner());
    let state = heads.entry(id).or_default();
    if state.active == 0 && state.regrow_at.is_empty() {
        state.active = HYDRA_START_HEADS;
        for head in &mut state.heads {
            *head = HydraHead::default();
        }
    }
    state.last_hurt = now;
    let active = state.active.min(HYDRA_MAX_HEADS) as usize;
    // Prefer the open-mouth head; otherwise spread the hit across the live
    // heads by attributing it to the one that has taken the least damage.
    let target = open_head
        .filter(|i| *i < active)
        .or_else(|| state.heads[..active].iter().enumerate().min_by(|(_, a), (_, b)| a.damage.total_cmp(&b.damage)).map(|(i, _)| i));
    if let Some(i) = target {
        state.heads[i].damage += dealt;
        if state.heads[i].damage > HYDRA_HEAD_DAMAGE {
            state.heads[i] = HydraHead {
                state: HEAD_DEAD,
                ..Default::default()
            };
            state.regrow_at.push(now + HYDRA_HEAD_RESPAWN);
            // The original also picks one already-dead head to regrow with it.
            let other = state.heads[..HYDRA_MAX_HEADS as usize]
                .iter()
                .enumerate()
                .filter(|(j, h)| *j != i && h.state == HEAD_DEAD)
                .map(|(j, _)| j)
                .nth((next_spawn_random() % 7) as usize % 3);
            if let Some(other) = other {
                state.regrow_at.push(now + HYDRA_HEAD_RESPAWN);
            }
            if let Ok(mut fx) = HYDRA_FX.get_or_init(Default::default).lock() {
                fx.push((id, false));
            }
        }
    }
}

/// `UrGhast.hurtServer` + `switchPhase`: the tantrum takes a tenth of the
/// damage and every 18 points spent swings the phase either way.
fn ur_ghast_take_damage(id: i32, dealt: f32, container: &mut DamageContainer) {
    let mut states = ur_ghast_states().lock().unwrap_or_else(|e| e.into_inner());
    let state = states.entry(id).or_default();
    if state.tantrum {
        let _ = container.scale_original(0.1);
    }
    state.damage_until_phase -= container.new_damage();
    if state.damage_until_phase <= 0.0 {
        state.tantrum = !state.tantrum;
        state.damage_until_phase = UR_GHAST_PHASE_DAMAGE;
        if state.tantrum {
            state.next_cry = 30;
            UR_GHAST_FX
                .get_or_init(Default::default)
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(id);
        }
    }
}


/// The TF bosses' signature skills, ticked from the server: the Snow Queen's
/// ice beam (particles, slowness and magic damage in a cone), the Hydra's fire
/// breath (three heads, flame and poison) and the Lich's bolts and summoned
/// minions. The original AI is Java code the content API cannot express, so
/// these are the port's own approximations with the original shapes and
/// timings; the client sees the effects through the commands.
fn boss_skills_tick(host: &mut dyn ServerHost) {
    use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};
    static TICK: AtomicU32 = AtomicU32::new(0);
    let raw = TICK.fetch_add(1, AtomicOrdering::Relaxed);
    if raw % 5 != 0 {
        return;
    }
    // The skills tick every five server ticks; phases count in those units.
    let tick = raw / 5;
    for dim in [OVERWORLD, DIM] {
        let Some(level) = host.level(dim) else {
            continue;
        };
        let Some(entities) = level.all_entities(host) else {
            continue;
        };
        let level_entities: Vec<EntityRef> = entities.clone();
        let mut players: Vec<([f64; 3], String)> = Vec::new();
        for candidate in &entities {
            let is_player = candidate
                .kind(host)
                .is_some_and(|kind| kind.id(host) == "minecraft:player");
            if !is_player {
                continue;
            }
            if let (Some(position), Some(name)) = (candidate.position(host), candidate.name(host)) {
                players.push((position, name));
            }
        }
        for entity in &entities {
            let Some(kind) = entity.kind(host) else {
                continue;
            };
            let id = kind.id(host);
            if !id.starts_with("twilightforest:") {
                continue;
            }
            let Some(pos) = entity.position(host) else {
                continue;
            };
            let phase = tick.wrapping_add(entity.id());
            let (x, y, z) = (pos[0], pos[1], pos[2]);
            let at = format!("execute positioned {x} {y} {z} run ");
            match id.as_str() {
                "twilightforest:snow_queen" if phase % 20 == 0 => {
                    // `SnowQueen.Phase`: SUMMON (minions) -> DROP (ice shields
                    // fall) -> BEAM, each leaving for the next.
                    let (current, volleys) = {
                        let mut map = SNOW_PHASE.get_or_init(Default::default).lock()
                            .unwrap_or_else(|e| e.into_inner());
                        let state = map.entry(entity.id() as i32).or_insert(SnowPhase {
                            phase: 0,
                            ticks: 0,
                            volleys: 0,
                            summons: 4,
                        });
                        state.ticks += 20;
                        (state.phase, state.volleys)
                    };
                    let crystals = level_entities
                        .iter()
                        .filter(|e| {
                            e.kind(host)
                                .is_some_and(|k| k.id(host) == "twilightforest:ice_crystal")
                        })
                        .count();
                    let origin = [x, y + 2.4, z];
                    let mut target = None;
                    let mut best = 24.0 * 24.0;
                    for (player_pos, name) in &players {
                        let dx = player_pos[0] - origin[0];
                        let dy = player_pos[1] - origin[1];
                        let dz = player_pos[2] - origin[2];
                        let distance = dx * dx + dy * dy + dz * dz;
                        if distance < best {
                            best = distance;
                            target = Some((player_pos, name));
                        }
                    }
                    match current {
                        0 => {
                            // SUMMON: raise the fixed number of minions, then
                            // drop once the arena is clear.
                            let mut budget = 0;
                            {
                                let mut map = SNOW_PHASE.get_or_init(Default::default).lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                if let Some(state) = map.get_mut(&(entity.id() as i32)) {
                                    budget = state.summons;
                                }
                            }
                            if budget > 0 && crystals < 4 {
                                let mut raised = 0;
                                for (dx, dz) in [(3.0_f64, 3.0), (-3.0, 3.0)] {
                                    if raised >= budget {
                                        break;
                                    }
                                    if let Some(_) = level.spawn_mob(
                                        host,
                                        "twilightforest:ice_crystal",
                                        [x + dx, y, z + dz],
                                        SpawnReason::Command,
                                    ) {
                                        raised += 1;
                                    }
                                }
                                let mut map = SNOW_PHASE.get_or_init(Default::default).lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                if let Some(state) = map.get_mut(&(entity.id() as i32)) {
                                    state.summons = state.summons.saturating_sub(raised);
                                }
                            }
                            if budget == 0 && crystals == 0 {
                                let mut map = SNOW_PHASE.get_or_init(Default::default).lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                if let Some(state) = map.get_mut(&(entity.id() as i32))
                                    && state.ticks >= 120
                                {
                                    state.phase = 1;
                                    state.ticks = 0;
                                    state.volleys = 0;
                                }
                            }
                        }
                        1 => {
                            // DROP: `SnowQueenIceShield`s fall on the target and
                            // squish what they land on. The host's summon parser
                            // refuses a nested `BlockState`, so the shields read
                            // as an ice ring plus `SQUISH`-like damage.
                            let centre = target.map(|(pos, _)| *pos).unwrap_or([x, y, z]);
                            for index in 0..7 {
                                let angle = index as f64 * std::f64::consts::TAU / 7.0;
                                let (px, pz) = (
                                    centre[0] + angle.cos() * 3.0,
                                    centre[2] + angle.sin() * 3.0,
                                );
                                let _ = host.commands().run_command(&format!(
                                    "particle minecraft:item_snowball {px} {} {pz} 0.2 0.2 0.2 0.05 8",
                                    centre[1] + 10.0
                                ));
                            }
                            if let Some((_, name)) = target {
                                let _ = host.commands().run_command(&format!(
                                    "damage {name} 8 minecraft:magic"
                                ));
                                let _ = host.commands().run_command(&format!(
                                    "effect give {name} minecraft:slowness 40 1 true"
                                ));
                            }
                            let _ = host.commands().run_command(&format!(
                                "playsound minecraft:block.glass.break hostile @a {x} {y} {z} 1.0 1.0"
                            ));
                            let mut map = SNOW_PHASE.get_or_init(Default::default).lock()
                                .unwrap_or_else(|e| e.into_inner());
                            if let Some(state) = map.get_mut(&(entity.id() as i32)) {
                                state.volleys += 1;
                                if state.volleys >= 3 {
                                    state.phase = 2;
                                    state.ticks = 0;
                                    state.volleys = 0;
                                }
                            }
                            let _ = volleys;
                        }
                        _ => {
                            // BEAM: the ice beam, ending after five volleys.
                            if let Some((player_pos, name)) = target {
                                for step in 1..=9 {
                                    let a = step as f64 / 10.0;
                                    let px = origin[0] + (player_pos[0] - origin[0]) * a;
                                    let py = origin[1] + (player_pos[1] + 1.0 - origin[1]) * a;
                                    let pz = origin[2] + (player_pos[2] - origin[2]) * a;
                                    let _ = host.commands().run_command(&format!(
                                        "particle minecraft:end_rod {px} {py} {pz} 0 0 0 0 1"
                                    ));
                                    if step % 2 == 0 {
                                        let _ = host.commands().run_command(&format!(
                                            "particle minecraft:snowflake {px} {py} {pz} 0 0 0 0 1"
                                        ));
                                    }
                                }
                                let _ = host.commands().run_command(&format!(
                                    "effect give {name} minecraft:slowness 8 3 true"
                                ));
                                let _ = host.commands().run_command(&format!(
                                    "damage {name} 6 minecraft:magic"
                                ));
                                let _ = host.commands().run_command(&format!(
                                    "playsound minecraft:entity.illusioner.cast_spell hostile {name}"
                                ));
                            }
                            let mut map = SNOW_PHASE.get_or_init(Default::default).lock()
                                .unwrap_or_else(|e| e.into_inner());
                            if let Some(state) = map.get_mut(&(entity.id() as i32))
                                && state.ticks >= 100
                            {
                                state.phase = 0;
                                state.ticks = 0;
                            }
                        }
                    }
                }
                "twilightforest:minoshroom" if phase % 20 == 0 => {
                    // `Minoshroom`'s `ChargeAttackGoal(1.5f)` plus its ground
                    // slam: charge from range, hit what it reaches, then stomp.
                    let mut target = None;
                    let mut best = 24.0 * 24.0;
                    for (player_pos, name) in &players {
                        let dx = player_pos[0] - x;
                        let dy = player_pos[1] - y;
                        let dz = player_pos[2] - z;
                        let distance = dx * dx + dy * dy + dz * dz;
                        if distance < best {
                            best = distance;
                            target = Some((player_pos, name));
                        }
                    }
                    if let Some((_, name)) = target {
                        if best > 9.0 {
                            let _ = host.commands().run_command(&format!(
                                "execute positioned {x} {y} {z} as @e[type=twilightforest:minoshroom,distance=..2,limit=1] \
                                 run effect give @s minecraft:speed 2 2 true"
                            ));
                        } else {
                            // `GROUND_ATTACK`: the slam hits everything in reach.
                            let _ = host.commands().run_command(&format!(
                                "damage {name} 8 minecraft:mob_attack"
                            ));
                            let _ = host.commands().run_command(&format!(
                                "particle minecraft:block minecraft:red_mushroom_block {x} {y} {z} 1.2 0.4 1.2 0.05 24"
                            ));
                            let _ = host.commands().run_command(&format!(
                                "playsound minecraft:entity.ravager.attack hostile @a {x} {y} {z} 1.0 1.0"
                            ));
                        }
                    }
                }
                "twilightforest:knight_phantom" if phase % 40 == 0 => {
                    // `KnightPhantom` fights as a formation, not a single body:
                    // the squadron grows to six and each member charges with a
                    // short speed burst (the original's CHARGE formations).
                    let squad = level_entities
                        .iter()
                        .filter(|e| {
                            e.kind(host).is_some_and(|k| {
                                k.id(host) == "twilightforest:knight_phantom"
                            })
                        })
                        .count();
                    if squad < 6 {
                        let angle = squad as f64 * std::f64::consts::TAU / 6.0;
                        let _ = level.spawn_mob(
                            host,
                            "twilightforest:knight_phantom",
                            [x + angle.cos() * 6.0, y, z + angle.sin() * 6.0],
                            SpawnReason::Command,
                        );
                        let _ = host.commands().run_command(&format!(
                            "playsound minecraft:entity.vex.ambient hostile @a {x} {y} {z} 1.0 1.0"
                        ));
                    }
                    let _ = host.commands().run_command(&format!(
                        "execute positioned {x} {y} {z} as @e[type=twilightforest:knight_phantom,distance=..24] \
                         run effect give @s minecraft:speed 2 1 true"
                    ));
                }
                "twilightforest:knight_phantom" if phase % 20 == 10 => {
                    // `PhantomThrowWeaponGoal`: hurls a knight's weapon at the
                    // player; the port uses a damaging trident projectile.
                    if let Some((pos, name)) = players.iter().min_by(|a, b| {
                        let da = (a.0[0] - x).powi(2) + (a.0[2] - z).powi(2);
                        let db = (b.0[0] - x).powi(2) + (b.0[2] - z).powi(2);
                        da.total_cmp(&db)
                    }) {
                        let dx = pos[0] - x;
                        let dy = pos[1] + 1.0 - y;
                        let dz = pos[2] - z;
                        let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
                        let _ = host.commands().run_command(&format!(
                            "execute positioned {x} {y} {z} run summon minecraft:trident {:.2} {:.2} {:.2} \
                             {{Motion:[{:.3},{:.3},{:.3}],ShotFromCrossbow:1b,Damage:7.0f}}",
                            x, y + 1.0, z, dx / len * 1.1, dy / len * 1.1 + 0.1, dz / len * 1.1
                        ));
                        let _ = name;
                    }
                }
                "twilightforest:alpha_yeti" => {
                    // `AlphaYeti`: YetiTiredGoal (100 ticks) then YetiRampageGoal
                    // (180 ticks) with RangedAttackGoal's snowball spread.
                    let tired = phase % 280 < 20;
                    let _ = host.commands().run_command(&format!(
                        "execute positioned {x} {y} {z} as @e[type=twilightforest:alpha_yeti,distance=..2,limit=1] \
                         run effect give @s minecraft:{} 2 1 true",
                        if tired { "slowness" } else { "speed" }
                    ));
                    if !tired && phase % 40 == 0
                        && let Some((pos, _)) = players.iter().min_by(|a, b| {
                            let da = (a.0[0] - x).powi(2) + (a.0[2] - z).powi(2);
                            let db = (b.0[0] - x).powi(2) + (b.0[2] - z).powi(2);
                            da.total_cmp(&db)
                        })
                    {
                        let dx = pos[0] - x;
                        let dy = pos[1] + 1.0 - y;
                        let dz = pos[2] - z;
                        let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
                        for spread in [-0.18_f64, 0.0, 0.18] {
                            let (vx, vz) = (
                                (dx / len * 1.2 + -dz / len * spread),
                                (dz / len * 1.2 + dx / len * spread),
                            );
                            let _ = host.commands().run_command(&format!(
                                "execute positioned {x} {y} {z} run summon minecraft:snowball {:.2} {:.2} {:.2} \
                                 {{Motion:[{vx:.3},{:.3},{vz:.3}]}}",
                                x, y + 2.0, z, dy / len * 1.2 + 0.15
                            ));
                        }
                    }
                }
                "twilightforest:ur_ghast" => {
                    // `UrGhast.customServerAiStep` + `UrGhastAttackGoal`, ticked
                    // at five server ticks per pass. The activated `ghast_trap`
                    // blocks stand in for the POI scan.
                    let traps: Vec<[i32; 3]> = {
                        let map = GHAST_TRAPS.get_or_init(Default::default).lock()
                            .unwrap_or_else(|e| e.into_inner());
                        map.keys().map(|(x, y, z)| [*x, *y, *z]).collect()
                    };
                    let now = hydra_ticks();
                    let ghastlings: Vec<[f64; 3]> = level_entities
                        .iter()
                        .filter(|e| {
                            e.kind(host).is_some_and(|k| {
                                k.id(host) == "twilightforest:carminite_ghastling"
                            })
                        })
                        .filter_map(|e| e.position(host))
                        .collect();

                    // The damage hook queued a tantrum start: `startTantrum`'s
                    // lightning strike near the boss, then ghastlings at two
                    // of the traps (`spawnGhastsAtTraps`).
                    let tantrum_started = {
                        let queue = UR_GHAST_FX.get_or_init(Default::default);
                        let mut queue = queue.lock().unwrap_or_else(|e| e.into_inner());
                        let mut mine = false;
                        queue.retain(|id| {
                            if *id == entity.id() as i32 {
                                mine = true;
                                false
                            } else {
                                true
                            }
                        });
                        mine
                    };
                    if tantrum_started {
                        let angle = (next_spawn_random() % 360) as f64;
                        let (ox, oz) = (
                            x + angle.to_radians().cos() * 18.0,
                            z + angle.to_radians().sin() * 18.0,
                        );
                        let _ = host.commands().run_command(&format!(
                            "summon minecraft:lightning_bolt {ox:.1} {y:.1} {oz:.1}"
                        ));
                        for trap in traps.iter().take(2) {
                            let (tx, ty, tz) = (
                                trap[0] as f64 + 0.5,
                                trap[1] as f64 + 4.0,
                                trap[2] as f64 + 0.5,
                            );
                            let _ = host.commands().run_command(&format!(
                                "particle minecraft:flash {tx} {ty} {tz} 0 0 0 0 1"
                            ));
                            for i in 0..6 {
                                let (sx, sy, sz) = (
                                    tx + ((next_spawn_random() % 9) as f64 - 4.0),
                                    ty + (next_spawn_random() % 8) as f64,
                                    tz + ((next_spawn_random() % 9) as f64 - 4.0),
                                );
                                let _ = host.commands().run_command(&format!(
                                    "summon twilightforest:carminite_ghastling {sx:.1} {sy:.1} {sz:.1}"
                                ));
                            }
                            let _ = host.commands().run_command(&format!(
                                "playsound minecraft:entity.ghast.scream hostile @a {tx} {ty} {tz} 2.0 0.7"
                            ));
                        }
                    }

                    // One locked pass computes the state transitions; the
                    // commands run outside it.
                    enum GhastAction {
                        Cry,
                        TantrumPulse,
                        Refill,
                        Warn,
                        Shoot([f64; 3], String),
                    }
                    let (tantrum, absorb, actions) = {
                        let mut map = ur_ghast_states().lock().unwrap_or_else(|e| e.into_inner());
                        let state = map.entry(entity.id() as i32).or_default();
                        let mut actions: Vec<GhastAction> = Vec::new();

                        // `customServerAiStep`: ghastlings in the boss's own box
                        // are swallowed for 2 health each.
                        let mut absorbed = 0u32;
                        let ghast_impacts: Vec<[f64; 3]> = state
                            .impacts
                            .iter()
                            .filter(|(_, ix, iy, iz)| {
                                let dx = ix - x;
                                let dy = iy - y;
                                let dz = iz - z;
                                (dx * dx + dy * dy + dz * dz) < 4.0 * 4.0 && {
                                    absorbed += 1;
                                    true
                                }
                            })
                            .map(|(.., ix, iy, iz)| [*ix, *iy, *iz])
                            .collect();
                        let _ = ghast_impacts;

                        if state.tantrum {
                            // `isInTantrum`: no attacks, a cry every 20-50
                            // ticks and a tear pulse every 10.
                            state.attack_timer = 0;
                            state.next_cry -= 5;
                            if state.next_cry <= 0 {
                                state.next_cry = 20 + (next_spawn_random() % 31) as i32;
                                actions.push(GhastAction::Cry);
                            }
                            state.tantrum_cadence += 5;
                            if state.tantrum_cadence % 10 == 0 {
                                actions.push(GhastAction::TantrumPulse);
                            }
                            state.trap_cadence += 5;
                            if state.trap_cadence >= 100 {
                                state.trap_cadence = 0;
                                // `checkGhastsAtTraps`: refill when a trap has
                                // fewer than four ghastlings around it.
                                let starved = traps.iter().any(|trap| {
                                    let (tx, ty, tz) = (
                                        trap[0] as f64,
                                        trap[1] as f64,
                                        trap[2] as f64,
                                    );
                                    ghastlings
                                        .iter()
                                        .filter(|p| {
                                            let (dx, dy, dz) = (p[0] - tx, p[1] - ty, p[2] - tz);
                                            dx * dx + dy * dy + dz * dz < 16.0 * 16.0
                                        })
                                        .count()
                                        < 4
                                });
                                if starved {
                                    actions.push(GhastAction::Refill);
                                }
                            }
                        } else if let Some((pos, name)) = players
                            .iter()
                            .filter(|(p, _)| {
                                let (dx, dy, dz) = (p[0] - x, p[1] - y, p[2] - z);
                                dx * dx + dy * dy + dz * dz < 64.0 * 64.0
                            })
                            .min_by(|(a, _), (b, _)| {
                                let da = (a[0] - x) * (a[0] - x)
                                    + (a[1] - y) * (a[1] - y)
                                    + (a[2] - z) * (a[2] - z);
                                let db = (b[0] - x) * (b[0] - x)
                                    + (b[1] - y) * (b[1] - y)
                                    + (b[2] - z) * (b[2] - z);
                                da.total_cmp(&db)
                            })
                            .map(|(p, n)| ([p[0], p[1], p[2]], n.clone()))
                        {
                            // `UrGhastAttackGoal.tick` at five ticks per pass.
                            state.attack_timer += 5;
                            if state.attack_timer == 10 {
                                actions.push(GhastAction::Warn);
                            }
                            if state.attack_timer >= 20 {
                                state.attack_timer = -40;
                                actions.push(GhastAction::Shoot(pos, name));
                            }
                        } else if state.attack_timer > 0 {
                            state.attack_timer -= 5;
                        }
                        (state.tantrum, absorbed, actions)
                    };

                    for action in actions {
                        match action {
                            GhastAction::Cry => {
                                let _ = host.commands().run_command(&format!(
                                    "playsound twilightforest:entity.twilightforest.ur_ghast.tantrum hostile @a {x} {y} {z} 4.0 1.0"
                                ));
                                let _ = host.commands().run_command(&format!(
                                    "particle minecraft:falling_obsidian_tear {x} {y:.1} {z} 1.2 0.8 1.2 0.01 12",
                                    y = y + 3.0
                                ));
                            }
                            GhastAction::TantrumPulse => {
                                // `doTantrumDamageEffects`: 3 damage to players
                                // beneath the storm; the open-sky check is left
                                // to the host's distance gate.
                                let _ = host.commands().run_command(&format!(
                                    "execute positioned {x} {y} {z} as @a[distance=..16] run damage @s 3 twilightforest:ghast_tear"
                                ));
                                // The ghastlings below are sucked up too.
                                let _ = host.commands().run_command(&format!(
                                    "execute positioned {x} {y} {z} as @e[type=twilightforest:carminite_ghastling,distance=..8,limit=6] run tp @s ~ ~0.6 ~"
                                ));
                            }
                            GhastAction::Refill => {
                                for trap in traps.iter().take(2) {
                                    let (tx, ty, tz) = (
                                        trap[0] as f64 + 0.5,
                                        trap[1] as f64 + 4.0,
                                        trap[2] as f64 + 0.5,
                                    );
                                    for i in 0..6 {
                                        let (sx, sy, sz) = (
                                            tx + ((next_spawn_random() % 9) as f64 - 4.0),
                                            ty + (next_spawn_random() % 8) as f64,
                                            tz + ((next_spawn_random() % 9) as f64 - 4.0),
                                        );
                                        let _ = host.commands().run_command(&format!(
                                            "summon twilightforest:carminite_ghastling {sx:.1} {sy:.1} {sz:.1}"
                                        ));
                                    }
                                }
                            }
                            GhastAction::Warn => {
                                let _ = host.commands().run_command(&format!(
                                    "playsound twilightforest:entity.twilightforest.ur_ghast.warn hostile @a {x} {y} {z} 10.0 1.0"
                                ));
                            }
                            GhastAction::Shoot(pos, name) => {
                                let _ = host.commands().run_command(&format!(
                                    "playsound twilightforest:entity.twilightforest.ur_ghast.shoot hostile {name}"
                                ));
                                // `spitFireball`: one aimed bolt, two spread by
                                // a full +-8 on the aim vector's x and z.
                                let (dx, dy, dz) = (
                                    pos[0] + 0.5 - x,
                                    pos[1] + 1.0 - (y + 2.0),
                                    pos[2] + 0.5 - z,
                                );
                                let dist = (dx * dx + dy * dy + dz * dz).sqrt().max(1.0);
                                let spawn = 8.5_f64.min(dist * 0.8);
                                let (ux, uy, uz) = (dx / dist, dy / dist, dz / dist);
                                let (sx, sy, sz) = (x + ux * spawn, y + 2.0 + uy * spawn, z + uz * spawn);
                                let mut scheduled = Vec::new();
                                for spread in [(0.0_f64, 0.0), (8.0, 8.0), (-8.0, -8.0)] {
                                    let (vx, vy, vz) = (dx / dist + spread.0 * 0.1, dy / dist, dz / dist + spread.1 * 0.1);
                                    let len = (vx * vx + vy * vy + vz * vz).sqrt().max(0.01);
                                    let (vx, vy, vz) = (vx / len * 1.6, vy / len * 1.6, vz / len * 1.6);
                                    let _ = host.commands().run_command(&format!(
                                        "summon minecraft:small_fireball {sx:.2} {sy:.2} {sz:.2} {{Motion:[{vx:.3}d,{vy:.3}d,{vz:.3}d]}}"
                                    ));
                                }
                                // `UrGhastFireball`: a power-1 blast where the
                                // aimed bolt lands, ~dist/1.6 ticks away.
                                let flight = (dist / 1.6).ceil().max(5.0) as u64;
                                scheduled.push((now + flight, pos[0] + 0.5, pos[1] + 1.0, pos[2] + 0.5));
                                let mut map = ur_ghast_states().lock().unwrap_or_else(|e| e.into_inner());
                                if let Some(state) = map.get_mut(&(entity.id() as i32)) {
                                    state.impacts.extend(scheduled);
                                }
                            }
                        }
                    }

                    // Fireballs due: the power-1 blast, no terrain damage
                    // (`ExplosionInteraction.NONE`), fire where it hit.
                    let due: Vec<[f64; 3]> = {
                        let mut map = ur_ghast_states().lock().unwrap_or_else(|e| e.into_inner());
                        let Some(state) = map.get_mut(&(entity.id() as i32)) else {
                            return;
                        };
                        let mut landed = Vec::new();
                        state.impacts.retain(|(at, ix, iy, iz)| {
                            if *at <= now {
                                landed.push([*ix, *iy, *iz]);
                                false
                            } else {
                                true
                            }
                        });
                        landed
                    };
                    for [ix, iy, iz] in due {
                        let _ = host.commands().run_command(&format!(
                            "particle minecraft:explosion {ix:.1} {iy:.1} {iz:.1} 0.4 0.4 0.4 0.02 8"
                        ));
                        let _ = host.commands().run_command(&format!(
                            "playsound minecraft:entity.generic.explode hostile @a {ix:.1} {iy:.1} {iz:.1} 2.0 1.0"
                        ));
                        let _ = host.commands().run_command(&format!(
                            "execute positioned {ix:.1} {iy:.1} {iz:.1} as @a[distance=..3.5] run damage @s 5 minecraft:fireball"
                        ));
                        let _ = host.commands().run_command(&format!(
                            "execute positioned {ix:.1} {iy:.1} {iz:.1} as @a[distance=..3.5] run data merge entity @s {{Fire:100}}"
                        ));
                    }

                    if tantrum || absorb > 0 {
                        if absorb > 0 {
                            let _ = host.commands().run_command(&format!(
                                "execute positioned {x} {y} {z} as @e[type=twilightforest:carminite_ghastling,distance=..4,limit={absorb}] run kill @s"
                            ));
                            for _ in 0..absorb {
                                let _ = host.commands().run_command(&format!(
                                    "execute positioned {x} {y} {z} as @e[type=twilightforest:ur_ghast,distance=..6,limit=1] run effect give @s minecraft:instant_health 1 0 true"
                                ));
                            }
                        }
                    }
                    let _ = tantrum;
                }
                "twilightforest:hydra" => {
                    // `Hydra.customServerAiStep` + `HydraHeadContainer.tick`,
                    // ticked at five server ticks per pass: each live head runs
                    // its own bite/flame/mortar state machine.
                    let now = hydra_ticks();

                    // 1. Regrow severed heads and reset their machines.
                    {
                        let mut map = hydra_heads().lock().unwrap_or_else(|e| e.into_inner());
                        let state = map.entry(entity.id() as i32).or_default();
                        let mut grew = false;
                        while state.active < HYDRA_MAX_HEADS
                            && state.regrow_at.first().is_some_and(|at| *at <= now)
                        {
                            state.regrow_at.remove(0);
                            let index = state.active as usize;
                            state.active += 1;
                            state.heads[index] = HydraHead::default();
                            grew = true;
                        }
                        if grew
                            && let Ok(mut fx) = HYDRA_FX.get_or_init(Default::default).lock()
                        {
                            fx.push((entity.id() as i32, true));
                        }
                    }
                    // 2. The sever/regrow sounds the damage hook queued.
                    {
                        let queue = HYDRA_FX.get_or_init(Default::default);
                        let mut queue = queue.lock().unwrap_or_else(|e| e.into_inner());
                        let mut mine = Vec::new();
                        queue.retain(|(id, regrew)| {
                            if *id == entity.id() as i32 {
                                mine.push(*regrew);
                                false
                            } else {
                                true
                            }
                        });
                        for regrew in mine {
                            let sound = if regrew {
                                "twilightforest:entity.twilightforest.hydra.growl"
                            } else {
                                "twilightforest:entity.twilightforest.hydra.hurt"
                            };
                            let _ = host.commands().run_command(&format!(
                                "playsound {sound} hostile @a {x} {y} {z} 1.0 1.0"
                            ));
                            let _ = host.commands().run_command(&format!(
                                "particle minecraft:crit {x} {head_y:.1} {z} 1.2 1.0 1.2 0.1 24",
                                head_y = y + 4.0
                            ));
                        }
                    }
                    // 3. The idle self-heal: one health per five ticks after
                    // 1000 without damage (`TICKS_BEFORE_HEALING`).
                    {
                        let starving = hydra_heads().lock().unwrap_or_else(|e| e.into_inner())
                            .get(&(entity.id() as i32))
                            .is_some_and(|state| now.saturating_sub(state.last_hurt) > 1000);
                        if starving {
                            let _ = host.commands().run_command(&format!(
                                "execute positioned {x} {y} {z} as @e[type=twilightforest:hydra,distance=..8,limit=1] run effect give @s minecraft:regeneration 8 4 true"
                            ));
                        }
                    }

                    // 4. Target: the nearest player within 48
                    // (`getNearestPlayer(this, 48)`).
                    let target = players
                        .iter()
                        .filter(|(p, _)| {
                            let (dx, dy, dz) = (p[0] - x, p[1] - y, p[2] - z);
                            dx * dx + dy * dy + dz * dz < 48.0 * 48.0
                        })
                        .min_by(|(a, _), (b, _)| {
                            let da = (a[0] - x) * (a[0] - x)
                                + (a[1] - y) * (a[1] - y)
                                + (a[2] - z) * (a[2] - z);
                            let db = (b[0] - x) * (b[0] - x)
                                + (b[1] - y) * (b[1] - y)
                                + (b[2] - z) * (b[2] - z);
                            da.total_cmp(&db)
                        })
                        .map(|(p, n)| ([p[0], p[1], p[2]], n.clone()));

                    // 5. Mortars in flight land on schedule.
                    let due: Vec<(f64, f64, f64)> = {
                        let mut map = hydra_heads().lock().unwrap_or_else(|e| e.into_inner());
                        let Some(state) = map.get_mut(&(entity.id() as i32)) else {
                            return;
                        };
                        let mut landed = Vec::new();
                        state.impacts.retain(|(at, ix, iy, iz, _)| {
                            if *at <= now {
                                landed.push((*ix, *iy, *iz));
                                false
                            } else {
                                true
                            }
                        });
                        landed
                    };
                    for (ix, iy, iz) in due {
                        // `HydraMortar.detonate` without the blast: an 18-point
                        // fire burst in one block.
                        let _ = host.commands().run_command(&format!(
                            "particle minecraft:explosion {ix:.1} {iy:.1} {iz:.1} 0.3 0.3 0.3 0.02 6"
                        ));
                        let _ = host.commands().run_command(&format!(
                            "playsound minecraft:entity.generic.explode hostile @a {ix:.1} {iy:.1} {iz:.1} 1.0 1.0"
                        ));
                        let _ = host.commands().run_command(&format!(
                            "execute positioned {ix:.1} {iy:.1} {iz:.1} as @a[distance=..2.5] run damage @s 18 twilightforest:hydra_mortar"
                        ));
                        let _ = host.commands().run_command(&format!(
                            "execute positioned {ix:.1} {iy:.1} {iz:.1} as @a[distance=..2.5] run data merge entity @s {{Fire:100}}"
                        ));
                    }

                    // 6. The heads' state machines. One locked pass collects
                    // what to do; the commands run outside it.
                    enum HeadAction {
                        WarnBite,
                        Bite(String, f64, f64, f64),
                        FlameParticles(f64, f64, f64, f64, f64, f64),
                        FlameHit(String),
                        MortarLaunch(f64, f64, f64, f64, f64, f64, bool, f64, f64, f64),
                        MortarSmoke(f64, f64, f64),
                        BreathStart(f64, f64, f64),
                    }
                    let actions: Vec<HeadAction> = {
                        let mut map = hydra_heads().lock().unwrap_or_else(|e| e.into_inner());
                        let state = map.entry(entity.id() as i32).or_default();
                        let mut actions: Vec<HeadAction> = Vec::new();
                        let active = state.active.min(HYDRA_MAX_HEADS) as usize;

                        // `areTooManyHeadsAttacking`: biting heads count triple.
                        let attacking = state.heads[..active]
                            .iter()
                            .filter(|h| {
                                matches!(
                                    h.state,
                                    HEAD_BITE_BEGINNING
                                        | HEAD_BITE_READY
                                        | HEAD_BITING
                                        | HEAD_BITE_ENDING
                                        | HEAD_FLAME_BEGINNING
                                        | HEAD_FLAMING
                                        | HEAD_FLAME_ENDING
                                        | HEAD_MORTAR_BEGINNING
                                        | HEAD_MORTAR_SHOOTING
                                        | HEAD_MORTAR_ENDING
                                )
                            })
                            .count();
                        let biting = state.heads[..active]
                            .iter()
                            .filter(|h| matches!(h.state, HEAD_BITE_READY | HEAD_BITING))
                            .count();

                        for index in 0..active {
                            let (target_pos, target_name, distance) = match &target {
                                Some((pos, name)) => (
                                    [pos[0], pos[1], pos[2]],
                                    name.clone(),
                                    ((pos[0] - x).powi(2) + (pos[2] - z).powi(2)).sqrt().max(0.5),
                                ),
                                None => continue,
                            };
                            let other_biting = state.heads[..active]
                                .iter()
                                .enumerate()
                                .any(|(other, h)| {
                                    other != index
                                        && matches!(h.state, HEAD_BITE_READY | HEAD_BITING)
                                });
                            let head = &mut state.heads[index];
                            if head.state == HEAD_DEAD {
                                continue;
                            }
                            head.ticks += 5;
                            if head.ticks >= HEAD_DURATION[head.state as usize] {
                                head.state = HEAD_NEXT[head.state as usize];
                                head.ticks = 0;
                                head.hit = false;
                                if head.state == HEAD_FLAMING {
                                    head.aim = [target_pos[0], target_pos[1] + 1.0, target_pos[2]];
                                }
                            }
                            // The mouth sits 3.5 ahead of the body toward the
                            // target (`addMouthParticles`'s dist).
                            let mouth = {
                                let len = (target_pos[0] - x)
                                    .hypot(target_pos[2] - z)
                                    .max(0.5);
                                [
                                    x + (target_pos[0] - x) / len * 3.5,
                                    y + 3.0,
                                    z + (target_pos[2] - z) / len * 3.5,
                                ]
                            };
                            match head.state {
                                HEAD_BITE_READY => {
                                    if head.ticks == 60 {
                                        actions.push(HeadAction::WarnBite);
                                    }
                                }
                                HEAD_BITING => {
                                    // `executeAttacks`: 48 in the head's box,
                                    // once per pass here.
                                    if !head.hit && distance < 6.5 {
                                        head.hit = true;
                                        actions.push(HeadAction::Bite(
                                            target_name,
                                            mouth[0],
                                            mouth[1],
                                            mouth[2],
                                        ));
                                    }
                                }
                                HEAD_FLAME_BEGINNING => {
                                    actions.push(HeadAction::BreathStart(
                                        mouth[0], mouth[1], mouth[2],
                                    ));
                                }
                                HEAD_FLAMING => {
                                    // The breath tracks at 0.04 per tick.
                                    let aim = &mut head.aim;
                                    let (dx, dy, dz) = (
                                        target_pos[0] - aim[0],
                                        target_pos[1] + 1.0 - aim[1],
                                        target_pos[2] - aim[2],
                                    );
                                    let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.01);
                                    let step: f64 = 0.04 * 5.0;
                                    let (ux, uy, uz) = (dx / len, dy / len, dz / len);
                                    aim[0] += ux * step.min(len);
                                    aim[1] += uy * step.min(len);
                                    aim[2] += uz * step.min(len);
                                    actions.push(HeadAction::FlameParticles(
                                        mouth[0], mouth[1], mouth[2], aim[0], aim[1], aim[2],
                                    ));
                                    // The strike lands once the breath has
                                    // flown the distance (`ticksProgress >=
                                    // distance / 1.5`).
                                    let (bx, by, bz) = (
                                        target_pos[0] - mouth[0],
                                        target_pos[1] + 1.0 - mouth[1],
                                        target_pos[2] - mouth[2],
                                    );
                                    let reach = (bx * bx + by * by + bz * bz).sqrt() / 1.5;
                                    if !head.hit && (head.ticks as f64) >= reach {
                                        head.hit = true;
                                        actions.push(HeadAction::FlameHit(target_name));
                                    }
                                }
                                HEAD_MORTAR_BEGINNING => {
                                    actions.push(HeadAction::MortarSmoke(
                                        mouth[0], mouth[1], mouth[2],
                                    ));
                                }
                                HEAD_MORTAR_SHOOTING => {
                                    // A mortar every 10 ticks; the blasting
                                    // lob when the target hides below the
                                    // body (`canEntityBeSeen`'s stand-in).
                                    if head.ticks % 10 == 0 {
                                        let mega = target_pos[1] < y - 4.0;
                                        let (bx, by, bz) = (
                                            target_pos[0] - mouth[0],
                                            target_pos[1] - mouth[1],
                                            target_pos[2] - mouth[2],
                                        );
                                        let len = (bx * bx + by * by + bz * bz).sqrt().max(0.5);
                                        let flight = (len / 0.8).ceil().clamp(8.0, 40.0);
                                        let (vx, vy, vz) = (bx / len * 0.8, by / len * 0.8, bz / len * 0.8);
                                        actions.push(HeadAction::MortarLaunch(
                                            mouth[0], mouth[1], mouth[2], vx, vy, vz, mega,
                                            target_pos[0], target_pos[1], target_pos[2],
                                        ));
                                        let _ = flight;
                                    }
                                }
                                _ => {}
                            }

                            // `attackEntity` on idle heads, chances scaled to
                            // five ticks per pass.
                            if head.state == HEAD_IDLE {
                                let others = attacking.saturating_sub(1);
                                let limit = 1.0 + state.active as f64 * 0.3;
                                let d = distance;
                                let target_above = target_pos[1] > y + 5.0;
                                let roll = |odds: u64| -> bool {
                                    (next_spawn_random() % odds) < odds / 5
                                };
                                if (d > 4.0 && d < 10.0)
                                    && state.active > 2
                                    && !other_biting
                                    && roll(10)
                                    && (others as f64) < limit
                                {
                                    head.state = HEAD_BITE_BEGINNING;
                                    head.ticks = 0;
                                } else if d < 20.0 && roll(100) && (others as f64) < limit {
                                    head.state = HEAD_FLAME_BEGINNING;
                                    head.ticks = 0;
                                    head.aim = [target_pos[0], target_pos[1] + 1.0, target_pos[2]];
                                } else if d > 8.0 && d < 32.0 && !target_above && roll(160)
                                    && (others as f64) < limit
                                {
                                    head.state = HEAD_MORTAR_BEGINNING;
                                    head.ticks = 0;
                                }
                            }
                        }
                        actions
                    };

                    for action in actions {
                        match action {
                            HeadAction::WarnBite => {
                                let _ = host.commands().run_command(&format!(
                                    "playsound twilightforest:entity.twilightforest.hydra.warn hostile @a {x} {y} {z} 2.0 1.0"
                                ));
                            }
                            HeadAction::Bite(name, bx, by, bz) => {
                                let _ = host.commands().run_command(&format!(
                                    "damage {name} 48 twilightforest:hydra_bite"
                                ));
                                let _ = host.commands().run_command(&format!(
                                    "playsound twilightforest:entity.twilightforest.hydra.roar hostile @a {bx:.1} {by:.1} {bz:.1} 2.0 0.8"
                                ));
                            }
                            HeadAction::BreathStart(bx, by, bz) => {
                                // `FLAME_BEGINNING`'s mouth particles.
                                let _ = host.commands().run_command(&format!(
                                    "particle minecraft:flame {bx:.1} {by:.1} {bz:.1} 0.5 0.5 0.5 0.01 8"
                                ));
                            }
                            HeadAction::FlameParticles(bx, by, bz, ax, ay, az) => {
                                let _ = host.commands().run_command(&format!(
                                    "playsound twilightforest:entity.twilightforest.hydra.shoot_fire hostile @a {bx:.1} {by:.1} {bz:.1} 0.8 1.0"
                                ));
                                for step in 1..=8 {
                                    let a = step as f64 / 8.0;
                                    let (px, py, pz) = (
                                        bx + (ax - bx) * a,
                                        by + (ay - by) * a,
                                        bz + (az - bz) * a,
                                    );
                                    let _ = host.commands().run_command(&format!(
                                        "particle minecraft:flame {px:.2} {py:.2} {pz:.2} 0.3 0.3 0.3 0.01 3"
                                    ));
                                }
                            }
                            HeadAction::FlameHit(name) => {
                                // `FLAME_DAMAGE` 19 + `igniteForSeconds(3)`.
                                let _ = host.commands().run_command(&format!(
                                    "damage {name} 19 twilightforest:hydra_fire"
                                ));
                                let _ = host.commands().run_command(&format!(
                                    "execute as {name} run data merge entity @s {{Fire:60}}"
                                ));
                            }
                            HeadAction::MortarSmoke(bx, by, bz) => {
                                let _ = host.commands().run_command(&format!(
                                    "particle minecraft:large_smoke {bx:.1} {by:.1} {bz:.1} 0.5 0.5 0.5 0.01 8"
                                ));
                            }
                            HeadAction::MortarLaunch(
                                bx, by, bz, vx, vy, vz, mega, tx, ty, tz,
                            ) => {
                                let _ = host.commands().run_command(&format!(
                                    "playsound twilightforest:entity.twilightforest.hydra.shoot hostile @a {bx:.1} {by:.1} {bz:.1} 3.0 1.0"
                                ));
                                if mega {
                                    // `setToBlasting`: a real power-4 blast.
                                    let _ = host.commands().run_command(&format!(
                                        "summon minecraft:fireball {bx:.2} {by:.2} {bz:.2} {{ExplosionPower:4b,Motion:[{vx:.3}d,{vy:.3}d,{vz:.3}d]}}"
                                    ));
                                } else {
                                    let _ = host.commands().run_command(&format!(
                                        "summon minecraft:small_fireball {bx:.2} {by:.2} {bz:.2} {{Motion:[{vx:.3}d,{vy:.3}d,{vz:.3}d]}}"
                                    ));
                                    let len = (vx * vx + vy * vy + vz * vz).sqrt().max(0.1);
                                    let flight = (((tx - bx).abs()
                                        .hypot((ty - by).abs())
                                        .hypot((tz - bz).abs()))
                                        / len)
                                        .ceil()
                                        .clamp(8.0, 60.0) as u64;
                                    let mut map = hydra_heads()
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner());
                                    if let Some(state) = map.get_mut(&(entity.id() as i32)) {
                                        state.impacts.push((
                                            now + flight,
                                            tx,
                                            ty,
                                            tz,
                                            false,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
                "twilightforest:lich" => {
                    if phase % 12 == 0 {
                        let _ = host.commands().run_command(&format!(
                            "{at}particle minecraft:soul_fire_flame {x} {y} {z} 1.5 1.0 1.5 0.02 30"
                        ));
                        let _ = host
                            .commands()
                            .run_command(&format!("{at}execute as @a[distance=..24] run damage @s 5 minecraft:magic"));
                        let _ = host.commands().run_command(&format!(
                            "{at}playsound minecraft:entity.wither.shoot hostile @a"
                        ));
                    }
                    if phase % 24 == 0 {
                        let mut close = None;
                        for (player_pos, _) in &players {
                            let dx = player_pos[0] - x;
                            let dz = player_pos[2] - z;
                            if dx * dx + dz * dz < 10.0 * 10.0 {
                                close = Some(());
                            }
                        }
                        // The escape itself is the hit-driven teleport below; a
                        // Lich this close only leaves a warning puff.
                        if close.is_some() {
                            let _ = host.commands().run_command(&format!(
                                "particle minecraft:soul_fire_flame {x} {y} {z} 0.5 0.5 0.5 0.02 20"
                            ));
                        }
                    }
                    if phase % 60 == 0 {
                        // `TFAttributes.MINION_COUNT` 9: the Lich keeps at most
                        // nine minions alive, and summons only up to the cap.
                        let mut minions = 0usize;
                        for other in &entities {
                            let is_minion = other
                                .kind(host)
                                .is_some_and(|k| k.id(host) == "twilightforest:lich_minion");
                            let near = other.position(host).is_some_and(|p| {
                                let (dx, dy, dz) = (p[0] - x, p[1] - y, p[2] - z);
                                dx * dx + dy * dy + dz * dz < 32.0 * 32.0
                            });
                            if is_minion && near {
                                minions += 1;
                            }
                        }
                        for dx in [-2.0_f64, 2.0] {
                            if minions >= 9 {
                                break;
                            }                            let _ = host.commands().run_command(&format!(
                                "execute positioned {} {} {} run summon twilightforest:lich_minion ~ ~ ~",
                                x + dx,
                                y,
                                z
                            ));
                            minions += 1;
                        }
                    }
               
                    if phase % 12 == 0 {
                        // `Lich.teleportToNewTarget`: every third hit, the Lich
                        // escapes to near its attacker instead of standing still.
                        let teleports = {
                            let queue = LICH_TELEPORTS.get_or_init(Default::default);
                            let mut queue = queue.lock().unwrap_or_else(|e| e.into_inner());
                            let mut mine = Vec::new();
                            queue.retain(|(id, attacker)| {
                                if *id == entity.id() as i32 {
                                    mine.push(*attacker);
                                    false
                                } else {
                                    true
                                }
                            });
                            mine
                        };
                        for attacker in teleports {
                            let target = host
                                .entity(attacker as u32)
                                .and_then(|other| other.position(host));
                            let (ox, oz) = [(6.0_f64, 0.0), (-6.0, 0.0), (0.0, 6.0), (0.0, -6.0)]
                                [(phase / 12) as usize % 4];
                            let base = target.unwrap_or([x, y, z]);
                            let dest = [base[0] + ox, base[1], base[2] + oz];
                            let _ = entity.teleport_to(host, dest, None);
                            let _ = host.commands().run_command(&format!(
                                "playsound minecraft:entity.enderman.teleport hostile @a {} {} {} 1.0 1.0",
                                dest[0], dest[1], dest[2]
                            ));
                            let _ = host.commands().run_command(&format!(
                                "particle minecraft:portal {} {} {} 0.6 0.6 0.6 0.2 24",
                                dest[0], dest[1], dest[2]
                            ));
                        }
                        // `Lich.hurtServer`: a shield takes the hit whole; a hit of a
                        // shield-breaking type above two points also spends one. The
                        // sounds the damage hook queued play here, where a host can run
                        // them, using the original's volume and pitch.
                        let queued = {
                            let fx = LICH_SHIELD_FX.get_or_init(Default::default);
                            let mut fx = fx.lock().unwrap_or_else(|e| e.into_inner());
                            let mut mine = Vec::new();
                            fx.retain(|(id, broke)| {
                                if *id == entity.id() as i32 {
                                    mine.push(*broke);
                                    false
                                } else {
                                    true
                                }
                            });
                            mine
                        };
                        for broke in queued {
                            let sound = if broke {
                                LICH_SHIELD_BREAK_SOUND
                            } else {
                                LICH_SHIELD_BLOCK_SOUND
                            };
                            let _ = host.commands().run_command(&format!(
                                "playsound {sound} hostile @a {x} {y} {z} 1.5 1.0"
                            ));
                            let _ = host.commands().run_command(&format!(
                                "particle minecraft:crit {x} {y} {z} 0.8 0.8 0.8 0.05 16"
                            ));
                        }
                        if lich_shields()
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&(entity.id() as i32))
                            .is_some_and(|shields| *shields > 0)
                        {
                            let _ = host.commands().run_command(&format!(
                                "particle minecraft:soul_fire_flame {x} {y} {z} 1.2 1.2 1.2 0.02 12"
                            ));
                        }
                    }
                }
                "twilightforest:ice_crystal" if phase % 8 == 0 => {
                    let mut target = None;
                    let mut best = 20.0 * 20.0;
                    for (player_pos, name) in &players {
                        let dx = player_pos[0] - x;
                        let dy = player_pos[1] - y;
                        let dz = player_pos[2] - z;
                        let distance = dx * dx + dy * dy + dz * dz;
                        if distance < best {
                            best = distance;
                            target = Some((player_pos, name));
                        }
                    }
                    if let Some((player_pos, name)) = target {
                        let origin = [x, y + 0.6, z];
                        for step in 1..=5 {
                            let a = step as f64 / 6.0;
                            let px = origin[0] + (player_pos[0] - origin[0]) * a;
                            let py = origin[1] + (player_pos[1] + 1.0 - origin[1]) * a;
                            let pz = origin[2] + (player_pos[2] - origin[2]) * a;
                            let _ = host.commands().run_command(&format!(
                                "particle minecraft:snowflake {px} {py} {pz} 0 0 0 0 1"
                            ));
                        }
                        let _ = host.commands().run_command(&format!(
                            "damage {name} 3 minecraft:magic"
                        ));
                        let _ = host.commands().run_command(&format!(
                            "effect give {name} minecraft:slowness 3 1 true"
                        ));
                    }
                }
                _ => {}
            }
        }
    }
}

/// The drying rack's recipes (`recipe/drying/*.json`): the item put on the rack
/// and what it becomes after `filter_time` ticks, as the original's
/// `DryingRecipe` reads them.
/// Every wood's drying rack: the blocks `DryingRack` answers for.
const DRYING_RACK_IDS: &[&str] = &[
    "twilightforest:acacia_drying_rack",
    "twilightforest:bamboo_drying_rack",
    "twilightforest:birch_drying_rack",
    "twilightforest:canopy_drying_rack",
    "twilightforest:cherry_drying_rack",
    "twilightforest:crimson_drying_rack",
    "twilightforest:dark_drying_rack",
    "twilightforest:dark_oak_drying_rack",
    "twilightforest:jungle_drying_rack",
    "twilightforest:mangrove_drying_rack",
    "twilightforest:mining_drying_rack",
    "twilightforest:oak_drying_rack",
    "twilightforest:pale_oak_drying_rack",
    "twilightforest:sorting_drying_rack",
    "twilightforest:spruce_drying_rack",
    "twilightforest:time_drying_rack",
    "twilightforest:transformation_drying_rack",
    "twilightforest:twilight_oak_drying_rack",
    "twilightforest:vangrove_drying_rack",
    "twilightforest:warped_drying_rack",
];

const DRYING_RECIPES: &[(&str, &str, u32)] = &[
    ("minecraft:beef", "twilightforest:beef_jerky", 6000),
    ("minecraft:brain_coral", "minecraft:dead_brain_coral", 40),
    ("minecraft:brain_coral_block", "minecraft:dead_brain_coral_block", 40),
    ("minecraft:brain_coral_fan", "minecraft:dead_brain_coral_fan", 40),
    ("minecraft:bubble_coral", "minecraft:dead_bubble_coral", 40),
    ("minecraft:bubble_coral_block", "minecraft:dead_bubble_coral_block", 40),
    ("minecraft:bubble_coral_fan", "minecraft:dead_bubble_coral_fan", 40),
    ("minecraft:chicken", "twilightforest:chicken_jerky", 6000),
    ("minecraft:cod", "twilightforest:cod_jerky", 6000),
    ("#c:foods/cooked_meat", "minecraft:leather", 10200),
    ("minecraft:fire_coral", "minecraft:dead_fire_coral", 40),
    ("minecraft:fire_coral_block", "minecraft:dead_fire_coral_block", 40),
    ("minecraft:fire_coral_fan", "minecraft:dead_fire_coral_fan", 40),
    ("minecraft:pufferfish", "twilightforest:fugu_jerky", 6000),
    ("#c:slime_balls/maze", "twilightforest:gelatinous_maze_slime_drop", 6000),
    ("minecraft:slime_ball", "twilightforest:gelatinous_slime_drop", 6000),
    ("minecraft:horn_coral", "minecraft:dead_horn_coral", 40),
    ("minecraft:horn_coral_block", "minecraft:dead_horn_coral_block", 40),
    ("minecraft:horn_coral_fan", "minecraft:dead_horn_coral_fan", 40),
    ("minecraft:kelp", "minecraft:dried_kelp", 3600),
    ("twilightforest:raw_meef", "twilightforest:meef_jerky", 6000),
    ("minecraft:rotten_flesh", "twilightforest:monster_jerky", 6000),
    ("minecraft:mud", "minecraft:clay", 7200),
    ("minecraft:mutton", "twilightforest:mutton_jerky", 6000),
    ("minecraft:porkchop", "twilightforest:pork_jerky", 6000),
    ("minecraft:rabbit", "twilightforest:rabbit_jerky", 6000),
    ("minecraft:salmon", "twilightforest:salmon_jerky", 6000),
    ("#minecraft:saplings", "minecraft:dead_bush", 7200),
    ("minecraft:wet_sponge", "minecraft:sponge", 2400),
    ("{'neoforge:ingredient_type': 'neoforge:components', 'components': {'minecraft:item_name': {'translate': 'item.minecraft.bread'}}, 'items': 'minecraft:bread'}", "minecraft:bread", 6000),
    ("twilightforest:treated_leather", "twilightforest:tanned_leather", 6000),
    ("minecraft:tropical_fish", "twilightforest:tropical_fish_jerky", 6000),
    ("minecraft:tube_coral", "minecraft:dead_tube_coral", 40),
    ("minecraft:tube_coral_block", "minecraft:dead_tube_coral_block", 40),
    ("minecraft:tube_coral_fan", "minecraft:dead_tube_coral_fan", 40),
    ("twilightforest:raw_venison", "twilightforest:venison_jerky", 6000),
];

/// What is drying, by `(dimension, pos)`: the result item and the tick it is
/// ready (`DryingRackBlockEntity`'s timer, `filter_time` ticks).
static DRYING_PENDING: OnceLock<Mutex<HashMap<(String, [i32; 3]), (String, u64)>>> =
    OnceLock::new();

/// Shared with the drying-rack menu for its timer and persistence.
pub(crate) fn drying_state() -> &'static Mutex<HashMap<(String, [i32; 3]), (String, u64)>> {
    DRYING_PENDING.get_or_init(Default::default)
}
/// The mod's own tick count, since the rack's timer needs one the host exposes
/// nowhere the part can read.
static DRYING_TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A drying rack's right-click: put a readable item on it. The rack has no
/// block entity here, so what is drying is kept by position and dropped as an
/// item entity when its `filter_time` has passed.
struct DryingRack;

#[mod_api::horizon_part]
impl BlockPart for DryingRack {
    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let stack = click.stack?;
        let item = stack.item().id(host).to_owned();
        let Some((_, result, ticks)) = DRYING_RECIPES.iter().find(|(input, _, _)| *input == item)
        else {
            return None;
        };
        let player = host.player(click.player)?;
        let entity = player.entity();
        let level = entity.level(host)?;
        let Some(dimension) = level.dimension().id(host).map(|id| id.to_owned()) else {
            return None;
        };
        let now = DRYING_TICKS.load(std::sync::atomic::Ordering::Relaxed);
        let mut pending = DRYING_PENDING.get_or_init(Default::default)
            .lock().unwrap_or_else(|e| e.into_inner());
        let std::collections::hash_map::Entry::Vacant(slot) = pending.entry((dimension,click.pos)) else {
            return Some(InteractionResult::Consume);
        };
        slot.insert((result.to_string(), now + u64::from(*ticks)));
        drop(pending);
        stations::drying_save(host);
        // `ItemStack.shrink(1)` on the hand that clicked: a survival player gives
        // the rack one item, a creative one gives none, as the original does.
        consume_one(host,player,click.hand,stack);
        Some(InteractionResult::Consume)
    }

    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let player = host.player(click.player)?;
        let dim = player.entity().level(host)?.dimension().id(host)?.to_owned();
        if drying_state().lock().unwrap_or_else(|e| e.into_inner()).contains_key(&(dim, click.pos)) {
            stations::open_drying(host, player, click.pos)
        } else {
            None
        }
    }
}

/// The uncrafting table: opens a menu that takes a crafted item apart into
/// the ingredients recorded in `data/twilightforest/recipe`.
struct UncraftingTable;

#[mod_api::horizon_part]
impl BlockPart for UncraftingTable {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        stations::on_use_without_item(host, event, stations::Kind::Uncrafting)
    }

    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        stations::on_use_item_on(host, event, stations::Kind::Uncrafting)
    }
}

/// Every tick: drop what has dried. The original's rack drops its result when
/// the timer reaches `filter_time`.
fn drying_tick(host: &mut dyn ServerHost) {
    use std::sync::atomic::Ordering as AtomicOrdering;
    let now = DRYING_TICKS.fetch_add(1, AtomicOrdering::Relaxed) + 1;
    let due: Vec<(String, [i32; 3], String)> = {
        let pending = DRYING_PENDING.get_or_init(Default::default);
        let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
        let mut due = Vec::new();
        pending.retain(|(dimension, pos), (result, ready)| {
            if *ready <= now {
                due.push((dimension.clone(), *pos, result.clone()));
                false
            } else {
                true
            }
        });
        due
    };
    if !due.is_empty() {
        stations::drying_save(host);
    }
    for (dimension, pos, result) in due {
        let x = f64::from(pos[0]) + 0.5;
        let y = f64::from(pos[1]) + 1.0;
        let z = f64::from(pos[2]) + 0.5;
        let _ = host.commands().run_command(&format!(
            "execute in {dimension} run summon minecraft:item {x} {y} {z} {{Item:{{id:\"{result}\",count:1}}}}"
        ));
        let _ = host.commands().run_command(&format!(
            "execute in {dimension} run playsound minecraft:block.crop.break block @a {x} {y} {z} 0.6 1.2"
        ));
    }
}


/// entities the mod spawns and moves (the original's `NagaSegment`s).
/// The Naga's body: per Naga entity id, the head entity and the twelve segment
/// entities the mod spawns and moves (the original's NagaSegments).
static NAGA_BODIES: OnceLock<Mutex<HashMap<u32, (EntityRef, Vec<EntityRef>)>>> = OnceLock::new();

fn naga_bodies() -> &'static Mutex<HashMap<u32, (EntityRef, Vec<EntityRef>)>> {
    NAGA_BODIES.get_or_init(|| Mutex::new(HashMap::new()))
}

const NAGA_ENTITY: &str = "twilightforest:naga";
const NAGA_SEGMENT_ENTITY: &str = "twilightforest:naga_segment";
const NAGA_SEGMENT_COUNT: usize = 12;
/// `Naga.healthPerSegment = getMaxHealth() / 10`: the health one body segment
/// stands for, 12 for the Naga's 120.
const NAGA_HEALTH_PER_SEGMENT: f32 = 12.0;
/// The Naga's hitbox (`sized(2.0f, 3.0f)`): the smash box is its bounding box
/// grown by 0.75 in x and z, as `NagaSmashGoal.start` reads it.
const NAGA_WIDTH: f64 = 2.0;
const NAGA_HEIGHT: f64 = 3.0;
/// How many stopped ticks count as jammed: the head was moving, then did not.
const NAGA_JAM_TICKS: u32 = 5;
/// Per Naga id: the last position the head moved from, the stopped tick count,
/// and how many ticks of "was moving" credit are left.
static NAGA_JAM: OnceLock<Mutex<HashMap<u32, (f64, f64, u32, u32)>>> = OnceLock::new();

/// `NagaSmashGoal`: a Naga held up by blocks smashes the leaves inside its box,
/// and all breakable non-block-entity blocks while charging or outside its home
/// area (`shouldDestroyAllBlocks`). The host API has no `horizontalCollision`,
/// so a jam is inferred: the head was travelling, then stopped while still
/// trying to move; a Naga standing still (no AI, no target) never smashes.
fn naga_smash(host: &mut dyn ServerHost, level: &LevelRef, id: u32, pos: [f64; 3]) {
    let jammed = {
        let mut jams = NAGA_JAM
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let entry = jams.entry(id).or_insert((pos[0], pos[2], 0, 0));
        let moved = ((pos[0] - entry.0).powi(2) + (pos[2] - entry.1).powi(2)).sqrt();
        if moved > 0.05 {
            *entry = (pos[0], pos[2], 0, 10);
            false
        } else {
            entry.3 = entry.3.saturating_sub(1);
            entry.2 += 1;
            if entry.2 >= NAGA_JAM_TICKS && entry.3 > 0 {
                entry.2 = 0;
                entry.3 = 0;
                true
            } else {
                false
            }
        }
    };
    if !jammed {
        // `NagaMovementPattern.doCharge`: while it still has a way to run, the
        // Naga charges; the speed effect stands in for its charge speed.
        if hydra_ticks() % 20 == 0 {
            let _ = host.commands().run_command(&format!(
                "execute positioned {x} {y} {z} as @e[type=twilightforest:naga,distance=..1.5,limit=1] \
                 run effect give @s minecraft:speed 3 2 true",
                x = pos[0],
                y = pos[1],
                z = pos[2]
            ));
        }
        return;
    }
    // `doDaze`: a Naga that ran into a wall stops for 60 ticks, rattling.
    let _ = host.commands().run_command(&format!(
        "execute positioned {x} {y} {z} as @e[type=twilightforest:naga,distance=..1.5,limit=1] \
         run effect give @s minecraft:slowness 4 255 true",
        x = pos[0],
        y = pos[1],
        z = pos[2]
    ));
    let _ = host.commands().run_command(&format!(
        "particle minecraft:crit {x} {y} {z} 1.2 1.0 1.2 0.1 24",
        x = pos[0],
        y = pos[1] + 1.5,
        z = pos[2]
    ));
    let _ = host.commands().run_command(&format!(
        "playsound minecraft:entity.ravager.roar hostile @a {x} {y} {z} 1.0 1.0",
        x = pos[0],
        y = pos[1],
        z = pos[2]
    ));
    let Some(air) = host.block_state_id("minecraft:air") else {
        return;
    };
    // `NagaSmashGoal.shouldDestroyAllBlocks`: `isCharging() || !isMobWithinHomeArea(this)`.
    // The engine has no charging flag, so a head that was moving credit is our
    // charge proxy, and `boss_homes` supplies the home point and radius.
    let charging = NAGA_JAM.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .is_some_and(|(_, _, _, credit)| *credit > 0);
    let outside_home = boss_homes()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(boss, _, _)| boss.id() == id)
        .any(|(_, home, radius)| {
            let dx = pos[0] - home[0];
            let dy = pos[1] - home[1];
            let dz = pos[2] - home[2];
            dx * dx + dy * dy + dz * dz > radius * radius
        });
    let destroy_all = charging || outside_home;
    const UNBREAKABLE: &[&str] = &[
        "minecraft:bedrock", "minecraft:obsidian", "minecraft:crying_obsidian",
        "minecraft:barrier", "minecraft:command_block", "minecraft:structure_block",
        "minecraft:reinforced_deepslate", "minecraft:end_portal_frame",
        "twilightforest:twilight_portal", "twilightforest:twilight_portal_safe",
    ];
    let half = NAGA_WIDTH / 2.0;
    let x0 = (pos[0] - half - 0.75).floor() as i32;
    let x1 = (pos[0] + half + 0.75).floor() as i32;
    let y0 = (pos[1] + 0.5).floor() as i32;
    let y1 = (pos[1] + NAGA_HEIGHT + 1.0).floor() as i32;
    let z0 = (pos[2] - half - 0.75).floor() as i32;
    let z1 = (pos[2] + half + 0.75).floor() as i32;
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let Some(state) = level.block_state(host, [x, y, z]) else {
                    continue;
                };
                let block = state.block().id(host);
                let is_leaves = host
                    .block_in_tag(state.block(), "minecraft:leaves")
                    .unwrap_or(false);
                let breakable = if is_leaves {
                    true
                } else if destroy_all {
                    !UNBREAKABLE.contains(&block.as_str())
                        && host.block_entity(*level, [x, y, z]).is_none()
                } else {
                    false
                };
                if breakable {
                    let _ = level.set_block(
                        host,
                        [x, y, z],
                        air,
                        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                    );
                }
            }
        }
    }
}

/// The segments' follow force, straight from `Naga.moveSegments`: each body
/// point is pulled two blocks toward its leader while a straightening force
/// along the head's facing keeps the chain behind it.

/// The Zombie Scepter's living zombies, refreshed periodically, and the attack
/// target each was last ordered to help with (so the target-change guard lets
/// that one target through and clears everything else).
static LOYAL_ZOMBIES: OnceLock<Mutex<HashMap<u32, EntityRef>>> = OnceLock::new();
static LOYAL_TARGETS: OnceLock<Mutex<HashMap<u32, u32>>> = OnceLock::new();

fn loyal_zombies() -> &'static Mutex<HashMap<u32, EntityRef>> {
    LOYAL_ZOMBIES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn loyal_targets() -> &'static Mutex<HashMap<u32, u32>> {
    LOYAL_TARGETS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Refresh the living zombies the scepter summoned: they carry the
/// `nclrf_loyal_zombie` tag, in either dimension.
fn loyal_zombies_tick(host: &mut dyn ServerHost) {
    use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};
    static SCAN: AtomicU32 = AtomicU32::new(0);
    if SCAN.fetch_add(1, AtomicOrdering::Relaxed) % 20 != 0 {
        return;
    }
    let mut found: HashMap<u32, EntityRef> = HashMap::new();
    for dim in [OVERWORLD, DIM] {
        let Some(level) = host.level(dim) else {
            continue;
        };
        let Some(entities) = level.all_entities(host) else {
            continue;
        };
        for entity in entities {
            let Some(tags) = entity.tags(host) else {
                continue;
            };
            if tags.iter().any(|tag| tag == "nclrf_loyal_zombie") {
                found.insert(entity.id(), entity);
            }
        }
    }
    if let Ok(mut zombies) = loyal_zombies().lock() {
        *zombies = found;
    }
}

/// The boss spawners' blocks, resolved once per process: the scan compares
/// `BlockKey`s instead of names, which `ServerHost` does not expose.
static BOSS_SPAWNER_KEYS: OnceLock<Mutex<Vec<(BlockKey, &'static str, i32, f64)>>> = OnceLock::new();

fn boss_spawner_keys(host: &mut dyn ServerHost) -> Vec<(BlockKey, &'static str, i32, f64)> {
    let cell = BOSS_SPAWNER_KEYS.get_or_init(Default::default);
    {
        let guard = cell.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.is_empty() {
            return guard.clone();
        }
    }
    let mut table = Vec::new();
    for (spawner, boss, range, home) in BOSS_SPAWNERS {
        if let Some(state) = host.block_state_id(spawner) {
            table.push((state.block(), *boss, *range, *home));
        }
    }
    *cell.lock().unwrap_or_else(|e| e.into_inner()) = table.clone();
    table
}

/// `BossSpawnerBlockEntity`: a boss spawner wakes its boss when a living player
/// is within `getRange()` (9, or 50 for the Naga and Hydra arenas), spawns it
/// at the spawner (or the free block below), then destroys the spawner and
/// never fires again.
fn boss_spawner_tick(host: &mut dyn ServerHost) {
    use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};
    static SCAN: AtomicU32 = AtomicU32::new(0);
    let tick = SCAN.fetch_add(1, AtomicOrdering::Relaxed);
    // Stagger the original near and arena scans across their full periods.
    // Disjoint regions avoid processing a spawner twice on the same tick.
    for dim in [OVERWORLD, DIM] {
        let Some(level) = host.level(dim) else { continue };
        let Some(players) = level.online_players(host) else { continue };
        if players.is_empty() { continue; }
        let spawners = boss_spawner_keys(host);
        for player in players {
            let Some(pos) = player.entity().position(host) else { continue };
            let [px, py, pz] = pos.map(|n| n.floor() as i32);
            for (radius, vertical, period) in [(16i32,12i32,20u32),(50,16,200)] {
                let width = 2 * radius + 1;
                let volume = width * width * (2 * vertical + 1);
                for index in ((tick % period) as i32..volume).step_by(period as usize) {
                    let dx = index % width - radius;
                    let dz = index / width % width - radius;
                    let dy = index / (width * width) - vertical;
                    if radius == 50 && dx.abs() <= 16 && dz.abs() <= 16 && dy.abs() <= 12 {
                        continue;
                    }
                    let (x,y,z) = (px+dx,py+dy,pz+dz);
                    if radius == 50 && dx*dx + dy*dy + dz*dz > 51*51 { continue; }
                    {
                        let Some(state) = level.block_state(host, [x, y, z]) else {
                            continue;
                        };
                        let Some((_, boss, range, home)) = spawners
                            .iter()
                            .find(|(spawner, _, _, _)| *spawner == state.block())
                        else {
                            continue;
                        };
                        let (dx, dy, dz) = (
                            pos[0] - (x as f64 + 0.5),
                            pos[1] - (y as f64 + 0.5),
                            pos[2] - (z as f64 + 0.5),
                        );
                        if dx * dx + dy * dy + dz * dz > (*range as f64) * (*range as f64) {
                            continue;
                        }
                        if !progression::unlocked(host, player, boss) {
                            continue;
                        }
                        // `getBlockState(below).getCollisionShape().isEmpty()`:
                        // a free block below takes the boss instead.
                        let below_free = level
                            .block_state(host, [x, y - 1, z])
                            .is_some_and(|below| {
                                host.block_state_id(AIR).is_some_and(|air| air == below)
                            });
                        let spawn = if below_free { [x, y - 1, z] } else { [x, y, z] };
                        if let Some(air) = host.block_state_id(AIR) {
                            let _ = level.set_block(
                                host,
                                [x, y, z],
                                air,
                                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                            );
                        }
                        if let Some(spawned) = level.spawn_mob(
                            host,
                            boss,
                            [spawn[0] as f64 + 0.5, spawn[1] as f64 + 0.5, spawn[2] as f64 + 0.5],
                            SpawnReason::Command,
                        ) {
                            boss_homes().lock().unwrap_or_else(|e| e.into_inner()).push((
                                spawned,
                                [
                                    spawn[0] as f64 + 0.5,
                                    spawn[1] as f64 + 0.5,
                                    spawn[2] as f64 + 0.5,
                                ],
                                *home,
                            ));
                        }
                        let _ = host.commands().run_command(&format!(
                            "playsound minecraft:entity.ender_dragon.growl hostile @a {x} {y} {z} 1.0 1.0"
                        ));
                    }
                }
            }
        }
    }
}

fn naga_segments_tick(host: &mut dyn ServerHost) {
    use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};
    static SCAN: AtomicU32 = AtomicU32::new(0);
    let scan = SCAN.fetch_add(1, AtomicOrdering::Relaxed) % 10 == 0;

    // Move the stored chains first: this needs no entity scan.
    let stored: Vec<(u32, EntityRef, Vec<EntityRef>)> = naga_bodies()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(id, (naga, segments))| (*id, *naga, segments.clone()))
        .collect();
    let mut alive: Vec<u32> = Vec::new();
    let mut dead: Vec<u32> = Vec::new();
    for (id, naga, segments) in stored {
        let Some(naga_pos) = naga.position(host) else {
            dead.push(id);
            continue;
        };
        let Some(naga_rotation) = naga.rotation(host) else {
            dead.push(id);
            continue;
        };
        if let Some(level) = naga.level(host) {
            naga_smash(host, &level, id, naga_pos);
        }
        let health = host
            .living(naga)
            .and_then(|living| living.health(host))
            .unwrap_or(1.0);
        if health <= 0.0 {
            dead.push(id);
            continue;
        }
        // The original keeps `clamp(health / healthPerSegment + 2, 0, 12)`
        // segments, healthPerSegment = maxHealth / 10.
        let wanted = ((health / NAGA_HEALTH_PER_SEGMENT + 2.0) as usize).min(NAGA_SEGMENT_COUNT);
        if let Ok(mut bodies) = naga_bodies().lock()
            && let Some(body) = bodies.get_mut(&id)
        {
            if body.1.len() > wanted {
                let extra: Vec<EntityRef> = body.1.drain(wanted..).collect();
                drop(bodies);
                for segment in extra {
                    let _ = segment.remove(host, RemovalReason::Discarded);
                }
            }
        }
        alive.push(id);
        let mut leader_pos = naga_pos;
        let mut leader_yaw = naga_rotation[0];
        for (index, segment) in segments.iter().enumerate() {
            let Some(segment_pos) = segment.position(host) else {
                break;
            };
            let angle = (f64::from(leader_yaw) + 180.0).to_radians();
            let straighten = 0.05 + 1.0 / ((index + 1) as f64) * 0.5;
            let ideal = [-angle.sin() * straighten, 0.0, angle.cos() * straighten];
            let mut diff = [
                segment_pos[0] - leader_pos[0],
                segment_pos[1] - leader_pos[1],
                segment_pos[2] - leader_pos[2],
            ];
            let length =
                (diff[0] * diff[0] + diff[1] * diff[1] + diff[2] * diff[2]).sqrt();
            if length > 1e-6 {
                for value in &mut diff {
                    *value /= length;
                }
            } else {
                diff = [ideal[0], 0.0, ideal[2]];
            }
            for (value, extra) in diff.iter_mut().zip(ideal) {
                *value += extra;
            }
            let length =
                (diff[0] * diff[0] + diff[1] * diff[1] + diff[2] * diff[2])
                    .sqrt()
                    .max(1e-6);
            for value in &mut diff {
                *value /= length;
            }
            let dest = [
                leader_pos[0] + 2.0 * diff[0],
                leader_pos[1] + 2.0 * diff[1],
                leader_pos[2] + 2.0 * diff[2],
            ];
            let horizontal = (diff[0] * diff[0] + diff[2] * diff[2]).sqrt();
            let pitch = -(diff[1].atan2(horizontal)).to_degrees() as f32;
            let yaw = ((diff[2].atan2(diff[0])).to_degrees() + 90.0) as f32;
            let _ = segment.teleport_to(host, dest, Some([yaw, pitch]));
            leader_pos = dest;
            leader_yaw = yaw;
        }
    }
    if !scan {
        return;
    }

    // Every ten ticks: find Nagas (overworld and the Twilight Forest), drop
    // dead chains, and give a new Naga its twelve segments.
    let mut nagas: Vec<EntityRef> = Vec::new();
    for dim in [OVERWORLD, DIM] {
        let Some(level) = host.level(dim) else {
            continue;
        };
        let Some(entities) = level.all_entities(host) else {
            continue;
        };
        for entity in entities {
            if let Some(kind) = entity.kind(host)
                && kind.id(host) == NAGA_ENTITY
            {
                nagas.push(entity);
            }
        }
    }
    for id in dead {
        if let Ok(mut bodies) = naga_bodies().lock()
            && let Some((_, segments)) = bodies.remove(&id)
        {
            drop(bodies);
            for segment in segments {
                let _ = segment.remove(host, RemovalReason::Discarded);
            }
        }
    }
    {
        let mut bodies = naga_bodies().lock().unwrap_or_else(|e| e.into_inner());
        bodies.retain(|id, _| alive.contains(id) && nagas.iter().any(|n| n.id() == *id));
    }
    for naga in nagas {
        let naga_id = naga.id();
        let Some(level) = naga.level(host) else {
            continue;
        };
        let Some(dim) = level.dimension().id(host) else {
            continue;
        };
        let Some(pos) = naga.position(host) else {
            continue;
        };
        // Orphan segments: a chain this map lost (a reload, a teleport that
        // discarded it, a respawned Naga) leaves its segments in the level, and
        // they are `Invulnerable`, so nothing else would ever clear them. Only
        // this mod spawns the type, so an untracked one near the head is ours.
        let tracked: Vec<u32> = naga_bodies()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&naga_id)
            .map(|(_, segments)| segments.iter().map(|segment| segment.id()).collect())
            .unwrap_or_default();
        if let Some(entities) = level.all_entities(host) {
            for entity in entities {
                if tracked.contains(&entity.id()) {
                    continue;
                }
                if let Some(kind) = entity.kind(host)
                    && kind.id(host) == NAGA_SEGMENT_ENTITY
                    && entity.position(host).is_some_and(|segment| {
                        (segment[0] - pos[0]).powi(2)
                            + (segment[1] - pos[1]).powi(2)
                            + (segment[2] - pos[2]).powi(2)
                            <= 48.0 * 48.0
                    })
                {
                    let _ = entity.remove(host, RemovalReason::Discarded);
                }
            }
        }
        loop {
            let have = naga_bodies()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&naga_id)
                .map_or(0, |(_, segments)| segments.len());
            let health = host
                .living(naga)
                .and_then(|living| living.health(host))
                .unwrap_or(1.0);
            let wanted =
                ((health / NAGA_HEALTH_PER_SEGMENT + 2.0) as usize).min(NAGA_SEGMENT_COUNT);
            if have >= wanted {
                break;
            }
            let known: Vec<EntityRef> = naga_bodies()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .flat_map(|(_, segments)| segments.iter().copied())
                .collect();
            let ran = host.commands().run_command(&format!(
                "execute in {dim} run summon {NAGA_SEGMENT_ENTITY} {:.2} {:.2} {:.2} {{NoAI:1b,Silent:1b,Invulnerable:1b,NoGravity:1b,PersistenceRequired:1b}}",
                pos[0] + 0.1 * (have as f64),
                pos[1] + 0.5,
                pos[2] + 0.1 * (have as f64)
            ));
            if !ran {
                break;
            }
            let Some(entities) = level.all_entities(host) else {
                break;
            };
            let mut spawned = None;
            for entity in entities {
                if known.contains(&entity) {
                    continue;
                }
                if let Some(kind) = entity.kind(host)
                    && kind.id(host) == NAGA_SEGMENT_ENTITY
                {
                    spawned = Some(entity);
                    break;
                }
            }
            let Some(spawned) = spawned else {
                break;
            };
            naga_bodies()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(naga_id)
                .or_insert_with(|| (naga, Vec::new()))
                .1
                .push(spawned);
        }
        naga_bodies()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(naga_id)
            .or_insert_with(|| (naga, Vec::new()));
    }
}

fn next_token() -> u64 {
    NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)
}

/// A biome, its climate point in the level's multi-noise source. Intervals are
/// `(min, max)` inside -2..2; the nearest point to a position's climate wins.
#[allow(clippy::type_complexity)]
const BIOME_POINTS: &[(&str, (f32, f32), (f32, f32), (f32, f32), (f32, f32), (f32, f32), (f32, f32), f32)] = &[
    // biome, temperature, humidity, continentalness, erosion, depth, weirdness, offset
    ("forest", (-0.3, 0.3), (0.2, 0.6), (-0.2, 0.4), (-0.3, 0.3), (-1.0, 0.2), (-1.0, 1.0), 0.0),
    ("dense_forest", (-0.1, 0.4), (0.6, 1.0), (-0.2, 0.4), (-0.5, 0.2), (-1.0, 0.2), (-1.0, 1.0), 0.0),
    ("clearing", (-0.2, 0.3), (-0.2, 0.3), (-0.6, -0.2), (-0.5, 0.5), (-1.0, 0.2), (-1.0, 1.0), 0.0),
    ("oak_savannah", (0.3, 0.7), (-0.5, 0.0), (-0.2, 0.4), (-0.5, 0.5), (-1.0, 0.2), (-1.0, 1.0), 0.0),
    ("mushroom_forest", (0.0, 0.5), (0.3, 0.8), (-0.4, 0.4), (-1.0, -0.4), (-1.0, 0.2), (-0.3, 0.7), 0.0),
    ("dense_mushroom_forest", (0.1, 0.6), (0.6, 1.0), (-0.4, 0.4), (-1.0, -0.4), (-1.0, 0.2), (0.3, 1.0), 0.0),
    ("enchanted_forest", (-0.2, 0.3), (0.2, 0.7), (-0.2, 0.4), (-0.2, 0.4), (-1.0, 0.2), (0.4, 1.2), 0.0),
    ("spooky_forest", (-0.6, -0.1), (0.0, 0.5), (-0.2, 0.4), (-0.4, 0.4), (-1.0, 0.2), (0.2, 0.8), 0.0),
    ("dark_forest", (0.1, 0.6), (0.4, 0.9), (0.0, 0.4), (0.2, 0.8), (-1.0, 0.2), (-0.8, -0.2), 0.0),
    ("dark_forest_center", (0.1, 0.5), (0.5, 0.9), (0.2, 0.6), (0.3, 0.8), (-1.0, 0.2), (0.6, 1.0), 0.0),
    ("firefly_forest", (0.2, 0.6), (0.1, 0.5), (-0.2, 0.4), (-0.2, 0.4), (-1.0, 0.2), (0.8, 1.6), 0.0),
    ("lake", (-0.4, 0.4), (0.2, 0.8), (0.6, 1.2), (-0.3, 0.3), (-1.0, 0.2), (-1.0, 1.0), 0.1),
    ("stream", (-0.4, 0.4), (0.2, 0.8), (0.7, 1.0), (-0.3, 0.3), (-1.0, 0.2), (-1.0, 1.0), 0.1),
    ("swamp", (0.0, 0.4), (0.8, 1.4), (-1.0, -0.5), (-0.3, 0.3), (-1.0, 0.2), (-1.0, 1.0), 0.1),
    ("fire_swamp", (0.6, 1.0), (0.8, 1.4), (-1.0, -0.5), (-0.3, 0.3), (-1.0, 0.2), (-1.0, 1.0), 0.1),
    ("snowy_forest", (-1.2, -0.6), (0.2, 0.8), (-0.2, 0.5), (-0.4, 0.4), (-1.0, 0.2), (-1.0, 1.0), 0.0),
    ("glacier", (-1.6, -1.0), (0.3, 1.0), (-0.2, 0.6), (-0.5, 0.5), (-1.0, 0.2), (-1.0, 1.0), 0.0),
    ("thornlands", (0.5, 1.0), (-0.9, -0.3), (0.2, 0.8), (0.3, 1.0), (-1.0, 0.2), (-1.0, 1.0), 0.0),
    ("highlands", (-0.5, 0.1), (-0.3, 0.3), (0.5, 1.0), (-0.8, -0.2), (-1.0, 0.2), (-1.0, 1.0), 0.0),
    ("highlands_underground", (-0.5, 0.1), (-0.3, 0.3), (0.5, 1.0), (-0.8, -0.2), (1.2, 2.0), (-1.0, 1.0), 0.2),
    ("final_plateau", (0.0, 0.6), (-0.2, 0.4), (1.0, 1.6), (0.6, 1.2), (-1.0, 0.2), (-1.0, 1.0), 0.0),
    ("underground", (-1.0, 1.0), (-1.0, 1.0), (-1.0, 1.0), (-1.0, 1.0), (1.0, 2.0), (-1.0, 1.0), 0.4),
];

fn biome_points() -> Vec<BiomePoint> {
    // The engine's Points source resolves each position to the nearest climate
    // point. Using the wide [min, max] boxes directly made many entries tie at
    // distance zero and collapse generation to a few forest biomes. Each biome
    // is therefore represented by the centre of its original climate box, which
    // gives every biome a distinct region while preserving their relative heat,
    // humidity, continentality, erosion, depth and weirdness positions.
    let mid = |(lo, hi): (f32, f32)| {
        let value = (lo + hi) * 0.5;
        (value, value)
    };
    BIOME_POINTS
        .iter()
        .map(
            |(biome, temperature, humidity, continentalness, erosion, depth, weirdness, offset)| BiomePoint {
                biome: format!("twilightforest:{biome}"),
                temperature: mid(*temperature),
                humidity: mid(*humidity),
                continentalness: mid(*continentalness),
                erosion: mid(*erosion),
                depth: mid(*depth),
                weirdness: mid(*weirdness),
                offset: *offset,
            },
        )
        .collect()
}

fn id_part(state: &str) -> &str {
    state.split('[').next().unwrap_or(state)
}

/// The vanilla blocks a Twilight Forest portal pool may stand on
/// (`#twilightforest:portal/edge`): grass, dirt and farmland.
fn is_portal_edge(id: &str) -> bool {
    matches!(
        id,
        "minecraft:grass_block"
            | "minecraft:dirt"
            | "minecraft:coarse_dirt"
            | "minecraft:rooted_dirt"
            | "minecraft:podzol"
            | "minecraft:mycelium"
            | "minecraft:moss_block"
            | "minecraft:mud"
            | "minecraft:farmland"
            | "minecraft:dirt_path"
    )
}

fn is_portal_id(id: &str) -> bool {
    id == PORTAL || id == PORTAL_SAFE
}

fn portal_block_state(host: &mut dyn ServerHost) -> Option<BlockState> {
    host.block_state_id(PORTAL_SAFE_STATE)
        .or_else(|| host.block_state_id(PORTAL_STATE))
}

fn is_portal_edge_block(host: &mut dyn ServerHost, state: BlockState) -> bool {
    let Some(name) = host.block_state_string(state) else {
        return false;
    };
    let id = id_part(&name).to_owned();
    if let Some(key) = host.block_key(&id)
        && host.block_in_tag(key, "twilightforest:portal/edge") == Some(true)
    {
        return true;
    }
    is_portal_edge(&id)
}

/// The nature blocks a Twilight Forest portal may be decorated with
/// (`#twilightforest:portal/decoration`): anything that grows on the rim
/// without enclosing the pool.
fn is_portal_decoration_id(id: &str) -> bool {
    id.ends_with("_grass")
        || id.ends_with("_fern")
        || id.ends_with("_bush")
        || id.ends_with("_flower")
        || id.ends_with("_tulip")
        || id.ends_with("_mushroom")
        || id.ends_with("_sapling")
        || id.ends_with("_petals")
        || matches!(
            id,
            "minecraft:short_grass"
                | "minecraft:tall_grass"
                | "minecraft:fern"
                | "minecraft:large_fern"
                | "minecraft:dead_bush"
                | "minecraft:bush"
                | "minecraft:firefly_bush"
                | "minecraft:sugar_cane"
                | "minecraft:sweet_berry_bush"
                | "minecraft:glow_lichen"
                | "minecraft:red_mushroom"
                | "minecraft:brown_mushroom"
                | "minecraft:dandelion"
                | "minecraft:poppy"
                | "minecraft:blue_orchid"
                | "minecraft:allium"
                | "minecraft:azure_bluet"
                | "minecraft:oxeye_daisy"
                | "minecraft:cornflower"
                | "minecraft:lily_of_the_valley"
                | "minecraft:pink_petals"
                | "minecraft:wildflowers"
                | "minecraft:leaf_litter"
                | "twilightforest:mushgloom"
                | "twilightforest:mayapple"
                | "twilightforest:fiddlehead"
                | "twilightforest:clover_patch"
                | "twilightforest:moss_patch"
                | "twilightforest:fallen_leaves"
                | "twilightforest:giant_leaves"
                | "twilightforest:hardened_dark_leaves"
                | "twilightforest:raspberry_bush"
                | "twilightforest:blackberry_bush"
                | "twilightforest:blueberry_bush"
                | "twilightforest:maloberry_bush"
                | "twilightforest:copper_oreberry_bush"
                | "twilightforest:iron_oreberry_bush"
                | "twilightforest:gold_oreberry_bush"
                | "twilightforest:essence_oreberry_bush"
                | "minecraft:short_dry_grass"
                | "minecraft:tall_dry_grass"
                | "minecraft:big_dripleaf"
                | "minecraft:big_dripleaf_stem"
                | "minecraft:small_dripleaf"
                | "minecraft:attached_melon_stem"
                | "minecraft:attached_pumpkin_stem"
        )
}

fn is_portal_decoration(host: &mut dyn ServerHost, state: BlockState) -> bool {
    let Some(name) = host.block_state_string(state) else {
        return false;
    };
    let id = id_part(&name).to_owned();
    if let Some(key) = host.block_key(&id)
        && host.block_in_tag(key, "twilightforest:portal/decoration") == Some(true)
    {
        return true;
    }
    is_flower(host, state) || is_portal_decoration_id(&id)
}

fn is_water_source(name: &str) -> bool {
    if id_part(name) != "minecraft:water" {
        return false;
    }
    name == "minecraft:water" || name == "minecraft:water[level=0]"
}

/// Whether a block is one of the Overworld's flowers (`#minecraft:flowers`),
/// the ring the original portal needs around its 2x2 pool. Falls back to the
/// vanilla flower names when the merged tag is unavailable.
fn is_flower(host: &mut dyn ServerHost, state: BlockState) -> bool {
    let Some(name) = host.block_state_string(state) else {
        return false;
    };
    let id = id_part(&name).to_owned();
    if let Some(key) = host.block_key(&id)
        && host.block_in_tag(key, "minecraft:flowers") == Some(true)
    {
        return true;
    }
    matches!(
        id.as_str(),
        "minecraft:dandelion"
            | "minecraft:poppy"
            | "minecraft:blue_orchid"
            | "minecraft:allium"
            | "minecraft:azure_bluet"
            | "minecraft:red_tulip"
            | "minecraft:orange_tulip"
            | "minecraft:white_tulip"
            | "minecraft:pink_tulip"
            | "minecraft:oxeye_daisy"
            | "minecraft:cornflower"
            | "minecraft:lily_of_the_valley"
            | "minecraft:wither_rose"
            | "minecraft:torchflower"
            | "minecraft:closed_eyeblossom"
            | "minecraft:open_eyeblossom"
            | "minecraft:sunflower"
            | "minecraft:lilac"
            | "minecraft:rose_bush"
            | "minecraft:peony"
            | "minecraft:pink_petals"
            | "minecraft:wildflowers"
    )
}

/// The 2x2 pool containing `at`, as `(min corner, max corner)`: four source
/// water blocks over solid ground and a grass/dirt rim with a nature block
/// growing above every rim cell. This mirrors `TFPortalBlock`'s
/// `recursivelyValidatePortal` check, simplified to the minimum 2x2 size.
fn portal_pool_at(
    level: LevelRef,
    host: &mut dyn ServerHost,
    at: [i32; 3],
) -> Option<([i32; 3], [i32; 3])> {
    for dx in 0..=1 {
        for dz in 0..=1 {
            let (x0, z0) = (at[0] - dx, at[2] - dz);
            let y = at[1];
            let mut water = true;
            let mut bottom = true;
            for px in 0..2 {
                for pz in 0..2 {
                    let pos = [x0 + px, y, z0 + pz];
                    let state = level.block_state(host, pos)?;
                    let name = host.block_state_string(state)?;
                    if !is_water_source(&name) {
                        water = false;
                    }
                    let below = level.block_state(host, [pos[0], y - 1, pos[2]])?;
                    let below_name = host.block_state_string(below)?;
                    let below_id = id_part(&below_name);
                    let solid = below_id != AIR
                        && !matches!(
                            below_id,
                            "minecraft:cave_air"
                                | "minecraft:void_air"
                                | "minecraft:water"
                                | "minecraft:lava"
                        )
                        && host.block_states().replaceable(below) != Some(true);
                    if !solid {
                        bottom = false;
                    }
                }
            }
            if !water || !bottom {
                continue;
            }
            // The rim sits at the water's own block level and must be
            // grass/dirt/farmland, with a nature block one block above it.
            let mut ring = true;
            for px in -1..=2 {
                for pz in -1..=2 {
                    if (0..2).contains(&px) && (0..2).contains(&pz) {
                        continue;
                    }
                    let rim_pos = [x0 + px, y, z0 + pz];
                    let Some(rim) = level.block_state(host, rim_pos) else {
                        ring = false;
                        break;
                    };
                    if !is_portal_edge_block(host, rim) {
                        ring = false;
                        break;
                    }
                    let above_pos = [x0 + px, y + 1, z0 + pz];
                    let Some(above) = level.block_state(host, above_pos) else {
                        ring = false;
                        break;
                    };
                    if !is_portal_decoration(host, above) {
                        ring = false;
                        break;
                    }
                }
                if !ring {
                    break;
                }
            }
            if ring {
                return Some(([x0, y, z0], [x0 + 1, y, z0 + 1]));
            }
        }
    }
    None
}

fn spawn_portal_particles(level: LevelRef, host: &mut dyn ServerHost, centre: [f64; 3], count: i32) {
    if let Some(particle) = PORTAL_PARTICLE.get().copied() {
        let options = ParticleOptions::simple(particle);
        let _ = level.send_particles(
            host,
            &options,
            None,
            centre,
            [0.6, 0.5, 0.6],
            0.02,
            count,
        );
    }
}

const SQUARE: [(i32, i32); 4] = [(0,0),(1,0),(0,1),(1,1)];

fn write_gate(level: LevelRef, host: &mut dyn ServerHost, [x,y,z]: Corner) -> bool {
    let Some(portal) = portal_block_state(host) else { return false; };
    let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS;
    let mut original = Vec::new();
    for (dx,dz) in SQUARE {
        let at = [x+dx, y, z+dz];
        let Some(state) = level.block_state(host, at) else { return false; };
        original.push((at, state));
    }
    for &(at, _) in &original {
        if level.set_block(host, at, portal, flags).is_err()
            || level.block_state(host, at) != Some(portal)
        {
            for &(pos, state) in &original {
                let _ = level.set_block(host, pos, state, flags);
            }
            return false;
        }
    }
    true
}

/// The original's lightning beat: the whoosh, a lightning bolt and the portal
/// particles over the pool, before the portal blocks themselves appear.
fn strike_portal(host: &mut dyn ServerHost, level: LevelRef, centre: [f64; 3]) {
    let _ = level.play_sound(host, WHOOSH, centre, SoundSource::Blocks, 1.0, 1.0);
    let _ = level.strike_lightning(host, centre, true);
    spawn_portal_particles(level, host, centre, 128);
}

fn name_at(level: LevelRef, host: &dyn ServerHost, at: Corner) -> Option<String> {
    let state = level.block_state(host, at)?;
    let name = host.block_state_string(state)?;
    Some(id_part(&name).to_owned())
}

fn clear_cell(id: &str) -> bool {
    matches!(id, AIR | "minecraft:cave_air" | "minecraft:void_air" | "minecraft:snow")
        || (is_portal_decoration_id(id) && !id.contains("berry_bush"))
}

fn safe_exit(level: LevelRef, host: &mut dyn ServerHost, [x,y,z]: Corner) -> Option<[f64; 3]> {
    for (dx,dz) in [(2,0),(2,1),(-1,0),(-1,1),(0,2),(1,2),(0,-1),(1,-1),
                    (-1,-1),(-1,2),(2,-1),(2,2)] {
        let (a,b) = (x+dx,z+dz);
        let Some(base) = name_at(level, host, [a,y,b]) else { continue; };
        if is_portal_id(&base) || matches!(base.as_str(), "minecraft:magma_block"
            | "minecraft:cactus" | "minecraft:campfire" | "minecraft:soul_campfire"
            | "minecraft:powder_snow" | "minecraft:wither_rose")
            || level.block_face_sturdy(host,[a,y,b],BlockFace::Up,SupportType::Full) != Some(true)
            || !(1..=2).all(|dy| name_at(level,host,[a,y+dy,b]).is_some_and(|id| clear_cell(&id)))
        { continue; }
        let (cx,cy,cz) = (a as f64+0.5, y as f64+1.0, b as f64+0.5);
        if level.has_collisions(host,[cx-0.31,cy,cz-0.31,cx+0.31,cy+1.85,cz+0.31]) == Some(false) {
            return Some([cx,cy,cz]);
        }
    }
    None
}

fn full_gate(level: LevelRef, host: &dyn ServerHost, [x,y,z]: Corner) -> bool {
    SQUARE.iter().all(|&(dx,dz)| name_at(level,host,[x+dx,y,z+dz])
        .is_some_and(|name| is_portal_id(&name)))
}

// Never merge a diagonal neighbour, an incomplete pool or a different floor.
fn portal_anchor(level: LevelRef, host: &dyn ServerHost, [x,y,z]: Corner) -> Option<Corner> {
    SQUARE.iter().map(|&(dx,dz)| [x-dx,y,z-dz]).find(|&pos| full_gate(level,host,pos))
}

fn natural_floor(id: &str) -> bool {
    is_portal_edge(id) || matches!(id, "minecraft:stone" | "minecraft:gravel"
        | "minecraft:sand" | "minecraft:snow_block" | "minecraft:deepslate"
        | "minecraft:clay" | "minecraft:ice" | "minecraft:packed_ice")
}

// Repair only the original four cells. Never dig into a player's building.
fn repair_gate(level: LevelRef, host: &mut dyn ServerHost, pos: Corner) -> bool {
    let [x,y,z] = pos;
    if full_gate(level,host,pos) { return true; }
    for (dx,dz) in SQUARE {
        let at = [x+dx,y,z+dz];
        if !name_at(level,host,at).is_some_and(|id|
            is_portal_id(&id) || clear_cell(&id) || id == "minecraft:water" || is_portal_edge(&id))
            || level.block_face_sturdy(host,[at[0],y-1,at[2]],BlockFace::Up,SupportType::Full) != Some(true)
        { return false; }
    }
    write_gate(level,host,pos)
}

// The inner square and its twelve rim cells are the entire footprint.
// Check the site before editing. Do not erase buildings or land in a canopy.
fn build_arrival(level: LevelRef, host: &mut dyn ServerHost, x: i32, z: i32) -> Option<Corner> {
    let (bottom,height) = level.height(host)?;
    let top = bottom + height - 1;
    let mut y = None;
    for h in (bottom+1..=top-2).rev() {
        let id = name_at(level,host,[x,h,z])?;
        if natural_floor(&id) || id == "minecraft:water" { y = Some(h); break; }
        if !clear_cell(&id) && !id.ends_with("_leaves") && !id.ends_with("_log")
            && !id.ends_with("_wood") { return None; }
    }
    let mut y = y?;
    for _ in 0..3 {
        let mut raise = false;
        for dx in -1..=2 {
            for dz in -1..=2 {
                for dy in 1..=2 {
                    let id = name_at(level,host,[x+dx,y+dy,z+dz])?;
                    if natural_floor(&id) || id == "minecraft:water" {
                        raise = true;
                    } else if !clear_cell(&id) { return None; }
                }
            }
        }
        if !raise { break; }
        y += 1;
    }
    let air = host.block_state_id(AIR)?;
    let dirt = host.block_state_id("minecraft:dirt")?;
    let grass = host.block_state_id("minecraft:grass_block[snowy=false]")?;
    let mut writes = Vec::new();
    let plants = ["minecraft:poppy","minecraft:fern","minecraft:dandelion","minecraft:short_grass",
                  "minecraft:azure_bluet","minecraft:oxeye_daisy","minecraft:cornflower"];
    for dx in -1..=2 {
        for dz in -1..=2 {
            let (a,b) = (x+dx,z+dz);
            let inside = (0..2).contains(&dx) && (0..2).contains(&dz);
            for dy in -1..=2 {
                let at = [a,y+dy,b];
                let id = name_at(level,host,at)?;
                if !clear_cell(&id) && (dy > 0 || !(natural_floor(&id) || id == "minecraft:water")) {
                    return None;
                }
                let state = match dy {
                    -1 if natural_floor(&id) => continue,
                    -1 => dirt,
                    0 if inside => continue,
                    0 => grass,
                    1 if !inside => host.block_state_id(plants[(a*13+b*17).rem_euclid(plants.len() as i32) as usize]).unwrap_or(air),
                    _ => air,
                };
                let old = level.block_state(host,at)?;
                if old != state { writes.push((at,old,state)); }
            }
        }
    }
    let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS;
    let mut done = 0;
    for &(at,_,new) in &writes {
        if level.set_block(host,at,new,flags).is_err() { break; }
        done += 1;
    }
    let pos = [x,y,z];
    if done == writes.len() && safe_exit(level,host,pos).is_some() && write_gate(level,host,pos) {
        return Some(pos);
    }
    for &(at,old,_) in writes[..done].iter().rev() {
        let _ = level.set_block(host,at,old,flags);
    }
    None
}

/// Where a portal in `from` sends the player: the Twilight Forest or the
/// Overworld.
fn destination(from: &str) -> &'static str {
    if from == DIM {
        OVERWORLD
    } else {
        DIM
    }
}

fn resolve_gate(level: LevelRef, host: &mut dyn ServerHost, source: Corner, linked: Option<Corner>,
                pairs: &[Pair], side: usize) -> Option<Corner> {
    if let Some(pos) = linked {
        return repair_gate(level,host,pos).then_some(pos);
    }
    // Upgrade pre-pairing worlds by looking down the exact column across
    // the whole level. Never borrow a neighbouring or already claimed gate.
    let [x,y,z] = source;
    let (bottom,height) = level.height(host)?;
    let mut existing = None;
    for h in bottom..bottom+height {
        let at = [x,h,z];
        if full_gate(level,host,at) && !pairs.iter().any(|p| p[side]==at)
            && existing.is_none_or(|old: Corner| (old[1]-y).abs() > (h-y).abs()) {
            existing = Some(at);
        }
    }
    if existing.is_some() { return existing; }
    for (dx,dz) in [(0,0),(5,0),(-5,0),(0,5),(0,-5),(5,5),(5,-5),(-5,5),(-5,-5)] {
        let (a,b)=(x+dx,z+dz);
        if pairs.iter().any(|p| (p[side][0]-a).abs()<4 && (p[side][2]-b).abs()<4) {
            continue;
        }
        if let Some(pos) = build_arrival(level,host,a,b) { return Some(pos); }
    }
    None
}

fn portal_below(level: LevelRef, host: &mut dyn ServerHost, feet: [f64; 3]) -> Option<Corner> {
    let [x,y,z] = feet.map(|v| v.floor() as i32);
    for at in [[x,y,z],[x,y-1,z]] {
        if feet[1] > at[1] as f64 + 1.05 { continue; }
        if let Some(id) = name_at(level,host,at)
            && is_portal_id(&id)
            && let Some(corner) = portal_anchor(level,host,at) {
            if id == PORTAL { write_gate(level,host,corner); }
            return Some(corner);
        }
    }
    None
}

#[derive(Default)]
pub struct TwilightForest;

/// The map id the original's map items are bound to, if `item` is one.
/// Single-player entry check: the local player has no guest move report, so the
/// `player_move` hook never sees them. The tick path checks the same block.
fn tick_portal(host: &mut dyn ServerHost, player: PlayerRef) {
    let uuid = player.uuid();
    let entity = player.entity();
    let Some(level) = entity.level(host) else {
        return;
    };
    let Some(pos) = entity.position(host) else {
        return;
    };
    let creative = player.is_creative(host).unwrap_or(false);
    schedule_portal(host, uuid, level, pos, creative);
}

fn schedule_portal(host: &mut dyn ServerHost, uuid: u128, level: LevelRef, pos: [f64;3], creative: bool) {
    let anchor = portal_below(level,host,pos);
    let dim = anchor.and_then(|_| level.dimension().id(host));
    let mut tasks = player_tasks().lock().unwrap_or_else(|e| e.into_inner());
    tasks.retain(|_,(player,world,at)| *player != uuid ||
        (Some(*at)==anchor && Some(world.as_str())==dim.as_deref()));
    if tasks.values().any(|t| t.0 == uuid) { return; }
    drop(tasks);
    let (Some(at),Some(world)) = (anchor,dim) else { return; };
    if world != OVERWORLD && world != DIM { return; }
    let Some(now) = level.game_time(host) else {
        return;
    };
    if cooldowns()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&uuid)
        .is_some_and(|until| now < *until)
    {
        return;
    }
    let token = next_token();
    player_tasks()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(token, (uuid,world,at));
    let cfg = tf_commands::config();
    let delay = if creative { cfg.portal_creative_delay } else { cfg.portal_default_delay };
    if host.schedule_task(delay, token).is_err() {
        player_tasks()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&token);
    }
}

fn map_id_of(item: &str) -> Option<i32> {
    match item {
        ITEM_MAGIC_MAP | ITEM_FILLED_MAGIC_MAP => Some(MAP_ID_MAGIC),
        ITEM_MAZE_MAP | ITEM_FILLED_MAZE_MAP => Some(MAP_ID_MAZE),
        ITEM_ORE_MAP | ITEM_FILLED_ORE_MAP => Some(MAP_ID_ORE),
        ITEM_BOSS_MAP | ITEM_FILLED_BOSS_MAP => Some(MAP_ID_BOSS),
        _ => None,
    }
}

/// A block's vanilla map colour id, shaded like `MapColor`'s four shades.
fn map_color(name: &str) -> u8 {
    let name = name.split('[').next().unwrap_or(name);
    let color = if name.contains("water") {
        12
    } else if name.contains("lava") {
        4
    } else if name.contains("snow") || name.contains("ice") {
        8
    } else if name.contains("grass") || name.contains("moss") {
        1
    } else if name.contains("leaves") || name.contains("sapling") || name.contains("flower") {
        7
    } else if name.contains("dirt") || name.contains("mud") || name.contains("farmland") {
        10
    } else if name.contains("sand") {
        2
    } else if name.contains("log") || name.contains("wood") || name.contains("planks") {
        13
    } else if name.contains("obsidian") || name.contains("bedrock") {
        29
    } else if name.contains("twilight_portal") {
        25
    } else {
        11
    };
    color * 4 + 1
}

/// A 128x128 map picture of the Twilight Forest around the player.
///
/// The original's magic map shows the explored dimension; sampling the world
/// surface in a 128-block square and mapping block kinds to vanilla map
/// colours gives the same reading at the map's scale 0 (one pixel = one block,
/// one sampled block per pixel, with an explored-area mask like the original).
fn magic_map_image(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    ore_only: bool,
) -> Option<Vec<u8>> {
    let entity = player.entity();
    let Some(position) = entity.position(host) else {
        return None;
    };
    let Some(level) = entity.level(host) else {
        return None;
    };
    let Some(dimension) = level.dimension().id(host) else {
        return None;
    };
    let uuid = player.uuid();
    mark_explored(uuid, position);
    save_explored(host);
    let center_x = position[0].floor() as i32;
    let center_z = position[2].floor() as i32;
    // One pixel per block: the original's scale-0 magic map (128x128 columns,
    // 2 blocks per column read from `read_columns`, well inside MAX_READ).
    const SAMPLE: usize = 128;
    let mut columns = Vec::with_capacity(SAMPLE * SAMPLE);
    for row in 0..SAMPLE {
        for column in 0..SAMPLE {
            columns.push((center_x - 64 + column as i32, center_z - 64 + row as i32));
        }
    }
    let read = match host.read_columns(&dimension, &columns, Heightmap::WorldSurface, (1, 0)) {
        Ok(read) => read,
        Err(_) => return None,
    };
    let heights = read.bases;
    let mut palette_colors = Vec::with_capacity(read.palette.len());
    let mut palette_is_ore = Vec::with_capacity(read.palette.len());
    for state in &read.palette {
        let name = host.block_state_string(*state).unwrap_or_default();
        let ore = name.contains("_ore");
        let color = host
            .block_states()
            .map_color(*state)
            .filter(|color| *color != 0)
            .unwrap_or_else(|| map_color(&name) / 4);
        palette_colors.push(color);
        palette_is_ore.push(ore);
    }
    let mut pixels = vec![0u8; 128 * 128];
    for row in 0..SAMPLE {
        for column in 0..SAMPLE {
            let index = row * SAMPLE + column;
            let Some(Some(height)) = heights.get(index).copied() else {
                continue;
            };
            let bx = center_x - 64 + column as i32;
            let bz = center_z - 64 + row as i32;
            let palette_index = read.blocks.get(index).copied().unwrap_or(u16::MAX) as usize;
            let (Some(color), Some(ore)) = (
                palette_colors.get(palette_index).copied(),
                palette_is_ore.get(palette_index).copied(),
            ) else {
                continue;
            };
            // `MapItem.update`'s shade from the north neighbour's height.
            let shade = if row > 0
                && let Some(Some(north)) = heights.get(index - SAMPLE).copied()
            {
                if height > north {
                    if height - 1 > north { 3 } else { 2 }
                } else if height + 1 < north {
                    0
                } else {
                    1
                }
            } else {
                1
            };
            let packed = if ore_only {
                if ore {
                    28 * 4 + shade
                } else {
                    11 * 4 + 1
                }
            } else {
                color.saturating_mul(4).saturating_add(shade)
            };
            let cell = [(bx).div_euclid(16), (bz).div_euclid(16)];
            if explored().lock().unwrap_or_else(|e| e.into_inner()).contains_key(&(uuid, cell)) {
                pixels[row * 128 + column] = packed;
            }
        }
    }
    // Boss markers: drawn from the cache the map marker task fills.
    draw_boss_markers(host, level, center_x, center_z, &mut pixels);
    Some(pixels)
}

/// The boss kinds a map marks, with their marker colour (a packed map colour:
/// `MapColor id * 4 + shade`).
const BOSS_MARKERS: &[(&str, u8)] = &[
    ("twilightforest:lich", 25 * 4 + 2),
    ("twilightforest:naga", 7 * 4 + 2),
    ("twilightforest:hydra", 28 * 4 + 2),
    ("twilightforest:ur_ghast", 23 * 4 + 2),
    ("twilightforest:snow_queen", 12 * 4 + 3),
    ("twilightforest:minoshroom", 10 * 4 + 2),
    ("twilightforest:alpha_yeti", 8 * 4 + 3),
    ("twilightforest:armored_giant", 11 * 4 + 2),
    ("twilightforest:giant_miner", 11 * 4 + 2),
    ("twilightforest:king_spider", 29 * 4 + 2),
    ("twilightforest:knight_phantom", 3 * 4 + 3),
    ("twilightforest:carminite_golem", 28 * 4 + 1),
];

/// The boss structures a map marks, with their marker colour (a packed map
/// colour: `MapColor id * 4 + shade`).
const BOSS_STRUCTURES: &[(&str, u8)] = &[
    ("twilightforest:lich_tower", 25 * 4 + 2),
    ("twilightforest:naga_courtyard", 7 * 4 + 2),
    ("twilightforest:hydra_lair", 28 * 4 + 2),
    ("twilightforest:dark_tower", 23 * 4 + 2),
    ("twilightforest:aurora_palace", 12 * 4 + 3),
    ("twilightforest:knight_stronghold", 3 * 4 + 3),
    ("twilightforest:giant_house", 11 * 4 + 2),
    ("twilightforest:labyrinth", 10 * 4 + 2),
    ("twilightforest:final_castle", 28 * 4 + 1),
    ("twilightforest:hedge_maze", 7 * 4 + 1),
    ("twilightforest:quest_grove", 6 * 4 + 2),
];

/// Draw a 9x9 boss skull marker at picture pixel `(cx, cz)`, clipped to the
/// picture; adjacent markers share their border.
fn draw_boss_icon(pixels: &mut [u8], cx: i32, cz: i32, color: u8) {
    const PATTERN: [&[u8]; 9] = [
        b"  #####  ",
        b" ####### ",
        b"##o###o##",
        b"#########",
        b"##o###o##",
        b" ####### ",
        b"  #####  ",
        b"   ###   ",
        b"   ###   ",
    ];
    for (row, line) in PATTERN.iter().enumerate() {
        for (col, cell) in line.iter().enumerate() {
            let x = cx - 4 + col as i32;
            let z = cz - 4 + row as i32;
            if !(0..128).contains(&x) || !(0..128).contains(&z) {
                continue;
            }
            let value = match cell {
                b'#' => color,
                b'o' => 8 * 4 + 3,
                _ => 29 * 4,
            };
            pixels[(z * 128 + x) as usize] = value;
        }
    }
}

/// Mark the boss structures whose starts are in this level's resident chunks,
/// pinned to the picture edge when outside it. A loaded-chunk read, not a
/// generator search, so it fits the wasm hook's tick budget.
fn draw_boss_markers(
    host: &mut dyn ServerHost,
    level: LevelRef,
    center_x: i32,
    center_z: i32,
    pixels: &mut [u8],
) {
    // Real structure starts from the engine's resident-chunk query, plus live
    // boss entities, pinned to the picture edge when outside the 128x128 frame.
    for (structure, color) in BOSS_STRUCTURES {
        let Some(starts) = level.loaded_structure_starts(host, structure) else { continue };
        for [sx, sy, sz] in starts {
            let px = (sx - center_x + 64).clamp(4, 123);
            let pz = (sz - center_z + 64).clamp(4, 123);
            draw_boss_icon(pixels, px, pz, *color);
            let _ = sy;
        }
    }
    if let Some(entities) = level.all_entities(host) {
        for entity in entities {
            let Some(kind) = entity.kind(host) else { continue };
            let id = kind.id(host);
            let Some((_, color)) = BOSS_MARKERS.iter().find(|(k, _)| *k == id) else { continue };
            let Some(pos) = entity.position(host) else { continue };
            let px = (pos[0].floor() as i32 - center_x + 64).clamp(4, 123);
            let pz = (pos[2].floor() as i32 - center_z + 64).clamp(4, 123);
            draw_boss_icon(pixels, px, pz, *color);
        }
    }
}
/// `"<phase name>"` for the game time's moon phase (day 0 is a full moon).
fn moon_phase_name(game_time: i64) -> &'static str {
    const NAMES: [&str; 8] = [
        "Full Moon",
        "Waning Gibbous",
        "Last Quarter",
        "Waning Crescent",
        "New Moon",
        "Waxing Crescent",
        "First Quarter",
        "Waxing Gibbous",
    ];
    let day = game_time.div_euclid(24000);
    NAMES[(day + 8) as usize % 8]
}

/// The overworld clock as `HH:MM`, tick 0 being 06:00.
fn watch_time(game_time: i64) -> String {
    let day_ticks = game_time.rem_euclid(24000);
    let minutes = day_ticks * 24 * 60 / 24000;
    let minutes = (minutes + 6 * 60) % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The original's magic maps: a filled map whose picture the server sends.
struct TwilightMap {
    item: &'static str,
}

#[mod_api::horizon_part]
impl ItemPart for TwilightMap {
    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let map_id = map_id_of(self.item)?;
        let player = host.player(event.player)?;
        let ore_only = matches!(self.item, ITEM_ORE_MAP | ITEM_FILLED_ORE_MAP);
        if let Some(colors) = magic_map_image(host, player, ore_only) {
            let _ = player.send_map(host, map_id, &colors);
        }
        None
    }
}

/// The moon dial and pocket watch: reading the level's clock.
struct TwilightDial {
    item: &'static str,
}

#[mod_api::horizon_part]
impl ItemPart for TwilightDial {
    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let now = level.game_time(host)?;
        let text = if self.item == ITEM_MOON_DIAL {
            format!("Moon Dial: {}", moon_phase_name(now))
        } else {
            format!("Pocket Watch: {}", watch_time(now))
        };
        let _ = player.action_bar(host, Text::literal(text));
        Some(InteractionResult::SuccessServer)
    }
}

/// The Moonworm Queen: a click on a block puts a moonworm (the original's
/// glowing torch-like block) on its face.
struct MoonwormQueen;

#[mod_api::horizon_part]
impl ItemPart for MoonwormQueen {
    fn use_on(
        &self,
        host: HostSide<'_>,
        event: &mut UseOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let level = host.player(event.player)?.level(host)?;
        let at = std::array::from_fn(|i| event.pos[i] + event.face[i]);
        if !matches!(name_at(level,host,at)?.as_str(), AIR | "minecraft:cave_air") { return None; }
        let worm = host.block_state_id("twilightforest:moonworm")?;
        level.set_block(host,at,worm,BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS).ok()?;
        Some(InteractionResult::SuccessServer)
    }
}

/// The Magic Painting: placing it hangs a painting on the clicked wall. The
/// original's layered TF painting entity is not reachable from a content mod,
/// so this hangs a vanilla painting (of the clicked face) as the closest
/// stand-in; the TF layered paintings themselves are only data in the jar.
struct MagicPainting;

#[mod_api::horizon_part]
impl ItemPart for MagicPainting {
    fn use_on(
        &self,
        host: HostSide<'_>,
        event: &mut UseOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let at = [
            event.pos[0] + event.face[0],
            event.pos[1] + event.face[1],
            event.pos[2] + event.face[2],
        ];
        // Painting direction: 0 south (+z), 1 west (-x), 2 north (-z), 3 east (+x).
        let facing = if event.face[2] != 0 {
            if event.face[2] > 0 { 2 } else { 0 }
        } else if event.face[0] != 0 {
            if event.face[0] > 0 { 1 } else { 3 }
        } else {
            0
        };
        // `variant` is the vanilla painting keyword without a namespace.
        let ran = host.commands().run_command(&format!(
            "summon minecraft:painting {} {} {} {{facing:{}b,variant:\"kebab\"}}",
            f64::from(at[0]) + 0.5,
            f64::from(at[1]) + 0.5,
            f64::from(at[2]) + 0.5,
            facing
        ));
        if ran {
            let _ = host
                .commands()
                .run_command("clear @s twilightforest:magic_painting 1");
        }
        ran.then_some(InteractionResult::SuccessServer)
    }
}

/// The Lamp of Cinders: lights a fire where the player clicked.
struct LampOfCinders;

#[mod_api::horizon_part]
impl ItemPart for LampOfCinders {
    fn use_on(
        &self,
        host: HostSide<'_>,
        event: &mut UseOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let level = host.player(event.player)?.level(host)?;
        let id = name_at(level,host,event.pos)?;
        if !matches!(id.as_str(), "twilightforest:green_thorns" | "twilightforest:brown_thorns") {
            return None;
        }
        let state = host.block_state_id("twilightforest:burnt_thorns")?;
        let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS;
        level.set_block(host,event.pos,state,flags).ok()?;
        Some(InteractionResult::SuccessServer)
    }
}

fn consume_one(host: &mut dyn ServerHost, player: PlayerRef, hand: Hand, stack: &ItemStack) {
    if player.is_creative(host) != Some(true) && let Some(living) = host.living(player.entity()) {
        let _ = living.set_hand_item(host, hand, stack.clone().shrink(1));
    }
}

struct MagicBeans;

#[mod_api::horizon_part]
impl ItemPart for MagicBeans {
    fn use_on(&self, host: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return None; };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let [x,y,z] = event.pos;
        if event.face != [0,1,0] || name_at(level,host,event.pos)? != "twilightforest:uberous_soil" {
            return None;
        }
        let stalk = host.block_state_id("twilightforest:huge_stalk[axis=y]")
            .or_else(|| host.block_state_id("twilightforest:huge_stalk"))?;
        let leaves = host.block_state_id("twilightforest:beanstalk_leaves")?;
        let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS;
        let open = |host: &dyn ServerHost, pos| name_at(level,host,pos)
            .is_some_and(|id| matches!(id.as_str(), AIR | "minecraft:cave_air" | "minecraft:short_grass"));
        let height = (1..=96).take_while(|dy| open(host,[x,y+dy,z])).count() as i32;
        if height < 4 { return None; }
        for dy in 1..=height {
            if level.set_block(host,[x,y+dy,z],stalk,flags).is_err() { break; }
            if dy == 1 { consume_one(host,player,event.hand,event.stack); }
            let (dx,dz) = [(1,0),(1,1),(0,1),(-1,1),(-1,0),(-1,-1),(0,-1),(1,-1)][(dy%8) as usize];
            let at = [x+dx,y+dy,z+dz];
            if open(host,at) { let _ = level.set_block(host,at,leaves,flags); }
        }
        Some(InteractionResult::SuccessServer)
    }
}

struct OreMeter;

#[mod_api::horizon_part]
impl ItemPart for OreMeter {
    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let position = player.entity().position(host)?;
        let (px, py, pz) = (
            position[0].floor() as i32,
            position[1].floor() as i32,
            position[2].floor() as i32,
        );
        let mut ores = 0;
        for dx in -3..=3 {
            for dy in -3..=3 {
                for dz in -3..=3 {
                    if let Some(state) = level.block_state(host, [px + dx, py + dy, pz + dz])
                        && let Some(name) = host.block_state_string(state)
                        && name.contains("_ore")
                    {
                        ores += 1;
                    }
                }
            }
        }
        let _ = player.action_bar(host, Text::literal(format!("Ore Meter: {ores} ores nearby")));
        Some(InteractionResult::SuccessServer)
    }
}

/// The Essence Berry: eating one gives experience, as the original drops an
/// experience orb instead of restoring hunger.
struct EssenceBerry;

#[mod_api::horizon_part]
impl ItemPart for EssenceBerry {
    fn use_item(
        &self,
        host: HostSide<'_>,
        _event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let _ = host.commands().run_command(
            "execute at @p run summon minecraft:experience_orb ~ ~1 ~ {Value:12s}",
        );
        let _ = host
            .commands()
            .run_command("execute at @p run clear @p twilightforest:essence_berry 1");
        Some(InteractionResult::SuccessServer)
    }
}

/// The Ore Magnet: on use, the first ore vein found up to 32 blocks along the
/// player's line of sight is pulled to the empty spot just ahead of them, the
/// way the original's `OreMagnetItem.doMagnet` moves a vein to its base block.
struct OreMagnet;

fn ore_magnet_replaceable(name: &str) -> bool {
    let id = id_part(name);
    id.contains("air")
        || id.contains("short_grass")
        || id == "minecraft:grass"
        || id.contains("fern")
        || name.contains("flower")
        || name.contains("vine")
        || name.contains("snow")
        || id == "minecraft:water"
}

#[mod_api::horizon_part]
impl ItemPart for OreMagnet {
    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let player = host.player(event.player)?;
        let entity = player.entity();
        let level = entity.level(host)?;
        let eye = entity.eye_position(host)?;
        let view = entity.view_vector(host)?;
        let mut base: Option<[i32; 3]> = None;
        let mut found: Option<([i32; 3], BlockState)> = None;
        for step in 1..=32 {
            let at = [
                (eye[0] + view[0] * f64::from(step)).floor() as i32,
                (eye[1] + view[1] * f64::from(step)).floor() as i32,
                (eye[2] + view[2] * f64::from(step)).floor() as i32,
            ];
            let Some(state) = level.block_state(host, at) else {
                break;
            };
            let Some(name) = host.block_state_string(state) else {
                break;
            };
            if base.is_none() {
                if ore_magnet_replaceable(&name) {
                    base = Some(at);
                }
                continue;
            }
            let id = id_part(&name).to_owned();
            if id.contains("_ore") && !id.contains("oreberry") {
                found = Some((at, state));
                break;
            }
        }
        let (base, (ore_at, ore_state)) = (base?, found?);
        let mut vein: Vec<[i32; 3]> = Vec::new();
        let mut stack = vec![ore_at];
        while let Some(at) = stack.pop() {
            if vein.len() >= 24 || vein.contains(&at) {
                continue;
            }
            let Some(state) = level.block_state(host, at) else {
                continue;
            };
            if state != ore_state {
                continue;
            }
            vein.push(at);
            for [dx, dy, dz] in [
                [1, 0, 0],
                [-1, 0, 0],
                [0, 1, 0],
                [0, -1, 0],
                [0, 0, 1],
                [0, 0, -1],
            ] {
                stack.push([at[0] + dx, at[1] + dy, at[2] + dz]);
            }
        }
        let Some(stone) = host.block_state_id("minecraft:stone") else {
            return None;
        };
        let offset = [
            base[0] - ore_at[0],
            base[1] - ore_at[1],
            base[2] - ore_at[2],
        ];
        let mut moved = 0;
        for at in &vein {
            let target = [at[0] + offset[0], at[1] + offset[1], at[2] + offset[2]];
            let Some(target_state) = level.block_state(host, target) else {
                continue;
            };
            let Some(target_name) = host.block_state_string(target_state) else {
                continue;
            };
            if !ore_magnet_replaceable(&target_name) {
                continue;
            }
            if level
                .set_block(
                    host,
                    *at,
                    stone,
                    BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS,
                )
                .is_err()
            {
                continue;
            }
            if level
                .set_block(
                    host,
                    target,
                    ore_state,
                    BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS,
                )
                .is_ok()
            {
                moved += 1;
            }
        }
        if moved == 0 {
            return None;
        }
        if let Some(pos) = entity.position(host) {
            let _ = level.play_sound(
                host,
                "minecraft:block.respawn_anchor.charge",
                pos,
                SoundSource::Blocks,
                1.0,
                1.0,
            );
        }
        let _ = player.action_bar(host, Text::literal(format!("Ore Magnet: moved {moved} ores")));
        Some(InteractionResult::SuccessServer)
    }
}

/// The Twilight Forest swords' on-hit magic: the Ice Sword slows, the Fiery
/// Sword sets the target alight (`Item.hurtEnemy` in the original).
struct SwordEffect {
    item: &'static str,
    slowness: Option<(i32, i32)>,
    fire_ticks: Option<i32>,
}

#[mod_api::horizon_part]
impl ItemPart for SwordEffect {
    fn hurt_enemy(&self, host: &mut dyn ServerHost, event: &mut HurtEnemyEvent<'_>) {
        if event.stack.item().id(host) != self.item {
            return;
        }
        let Some(target) = host.entity(event.entity) else {
            return;
        };
        if let Some(ticks) = self.fire_ticks {
            let _ = target.set_remaining_fire_ticks(host, ticks);
        }
        if let Some((duration, amplifier)) = self.slowness
            && let Some(key) = host.effect_key("minecraft:slowness")
            && let Some(living) = host.living(target)
        {
            let _ = living.add_effect(
                host,
                &ActiveEffect::new(key, duration, amplifier, false, true, true),
            );
        }
    }
}

/// The Mazebreaker and the Twilight tools that cut maze and castle blocks
/// faster: a break-speed multiplier on those blocks only.
struct MazeBreaker {
    item: &'static str,
    speed: f32,
}

impl MazeBreaker {
    fn applies(&self, host: &mut dyn ServerHost, event: &PlayerBreakSpeedEvent) -> bool {
        let Some(entity) = host.entity(event.player) else {
            return false;
        };
        let Some(living) = host.living(entity) else {
            return false;
        };
        let Some(stack) = living.weapon_item(host) else {
            return false;
        };
        if stack.item().id(host) != self.item {
            return false;
        }
        let Some(name) = host
            .entity(event.player)
            .and_then(|entity| entity.level(host))
            .and_then(|level| level.block_state(host, event.pos))
            .and_then(|state| host.block_state_string(state))
        else {
            return false;
        };
        ["maze", "castle", "towerwood", "underbrick", "nagastone", "deadrock"]
            .iter()
            .any(|kind| name.contains(kind))
    }
}

/// An item whose use runs a few server commands, the way the original's
/// magic items act on the world (`use_item` on both sides; the server runs it).
struct EffectItem {
    commands: &'static [&'static str],
}

const ICE_BOMB: &[&str] = &[
    "execute at @p run particle minecraft:snowflake ~ ~1 ~2 0.5 0.5 0.5 0.1 60",
    "execute at @p run effect give @e[type=!player,distance=..5] minecraft:slowness 5 2",
];
const ZOMBIE_SCEPTER: &[&str] = &[
    "execute at @p run summon minecraft:zombie ~ ~ ~2 {PersistenceRequired:1b,Tags:[\"nclrf_loyal_zombie\"]}",
];
const LIFEDRAIN_SCEPTER: &[&str] = &[
    "execute at @p run damage @e[type=!player,distance=..6,sort=nearest,limit=1] 6",
    "execute at @p run effect give @p minecraft:instant_health 1 1",
];
const FORTIFICATION_SCEPTER: &[&str] = &[
    "execute at @p run effect give @p minecraft:resistance 20 2",
];
const TWILIGHT_SCEPTER: &[&str] = &[
    "execute at @p run particle minecraft:end_rod ~ ~1 ~2 0.3 0.3 0.3 0.05 40",
    "execute at @p run effect give @e[type=!player,distance=..6] minecraft:glowing 10 0",
];
const CUBE_OF_ANNIHILATION: &[&str] = &[
    "execute at @p run fill ~-1 ~-1 ~2 ~1 ~1 ~4 minecraft:air",
];
const PEACOCK_FEATHER_FAN: &[&str] = &[
    "execute at @p run effect give @e[type=!player,distance=..6] minecraft:levitation 10 2",
];

#[mod_api::horizon_part]
impl ItemPart for EffectItem {
    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return None; };
        let player = host.player(event.player)?;
        let name = player.name(host)?;
        if !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') { return None; }
        let mut used = false;
        for command in self.commands {
            let command = command.replace("@p", &name);
            used |= host.commands().run_command(&command);
        }
        if !used { return None; }
        if event.stack.item().id(host) == "twilightforest:ice_bomb" {
            consume_one(host, player, event.hand, event.stack);
        }
        Some(InteractionResult::SuccessServer)
    }
}

/// `twilightforest:entity.twilightforest.quest_ram.ambient`, the sound
/// `CrumbleHornItem` plays when the use starts and at every crumble tick.
const QUEST_RAM_AMBIENT: &str = "twilightforest:entity.twilightforest.quest_ram.ambient";
/// `TFSounds.QUEST_RAM_AMBIENT`'s pitch, on both calls.
const QUEST_RAM_PITCH: f32 = 0.8;
/// `TFStats.BLOCKS_CRUMBLED`, the custom statistic the horn counts per block.
const BLOCKS_CRUMBLED: &str = "twilightforest:blocks_crumbled";

/// The special item-model types the original's item definitions name. Each is registered so
/// its definition loads; the parts a renderer could add are drawn from entity models the
/// engine does not read here, so the answer is empty and the model's `base` draws instead.
const SPECIAL_ITEM_MODELS: &[&str] = &[
    "twilightforest:trophy",
    "twilightforest:firefly",
    "twilightforest:brazier",
    "twilightforest:candelabra",
    "twilightforest:mason_jar",
    "twilightforest:skull_candle",
    "twilightforest:knightmetal_shield",
    "twilightforest:mystic_crown",
    "twilightforest:keepsake_casket",
    "twilightforest:cicada",
    "twilightforest:skull_chest",
    "twilightforest:moonworm",
];

/// The renderer of [`SPECIAL_ITEM_MODELS`]: no parts, so the special model's `base` draws.
struct BaseOnlySpecialModel;

impl SpecialModelRenderer for BaseOnlySpecialModel {
    fn extract(
        &self,
        _host: &dyn ClientHost,
        _stack: &ItemStack,
        _config: &Tag,
    ) -> Result<Vec<SpecialModelPart>, String> {
        Ok(Vec::new())
    }
}

/// `CrumbleHornItem`: the horn is channelled for 72 000 ticks. While its
/// remaining use time is above 10 ticks and a multiple of five, `doCrumble`
/// maps the 4x4x4 blocks around the point three blocks ahead of the user's
/// eyes through `twilightforest:crumble_horn` and crumbles each one that
/// rolls under its chance: air is removed as a player would remove it, any
/// other block is replaced keeping the properties it shares, and every
/// crumbled block wears the horn by one point until it breaks.
struct CrumbleHorn;

/// Replace the block at `pos` with `target`, keeping every property `target`
/// also declares, as `CrumbledBlock.result().withPropertiesOf(state)` does.
/// False when the state cannot be resolved.
fn crumble_replace(
    host: &mut dyn ServerHost,
    level: &LevelRef,
    pos: [i32; 3],
    current: &str,
    target: &str,
) -> bool {
    let Some(source) = host.block_state_id(current) else { return false; };
    let Some(mut replacement) = host.block_state_id(target) else { return false; };
    let block_states = host.block_states();
    let target_definition = block_states.definition(replacement.block()).unwrap_or_default();
    for property in target_definition {
        let Some(value) = source.property(&block_states, &property.name).ok().flatten() else { continue; };
        if !property.values.iter().any(|candidate| candidate == value) { continue; }
        let Ok(next) = replacement.with(&block_states, &property.name, value) else { continue; };
        replacement = next;
    }
    level
        .set_block(
            host,
            pos,
            replacement,
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        )
        .unwrap_or(false)
}

#[mod_api::horizon_part]
impl ItemPart for CrumbleHorn {
    fn use_duration(&self, _host: &dyn Host, event: &mut UseDurationEvent<'_>) {
        event.duration = 72_000;
    }
    fn use_animation(&self, _host: &dyn ClientHost, event: &mut UseAnimationEvent<'_>) {
        *event.animation = UseAnimation::TootHorn;
    }
    /// `shouldCauseReequipAnimation`: only a slot change or another item lowers
    /// and raises the hand; wearing the horn does not.
    fn should_cause_reequip_animation(
        &self,
        _host: &dyn ClientHost,
        event: &mut ShouldCauseReequipAnimationEvent<'_>,
    ) {
        event.reequip = event.slot_changed
            || event.old.is_none_or(|old| old.item() != event.stack.item());
    }
    fn use_item(&self, host: HostSide<'_>, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return None; };
        let player = host.player(event.player)?;
        let living = host.living(player.entity())?;
        let entity = player.entity();
        let Some(level) = entity.level(host) else { return None; };
        // `use`: start using the horn in the clicked hand, then sound it.
        if !living.start_using_item(host, event.hand) { return None; }
        if let Some(at) = entity.position(host) {
            let _ = level.play_sound(host, QUEST_RAM_AMBIENT, at, SoundSource::Players, 1.0, QUEST_RAM_PITCH);
        }
        Some(InteractionResult::Consume)
    }
    fn on_use_tick(&self, host: HostSide<'_>, event: &mut OnUseTickEvent<'_>) {
        let HostSide::Server(host) = host else { return; };
        // `onUseTick` tests the ticks left, not the ticks used: it crumbles
        // while `count > 10 && count % 5 == 0`. The hook passes that same
        // remaining count, so the cadence matches the original exactly.
        let remaining = event.remaining;
        if remaining <= 10 || remaining % 5 != 0 { return; }
        // Player item-use hooks carry entity=None; this is the acting player
        // context set by the dispatcher.
        let Some(player) = host.players().acting_player() else { return; };
        let entity = player.entity();
        let Some(level) = entity.level(host) else { return; };
        let Some(eye) = entity.eye_position(host) else { return; };
        let Some(view) = entity.view_vector(host) else { return; };
        let center = [eye[0] + view[0]*3.0, eye[1] + view[1]*3.0, eye[2] + view[2]*3.0];
        let c = [center[0].floor() as i32, center[1].floor() as i32, center[2].floor() as i32];
        // The channel's own stack, which the air path passes as the tool.
        let tool = event.stack;
        'crumble_box: for x in (c[0]-2)..=(c[0]+1) {
            for y in (c[1]-2)..=(c[1]+1) {
                for z in (c[2]-2)..=(c[2]+1) {
                    let pos = [x,y,z];
                    let Some(state) = level.block_state(host,pos) else { continue; };
                    let Some(name) = host.block_state_string(state) else { continue; };
                    let id = id_part(&name);
                    if id == AIR || id == "minecraft:cave_air" || id == "minecraft:void_air" { continue; }
                    let Ok(Some(Tag::Compound(data))) = data_map_value(host,"minecraft:block",id,"twilightforest:crumble_horn") else { continue; };
                    let lookup = |key: &str| data.iter().find(|(name, _)| name.to_string_lossy() == key).map(|(_, value)| value);
                    let chance = match lookup("crumble_chance") { Some(Tag::Float(v))=>f32::from_bits(*v), Some(Tag::Double(v))=>f64::from_bits(*v) as f32, _=>continue };
                    let result = match lookup("crumble_to") { Some(Tag::String(v))=>v.to_string_lossy(), _=>continue };
                    // A fresh roll per block, as the original's `getRandom()`.
                    let roll = crumble_roll();
                    if roll >= chance.clamp(0.0,1.0) { continue; }
                    let crumbled = if result == "minecraft:air" {
                        // `removeBlock` + `playerDestroy`: the one level drop
                        // path, with the horn as the harvester's tool.
                        level
                            .destroy_block(host, pos, true, Some(tool), false)
                            .is_ok_and(|dropped| dropped.is_some())
                    } else {
                        crumble_replace(host, &level, pos, &name, &result)
                    };
                    if !crumbled { continue; }
                    // `levelEvent(2001, pos, Block.getId(state))`: the break effect.
                    let _ = host.commands().run_command(&format!("particle minecraft:block_crumble{{block_state:\"{name}\"}} {x} {y} {z} 0.2 0.2 0.2 0.01 12"));
                    // `stack.hurtAndBreak(1, living, getUsedItemHand())`. The API
                    // returns Some only when the item broke, so ordinary wear
                    // must not stop the current box scan. The handles are taken
                    // again here: the block writes above may have retired them.
                    let Some(living) = host.living(player.entity()) else { break 'crumble_box; };
                    let hand = living.used_item_hand(host).unwrap_or(Hand::Main);
                    let slot = match hand {
                        Hand::Main => EquipmentSlot::MainHand,
                        Hand::Off => EquipmentSlot::OffHand,
                    };
                    if living.hurt_and_break(host, slot, 1).is_some() { break 'crumble_box; }
                    // `awardStat(BLOCKS_CRUMBLED)` and `awardStat(ITEM_USED)`.
                    player.award_stat(host, StatType::Custom, BLOCKS_CRUMBLED, 1);
                    player.award_stat(host, StatType::Used, "twilightforest:crumble_horn", 1);
                }
            }
        }
        // The original sounds the horn on every crumble tick, whether or not
        // a block crumbled.
        if let Some(at) = entity.position(host) {
            let _ = level.play_sound(host, QUEST_RAM_AMBIENT, at, SoundSource::Players, 1.0, QUEST_RAM_PITCH);
        }
    }
}

/// A uniform draw in `[0, 1)` for one crumble roll, advancing the shared
/// generator. `CrumbleHornItem` uses `ServerLevel.getRandom()` per block.
fn crumble_roll() -> f32 {
    static STATE: AtomicU64 = AtomicU64::new(0x2545_F491_4F6C_DD1D);
    let mut current = STATE.load(Ordering::Relaxed);
    loop {
        let mut next = current;
        next ^= next << 13;
        next ^= next >> 7;
        next ^= next << 17;
        match STATE.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return (next >> 40) as f32 / (1u32 << 24) as f32,
            Err(actual) => current = actual,
        }
    }
}

/// player UUID -> ticks counted towards the next natural spawn attempt.
static SPAWN_TICKS: OnceLock<Mutex<HashMap<u128, u32>>> = OnceLock::new();
/// A deterministic-enough stream for the mod-side natural spawner.
static SPAWN_RNG: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);

fn spawn_ticks() -> &'static Mutex<HashMap<u128, u32>> {
    SPAWN_TICKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_spawn_random() -> u64 {
    let mut current = SPAWN_RNG.load(Ordering::Relaxed);
    loop {
        let next = current
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        match SPAWN_RNG.compare_exchange(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return next ^ (next >> 29),
            Err(actual) => current = actual,
        }
    }
}

/// The original's natural spawners, approximated on the mod side: in the
/// Twilight Forest, monsters appear in the dark and animals on lit grass.
const HOSTILE_KINDS: &[&str] = &[
    "twilightforest:skeleton_druid",
    "twilightforest:redcap",
    "twilightforest:kobold",
    "twilightforest:hedge_spider",
    "twilightforest:swarm_spider",
    "twilightforest:fire_beetle",
    "twilightforest:slime_beetle",
    "twilightforest:pinch_beetle",
    "twilightforest:hostile_wolf",
    "twilightforest:mist_wolf",
    "twilightforest:death_tome",
    "twilightforest:wraith",
    "twilightforest:maze_slime",
    "twilightforest:skeleton_druid",
];
const PASSIVE_KINDS: &[&str] = &[
    "twilightforest:boar",
    "twilightforest:deer",
    "twilightforest:bighorn_sheep",
    "twilightforest:penguin",
    "twilightforest:squirrel",
    "twilightforest:tiny_bird",
    "twilightforest:raven",
    "twilightforest:dwarf_rabbit",
];

/// One tick of the mod's natural spawner: every 400 ticks, look for a loaded
/// column near the player and summon a fitting mob there.
fn natural_spawn_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    if !tf_commands::config().natural_spawn { return; }
    let uuid = player.uuid();
    let count = {
        let mut counts = spawn_ticks().lock().unwrap_or_else(|e| e.into_inner());
        let count = counts.entry(uuid).or_insert(0);
        *count += 1;
        *count
    };
    if count % 400 != 0 {
        return;
    }
    let entity = player.entity();
    let Some(level) = entity.level(host) else {
        return;
    };
    let Some(dim) = level.dimension().id(host) else {
        return;
    };
    if dim != DIM {
        return;
    }
    let Some(pos) = entity.position(host) else {
        return;
    };
    let Some((min_y, _height)) = level.height(host) else {
        return;
    };
    for _ in 0..8 {
        let roll = next_spawn_random();
        let dx = ((roll >> 8) % 65) as i32 - 32;
        let dz = ((roll >> 24) % 65) as i32 - 32;
        if dx.abs() < 12 && dz.abs() < 12 {
            continue;
        }
        let x = pos[0].floor() as i32 + dx;
        let z = pos[2].floor() as i32 + dz;
        let top = (pos[1].floor() as i32 + 24).min(min_y + 400);
        let mut spot = None;
        for y in (min_y + 2..=top).rev() {
            let Some(state) = level.block_state(host, [x, y, z]) else {
                break;
            };
            let Some(name) = host.block_state_string(state) else {
                break;
            };
            let id = id_part(&name);
            if id == AIR || id == "minecraft:cave_air" || id == "minecraft:water" {
                continue;
            }
            if host.block_states().replaceable(state).unwrap_or(true) {
                continue;
            }
            let above = level
                .block_state(host, [x, y + 1, z])
                .and_then(|s| host.block_state_string(s))
                .map(|s| id_part(&s).to_owned());
            let above2 = level
                .block_state(host, [x, y + 2, z])
                .and_then(|s| host.block_state_string(s))
                .map(|s| id_part(&s).to_owned());
            if above.as_deref() == Some(AIR) && above2.as_deref() == Some(AIR) {
                spot = Some((y + 1, id.to_owned()));
            }
            break;
        }
        let Some((y, ground)) = spot else {
            continue;
        };
        let block_light = level
            .brightness(host, LightLayer::Block, [x, y, z])
            .unwrap_or(0);
        let sky_light = level
            .brightness(host, LightLayer::Sky, [x, y, z])
            .unwrap_or(0);
        let kinds = if block_light <= 7 && ground != "minecraft:water" {
            HOSTILE_KINDS
        } else if sky_light >= 9 && ground == "minecraft:grass_block" {
            PASSIVE_KINDS
        } else {
            continue;
        };
        let kind = kinds[((roll >> 40) as usize) % kinds.len()];
        let _ = host.commands().run_command(&format!(
            "execute in {dim} run summon {kind} {} {y} {}",
            f64::from(x) + 0.5,
            f64::from(z) + 0.5
        ));
        return;
    }
}

/// Vanilla mob -> Twilight Forest mob for the transformation powder.
const TRANSFORM: &[(&str, &str)] = &[
    ("minecraft:cow", "twilightforest:deer"),
    ("minecraft:pig", "twilightforest:boar"),
    ("minecraft:sheep", "twilightforest:bighorn_sheep"),
    ("minecraft:chicken", "twilightforest:penguin"),
    ("minecraft:wolf", "twilightforest:hostile_wolf"),
    ("minecraft:spider", "twilightforest:hedge_spider"),
    ("minecraft:cave_spider", "twilightforest:swarm_spider"),
    ("minecraft:skeleton", "twilightforest:skeleton_druid"),
    ("minecraft:zombie", "twilightforest:skeleton_druid"),
    ("minecraft:creeper", "twilightforest:fire_beetle"),
    ("minecraft:slime", "twilightforest:maze_slime"),
    ("minecraft:rabbit", "twilightforest:dwarf_rabbit"),
    ("minecraft:bat", "twilightforest:raven"),
    ("minecraft:witch", "twilightforest:redcap"),
    ("minecraft:vindicator", "twilightforest:kobold"),
    ("minecraft:enderman", "twilightforest:wraith"),
];

/// The original's transformation powder: one vanilla mob near the player turns
/// into its Twilight Forest counterpart.
struct TransformationPowder;

#[mod_api::horizon_part]
impl ItemPart for TransformationPowder {
    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let player = host.player(event.player)?;
        let entity = player.entity();
        let level = entity.level(host)?;
        let pos = entity.position(host)?;
        let candidates = level.all_entities(host)?;
        let mut nearest: Option<(f64, EntityRef)> = None;
        for target in candidates {
            if target == entity {
                continue;
            }
            let Some(target_pos) = target.position(host) else {
                continue;
            };
            let distance = ((target_pos[0] - pos[0]).powi(2)
                + (target_pos[1] - pos[1]).powi(2)
                + (target_pos[2] - pos[2]).powi(2))
            .sqrt();
            if distance <= 8.0 && nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, target));
            }
        }
        let mut transformed = false;
        if let Some((_, target)) = nearest {
            let Some(kind) = target.kind(host) else {
                return None;
            };
            let kind_id = kind.id(host);
            let Some((_, to)) = TRANSFORM.iter().find(|(from, _)| *from == kind_id.as_str()) else {
                return None;
            };
            let Some(target_pos) = target.position(host) else {
                return None;
            };
            if level
                .spawn_mob(host, to, target_pos, SpawnReason::Command)
                .is_some()
            {
                if !target.discard(host) {
                    let _ = target.remove(host, RemovalReason::Discarded);
                }
                transformed = true;
            }
        }
        if !transformed {
            return None;
        }
        if let Some(name) = player.name(host) {
            let _ = host
                .commands()
                .run_command(&format!("clear {name} twilightforest:transformation_powder 1"));
        }
        let _ = player.action_bar(host, Text::literal("Transformation!"));
        Some(InteractionResult::SuccessServer)
    }
}

/// player UUID -> the inventory slots a charm of keeping rescued from death.
static KEPT_INVENTORIES: OnceLock<Mutex<HashMap<u128, Vec<(u32, ItemStack)>>>> = OnceLock::new();

fn kept_inventories() -> &'static Mutex<HashMap<u128, Vec<(u32, ItemStack)>>> {
    KEPT_INVENTORIES.get_or_init(|| Mutex::new(HashMap::new()))
}


/// The potion flasks: content items copy vanilla `minecraft:potion`, whose
/// effects are keyed on the potion stack data, and the engine's content item
/// components do not reach the stack yet 闁?so the flask applies its contents
/// through the item part instead. A brittle flask heals and breaks; a greater
/// flask gives regeneration and resistance and is kept (the original's refills
/// are not modelled).
struct PotionFlask {
    greater: bool,
}

#[mod_api::horizon_part]
impl ItemPart for PotionFlask {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let player = host.player(event.player)?;
        let living = LivingRef::new(player.entity());
        if self.greater {
            if let Some(key) = host.effect_key("minecraft:regeneration") {
                let _ = living.add_effect(host, &ActiveEffect::new(key, 400, 1, false, true, true));
            }
            if let Some(key) = host.effect_key("minecraft:resistance") {
                let _ = living.add_effect(host, &ActiveEffect::new(key, 400, 0, false, true, true));
            }
        } else {
            let _ = living.heal(host, 6.0);
            consume_one(host,player,event.hand,event.stack);
        }
        Some(InteractionResult::SuccessServer)
    }
}


/// The boss spawner blocks the generated lairs carry: right-click one to summon
/// its boss (the content API has no block-entity spawner, so the block's part
/// asks the server for the mob directly).
struct BossSpawner {
    boss: &'static str,
}

/// `BossSpawnerBlockEntity` + `EnforcedHomePoint`: spawner, boss, activation
/// range (`getRange`) and home radius (`getHomeRadius`).
const BOSS_SPAWNERS: &[(&str, &str, i32, f64)] = &[
    ("twilightforest:hydra_boss_spawner", "twilightforest:hydra", 50, 20.0),
    ("twilightforest:alpha_yeti_boss_spawner", "twilightforest:alpha_yeti", 9, 30.0),
    ("twilightforest:minoshroom_boss_spawner", "twilightforest:minoshroom", 9, 20.0),
    ("twilightforest:lich_boss_spawner", "twilightforest:lich", 9, 30.0),
    ("twilightforest:snow_queen_boss_spawner", "twilightforest:snow_queen", 9, 20.0),
    ("twilightforest:ur_ghast_boss_spawner", "twilightforest:ur_ghast", 9, 64.0),
    ("twilightforest:knight_phantom_boss_spawner", "twilightforest:knight_phantom", 9, 30.0),
    ("twilightforest:naga_boss_spawner", "twilightforest:naga", 50, 40.0),
];

/// Every boss a spawner woke, with its home point and radius: outside that
/// area it is walked back, as `AttemptToGoHomeGoal` does.
static BOSS_HOMES: OnceLock<Mutex<Vec<(EntityRef, [f64; 3], f64)>>> = OnceLock::new();

/// `AttemptToGoHomeGoal`: a boss outside `getHomeRadius()` of its spawner is
/// moved back toward it (the original navigates at 1.25 speed).
fn boss_home_tick(host: &mut dyn ServerHost) {
    use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};
    static SCAN: AtomicU32 = AtomicU32::new(0);
    if SCAN.fetch_add(1, AtomicOrdering::Relaxed) % 20 != 0 {
        return;
    }
    let entries: Vec<(EntityRef, [f64; 3], f64)> = boss_homes()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut keep = Vec::new();
    for (boss, home, radius) in entries {
        let Some(pos) = boss.position(host) else {
            continue;
        };
        let (dx, dy, dz) = (home[0] - pos[0], home[1] - pos[1], home[2] - pos[2]);
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
        if distance <= radius {
            keep.push((boss, home, radius));
            continue;
        }
        // Step two blocks home per tick of this scan.
        let step = (distance - radius).min(2.0) / distance;
        let dest = [
            pos[0] + dx * step,
            pos[1] + dy * step,
            pos[2] + dz * step,
        ];
        let _ = boss.teleport_to(host, dest, None);
        keep.push((boss, home, radius));
    }
    *boss_homes().lock().unwrap_or_else(|e| e.into_inner()) = keep;
}

fn boss_homes() -> &'static Mutex<Vec<(EntityRef, [f64; 3], f64)>> {
    BOSS_HOMES.get_or_init(Default::default)
}


#[mod_api::horizon_part]
impl BlockPart for BossSpawner {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let pos = click.pos;
        let player = host.player(click.player)?;
        if !progression::unlocked(host, player, self.boss) {
            progression::blocked(host, player, self.boss);
            return Some(InteractionResult::SuccessServer);
        }
        let x = f64::from(pos[0]) + 0.5;
        let y = f64::from(pos[1]) + 1.0;
        let z = f64::from(pos[2]) + 0.5;
        let ok = host
            .commands()
            .run_command(&format!("summon {} {x} {y} {z}", self.boss));
        if ok {
            let _ = host.commands().run_command("playsound minecraft:block.beacon.activate hostile @a");
        }
        Some(InteractionResult::SuccessServer)
    }
}

/// The trophy pedestal: right-clicked with a trophy it shows it, standing the
/// block on top of the pedestal the way the original's `TrophyPedestalBlock`
/// displays the trophy it was given.
struct TrophyPedestal;

#[mod_api::horizon_part]
impl BlockPart for TrophyPedestal {
    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let stack = click.stack?;
        let item = stack.item().id(host).to_owned();
        // Only the boss trophies stand on a pedestal (`naga_trophy`, `lich_trophy`, ...).
        if !item.starts_with("twilightforest:") || !item.ends_with("_trophy") {
            return None;
        }
        let target = [click.pos[0], click.pos[1] + 1, click.pos[2]];
        let player = host.player(click.player)?;
        let level = player.entity().level(host)?;
        let state = host.block_state_id(&item)?;
        let placed = level
            .set_block(
                host,
                target,
                state,
                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
            )
            .unwrap_or(false);
        placed.then_some(InteractionResult::Consume)
    }
}

/// `UrGhast`'s trap: the Dark Tower's `ghast_trap` blocks hold the boss while
/// they are active. Four activations drop it out of the air (`setInTrap`).
struct GhastTrap;

#[mod_api::horizon_part]
impl BlockPart for GhastTrap {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let (x, y, z) = (click.pos[0], click.pos[1], click.pos[2]);
        // The nearest Ur-Ghast within the trap's reach; the host's command
        // surface knows the entity selectors, so the whole step runs there.
        let mut dropped = false;
        {
            let mut map = GHAST_TRAPS.get_or_init(Default::default).lock()
                .unwrap_or_else(|e| e.into_inner());
            let count = map.entry((click.pos[0], click.pos[1], click.pos[2])).or_insert(0);
            *count += 1;
            dropped = *count % 4 == 0;
        }
        let _ = host.commands().run_command(&format!(
            "execute positioned {x} {y} {z} as @e[type=twilightforest:ur_ghast,distance=..16,limit=1] \
             run effect give @s minecraft:slowness 3 255 true"
        ));
        let _ = host.commands().run_command(&format!(
            "particle minecraft:smoke {x} {y} {z} 0.4 0.4 0.4 0.02 24"
        ));
        let _ = host.commands().run_command(&format!(
            "playsound minecraft:block.respawn_anchor.deplete hostile @a {x} {y} {z} 1.0 1.0"
        ));
        if dropped {
            // `setInTrap`: the boss loses its hover and falls out of the trap.
            let _ = host.commands().run_command(&format!(
                "execute positioned {x} {y} {z} as @e[type=twilightforest:ur_ghast,distance=..16,limit=1] \
                 run tp @s ~ ~-6 ~"
            ));
            let _ = host.commands().run_command(&format!(
                "playsound minecraft:entity.ghast.hurt hostile @a {x} {y} {z} 1.2 1.0"
            ));
        }
        Some(InteractionResult::Consume)
    }
}

/// Opens the vanilla chest menu for the content chests: the block entity exists
/// (the block is a valid member of minecraft:chest), but the content block
/// class has no right-click behaviour of its own, so the part asks the player's
/// menu opener for the block entity's menu.
struct ChestOpener;

#[mod_api::horizon_part]
impl BlockPart for ChestOpener {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let player = host.player(click.player)?;
        let level = player.entity().level(host)?;
        let entity = host.block_entity(level, click.pos)?;
        match player.open_menu(host, entity) {
            Ok(true) => Some(InteractionResult::SuccessServer),
            _ => None,
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for TwilightForest {
    fn register_entity_renderers(
        &self,
        _: &RegistrationContext,
        event: &mut RegisterEntityRenderersEvent<'_>,
    ) {
        crate::render::register_renderers(event);
    }

    /// A wasm custom goal registered by `ai::register` asks for one lifecycle op.
    fn wasm_mob_goal(
        &self,
        host: &dyn mod_api::Host,
        event: &mut mod_api::WasmMobGoalEvent<'_>,
    ) -> Option<mod_api::WasmGoalAnswer> {
        ai::on_wasm_goal(host, event)
    }

    /// Opt into per-entity tick events so `ai::on_entity_tick` drives combat and
    /// Twilight Forest signature behaviours for every creature.
    fn entity_tick_listened(&self, _host: &mut dyn ServerHost, event: &mut mod_api::EntityTickListenedEvent) {
        event.listened = true;
    }

    fn entity_tick_pre(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityTickPreEvent<'_>,
    ) -> Flow {
        if let Some(entity) = host.entity(event.entity) {
            ai::on_entity_pre(host, entity, event.kind);
        }
        Flow::Continue
    }

    fn entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut mod_api::EntityTickPostEvent<'_>) {
        if let Some(entity) = host.entity(event.entity) {
            ai::on_entity_tick(host, entity, event.kind);
        }
    }

    /// Gives a boss its goal set as it joins. Regular creatures use the WASM
    /// goal selectors registered by `ai::register` instead.
    fn entity_join_level(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityJoinLevelEvent<'_>,
    ) -> Flow {
        crate::boss::on_join(host, event)
    }

    /// Sizes a boss to the box the original gives it.
    fn entity_size(&self, host: &dyn mod_api::Host, event: &mut mod_api::EntitySizeEvent<'_>) {
        crate::boss::on_entity_size(host, event);
    }

    /// Declares a book category for each of the mod's own recipe types, so a
    /// recipe viewer that listens to these declarations (JEI) asks the engine
    /// for those kinds; they share one book and search group.
    fn recipe_book_categories(&self, _: HostSide, event: &mut mod_api::RecipeBookCategoriesEvent<'_>) {
        let Some(book) = RECIPE_BOOK.get() else {
            return;
        };
        const CATEGORIES: &[(&str, &str)] = &[
            ("twilightforest:drying", "twilightforest:canopy_drying_rack"),
            ("twilightforest:uncrafting", "twilightforest:uncrafting_table"),
            ("twilightforest:complex_repair", "twilightforest:knightmetal_ingot"),
            ("twilightforest:simple_repair", "twilightforest:ironwood_ingot"),
            ("twilightforest:casket_repair_recipe", "twilightforest:steeleaf_ingot"),
            ("twilightforest:emperors_cloth_recipe", "twilightforest:emperors_cloth"),
            ("twilightforest:no_template_smithing", "twilightforest:fiery_ingot"),
            ("twilightforest:travellers_gear_modifier_shaped_recipe", "twilightforest:travellers_boots"),
            ("twilightforest:travellers_gear_modifier_shapeless_recipe", "twilightforest:travellers_gloves"),
            ("twilightforest:travellers_vest_gloves_merge_recipe", "twilightforest:travellers_vest"),
        ];
        for (recipe_type, icon) in CATEGORIES {
            event.categories.push(mod_api::RecipeBookCategory {
                id: (*recipe_type).to_owned(),
                recipe_type: (*recipe_type).to_owned(),
                icon: (*icon).to_owned(),
                target_menu: "minecraft:crafting".to_owned(),
                book: book.clone(),
                search_group: "twilightforest:recipes".to_owned(),
                displays: Vec::new(),
            });
        }
    }

    fn register_texture_atlases(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterTextureAtlasesEvent<'_>,
    ) {
        if let (Ok(atlas), Ok(definition)) = (
            Identifier::parse("twilightforest:trophies"),
            Identifier::parse("twilightforest:trophies"),
        ) {
            event.atlases.push(TextureAtlasRegistration { atlas, definition });
        }
    }

    /// Charm of Life first: a lethal blow is cancelled and the player healed,
    /// the charm consumed, as the original's charm saves its holder once.
    /// Charm of Keeping: the death happens but the inventory is lifted into a
    /// kept-slots table before the drops run and put back after the respawn.
    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        crate::progression::on_boss_death(host, event);
        if event.kind != "minecraft:player" {
            return Flow::Continue;
        }
        let Some(entity) = host.entity(event.entity) else {
            return Flow::Continue;
        };
        let Some(player) = entity
            .level(host)
            .and_then(|level| level.online_players(host))
            .and_then(|players| players.into_iter().find(|candidate| candidate.entity() == entity))
        else {
            return Flow::Continue;
        };
        let Some(inventory) = player.inventory(host) else {
            return Flow::Continue;
        };
        let uuid = player.uuid();
        if let Some(charm) = inventory.iter().find_map(|stack| {
            let id = stack.item().id(host);
            id.starts_with("twilightforest:charm_of_life")
                .then(|| id.to_owned())
        }) {
            let Some(living) = host.living(entity) else {
                return Flow::Continue;
            };
            let max = living.max_health(host).unwrap_or(20.0);
            living.set_health(host, max.max(1.0));
            if let Some(name) = player.name(host) {
                let _ = host
                    .commands()
                    .run_command(&format!("clear {name} {charm} 1"));
            }
            if let Some(level) = entity.level(host)
                && let Some(pos) = entity.position(host)
            {
                let _ = level.play_sound(
                    host,
                    "minecraft:item.totem.use",
                    pos,
                    SoundSource::Players,
                    1.0,
                    1.0,
                );
            }
            let _ = player.action_bar(host, Text::literal("Charm of Life saved you!"));
            event.cancelled = true;
            return Flow::Cancel;
        }
        let Some(charm) = inventory.iter().find_map(|stack| {
            let id = stack.item().id(host);
            id.starts_with("twilightforest:charm_of_keeping")
                .then(|| id.to_owned())
        }) else {
            return Flow::Continue;
        };
        if let Some(slots) = player.inventory_slots(host) {
            // The charm itself is consumed; the rest is lifted until respawn.
            let kept: Vec<(u32, ItemStack)> = slots
                .iter()
                .filter(|(_, stack)| {
                    !stack
                        .item()
                        .id(host)
                        .starts_with("twilightforest:charm_of_keeping")
                })
                .cloned()
                .collect();
            kept_inventories()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(uuid, kept);
            for (slot, _) in &slots {
                let _ = player.set_inventory_slot(host, *slot, None);
            }
        }
        let _ = player.action_bar(host, Text::literal("Charm of Keeping saved your items!"));
        Flow::Continue
    }

    /// The Triple Bow fires two extra arrows beside the vanilla one, when the
    /// player's arrow enters the level.
    fn projectile_launch(&self, host: &mut dyn ServerHost, event: &mut ProjectileLaunchEvent<'_>) {
        if event.kind != "minecraft:arrow" {
            return;
        }
        let Some(uuid) = event.player else {
            return;
        };
        let Some(player) = host.player(uuid) else {
            return;
        };
        let Some(slot) = player.selected_slot(host) else {
            return;
        };
        let Some(slots) = player.inventory_slots(host) else {
            return;
        };
        let Some((_, stack)) = slots.iter().find(|(at, _)| *at == slot as u32) else {
            return;
        };
        let held = stack.item().id(host).to_owned();
        let Some(arrow) = host.entity(event.entity) else {
            return;
        };
        if held == "twilightforest:seeker_bow" {
            if let Some(level) = arrow.level(host)
                && let Some(dim) = level.dimension().id(host)
                && let Ok(mut arrows) = seeker_arrows().lock()
            {
                if arrows.len() > 32 {
                    arrows.clear();
                }
                arrows.push((event.entity, dim, 200));
            }
            return;
        }
        if held == "twilightforest:ice_bow" || held == "twilightforest:ender_bow" {
            // The impact hook may run after the arrow left the entity map, so
            // remember what the arrow was fired by; the impact drains it.
            if let Ok(mut arrows) = bow_arrows().lock() {
                if arrows.len() > 256 {
                    arrows.clear();
                }
                arrows.insert(
                    event.entity,
                    if held.ends_with("ice_bow") { "ice" } else { "ender" },
                );
            }
            return;
        }
        if held != "twilightforest:triple_bow" {
            return;
        }
        let Some(pos) = arrow.position(host) else {
            return;
        };
        let Some(velocity) = arrow.velocity(host) else {
            return;
        };
        let Some(level) = arrow.level(host) else {
            return;
        };
        let Some(dim) = level.dimension().id(host) else {
            return;
        };
        for angle in [-0.16f64, 0.16] {
            let (sin, cos) = angle.sin_cos();
            let vx = velocity[0] * cos - velocity[2] * sin;
            let vz = velocity[0] * sin + velocity[2] * cos;
            let _ = host.commands().run_command(&format!(
                "execute in {dim} run summon minecraft:arrow {} {} {} {{Motion:[{vx},{},{vz}],pickup:0b}}",
                pos[0], pos[1], pos[2], velocity[1]
            ));
        }
    }

    /// Opt in to the projectile impact copy: the Ice Bow's slow and the Ender
    /// Bow's teleport act where the arrow lands.
    fn hears_projectile_impacts(&self, _host: &dyn Host, event: &mut HearsProjectileImpactsEvent) {
        event.hears = true;
    }

    /// The Ice Bow slows what its arrow hits and the Ender Bow teleports its
    /// shooter to where the arrow lands (the original's `IceBowItem` and
    /// `EnderBowItem`); the arrows were tagged when they were launched.
    fn projectile_impact(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ProjectileImpactEvent<'_>,
    ) -> Flow {
        if event.kind != "minecraft:arrow" {
            return Flow::Continue;
        }
        let bow = bow_arrows()
            .lock()
            .ok()
            .and_then(|mut arrows| arrows.remove(&event.projectile));
        match bow {
            Some("ice") => {
                if let Some(target) = event.entity.and_then(|id| host.entity(id))
                    && let Some(living) = host.living(target)
                    && let Some(key) = host.effect_key("minecraft:slowness")
                {
                    let _ = living.add_effect(
                        host,
                        &ActiveEffect::new(key, 200, 2, false, true, true),
                    );
                }
            }
            Some("ender") => {
                if event.owner != 0
                    && let Some(owner) = host.entity(event.owner)
                {
                    let _ = owner.teleport_to(host, event.at, None);
                    if let Some(level) = owner.level(host) {
                        let _ = level.play_sound(
                            host,
                            "minecraft:entity.enderman.teleport",
                            event.at,
                            SoundSource::Players,
                            1.0,
                            1.0,
                        );
                    }
                }
            }
            _ => {}
        }
        Flow::Continue
    }


    /// Make every TF chest a member of the vanilla chest block entity type, so
    /// it creates, ticks, saves and renders like a real chest.
    fn block_entity_type_add_blocks(
        &self,
        _context: &RegistrationContext,
        event: &mut BlockEntityTypeAddBlocksEvent<'_>,
    ) {
        let Ok(keys) = chest_entity_keys().lock() else {
            return;
        };
        let Some((kind, blocks)) = &*keys else {
            return;
        };
        for block in blocks {
            event.additions.push((*kind, *block));
        }
        if let Ok(keys) = FURNACE_ENTITY_KEYS.get_or_init(|| Mutex::new(None)).lock()
            && let Some((kind, blocks)) = &*keys
        {
            for block in blocks {
                event.additions.push((*kind, *block));
            }
        }
    }

    
/// Put the kept slots back once the player respawns.
    fn player_respawned(&self, host: &mut dyn ServerHost, event: &mut PlayerRespawnedEvent<'_>) {
        let kept = kept_inventories()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&event.player);
        let Some(slots) = kept else {
            return;
        };
        let Some(player) = host.player(event.player) else {
            return;
        };
        for (slot, stack) in slots {
            let _ = player.set_inventory_slot(host, slot, Some(stack));
        }
    }

    fn player_advancement_done(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerAdvancementDoneEvent<'_>,
    ) {
        crate::progression::on_advancement(host, event);
    }

    fn player_tick_post(&self, host: HostSide<'_>, event: &mut PlayerTickPostEvent) {
        if let HostSide::Server(host) = host {
            if let Some(player) = host.player(event.player.uuid())
                && let Some(pos) = player.entity().position(host)
                && player.entity().level(host).and_then(|l| l.dimension().id(host)).as_deref() == Some(crate::DIM)
            {
                mark_explored(player.uuid(), pos);
            }
            natural_spawn_tick(host, event.player);
            // Single-player has no guest movement reports, so `player_move` never
            // hears the local player; check the portal from the tick instead.
            tick_portal(host, event.player);
        }
    }

    /// The Mazebreaker mines maze and castle blocks faster, as the original's
    /// `MazebreakerPickItem` does.
    fn player_break_speed(
        &self,
        host: HostSide<'_>,
        event: &mut PlayerBreakSpeedEvent,
    ) -> Flow {
        let HostSide::Server(host) = host else {
            return Flow::Continue;
        };
        let breaker = MazeBreaker {
            item: "twilightforest:mazebreaker_pickaxe",
            speed: 3.0,
        };
        if breaker.applies(host, event) {
            event.new_speed *= breaker.speed;
        }
        Flow::Continue
    }

    /// The Seeker Bow's arrows home toward the nearest mob: every server tick,
    /// steer each tracked arrow's velocity at its target.
    fn chunk_load(&self, host: &mut dyn ServerHost, event: &mut ChunkLoadEvent<'_>) {
        crate::worldgen::on_chunk_load(host, event);
    }

    fn menu_clicked(&self, host: &mut dyn ServerHost, event: &mut MenuClickedEvent) {
        stations::click(host, event);
    }

    fn menu_closed(&self, _host: &mut dyn ServerHost, event: &mut MenuClosedEvent) {
        stations::close(event.uuid, event.window);
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        stations::render_overlay(host, event);
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        tf_commands::register(event);
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        tf_commands::run(host, event)
    }

    fn server_tick(&self, host: &mut dyn ServerHost, _event: &mut ServerTickEvent<'_>) {
        static CONFIG_LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !CONFIG_LOADED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            tf_commands::load(host);
            stations::drying_load(host);
            worldgen::load(host);
            load_explored(host);
            progression::load(host);
        }
        let _tick = HYDRA_TICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        crate::worldgen::worldgen_tick(host);
        naga_segments_tick(host);
        boss_spawner_tick(host);
        boss_home_tick(host);
        loyal_zombies_tick(host);
        boss_skills_tick(host);
        drying_tick(host);
        crate::boss::on_server_tick(host);
        let pending = {
            let Ok(mut arrows) = seeker_arrows().lock() else {
                return;
            };
            if arrows.is_empty() {
                return;
            }
            std::mem::take(&mut *arrows)
        };
        let mut keep = Vec::new();
        for (id, dim, left) in pending {
            let Some(entity) = host.entity(id) else {
                continue;
            };
            let Some(pos) = entity.position(host) else {
                continue;
            };
            let mut best: Option<(f64, [f64; 3])> = None;
            if let Some(level) = entity.level(host)
                && let Some(entities) = level.all_entities(host)
            {
                for other in entities {
                    if other == entity {
                        continue;
                    }
                    let Some(kind) = other.kind(host) else {
                        continue;
                    };
                    if kind.id(host) == "minecraft:player" {
                        continue;
                    }
                    let Some(opos) = other.position(host) else {
                        continue;
                    };
                    let d2 = (opos[0] - pos[0]).powi(2)
                        + (opos[1] - pos[1]).powi(2)
                        + (opos[2] - pos[2]).powi(2);
                    if d2 < 24.0 * 24.0 && best.is_none_or(|(best, _)| d2 < best) {
                        best = Some((d2, opos));
                    }
                }
            }
            if let Some((_, target)) = best {
                let (dx, dy, dz) = (
                    target[0] - pos[0],
                    target[1] + 0.8 - pos[1],
                    target[2] - pos[2],
                );
                let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
                let speed = entity
                    .velocity(host)
                    .map(|v| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt())
                    .unwrap_or(1.5)
                    .max(1.0);
                let _ = entity.set_velocity(
                    host,
                    [dx / len * speed, dy / len * speed, dz / len * speed],
                );
            }
            keep.push((id, dim, left.saturating_sub(1)));
        }
        if let Ok(mut arrows) = seeker_arrows().lock() {
            *arrows = keep;
        }
    }

    /// The Zombie Scepter's zombies are loyal: they never pick a target, so
    /// they cannot attack the summoner (the original's `LoyalZombie` only
    /// attacks what its owner attacks; a later private AI API will restore
    /// that, this keeps the summoner safe).
    fn living_change_target(
        &self,
        host: &dyn Host,
        event: &mut LivingChangeTargetEvent<'_>,
    ) -> Flow {
        let Ok(tags) = event.mob.entity().tags(host).ok_or(()) else {
            return Flow::Continue;
        };
        let loyal = tags.iter().any(|tag| tag == "nclrf_loyal_zombie");
        if !loyal {
            return Flow::Continue;
        }
        let mob_id = event.mob.entity().id();
        let Some(target_id) = event.new_target.map(|target| target.entity().id()) else {
            if let Ok(mut targets) = loyal_targets().lock() {
                targets.remove(&mob_id);
            }
            *event.new_target = None;
            return Flow::Continue;
        };
        let ordered = loyal_targets()
            .lock()
            .map(|targets| targets.get(&mob_id).copied() == Some(target_id))
            .unwrap_or(false);
        if !ordered {
            *event.new_target = None;
        }
        Flow::Continue
    }

    /// The Zombie Scepter's zombies help their summoner: when a player hits a
    /// mob, every loyal zombie within sixteen blocks is ordered onto it (the
    /// target guard above lets exactly that target through).
    fn attack_entity(
        &self,
        host: &mut dyn ServerHost,
        event: &mut AttackEntityEvent<'_>,
    ) -> Flow {
        if event.kind == "minecraft:player" {
            return Flow::Continue;
        }
        let Some(victim) = host.entity(u32::try_from(event.entity).unwrap_or(u32::MAX)) else {
            return Flow::Continue;
        };
        let victim_living = LivingRef::new(victim);
        let zombies: Vec<(u32, EntityRef)> = loyal_zombies()
            .lock()
            .map(|map| map.iter().map(|(id, entity)| (*id, *entity)).collect())
            .unwrap_or_default();
        for (id, zombie) in zombies {
            let Some(pos) = zombie.position(host) else {
                continue;
            };
            let dx = pos[0] - event.pos[0];
            let dy = pos[1] - event.pos[1];
            let dz = pos[2] - event.pos[2];
            if dx * dx + dy * dy + dz * dz > 16.0 * 16.0 {
                continue;
            }
            let mob = MobRef::new(zombie);
            if mob.set_target(host, Some(victim_living)) {
                if let Ok(mut targets) = loyal_targets().lock() {
                    targets.insert(id, victim.id());
                }
            }
        }
        Flow::Continue
    }

    fn data_pack_files(&self, _host: &mut dyn ServerHost, event: &mut DataPackFilesEvent<'_>) {
        let path = "data_maps/twilightforest:block/crumble_horn";
        let bytes = include_bytes!("../data/twilightforest/data_maps/block/crumble_horn.json");
        event.files.push((path.to_owned(), bytes.to_vec()));
    }

    fn data_map_types(&self, _host: &mut dyn ServerHost, event: &mut DataMapTypesEvent<'_>) {
        event.types.push(DataMapType::new(
            "twilightforest:crumble_horn",
            "minecraft:block",
        ));
    }

    /// A special item model the original draws from its entity models answers no extra
    /// parts here: the model's own `base` then draws, which is the plain item form. A type
    /// left unregistered fails the whole item definition, so every type the packs use is
    /// registered, even when there is nothing to add yet.
    fn register_special_model_renderer(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterSpecialModelRendererEvent<'_>,
    ) {
        for kind in SPECIAL_ITEM_MODELS {
            event
                .renderers
                .register((*kind).to_owned(), std::sync::Arc::new(BaseOnlySpecialModel));
        }
    }

    /// The item model nodes above read these component ids, so they are registered before
    /// content loads; an unknown id fails the whole item definition.
    fn component_types(
        &self,
        _context: &RegistrationContext,
        event: &mut ComponentTypesEvent<'_>,
    ) {
        for id in [
            "twilightforest:thrown_projectile",
            "twilightforest:flask_contents",
            "twilightforest:has_travellers_gloves",
        ] {
            event.types.push(id.to_owned());
        }
    }

    /// `LivingEntity.hurtServer` of a Lich (`Lich.hurtServer`): a shield takes the
    /// hit whole 闁?no health is lost 闁?and a hit of a shield-breaking type stronger
    /// than two points also spends one shield. At zero shields the hit lands normally.
    fn living_damage_pre(
        &self,
        _level: &mut dyn LevelRandomHost,
        event: &mut LivingDamagePreEvent<'_>,
    ) {
        if event.kind == "twilightforest:hydra" {
            // `Hydra.attackEntityFromPart`: a closed mouth takes 1/8 damage.
            if hydra_open_head(event.entity).is_none() {
                let reduced = (event.container.new_damage() / 8.0).round();
                event.container.set_new_damage(reduced);
            }
            return;
        }
        if event.kind == "twilightforest:ur_ghast" {
            ur_ghast_take_damage(event.entity, event.container.new_damage(), event.container);
            return;
        }
        if event.kind != "twilightforest:lich" {
            return;
        }
        let shields = {
            let mut map = lich_shields().lock().unwrap_or_else(|e| e.into_inner());
            *map.entry(event.entity).or_insert(LICH_MAX_SHIELDS)
        };
        if shields == 0 {
            return;
        }
        let breaks = event.container.new_damage() > 2.0
            && BREAKS_LICH_SHIELDS.contains(&event.source.damage_type);
        if breaks {
            let next = shields - 1;
            lich_shields()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(event.entity, next);
            LICH_SHIELD_FX
                .get_or_init(Default::default)
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((event.entity, next == 0));
        }
        event.container.set_new_damage(0.0);
    }

    /// The lich's escape counting, read-only on the applied damage.
    fn living_damage_post(
        &self,
        _level: &mut dyn LevelRandomHost,
        event: &mut LivingDamagePostEvent<'_>,
    ) {
        if event.kind == "twilightforest:hydra" && event.container.inflicted() > 0.0 {
            let open = hydra_open_head(event.entity);
            hydra_take_damage(event.entity, event.container.inflicted(), open);
        }
        if event.kind == "twilightforest:lich" && event.container.inflicted() > 0.0 {
            // `Lich.hurtServer`: a hit counts toward its escape; the attacker it
            // teleports to is the hit's causing entity, or the direct one.
            let attacker = if event.source.causing != 0 {
                event.source.causing
            } else {
                event.source.direct
            };
            if attacker != 0 {
                lich_take_hit(event.entity, attacker);
            }
        }
    }
    fn register(&self, r: &mut dyn Registrar, _context: &RegistrationContext) {
        for item in [
            ITEM_MAGIC_MAP,
            ITEM_MAZE_MAP,
            ITEM_ORE_MAP,
            ITEM_BOSS_MAP,
            ITEM_FILLED_MAGIC_MAP,
            ITEM_FILLED_MAZE_MAP,
            ITEM_FILLED_ORE_MAP,
            ITEM_FILLED_BOSS_MAP,
        ] {
            let key = r.item_key(item);
            r.item_part(key, TwilightMap { item });
        }
        for item in [ITEM_MOON_DIAL, ITEM_POCKET_WATCH] {
            let key = r.item_key(item);
            r.item_part(key, TwilightDial { item });
        }
        let moonworm = r.item_key("twilightforest:moonworm_queen");
        r.item_part(moonworm, MoonwormQueen);
        let lamp = r.item_key("twilightforest:lamp_of_cinders");
        r.item_part(lamp, LampOfCinders);
        let beans = r.item_key("twilightforest:magic_beans");
        r.item_part(beans, MagicBeans);
        let painting = r.item_key("twilightforest:magic_painting");
        r.item_part(painting, MagicPainting);
        // Make the chest blocks valid members of the vanilla chest block entity
        // type (the block_entity_type_add_blocks hook below adds them).
        {
            let chest_type = r.block_entity_type_key("minecraft:chest");
            let mut blocks = Vec::new();
            for id in CHEST_BLOCK_IDS {
                blocks.push(r.block_key(id));
            }
            if let Ok(mut keys) = chest_entity_keys().lock() {
                *keys = Some((chest_type, blocks));
            }
            let furnace_type = r.block_entity_type_key("minecraft:furnace");
            let furnace_block = r.block_key("twilightforest:cinder_furnace");
            if let Ok(mut keys) = FURNACE_ENTITY_KEYS
                .get_or_init(|| Mutex::new(None))
                .lock()
            {
                *keys = Some((furnace_type, vec![furnace_block]));
            }
        for (id, greater) in [
            ("twilightforest:brittle_potion_flask", false),
            ("twilightforest:greater_potion_flask", true),
        ] {
            let flask = r.item_key(id);
            r.item_part(flask, PotionFlask { greater });
        }
        for (block, boss, _, _) in BOSS_SPAWNERS {
            let key = r.block_key(block);
            r.block_part(key, BossSpawner { boss });
        }
        for id in CHEST_BLOCK_IDS {
            let block = r.block_key(id);
            r.block_part(block, ChestOpener);
        }
        let uncrafting = r.block_key("twilightforest:uncrafting_table");
        r.block_part(uncrafting, UncraftingTable);
        let pedestal = r.block_key("twilightforest:trophy_pedestal");
        r.block_part(pedestal, TrophyPedestal);
        let lock = r.block_key("twilightforest:locked_vanishing_block");
        r.block_part(lock, TowerLock);
        let trap = r.block_key("twilightforest:ghast_trap");
        r.block_part(trap, GhastTrap);
        for id in DRYING_RACK_IDS {
            let rack = r.block_key(id);
            r.block_part(rack, DryingRack);
        }
        }
        let meter = r.item_key("twilightforest:ore_meter");
        r.item_part(meter, OreMeter);
        let powder = r.item_key("twilightforest:transformation_powder");
        r.item_part(powder, TransformationPowder);
        let magnet = r.item_key("twilightforest:ore_magnet");
        r.item_part(magnet, OreMagnet);
        let berry = r.item_key("twilightforest:essence_berry");
        r.item_part(berry, EssenceBerry);
        let ice_sword = r.item_key("twilightforest:ice_sword");
        r.item_part(
            ice_sword,
            SwordEffect {
                item: "twilightforest:ice_sword",
                slowness: Some((200, 2)),
                fire_ticks: None,
            },
        );
        let fiery_sword = r.item_key("twilightforest:fiery_sword");
        r.item_part(
            fiery_sword,
            SwordEffect {
                item: "twilightforest:fiery_sword",
                slowness: None,
                fire_ticks: Some(300),
            },
        );
        let fiery_pick = r.item_key("twilightforest:fiery_pickaxe");
        r.item_part(
            fiery_pick,
            SwordEffect {
                item: "twilightforest:fiery_pickaxe",
                slowness: None,
                fire_ticks: Some(300),
            },
        );
        for (item, commands) in [
            ("twilightforest:ice_bomb", ICE_BOMB),
            ("twilightforest:zombie_scepter", ZOMBIE_SCEPTER),
            ("twilightforest:lifedrain_scepter", LIFEDRAIN_SCEPTER),
            ("twilightforest:fortification_scepter", FORTIFICATION_SCEPTER),
            ("twilightforest:twilight_scepter", TWILIGHT_SCEPTER),
            ("twilightforest:cube_of_annihilation", CUBE_OF_ANNIHILATION),
            ("twilightforest:peacock_feather_fan", PEACOCK_FEATHER_FAN),
        ] {
            let key = r.item_key(item);
            r.item_part(key, EffectItem { commands });
        }
        let crumble_horn = r.item_key("twilightforest:crumble_horn");
        r.item_part(crumble_horn, CrumbleHorn);
        r.register_dimension(
            "twilight_forest",
            DimensionSettings {
                min_y: -32,
                height: 288,
                logical_height: 288,
                has_skylight: true,
                generator: "minecraft:noise".to_owned(),
                // The engine's router can now decode a 1.21 setting's field names,
                // but not its inline `surface_rule`, so the level keeps the
                // vanilla noise shape (see the acceptance list for the gap).
                noise_settings: "twilightforest:twilight_noise_gen".to_owned(),
                biome_source: BiomeSourceKind::Points,
                biome_points: biome_points(),
                coordinate_scale: 1.0,
                ambient_light: 0.01,
                // The carried dimension type's sky and spawn rules: eternal
                // twilight (fixed time), a sky light level of 9, and monsters
                // allowed wherever the light test (0..7) passes and block
                // light stays at or below 7.
                has_fixed_time: true,
                sky_light_level: 9.0,
                monster_spawn_light_level: (0, 7),
                monster_spawn_block_light_limit: 7,
                // The carried dimension type's look: a dim, starry twilight sky
                // rather than the Overworld's bright day.
                sky_light_factor: Some(0.35),
                star_brightness: Some(1.0),
                sky_light_color: Some("#a5a5ff".to_owned()),
                ambient_light_color: Some("#0a0a0a".to_owned()),
                cloud_color: Some("#ff7f7f8c".to_owned()),
                cloud_height: Some(128.0),
                // The carried TF timeline is always twilight; the engine has
                // no content-pack timeline loader yet, so name the Nether
                // cycle (always dark, no day clock) for the same light.
                day_cycle: "nether".to_owned(),
                ..DimensionSettings::default()
            },
        );
        let _ = PORTAL_PARTICLE.set(r.particle_key("minecraft:portal"));
        // The recipe files carry the mod's own serializer types (drying rack,
        // uncrafting, repairs, travellers' gear modifiers). Declaring them
        // read-only keeps the files loadable and listable in recipe viewers;
        // the drying rack's own mechanics live in its `BlockPart` above.
        if let Ok(book) = r.recipe_book_type("twilightforest:recipe_book") {
            let _ = RECIPE_BOOK.set(book);
        }
        for name in [
            "twilightforest:casket_repair_recipe",
            "twilightforest:complex_repair",
            "twilightforest:drying",
            "twilightforest:emperors_cloth_recipe",
            "twilightforest:no_template_smithing",
            "twilightforest:simple_repair",
            "twilightforest:travellers_gear_modifier_shaped_recipe",
            "twilightforest:travellers_gear_modifier_shapeless_recipe",
            "twilightforest:travellers_vest_gloves_merge_recipe",
            "twilightforest:uncrafting",
        ] {
            r.register_recipe_type(name);
            r.register_raw_recipe_serializer(name, name);
        }
        ai::register(r);
    }

    /// A thrown diamond is the portal catalyst: check at its landing tick
    /// whether it fell into a valid pool, and open the portal then.
    fn item_toss(&self, host: &mut dyn ServerHost, event: &mut ItemTossEvent) -> Flow {
        let Some(stack) = event.item.stack(host) else {
            return Flow::Continue;
        };
        if stack.item().id(host) != DIAMOND {
            return Flow::Continue;
        }
        let token = next_token();
        item_tasks()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(token, (event.item.entity(), 0));
        if host.schedule_task(CATALYST_CHECK_DELAY, token).is_err() {
            item_tasks()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&token);
        }
        Flow::Continue
    }

    /// A player in a portal waits `PORTAL_DELAY` ticks; the timer is scheduled
    /// when they walk onto one (the original's portal timer starts on contact).
    fn player_move(&self, host: &mut dyn ServerHost, event: &mut PlayerMoveEvent) -> Flow {
        let Some(player) = host.player(event.player) else {
            return Flow::Continue;
        };
        let entity = player.entity();
        let Some(level) = entity.level(host) else {
            return Flow::Continue;
        };
        let creative = player.is_creative(host).unwrap_or(false);
        schedule_portal(host, event.player, level, event.to, creative);
        Flow::Continue
    }

    /// The delayed halves: the catalyst's landing check and the player's trip.
    fn scheduled_task(&self, host: &mut dyn ServerHost, event: &mut ScheduledTaskEvent<'_>) {
        let token = event.token;
        // Take the task out first: an `if let` over the guard keeps the mutex
        // borrowed through the body (wasm's mutex then panics on the re-lock).
        let item_task = item_tasks()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&token);
        if let Some((entity, checks)) = item_task {
            let Some(item) = host.item_entity(entity) else {
                return;
            };
            let Some(stack) = item.stack(host) else {
                return;
            };
            if stack.item().id(host) != DIAMOND {
                return;
            }
            let Some(pos) = entity.position(host) else {
                return;
            };
            let Some(level) = entity.level(host) else {
                return;
            };
            let Some(dim) = level.dimension().id(host) else {
                return;
            };
            if dim != OVERWORLD { return; }
            let [x,y,z] = pos.map(|v| v.floor() as i32);
            let pool = [y,y-1].into_iter().find_map(|h| {
                if pos[1] > h as f64 + 1.15 { return None; }
                let state = level.block_state(host,[x,h,z])?;
                if !is_water_source(&host.block_state_string(state)?) { return None; }
                portal_pool_at(level,host,[x,h,z])
            });
            if let Some((min,_)) = pool {
                if open_tasks().lock().unwrap_or_else(|e| e.into_inner()).values()
                    .any(|(d,at,_)| *d==dim && *at==min) { return; }
                let open_token = next_token();
                if host.schedule_task(OPEN_DELAY, open_token).is_err() { return; }
                let mut one = stack.clone();
                if one.set_count(1).is_err() { return; }
                let paid = if let Some(rest) = stack.shrink(1) {
                    item.set_stack(host,rest).unwrap_or(false)
                } else {
                    entity.remove(host,RemovalReason::Discarded)
                };
                if !paid { return; }
                open_tasks().lock().unwrap_or_else(|e| e.into_inner())
                    .insert(open_token,(dim,min,one));
                strike_portal(host,level,[min[0] as f64+1.0,min[1] as f64+1.0,min[2] as f64+1.0]);
                return;
            }
            // Still in flight (or floating in the pool): check again shortly,
            // unless the retry budget is spent.
            if checks + 1 < CATALYST_CHECKS {
                item_tasks()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(token, (entity, checks + 1));
                if host.schedule_task(CATALYST_CHECK_DELAY, token).is_err() {
                    item_tasks().lock().unwrap_or_else(|e| e.into_inner()).remove(&token);
                }
            }
            return;
        }
        // The lightning has struck; the pool becomes the portal now.
        let open_task = open_tasks()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&token);
        if let Some((dim, min, one)) = open_task {
            if let Some(level) = host.level(&dim) {
                let valid = portal_pool_at(level,host,min).is_some_and(|(at,_)| at==min);
                if !valid || !write_gate(level,host,min) {
                    let _ = level.spawn_item(host,min[0] as f64+1.0,min[1] as f64+1.0,
                        min[2] as f64+1.0,one,10);
                }
            }
            return;
        }
        let Some((uuid,start_dim,start_anchor)) = player_tasks()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&token)
        else {
            return;
        };
        let Some(player) = host.player(uuid) else {
            return;
        };
        let entity = player.entity();
        let Some(level) = entity.level(host) else {
            return;
        };
        let Some(pos) = entity.position(host) else {
            return;
        };
        let Some(now) = level.game_time(host) else {
            return;
        };
        if cooldowns()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&uuid)
            .is_some_and(|until| now < *until)
        {
            return;
        }
        // Still standing in a portal at the end of the delay?
        let Some(portal_pos) = portal_below(level, host, pos) else {
            return;
        };
        let source_anchor = portal_pos;
        let Some(dim) = level.dimension().id(host) else { return; };
        if dim != start_dim || source_anchor != start_anchor { return; }
        let from = dim.as_str();
        let to = destination(from);
        let side = usize::from(from == DIM);
        let Some(pairs) = read_pairs(host) else { return; };
        let linked = pairs.iter().find(|p| p[side]==source_anchor).map(|p| p[1-side]);
        let target = linked.unwrap_or(source_anchor);
        let at = [target[0] as f64+0.5,target[1] as f64+1.0,target[2] as f64+0.5];
        let back = safe_exit(level,host,source_anchor).unwrap_or(pos);
        cooldowns()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(uuid, now + PORTAL_COOLDOWN);
        portal_trips()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(uuid, (from.to_owned(), source_anchor, linked, back));
        let _ = level.play_sound(host, TRAVEL, pos, SoundSource::Blocks, 1.0, 1.0);
        let _ = level.play_sound(host, AMBIENT, pos, SoundSource::Blocks, 0.6, 1.0);
        if entity.teleport_to_level(host, to, at, None) {
            spawn_portal_particles(level, host, pos, 64);
        } else {
            cooldowns().lock().unwrap_or_else(|e| e.into_inner()).remove(&uuid);
            portal_trips()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&uuid);
        }
    }

    /// Landing: use an existing portal when there is one, otherwise make the
    /// original's flat 2x2 pool in the destination.
    fn player_changed_dimension(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerChangedDimensionEvent<'_>,
    ) {
        let between = (event.to == DIM && event.from == OVERWORLD)
            || (event.to == OVERWORLD && event.from == DIM);
        if !between {
            return;
        }
        // The root advancement's custom `make_tf_portal` trigger is not part
        // of the engine's vanilla trigger set. Award its standard dimension
        // criterion directly when the portal actually moves the player into
        // the Forest, so the advancement is obtainable in this port.
        if event.to == DIM
            && let (Some(player), Ok(root)) = (
                host.player(event.player),
                Identifier::parse("twilightforest:root"),
            )
        {
            let _ = host.grant_advancement_criterion(player, &root, "in_tf");
        }
        // Only a trip our own portal started gets a landing portal. The pending
        // trip records the exact source corner and, on a return, the linked
        // Overworld corner, so neither player drift nor nearby portals can move it.
        let pending = portal_trips()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&event.player);
        let Some((from, source, linked, back)) = pending else { return; };
        if from != event.from { return; }
        let Some(player) = host.player(event.player) else { return; };
        let entity = player.entity();
        let side = usize::from(event.to == DIM);
        let arrived = (|| {
            let level = entity.level(host)?;
            let pairs = read_pairs(host)?;
            let dest = resolve_gate(level,host,source,linked,&pairs,side)?;
            let exit = safe_exit(level,host,dest)?;
            let pair = if side==1 { [source,dest] } else { [dest,source] };
            if !save_pair(host,pairs,pair) { return None; }
            if !entity.teleport_to(host,exit,None) { return None; }
            if let Some(t) = level.game_time(host) {
                cooldowns().lock().unwrap_or_else(|e| e.into_inner()).insert(event.player,t+PORTAL_COOLDOWN);
            }
            spawn_portal_particles(level,host,[dest[0] as f64+1.0,dest[1] as f64+1.0,dest[2] as f64+1.0],32);
            Some(())
        })();
        if arrived.is_none() {
            let _ = entity.teleport_to_level(host,&from,back,None);
        }
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        for clear in [|| item_tasks().lock().unwrap_or_else(|e| e.into_inner()).clear(),
                      || player_tasks().lock().unwrap_or_else(|e| e.into_inner()).clear(),
                      || open_tasks().lock().unwrap_or_else(|e| e.into_inner()).clear(),
                      || portal_trips().lock().unwrap_or_else(|e| e.into_inner()).clear(),
                      || cooldowns().lock().unwrap_or_else(|e| e.into_inner()).clear()] { clear(); }
    }
}

struct TowerLock;

#[mod_api::horizon_part]
impl BlockPart for TowerLock {
    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let stack = click.stack?;
        if stack.item().id(host) != "twilightforest:tower_key" {
            return None;
        }
        let player = host.player(click.player)?;
        let entity = player.entity();
        let level = entity.level(host)?;
        let living = host.living(entity)?;
        let creative = player.has_infinite_materials(host)?;
        let lock = host.block_state_id("twilightforest:locked_vanishing_block")?;
        let panel = host.block_state_id("twilightforest:unbreakable_vanishing_block")?;
        let air = host.block_state_id("minecraft:air")?;
        let [x, y, z] = click.pos;
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        // Identify a 3x3 panel from any corner in either horizontal orientation.
        for (a, b) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            for dy in [-1, 1] {
                let mut cells = Vec::new();
                let mut locks = 0;
                for i in 0..3 {
                    for j in 0..3 {
                        let pos = [x + a * i, y + dy * j, z + b * i];
                        let Some(state) = level.block_state(host, pos) else {
                            continue;
                        };
                        if state.block() == lock.block() && i != 1 && j != 1 {
                            locks += 1;
                        } else if state.block() != panel.block() {
                            continue;
                        }
                        cells.push(pos);
                    }
                }
                if cells.len() != 9 || locks == 0 {
                    continue;
                }
                if !level.set_block(host, click.pos, panel, flags).ok()? {
                    return None;
                }
                if !creative
                    && !living
                        .set_hand_item(host, click.hand, (*stack).clone().shrink(1))
                        .unwrap_or(false)
                {
                    let _ = level.set_block(host, click.pos, lock, flags);
                    return None;
                }
                if locks == 1 {
                    for pos in cells {
                        let _ = level.set_block(host, pos, air, flags);
                    }
                }
                return Some(InteractionResult::Consume);
            }
        }
        None
    }
}
