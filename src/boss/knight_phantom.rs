//! The Knight Phantom: a flying formation boss that hunts the player from
//! above and throws its knight's weapons.
//!
//! The original (KnightPhantom) has a flying body with no ground navigation,
//! so like UrGhast it keeps only the target selector and look goals; the
//! squadron formation and weapon throws are driven by `boss_skills_tick`.

use mod_api::{MobFilter, MobRef, ServerHost};

use super::{PRIORITY_ATTACK, PRIORITY_LOOK};

pub(super) fn goals(host: &mut dyn ServerHost, mob: MobRef) -> bool {
    let mut ok = true;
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
        PRIORITY_LOOK,
        &mod_api::GoalSpec::LookAtPlayer {
            range: 24.0,
            probability: 0.05,
            only_horizontal: false,
            mobs: false,
            only: None,
        },
    );
    ok &= mob.add_goal(host, PRIORITY_LOOK, &mod_api::GoalSpec::RandomLookAround);
    ok
}
