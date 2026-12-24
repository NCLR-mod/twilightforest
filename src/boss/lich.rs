//! The Lich: a caster that keeps its distance and throws.
//!
//! The original (`LichEntity`) hovers back from the player, summons minions and
//! fires a projectile. What a `GoalSpec` set can say here is the retreat and
//! the spacing: `AvoidEntity` makes it back away from the player inside a
//! radius, and its vanilla body supplies the rest. Summoning minions and
//! throwing are code, not parameters, so they stay out until the engine's
//! typed goal surface lands (arismoko/horizon#1077).
//!
//! The mod's own `entity_join_level` half does the summoning for the ids this
//! module names: see `lich_minion`, whose goal set is the melee one.

use mod_api::{MobFilter, MobRef, ServerHost};

use super::{PRIORITY_ATTACK, PRIORITY_FLOAT, PRIORITY_LEAP, PRIORITY_LOOK, PRIORITY_STROLL};

/// Blocks the Lich backs away inside of the player.
const KEEP_AWAY: f32 = 8.0;

/// Adds the Lich's goals: flee the player at close range, and hit back if it is
/// cornered.
pub(super) fn goals(host: &mut dyn ServerHost, mob: MobRef) -> bool {
    let mut ok = true;
    ok &= mob.add_goal(host, PRIORITY_FLOAT, &mod_api::GoalSpec::Float);
    // Backing off outranks the melee: a caster that trades blows is not one.
    ok &= mob.add_goal(
        host,
        PRIORITY_ATTACK - 1,
        &mod_api::GoalSpec::AvoidEntity {
            what: MobFilter::Player,
            max_dist: KEEP_AWAY,
            // Quick steps away rather than a stroll, so it keeps the gap.
            walk: 1.2,
            sprint: 1.4,
        },
    );
    ok &= mob.add_target_goal(
        host,
        PRIORITY_ATTACK,
        &mod_api::GoalSpec::NearestTarget {
            prey: MobFilter::Player,
            must_see: true,
            must_reach: false,
            interval: 10,
        },
    );
    ok &= mob.add_goal(
        host,
        PRIORITY_ATTACK,
        &mod_api::GoalSpec::MeleeAttack {
            speed: 1.0,
            follow_unseen: false,
        },
    );
    ok &= mob.add_goal(host, PRIORITY_LEAP, &mod_api::GoalSpec::LeapAtTarget { yd: 0.4 });
    ok &= mob.add_goal(
        host,
        PRIORITY_LOOK,
        &mod_api::GoalSpec::LookAtPlayer {
            range: 16.0,
            probability: 0.02,
            only_horizontal: false,
            mobs: false,
            only: None,
        },
    );
    ok &= mob.add_goal(host, PRIORITY_STROLL, &mod_api::GoalSpec::RandomLookAround);
    ok
}
