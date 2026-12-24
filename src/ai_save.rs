//! Automatic save/restore for TwilightForest wasm-goal state.
//!
//! Horizon's wasm goals keep their state in the guest and do not save it.
//! This module mirrors the mutable AI state in one entity scoreboard tag
//! (`tf_ai:...`), which is stored in the entity's saved NBT. The tag is
//! written periodically and whenever a meaningful transition happens, and
//! read back in `entity_tick_pre` before the mob's goals run, so cooldowns,
//! combat pacing, wander/panic state and the current attack target survive
//! chunk unloads and world saves.

use mod_api::*;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

const TAG_PREFIX: &str = "tf_ai:";
const TAG_VERSION: u32 = 1;
const SAVE_PERIOD: u32 = 10;

#[derive(Clone, Copy, Default)]
pub struct WanderData {
    pub dest: Option<[f64; 3]>,
    pub remaining: u32,
    pub nav: u32,
    pub attempts: u32,
}

pub struct AiState {
    pub target_uuid: Option<u128>,
    pub attack_cd: i64,
    pub hits: u32,
    pub combat_ticks: u32,
    pub combat_nav: u32,
    pub strafe_dir: f64,
    pub leap_cd: u32,
    pub last_target: u32,
    pub target_scans: u32,
    pub npc_scans: u32,
    pub npc_target: Option<EntityRef>,
    pub wander: [WanderData; 2],
    pub since_save: u32,
    pub dirty: bool,
    pub loaded: bool,
    pub has_tag: bool,
}

impl Default for AiState {
    fn default() -> Self {
        Self {
            target_uuid: None,
            attack_cd: 0,
            hits: 0,
            combat_ticks: 0,
            combat_nav: 0,
            strafe_dir: 1.0,
            leap_cd: 0,
            last_target: 0,
            target_scans: 0,
            npc_scans: 0,
            npc_target: None,
            wander: [WanderData::default(); 2],
            since_save: 0,
            dirty: false,
            loaded: false,
            has_tag: false,
        }
    }
}

static STATES: OnceLock<Mutex<HashMap<u32, AiState>>> = OnceLock::new();

fn map() -> &'static Mutex<HashMap<u32, AiState>> {
    STATES.get_or_init(Default::default)
}

pub fn lock() -> MutexGuard<'static, HashMap<u32, AiState>> {
    map().lock().unwrap_or_else(|e| e.into_inner())
}

pub fn reset() {
    lock().clear();
}

pub fn with_state<R>(id: u32, f: impl FnOnce(&mut AiState) -> R) -> R {
    let mut states = lock();
    f(states.entry(id).or_default())
}

/// Read an entity's saved AI tag once per entity instance and put the state in
/// the shared map. Also restores the attack target from its persisted UUID.
pub fn ensure_loaded(host: &mut dyn ServerHost, entity: EntityRef, kind: &str) {
    if !kind.starts_with("twilightforest:") {
        return;
    }
    {
        let states = lock();
        if states.get(&entity.id()).is_some_and(|s| s.loaded) {
            return;
        }
    }
    let tags = entity.tags(host).unwrap_or_default();
    let mut state = tags
        .iter()
        .find(|t| t.starts_with(TAG_PREFIX))
        .and_then(|t| decode(t))
        .unwrap_or_default();
    state.loaded = true;
    state.has_tag = tags.iter().any(|t| t.starts_with(TAG_PREFIX));
    state.dirty = false;
    state.since_save = 0;

    if let Some(uuid) = state.target_uuid {
        if let Some(mob) = host.mob(entity) {
            if let Some(level) = entity.level(host) {
                if let Some(target_entity) = level.entity_by_uuid(host, EntityUuid(uuid)) {
                    if target_entity.id() != entity.id() {
                        if let Some(living) = host.living(target_entity) {
                            if living.health(host).unwrap_or(0.0) > 0.0 {
                                let _ = mob.set_target(host, Some(living));
                            }
                        }
                    }
                }
            }
        }
    }
    lock().insert(entity.id(), state);
}

/// Called after each tick: update target UUID, and periodically (or on a
/// meaningful change) rewrite the entity's saved AI tag.
pub fn maybe_save(host: &mut dyn ServerHost, entity: EntityRef, mob: Option<MobRef>) {
    let id = entity.id();
    let mut states = lock();
    let Some(state) = states.get_mut(&id) else {
        return;
    };
    if !state.loaded {
        return;
    }
    if let Some(mob) = mob {
        let new_target = match mob.target(host) {
            Some(t) => t.entity().uuid(host),
            None => None,
        };
        if new_target != state.target_uuid {
            state.target_uuid = new_target;
            state.dirty = true;
        }
    }
    state.since_save = state.since_save.saturating_add(1);
    if !state.dirty && state.since_save < SAVE_PERIOD {
        return;
    }
    state.since_save = 0;
    state.dirty = false;
    let meaningful = is_meaningful(state);
    let encoded = meaningful.then(|| encode(state));
    let had_tag = state.has_tag;
    drop(states);

    if let Some(value) = encoded {
        write_tag(host, entity, &value);
        let mut states = lock();
        if let Some(state) = states.get_mut(&id) {
            state.has_tag = true;
        }
    } else if had_tag {
        remove_tags(host, entity);
        let mut states = lock();
        if let Some(state) = states.get_mut(&id) {
            state.has_tag = false;
        }
    }
}

fn is_meaningful(st: &AiState) -> bool {
    st.target_uuid.is_some()
        || st.attack_cd > 0
        || st.combat_ticks > 0
        || st.combat_nav > 0
        || st.leap_cd > 0
        || st.wander
            .iter()
            .any(|w| w.dest.is_some() || w.remaining > 0 || w.nav > 0)
}

fn write_tag(host: &mut dyn ServerHost, entity: EntityRef, value: &str) {
    let tags = entity.tags(host).unwrap_or_default();
    if tags.iter().len() == 1 && tags[0] == value {
        return;
    }
    if tags.iter().any(|t| t == value) && tags.iter().filter(|t| t.starts_with(TAG_PREFIX)).count() == 1 {
        return;
    }
    for t in tags.iter().filter(|t| t.starts_with(TAG_PREFIX)) {
        entity.remove_tag(host, t);
    }
    entity.add_tag(host, value);
}

fn remove_tags(host: &mut dyn ServerHost, entity: EntityRef) {
    let tags = entity.tags(host).unwrap_or_default();
    for t in tags.iter().filter(|t| t.starts_with(TAG_PREFIX)) {
        entity.remove_tag(host, t);
    }
}

fn fbits(v: f64) -> String {
    format!("{:x}", v.to_bits())
}

fn parse_fbits(s: &str) -> Option<f64> {
    u64::from_str_radix(s, 16).ok().map(f64::from_bits)
}

fn encode(st: &AiState) -> String {
    let target = st
        .target_uuid
        .map_or_else(|| "-".to_string(), |u| format!("{u:x}"));
    let mut parts: Vec<String> = Vec::with_capacity(24);
    parts.push(format!("{TAG_PREFIX}{TAG_VERSION}"));
    parts.push(target);
    parts.push(st.attack_cd.to_string());
    parts.push(st.hits.to_string());
    parts.push(st.combat_ticks.to_string());
    parts.push(st.combat_nav.to_string());
    parts.push(if st.strafe_dir < 0.0 { "-1".into() } else { "1".into() });
    parts.push(st.leap_cd.to_string());
    parts.push(st.target_scans.to_string());
    parts.push(st.npc_scans.to_string());
    for w in st.wander {
        match w.dest {
            Some(d) => {
                parts.push("1".into());
                parts.push(fbits(d[0]));
                parts.push(fbits(d[1]));
                parts.push(fbits(d[2]));
            }
            None => {
                parts.push("0".into());
                parts.push("0".into());
                parts.push("0".into());
                parts.push("0".into());
            }
        }
        parts.push(w.remaining.to_string());
        parts.push(w.nav.to_string());
        parts.push(w.attempts.to_string());
    }
    parts.join(",")
}

fn decode(tag: &str) -> Option<AiState> {
    let parts: Vec<&str> = tag.split(',').collect();
    if parts.len() != 24 {
        return None;
    }
    if parts[0] != format!("{TAG_PREFIX}{TAG_VERSION}") {
        return None;
    }
    let target_uuid = match parts[1] {
        "-" => None,
        s => Some(u128::from_str_radix(s, 16).ok()?),
    };
    let mut st = AiState::default();
    st.target_uuid = target_uuid;
    st.attack_cd = parts[2].parse().ok()?;
    st.hits = parts[3].parse().ok()?;
    st.combat_ticks = parts[4].parse().ok()?;
    st.combat_nav = parts[5].parse().ok()?;
    st.strafe_dir = if parts[6] == "-1" { -1.0 } else { 1.0 };
    st.leap_cd = parts[7].parse().ok()?;
    st.target_scans = parts[8].parse().ok()?;
    st.npc_scans = parts[9].parse().ok()?;
    let mut p = 10;
    for wi in 0..2 {
        let present = parts[p] == "1";
        let x = parse_fbits(parts[p + 1])?;
        let y = parse_fbits(parts[p + 2])?;
        let z = parse_fbits(parts[p + 3])?;
        let w = &mut st.wander[wi];
        w.dest = present.then_some([x, y, z]);
        w.remaining = parts[p + 4].parse().ok()?;
        w.nav = parts[p + 5].parse().ok()?;
        w.attempts = parts[p + 6].parse().ok()?;
        p += 7;
    }
    let _ = p;
    Some(st)
}
