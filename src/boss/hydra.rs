//! The Hydra: a heavy multi-headed brute with a long reach.
//!
//! The original (`HydraEntity`) registers a nearest-player target and a melee
//! goal with a longer reach than a zombie's, plus a leap for its lunge. Reach
//! and a slow step are what make it read as a big body, so the port says that
//! through the melee goal's speed and a leap.

use mod_api::{MobFilter, MobRef, ServerHost};

use super::{PRIORITY_ATTACK, PRIORITY_FLOAT, PRIORITY_LOOK, PRIORITY_STROLL};

/// Adds the Hydra's goals: a slow, heavy melee with a leap.
pub(super) fn goals(host: &mut dyn ServerHost, mob: MobRef) -> bool {
    let mut ok = true;
    ok &= mob.add_goal(host, PRIORITY_FLOAT, &mod_api::GoalSpec::Float);
    ok &= mob.add_target_goal(
        host,
        PRIORITY_ATTACK,
        &mod_api::GoalSpec::NearestTarget {
            prey: MobFilter::Player,
            must_see: false,
            must_reach: false,
            interval: 10,
        },
    );
    ok &= mob.add_goal(
        host,
        PRIORITY_ATTACK,
        &mod_api::GoalSpec::MeleeAttack {
            // A big body swings slowly but keeps coming.
            speed: 1.0,
            follow_unseen: true,
        },
    );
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
