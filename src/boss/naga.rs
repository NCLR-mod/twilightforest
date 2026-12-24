//! The Naga: a fast serpent that charges the nearest player and bites.
//!
//! The original (`NagaEntity`) registers a target selector of the nearest
//! player plus a melee goal, and moves faster than a zombie. That is exactly
//! what a `GoalSpec` set can say, so the port is the same two goals: find the
//! player, then close and bite. Its charge is the melee goal's own run-up; a
//! separate wind-up would need a goal with code in it, which is the native
//! `entity_part` surface this mod cannot reach.

use mod_api::{MobFilter, MobRef, ServerHost};

use super::{PRIORITY_ATTACK, PRIORITY_FLOAT, PRIORITY_LOOK, PRIORITY_STROLL};

/// Adds the Naga's goals: the player as target, a fast melee, and the walks
/// a zombie body already knows how to run.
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
            // The Naga watches for a target every 10 ticks, as the original's
            // nearest-attackable-target goal does.
            interval: 10,
        },
    );
    ok &= mob.add_goal(
        host,
        PRIORITY_ATTACK,
        &mod_api::GoalSpec::MeleeAttack {
            // Quicker than a zombie's 1.0: the original's charge.
            speed: 1.4,
            // It keeps coming through cover, as the original's charge does.
            follow_unseen: true,
        },
    );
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
