//! Twilight Forest — wasm mob AI.
//!
//! The content package gives every living entity a vanilla template and
//! therefore a vanilla goal set. This module layers TwilightForest-style behaviour on top
//! through Horizon's wasm custom-goal API plus a per-entity tick hook that
//! performs melee blows and arrow volleys:
//!
//! * hostile mobs acquire players (and retaliate against attackers), then use
//!   one of five combat styles — melee chaser, ranged kiter, flyer, aquatic
//!   hunter, leaper or enraged boss;
//! * animals flee when hurt and otherwise wander near where they are;
//! * NPCs keep their village behaviour and look at nearby players.
//!
//! Mutable goal state lives in the shared [`ai_save`] map and is mirrored to a
//! saved entity tag, so it survives world saves and chunk reloads.

use mod_api::*;

#[path = "ai_roster.rs"]
mod roster;
#[path = "ai_save.rs"]
mod ai_save;

const STYLE_MELEE: u8 = 0;
const STYLE_KITER: u8 = 1;
const STYLE_FLYER: u8 = 2;
const STYLE_AQUATIC: u8 = 3;
const STYLE_LEAPER: u8 = 4;
const STYLE_BOSS: u8 = 5;

const WANDER_PASSIVE: u8 = 0;
const WANDER_PANIC: u8 = 1;

const DETECT_RANGE: f64 = 16.0;
const LEASH_RANGE: f64 = 30.0;

pub fn on_server_stopped() {
    ai_save::reset();
}

// ---------------------------------------------------------------------------
// registration
// ---------------------------------------------------------------------------

/// Register the AI of every TwilightForest living entity with the engine.
pub fn register(r: &mut dyn Registrar) {
    for &id in roster::ALL {
        let full = format!("twilightforest:{id}");
        r.entity_tick_each(&full);
        if roster::HOSTILE.binary_search(&id).is_ok() {
            let style = style_for(id);
            r.wasm_goal::<TargetPlayerGoal>(&full, 0, true);
            match style {
                STYLE_KITER => r.wasm_goal::<CombatGoal<STYLE_KITER>>(&full, 0, false),
                STYLE_FLYER => r.wasm_goal::<CombatGoal<STYLE_FLYER>>(&full, 0, false),
                STYLE_AQUATIC => r.wasm_goal::<CombatGoal<STYLE_AQUATIC>>(&full, 0, false),
                STYLE_LEAPER => r.wasm_goal::<CombatGoal<STYLE_LEAPER>>(&full, 0, false),
                STYLE_BOSS => r.wasm_goal::<CombatGoal<STYLE_BOSS>>(&full, 0, false),
                _ => r.wasm_goal::<CombatGoal<STYLE_MELEE>>(&full, 0, false),
            }
            // Fallback roaming when no target is around. It sits below the
            // vanilla template's own goals so it only adds movement when they
            // are idle.
            r.wasm_goal::<WanderGoal<WANDER_PASSIVE>>(&full, 8, false);
        } else if roster::ANIMAL.binary_search(&id).is_ok() {
            r.wasm_goal::<WanderGoal<WANDER_PANIC>>(&full, 0, false);
            r.wasm_goal::<WanderGoal<WANDER_PASSIVE>>(&full, 6, false);
        } else if roster::NPC.binary_search(&id).is_ok() {
            r.wasm_goal::<NpcLookGoal>(&full, 2, false);
        }
    }
}

fn is_ranged(id: &str) -> bool {
    matches!(
        id,
        "skeleton_druid" | "ice_crystal" | "stable_ice_core" | "unstable_ice_core"
            | "redcap_sapper" | "carminite_ghastguard" | "carminite_ghastling"
    )
}

fn is_flying(id: &str) -> bool {
    matches!(
        id,
        "death_tome" | "wraith" | "mosquito_swarm" | "carminite_ghastguard"
            | "carminite_ghastling"
    )
}

fn is_aquatic(id: &str) -> bool {
    false
}

fn is_leaper(id: &str) -> bool {
    matches!(
        id,
        "hedge_spider" | "swarm_spider" | "king_spider" | "fire_beetle" | "pinch_beetle"
            | "slime_beetle" | "redcap" | "maze_slime" | "skull" | "kobold"
    )
}

fn is_boss(id: &str) -> bool {
    matches!(
        id,
        "armored_giant" | "carminite_golem" | "giant_miner" | "minotaur" | "snow_guardian"
            | "troll" | "block_and_chain_goblin" | "upper_goblin_knight" | "lower_goblin_knight"
    )
}

fn style_for(id: &str) -> u8 {
    if is_boss(id) {
        STYLE_BOSS
    } else if is_aquatic(id) {
        STYLE_AQUATIC
    } else if is_flying(id) {
        STYLE_FLYER
    } else if is_ranged(id) {
        STYLE_KITER
    } else if is_leaper(id) {
        STYLE_LEAPER
    } else {
        STYLE_MELEE
    }
}

// ---------------------------------------------------------------------------
// shared reads
// ---------------------------------------------------------------------------

fn is_alive_living(host: &dyn Host, entity: EntityRef) -> Option<LivingRef> {
    if entity.is_alive(host) != Some(true) {
        return None;
    }
    let living = host.living(entity)?;
    if living.health(host).unwrap_or(0.0) <= 0.0 {
        return None;
    }
    Some(living)
}

fn is_player(host: &dyn Host, entity: EntityRef) -> bool {
    entity
        .kind(host)
        .is_some_and(|key| key.id(host) == "minecraft:player")
}

/// Nearest survival/adventure player in `range`; the goal view excludes
/// spectators from `level_entities_in`.
fn nearest_player(host: &dyn Host, mob: MobRef, range: f64) -> Option<(LivingRef, [f64; 3])> {
    let entity = mob.entity();
    let pos = entity.position(host)?;
    let level = entity.level(host)?;
    let min = [pos[0] - range, pos[1] - range, pos[2] - range];
    let max = [pos[0] + range, pos[1] + range, pos[2] + range];
    let candidates = level.entities_in(host, min, max)?;
    let mut best: Option<(f64, LivingRef, [f64; 3])> = None;
    for other in candidates {
        if other.id() == entity.id() || !is_player(host, other) {
            continue;
        }
        let Some(living) = is_alive_living(host, other) else {
            continue;
        };
        let Some(op) = other.position(host) else {
            continue;
        };
        let d2 = dist_sqr(pos, op);
        if d2 <= range * range && best.is_none_or(|(bd, _, _)| d2 < bd) {
            best = Some((d2, living, op));
        }
    }
    best.map(|(_, living, op)| (living, op))
}

fn valid_target(host: &dyn Host, mob: MobRef, max_range: f64) -> Option<(LivingRef, [f64; 3])> {
    let target = mob.target(host)?;
    let alive = is_alive_living(host, target.entity())?;
    let mpos = mob.entity().position(host)?;
    let tpos = target.entity().position(host)?;
    (dist_sqr(mpos, tpos) <= max_range * max_range).then_some((alive, tpos))
}

fn dist_sqr(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    dist_sqr(a, b).sqrt()
}

fn fallback_attacker(host: &dyn Host, mob: MobRef) -> Option<(EntityRef, [f64; 3])> {
    let attacker = mob.living().last_attacker(host)?;
    is_alive_living(host, attacker)?;
    let pos = attacker.position(host)?;
    Some((attacker, pos))
}

// ---------------------------------------------------------------------------
// target selection
// ---------------------------------------------------------------------------

/// Target-selector goal: hostile mobs pick the closest player in 16 blocks and
/// also turn on whoever hurt them; animals are not registered with this goal.
#[derive(Default)]
struct TargetPlayerGoal;

impl WasmGoal for TargetPlayerGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::TARGET
    }

    fn is_interruptable(&self) -> bool {
        false
    }

    fn name(&self) -> &'static str {
        "TwilightForestTargetPlayer"
    }

    fn can_use(&mut self, cx: &mut WasmGoalCx<'_>) -> bool {
                let mob = cx.mob();
        if valid_target(cx.host(), mob, DETECT_RANGE).is_some() {
            return true;
        }
        // Retaliate against anything living that hurt us, even outside the scan.
        if let Some((attacker, _)) = fallback_attacker(cx.host(), mob) {
            if attacker.id() != mob.entity().id() {
                if let Some(living) = is_alive_living(cx.host(), attacker) {
                    cx.set_target(Some(living));
                    return true;
                }
            }
        }
        let scans = ai_save::with_state(mob.entity().id(), |st| {
            st.target_scans = st.target_scans.wrapping_add(1);
            st.target_scans
        });
        if scans % 4 != 0 {
            return false;
        }
        if let Some((living, _)) = nearest_player(cx.host(), mob, DETECT_RANGE) {
            cx.set_target(Some(living));
            return true;
        }
        false
    }

    fn can_continue(&mut self, cx: &mut WasmGoalCx<'_>) -> bool {
                let mob = cx.mob();
        match valid_target(cx.host(), mob, LEASH_RANGE) {
            Some(_) => true,
            None => {
                cx.set_target(None);
                false
            }
        }
    }
}

// ---------------------------------------------------------------------------
// combat movement
// ---------------------------------------------------------------------------

struct CombatGoal<const STYLE: u8>;

impl<const STYLE: u8> Default for CombatGoal<STYLE> {
    fn default() -> Self {
        Self
    }
}

fn speed_for(style: u8, enraged: bool) -> f64 {
    let base = match style {
        STYLE_KITER => 1.0,
        STYLE_FLYER => 1.25,
        STYLE_AQUATIC => 1.15,
        STYLE_LEAPER => 1.2,
        STYLE_BOSS => 1.15,
        _ => 1.1,
    };
    if enraged { base * 1.25 } else { base }
}

impl<const STYLE: u8> WasmGoal for CombatGoal<STYLE> {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
            .union(GoalFlags::LOOK)
            .union(GoalFlags::JUMP)
    }

    fn requires_update_every_tick(&self) -> bool {
        true
    }

    fn is_interruptable(&self) -> bool {
        false
    }

    fn name(&self) -> &'static str {
        "TwilightForestCombat"
    }

    fn can_use(&mut self, cx: &mut WasmGoalCx<'_>) -> bool {
        valid_target(cx.host(), cx.mob(), LEASH_RANGE).is_some()
    }

    fn can_continue(&mut self, cx: &mut WasmGoalCx<'_>) -> bool {
        valid_target(cx.host(), cx.mob(), LEASH_RANGE + 6.0).is_some()
    }

    fn stop(&mut self, cx: &mut WasmGoalCx<'_>) {
        let id = cx.mob().entity().id();
        ai_save::with_state(id, |st| {
            st.combat_ticks = 0;
            st.combat_nav = 0;
            st.leap_cd = 0;
            st.last_target = 0;
            st.dirty = true;
        });
    }

    fn start(&mut self, cx: &mut WasmGoalCx<'_>) {
        let mob = cx.mob();
        let last_target = mob.target(cx.host()).map(|t| t.id()).unwrap_or(0);
        ai_save::with_state(mob.entity().id(), |st| {
            st.combat_ticks = 0;
            st.combat_nav = 0;
            st.leap_cd = 0;
            st.last_target = last_target;
            st.dirty = true;
        });
    }

    fn tick(&mut self, cx: &mut WasmGoalCx<'_>) {
        let mob = cx.mob();
        let Some((target, tpos)) = valid_target(cx.host(), mob, LEASH_RANGE + 6.0) else {
            return;
        };
        let id = mob.entity().id();
        let mut states = ai_save::lock();
        let st = states.entry(id).or_default();
        let Some(mpos) = mob.entity().position(cx.host()) else {
            return;
        };
        if target.id() != st.last_target {
            st.last_target = target.id();
            st.combat_ticks = 0;
        }
        st.combat_ticks = st.combat_ticks.wrapping_add(1);
        st.combat_nav = st.combat_nav.saturating_sub(1);
        st.leap_cd = st.leap_cd.saturating_sub(1);

        let eye = target
            .entity()
            .eye_position(cx.host())
            .unwrap_or([tpos[0], tpos[1] + 1.5, tpos[2]]);
        cx.look_at(eye);

        let enraged = matches!(STYLE, STYLE_BOSS)
            && mob
                .living()
                .max_health(cx.host())
                .zip(mob.living().health(cx.host()))
                .is_some_and(|(max, hp)| max > 0.0 && hp / max < 0.5);
        let speed = speed_for(STYLE, enraged);
        let dx = tpos[0] - mpos[0];
        let dy = tpos[1] - mpos[1];
        let dz = tpos[2] - mpos[2];
        let horiz = (dx * dx + dz * dz).sqrt();
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
        let has_los = mob.living().has_line_of_sight(cx.host(), target.entity()) != Some(false);

        // Flip strafe direction periodically.
        if st.combat_ticks % 50 == 0 {
            st.strafe_dir = -st.strafe_dir;
        }

        if st.combat_nav != 0 && has_los && matches!(STYLE, STYLE_KITER) {
            // Keep looking while kiting, but let the current path run.
            self.try_jump(cx, mob, mpos, target, tpos, dy, distance, st.combat_ticks);
            return;
        }

        match STYLE {
            STYLE_KITER => {
                let (min_r, max_r) = if enraged { (7.0, 14.0) } else { (6.0, 13.0) };
                if !has_los || distance > max_r {
                    // Close in until line of sight or range is regained.
                    if horiz > 0.01 {
                        let step = 2.0_f64.min(horiz);
                        let dest = [mpos[0] + dx / horiz * step, mpos[1], mpos[2] + dz / horiz * step];
                        cx.move_to(dest, speed);
                    }
                    st.combat_nav = 5;
                } else if distance < min_r && horiz > 0.01 {
                    // Back away from the target.
                    let dest = [mpos[0] - dx / horiz * 7.0, mpos[1], mpos[2] - dz / horiz * 7.0];
                    cx.move_to(dest, speed);
                    st.combat_nav = 6;
                } else if horiz > 0.01 {
                    // Strafe sideways around the target.
                    let side = [-dz / horiz * st.strafe_dir, 0.0, dx / horiz * st.strafe_dir];
                    let dest = [
                        mpos[0] + side[0] * 4.5,
                        mpos[1],
                        mpos[2] + side[2] * 4.5,
                    ];
                    cx.move_to(dest, speed);
                    st.combat_nav = 10;
                }
            }
            STYLE_FLYER => {
                // Approach from slightly above the target so phantoms keep
                // their swoop.
                let dest = [tpos[0], tpos[1] + 1.5, tpos[2]];
                if distance > 2.2 {
                    cx.move_to(dest, speed);
                }
                st.combat_nav = 4;
            }
            STYLE_AQUATIC => {
                if distance > 1.8 {
                    cx.move_to([tpos[0], tpos[1], tpos[2]], speed);
                }
                st.combat_nav = 5;
            }
            STYLE_LEAPER => {
                // Sprint in, then leap at the target when the cooldown is up.
                if distance > 1.8 {
                    cx.move_to([tpos[0], tpos[1], tpos[2]], speed);
                }
                if distance < 6.5 && distance > 1.6 && st.leap_cd == 0 && horiz > 0.01 {
                    let vx = dx / horiz * 0.42;
                    let vz = dz / horiz * 0.42;
                    let vy = if dy > 0.5 { 0.55 } else { 0.45 };
                    cx.set_delta_movement([vx, vy, vz]);
                    st.leap_cd = 45;
                    st.dirty = true;
                }
                st.combat_nav = 4;
            }
            STYLE_BOSS => {
                // Bosses cycle between pressuring and circling; enraged bosses
                // shorten the cycle and close faster.
                let phase_len = if enraged { 60 } else { 90 };
                let circling = (st.combat_ticks / phase_len) % 2 == 1;
                if !has_los || !circling || distance > 12.0 {
                    if distance > 2.4 {
                        cx.move_to([tpos[0], tpos[1], tpos[2]], speed);
                    }
                    st.combat_nav = 4;
                } else if horiz > 0.01 {
                    let side = [-dz / horiz * st.strafe_dir, 0.0, dx / horiz * st.strafe_dir];
                    let radius = if enraged { 5.5 } else { 7.0 };
                    let dest = [mpos[0] + side[0] * radius, mpos[1], mpos[2] + side[2] * radius];
                    cx.move_to(dest, speed);
                    st.combat_nav = 8;
                }
            }
            _ => {
                // Melee: chase until the reach used by the tick hook.
                if distance > 1.6 {
                    cx.move_to([tpos[0], tpos[1], tpos[2]], speed);
                }
                st.combat_nav = 4;
            }
        }

        self.try_jump(cx, mob, mpos, target, tpos, dy, distance, st.combat_ticks);
    }
}

impl<const STYLE: u8> CombatGoal<STYLE> {
    #[allow(clippy::too_many_arguments)]
    fn try_jump(
        &mut self,
        cx: &mut WasmGoalCx<'_>,
        _mob: MobRef,
        mpos: [f64; 3],
        _target: LivingRef,
        _tpos: [f64; 3],
        dy: f64,
        distance: f64,
        ticks: u32,
    ) {
        let _ = mpos;
        // Jump when the target is above, or periodically while closing in to
        // hop over one-block ledges.
        if (dy > 0.6 && distance < 5.0) || (STYLE != STYLE_FLYER && STYLE != STYLE_AQUATIC && ticks % 30 == 0 && distance < 4.0) {
            cx.jump();
        }
    }
}

// ---------------------------------------------------------------------------
// wandering, panic and NPC look
// ---------------------------------------------------------------------------

struct WanderGoal<const MODE: u8>;

impl<const MODE: u8> Default for WanderGoal<MODE> {
    fn default() -> Self {
        Self
    }
}

fn hash_u64(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
    x ^ (x >> 33)
}

impl<const MODE: u8> WasmGoal for WanderGoal<MODE> {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }

    fn name(&self) -> &'static str {
        if MODE == WANDER_PANIC {
            "TwilightForestPanic"
        } else {
            "TwilightForestWander"
        }
    }

    fn can_use(&mut self, cx: &mut WasmGoalCx<'_>) -> bool {
        let mob = cx.mob();
        if MODE == WANDER_PANIC {
            return match fallback_attacker(cx.host(), mob) {
                Some((attacker, ap)) => mob.entity().position(cx.host())
                    .is_some_and(|mp| attacker.id() != mob.entity().id() && dist_sqr(mp, ap) < 12.0 * 12.0),
                None => false,
            };
        }
        let Some(mpos) = mob.entity().position(cx.host()) else {
            return false;
        };
        let _ = mpos;
        let Some(ticks) = mob.entity().tick_count(cx.host()) else {
            return false;
        };
        let id = mob.entity().id();
        let wi = MODE as usize;
        ai_save::with_state(id, |st| {
            let w = &mut st.wander[wi];
            w.attempts = w.attempts.wrapping_add(1);
        });
        let seed = hash_u64(mob.entity().id() as u64);
        // Hostile fallback wander is a bit less eager than passive roaming.
        let period = if is_hostile_kind(cx.host(), mob) { 140 } else { 100 };
        (ticks as u32).wrapping_add(seed as u32) % period == 0
    }

    fn start(&mut self, cx: &mut WasmGoalCx<'_>) {
        let mob = cx.mob();
        let id = mob.entity().id();
        let wi = MODE as usize;
        let mut states = ai_save::lock();
        let w = &mut states.entry(id).or_default().wander[wi];
        w.remaining = 70;
        w.nav = 0;
        let Some(mpos) = mob.entity().position(cx.host()) else {
            w.remaining = 0;
            return;
        };
        if MODE == WANDER_PANIC {
            if let Some((_, ap)) = fallback_attacker(cx.host(), mob) {
                let dx = mpos[0] - ap[0];
                let dz = mpos[2] - ap[2];
                let len = (dx * dx + dz * dz).sqrt().max(0.001);
                let dest = [mpos[0] + dx / len * 10.0, mpos[1], mpos[2] + dz / len * 10.0];
                w.dest = Some(dest);
                states.entry(id).or_default().dirty = true;
                cx.move_to(dest, 1.3);
                return;
            }
            w.remaining = 0;
            return;
        }
        let seed = hash_u64((mob.entity().id() as u64) ^ ((w.attempts as u64) << 32));
        let angle = (seed & 0xffff) as f64 / 65536.0 * std::f64::consts::TAU;
        let radius = 5.0 + ((seed >> 16) & 0xff) as f64 / 255.0 * 6.0;
        let dest = [
            mpos[0] + angle.cos() * radius,
            mpos[1],
            mpos[2] + angle.sin() * radius,
        ];
        w.dest = Some(dest);
        states.entry(id).or_default().dirty = true;
        cx.move_to(dest, 0.7);
    }

    fn can_continue(&mut self, cx: &mut WasmGoalCx<'_>) -> bool {
        let mob = cx.mob();
        let id = mob.entity().id();
        let wi = MODE as usize;
        let (remaining, dest) = ai_save::with_state(id, |st| {
            let w = &st.wander[wi];
            (w.remaining, w.dest)
        });
        if remaining == 0 {
            return false;
        }
        if let Some(mpos) = mob.entity().position(cx.host()) {
            if let Some(dest) = dest {
                if dist_sqr(mpos, dest) < 1.5 * 1.5 {
                    return false;
                }
            }
        }
        true
    }

    fn stop(&mut self, cx: &mut WasmGoalCx<'_>) {
        let id = cx.mob().entity().id();
        let wi = MODE as usize;
        ai_save::with_state(id, |st| {
            let w = &mut st.wander[wi];
            w.dest = None;
            w.remaining = 0;
            w.nav = 0;
            st.dirty = true;
        });
        cx.stop_navigation();
    }

    fn tick(&mut self, cx: &mut WasmGoalCx<'_>) {
        let mob = cx.mob();
        let id = mob.entity().id();
        let wi = MODE as usize;
        let mut states = ai_save::lock();
        let w = &mut states.entry(id).or_default().wander[wi];
        if w.remaining == 0 {
            return;
        }
        w.remaining -= 1;
        if MODE == WANDER_PANIC {
            let Some(mpos) = mob.entity().position(cx.host()) else {
                return;
            };
            let Some((_, ap)) = fallback_attacker(cx.host(), mob) else {
                w.remaining = 0;
                return;
            };
            let dx = mpos[0] - ap[0];
            let dz = mpos[2] - ap[2];
            let len = (dx * dx + dz * dz).sqrt().max(0.001);
            let dest = [mpos[0] + dx / len * 10.0, mpos[1], mpos[2] + dz / len * 10.0];
            w.dest = Some(dest);
            cx.move_to(dest, 1.3);
            let _ = ap;
            return;
        }
        w.nav = w.nav.saturating_sub(1);
        if w.nav == 0 {
            if let Some(dest) = w.dest {
                cx.move_to(dest, 0.7);
            }
            w.nav = 15;
        }
    }
}

fn is_hostile_kind(host: &dyn Host, mob: MobRef) -> bool {
    mob.entity()
        .kind(host)
        .map(|key| key.id(host))
        .and_then(|id| id.strip_prefix("twilightforest:").map(str::to_owned))
        .is_some_and(|id| roster::HOSTILE.binary_search(&id.as_str()).is_ok())
}

struct NpcLookGoal;

impl Default for NpcLookGoal {
    fn default() -> Self {
        Self
    }
}

impl WasmGoal for NpcLookGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::LOOK
    }

    fn is_interruptable(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "TwilightForestNpcLook"
    }

    fn can_use(&mut self, cx: &mut WasmGoalCx<'_>) -> bool {
        let mob = cx.mob();
        let id = mob.entity().id();
        let target = ai_save::with_state(id, |st| st.npc_target);
        if let Some(t) = target {
            if is_alive_living(cx.host(), t).is_some() {
                if let (Some(mp), Some(tp)) = (
                    mob.entity().position(cx.host()),
                    t.position(cx.host()),
                ) {
                    if dist_sqr(mp, tp) < 12.0 * 12.0 {
                        return true;
                    }
                }
            }
        }
        let scans = ai_save::with_state(id, |st| {
            st.npc_scans = st.npc_scans.wrapping_add(1);
            st.npc_scans
        });
        if scans % 10 != 0 {
            return false;
        }
        match nearest_player(cx.host(), mob, 8.0) {
            Some((living, _)) => {
                let target = living.entity();
                ai_save::with_state(id, |st| st.npc_target = Some(target));
                true
            }
            None => {
                ai_save::with_state(id, |st| st.npc_target = None);
                false
            }
        }
    }

    fn can_continue(&mut self, cx: &mut WasmGoalCx<'_>) -> bool {
        self.can_use(cx)
    }

    fn tick(&mut self, cx: &mut WasmGoalCx<'_>) {
        let mob = cx.mob();
        let id = mob.entity().id();
        let target = ai_save::with_state(id, |st| st.npc_target);
        let Some(target) = target else {
            return;
        };
        if let Some(eye) = target.eye_position(cx.host()) {
            cx.look_at(eye);
        }
        let _ = mob;
    }
}

// ---------------------------------------------------------------------------
// wasm goal dispatch and combat tick
// ---------------------------------------------------------------------------

pub fn on_wasm_goal(host: &dyn Host, event: &WasmMobGoalEvent<'_>) -> Option<WasmGoalAnswer> {
    mod_api::dispatch_registered_wasm_goal(host, event.kind, event.instance, event.op, event.mob)
}

/// Before an TwilightForest mob ticks: read its saved AI tag back into the shared state.
pub fn on_entity_pre(host: &mut dyn ServerHost, entity: EntityRef, kind: &str) {
    ai_save::ensure_loaded(host, entity, kind);
}

/// Per-entity tick hook: melee blows, arrow volleys, boss enrage pacing, and
/// automatic mirroring of AI state to the entity's saved tag.
pub fn on_entity_tick(host: &mut dyn ServerHost, entity: EntityRef, kind: &str) {
    let Some(name) = kind.strip_prefix("twilightforest:") else {
        return;
    };
    ai_save::ensure_loaded(host, entity, kind);
    // Twilight Forest signature behaviours (Quest Ram wool, Troll stones,
    // Kobold bread theft, ...), now driven per entity by entity_tick_each.
    crate::mobs::signature_tick(host, entity, kind);
    let mob = host.mob(entity);
    if roster::HOSTILE.binary_search(&name).is_ok() {
        if let Some(mob) = mob {
            hostile_combat_tick(host, entity, mob, name);
        }
    }
    ai_save::maybe_save(host, entity, mob);
}

fn hostile_combat_tick(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    mob: MobRef,
    name: &str,
) {
    let style = style_for(name);
    let target_opt = mob.target(host);
    let tpos_opt = target_opt.and_then(|t| t.entity().position(host));
    let mpos_opt = entity.position(host);
    let distance = match (mpos_opt, tpos_opt) {
        (Some(mpos), Some(tpos)) => dist(mpos, tpos),
        _ => 0.0,
    };
    let enraged = style == STYLE_BOSS
        && mob
            .living()
            .max_health(host)
            .zip(mob.living().health(host))
            .is_some_and(|(max, hp)| max > 0.0 && hp / max < 0.5);

    let mut states = ai_save::lock();
    let st = states.entry(entity.id()).or_default();
    if st.attack_cd > 0 {
        st.attack_cd -= 1;
    }
    let Some(target) = target_opt else {
        return;
    };
    if tpos_opt.is_none() || mpos_opt.is_none() {
        return;
    }
    if st.attack_cd > 0 {
        return;
    }

    match style {
        STYLE_KITER => {
            let range = if enraged { 20.0 } else { 17.0 };
            if distance > range {
                return;
            }
            if mob.living().has_line_of_sight(host, target.entity()) == Some(false) {
                return;
            }
            let Some(eye) = target.entity().eye_position(host) else {
                return;
            };
            let _ = mob.look_at(host, eye);
            let Ok(arrow) = Identifier::parse("minecraft:arrow") else {
                return;
            };
            let Some(item) = mod_api::__private::item_key("minecraft:arrow") else {
                return;
            };
            let stack = ItemStack::of(item);
            let inaccuracy = if enraged { 2.0 } else { 3.5 };
            if host
                .spawn_projectile_from_rotation(mob.living(), &arrow, &stack, 0.3, 1.75, inaccuracy)
                .is_some()
            {
                st.hits = st.hits.wrapping_add(1);
                st.attack_cd = if enraged { 22 } else { 38 };
                st.dirty = true;
            }
        }
        _ => {
            let reach = match style {
                STYLE_BOSS => 3.4,
                STYLE_FLYER => 2.8,
                STYLE_LEAPER => 2.7,
                STYLE_AQUATIC => 2.4,
                _ => 2.4,
            };
            if distance > reach {
                return;
            }
            // Face the target so the blow and knockback direction look right.
            if let Some(eye) = target.entity().eye_position(host) {
                let _ = mob.look_at(host, eye);
            }
            if mob.attack(host, target) {
                st.hits = st.hits.wrapping_add(1);
                let base = match style {
                    STYLE_BOSS => if enraged { 12 } else { 18 },
                    STYLE_LEAPER => 18,
                    STYLE_FLYER => 20,
                    _ => 20,
                };
                st.attack_cd = base;
                st.dirty = true;
            }
        }
    }
}
