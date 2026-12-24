//! Mod-side worldgen for the Twilight Forest.
//!
//! The engine generates the dimension with a vanilla noise router and a Points
//! biome source; it does not run Twilight Forest's own surface rules, carvers,
//! jigsaw processors or placement modifiers. This module restores the visible
//! part of that worldgen on `chunk_load` / `server_tick`:
//!
//! - one configured `placed_feature` (trees, mushrooms, fallen logs) per new
//!   chunk and one ore/plant feature every few chunks, using the engine's
//!   `level_place_placed_feature` on the carried 214 feature definitions;
//! - landmark structure templates from `data/twilightforest/structure/**/*.nbt`
//!   placed at deterministic random-spread cells (the same `spacing` and `salt`
//!   as the carried `structure_set` files), with the biome check and a boss
//!   spawn for the boss arenas.
//!
//! Everything is rate-limited (two chunks and at most 4096 block writes per
//! tick) and placed cells are saved in `tf_landmarks_v1.txt` so a reload never
//! duplicates a landmark.

use mod_api::{
    BlockUpdateFlags, ChunkLoadEvent, ConfigPath, Host, LevelRef, ServerHost,
    StructureMirror, StructureRotation,
};
use std::collections::{HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};

const LANDMARK_FILE: &str = "tf_landmarks_v1.txt";
const MAX_WRITES_PER_TICK: usize = 4096;

static QUEUE: OnceLock<Mutex<VecDeque<[i32; 2]>>> = OnceLock::new();
static QUEUED: OnceLock<Mutex<HashSet<[i32; 2]>>> = OnceLock::new();
static PLACED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static PENDING: OnceLock<Mutex<VecDeque<(String, Vec<(i32, [i32; 3], mod_api::BlockState)> , Option<String>, Option<[f64; 3]>)>>> = OnceLock::new();

fn queue() -> &'static Mutex<VecDeque<[i32; 2]>> {
    QUEUE.get_or_init(Default::default)
}
fn queued() -> &'static Mutex<HashSet<[i32; 2]>> {
    QUEUED.get_or_init(Default::default)
}
fn placed() -> &'static Mutex<HashSet<String>> {
    PLACED.get_or_init(Default::default)
}
fn pending() -> &'static Mutex<VecDeque<(String, Vec<(i32, [i32; 3], mod_api::BlockState)>, Option<String>, Option<[f64; 3]>)>> {
    PENDING.get_or_init(Default::default)
}

fn hash(a: i64, b: i64, salt: i64) -> u64 {
    let mut x = (a as u64) ^ (b as u64).wrapping_mul(0x9e3779b97f4a7c15)
        ^ (salt as u64).wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 31;
    x
}

fn floor_div(a: i32, b: i32) -> i32 {
    let q = a / b;
    if a < 0 && a % b != 0 { q - 1 } else { q }
}

pub(crate) fn load(host: &dyn ServerHost) {
    let Ok(path) = ConfigPath::new(LANDMARK_FILE) else { return };
    let Ok(bytes) = host.world_data_files().read(&path) else { return };
    let Ok(text) = std::str::from_utf8(&bytes) else { return };
    let mut set = placed().lock().unwrap_or_else(|e| e.into_inner());
    for line in text.lines() {
        if !line.trim().is_empty() {
            set.insert(line.trim().to_owned());
        }
    }
}

fn save(host: &dyn ServerHost) {
    let Ok(path) = ConfigPath::new(LANDMARK_FILE) else { return };
    let set = placed().lock().unwrap_or_else(|e| e.into_inner());
    let mut out = String::new();
    for key in set.iter() {
        out.push_str(key);
        out.push('\n');
    }
    let _ = host.world_data_files().write(&path, out.as_bytes());
}

/// Queues newly generated Twilight Forest chunks for decoration.
pub(crate) fn on_chunk_load(host: &mut dyn ServerHost, event: &mut ChunkLoadEvent<'_>) {
    if event.dimension != crate::DIM || !event.new {
        return;
    }
    let [cx, cz] = event.chunk;
    if queued().lock().unwrap_or_else(|e| e.into_inner()).insert([cx, cz]) {
        queue().lock().unwrap_or_else(|e| e.into_inner()).push_back([cx, cz]);
    }
    let _ = host;
}

/// Finds the top solid block in a column, bounded to keep the wasm hook cheap.
fn surface_y(host: &dyn Host, level: LevelRef, x: i32, z: i32) -> Option<i32> {
    for y in (0..=192).rev() {
        if let Some(state) = level.block_state(host, [x, y, z]) {
            let id = state.block().id(host);
            if id != "minecraft:air" && id != "minecraft:cave_air" && !id.contains("leaves") {
                return Some(y + 1);
            }
        }
    }
    None
}

/// Places one landmark's template blocks and, when present, its boss.
fn start_landmark(
    host: &mut dyn ServerHost,
    level: LevelRef,
    lm: &crate::world_data::Landmark,
    cell_x: i32,
    cell_z: i32,
) -> bool {
    let key = format!("{}|{cell_x}|{cell_z}", lm.name);
    if placed().lock().unwrap_or_else(|e| e.into_inner()).contains(&key) {
        return false;
    }
    let spacing = lm.spacing;
    let jitter = hash(cell_x as i64, cell_z as i64, lm.salt);
    let bx = cell_x * spacing * 16 + ((jitter % ((spacing - 8).max(1) as u64)) as i32 + 4) * 16;
    let bz = cell_z * spacing * 16 + (((jitter >> 16) % ((spacing - 8).max(1) as u64)) as i32 + 4) * 16;
    let ccx = floor_div(bx, 16);
    let ccz = floor_div(bz, 16);
    // Wait until the 3x3 chunk ring around the candidate is loaded so the
    // template does not cut into ungenerated chunks.
    for dx in -1..=1 {
        for dz in -1..=1 {
            if level.chunk_ref(host, [ccx + dx, ccz + dz]).is_none() {
                return false;
            }
        }
    }
    let Some(y) = surface_y(host, level, bx, bz) else { return false };
    let biome = level.biome_at(host, [bx, y, bz]).unwrap_or_default();
    if !lm.biomes.is_empty() && !lm.biomes.iter().any(|b| biome.contains(b)) {
        return false;
    }
    let Some(snap) = host.structure_template(lm.template, [bx, y, bz], StructureRotation::None, StructureMirror::None)
    else { return false };
    let boss = lm.boss.map(|id| id.to_owned());
    let mut blocks: Vec<(i32, [i32; 3], mod_api::BlockState)> = snap.blocks
        .into_iter()
        .map(|b| (0, b.pos, b.state))
        .collect();
    let boss_pos = boss.as_ref().map(|_| [bx as f64 + 0.5, y as f64 + 4.0, bz as f64 + 0.5]);
    placed().lock().unwrap_or_else(|e| e.into_inner()).insert(key);
    save(host);
    pending().lock().unwrap_or_else(|e| e.into_inner()).push_back((lm.name.to_owned(), blocks, boss, boss_pos));
    true
}

/// Called every server tick: at most two chunks and a bounded batch of blocks.
pub(crate) fn worldgen_tick(host: &mut dyn ServerHost) {
    let Some(level) = host.level(crate::DIM) else { return };
    // Finish any in-progress template first.
    let batch = {
        let mut p = pending().lock().unwrap_or_else(|e| e.into_inner());
        p.front_mut().map(|entry| {
            let n = entry.1.len().min(MAX_WRITES_PER_TICK);
            entry.1.drain(..n).collect::<Vec<_>>()
        })
    };
    if let Some(batch) = batch {
        for (_, pos, state) in batch {
            let _ = level.set_block(host, pos, state, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
        }
        let done = {
            let mut p = pending().lock().unwrap_or_else(|e| e.into_inner());
            let empty = p.front().is_some_and(|e| e.1.is_empty());
            if empty { p.pop_front() } else { None }
        };
        if let Some((name, _, boss, pos)) = done {
            if let (Some(mob), Some(at)) = (boss, pos) {
                let _ = level.spawn_mob(host, &mob, at, mod_api::SpawnReason::Command);
            }
            let _ = crate::tf_commands::say(host, format!("[TF] Generated {name} landmark"));
        }
        return;
    }
    // Process up to two queued chunks.
    for _ in 0..2 {
        let Some([cx, cz]) = queue().lock().unwrap_or_else(|e| e.into_inner()).pop_front() else { break };
        queued().lock().unwrap_or_else(|e| e.into_inner()).remove(&[cx, cz]);
        let x = cx * 16 + 8;
        let z = cz * 16 + 8;
        let Some(y) = surface_y(host, level, x, z) else { continue };
        let h = hash(cx as i64, cz as i64, 9173);
        let trees = crate::world_data::TREE_FEATURES;
        let tree = trees[(h as usize) % trees.len()];
        let _ = level.place_placed_feature(host, tree, [x, y, z]);
        if h % 3 == 0 {
            let ores = crate::world_data::ORE_PLANT_FEATURES;
            let ore = ores[((h >> 8) as usize) % ores.len()];
            let _ = level.place_placed_feature(host, ore, [x + 4, y, z + 4]);
        }
        // Landmarks are anchored to their random-spread cell; check whether
        // this chunk is that cell for any of the 21 structures.
        for lm in crate::world_data::LANDMARKS {
            let cell_x = floor_div(cx, lm.spacing);
            let cell_z = floor_div(cz, lm.spacing);
            // Only try when this chunk is the cell's origin chunk region.
            if cx != cell_x * lm.spacing && cx != cell_x * lm.spacing + 1 { continue; }
            if cz != cell_z * lm.spacing && cz != cell_z * lm.spacing + 1 { continue; }
            if start_landmark(host, level, lm, cell_x, cell_z) {
                break;
            }
        }
    }
}
