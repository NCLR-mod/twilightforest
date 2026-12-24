//! The Snow Queen: an ice caster that keeps a ring.
//!
//! The original (`SnowQueenEntity`) drifts around the arena at range and fires
//! ice. The ranged spacing is what a goal set can say: `AvoidEntity` keeps the
//! player out of a band around her, and the melee goal only matters if the
//! player closes anyway. Her ice fan is code, so it stays out.

use mod_api::{MobFilter, MobRef, ServerHost};

use super::{PRIORITY_ATTACK, PRIORITY_FLOAT, PRIORITY_LOOK, PRIORITY_STROLL};

/// Blocks the Queen keeps the player out of.
const KEEP_AWAY: f32 = 10.0;

/// Adds the Snow Queen's goals.
pub(super) fn goals(host: &mut dyn ServerHost, mob: MobRef) -> bool {
    let mut ok = true;
    ok &= mob.add_goal(host, PRIORITY_FLOAT, &mod_api::GoalSpec::Float);
    ok &= mob.add_goal(
        host,
        PRIORITY_ATTACK - 1,
        &mod_api::GoalSpec::AvoidEntity {
            what: MobFilter::Player,
            max_dist: KEEP_AWAY,
            walk: 1.1,
            sprint: 1.3,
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
    ok &= mob.add_goal(
        host,
        PRIORITY_LOOK,
        &mod_api::GoalSpec::LookAtPlayer {
            range: 20.0,
            probability: 0.02,
            only_horizontal: false,
            mobs: false,
            only: None,
        },
    );
    ok &= mob.add_goal(host, PRIORITY_STROLL, &mod_api::GoalSpec::RandomLookAround);
    ok
}
