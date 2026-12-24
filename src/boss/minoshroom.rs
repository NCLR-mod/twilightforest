//! The Minoshroom: a bull that charges and leaps.
//!
//! The original (`MinoshroomEntity`) is a close-range bruiser: it picks the
//! nearest player, leaps, and bites hard. The leap is the piece that reads as
//! a bull, so the port keeps it at a high priority beside the melee.

use mod_api::{MobFilter, MobRef, ServerHost};

use super::{PRIORITY_ATTACK, PRIORITY_FLOAT, PRIORITY_LEAP, PRIORITY_LOOK, PRIORITY_STROLL};

/// Adds the Minoshroom's goals: a lively melee with a lunge.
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
            // Faster than a zombie: the bull's charge.
            speed: 1.3,
            follow_unseen: true,
        },
    );
    ok &= mob.add_goal(host, PRIORITY_LEAP, &mod_api::GoalSpec::LeapAtTarget { yd: 0.5 });
    ok &= mob.add_goal(
        host,
        PRIORITY_LOOK,
        &mod_api::GoalSpec::LookAtPlayer {
            range: 12.0,
            probability: 0.02,
            only_horizontal: false,
            mobs: false,
            only: None,
        },
    );
    ok &= mob.add_goal(host, PRIORITY_STROLL, &mod_api::GoalSpec::RandomLookAround);
    ok
}
