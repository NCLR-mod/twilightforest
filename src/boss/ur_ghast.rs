//! The Ur-Ghast: a flying boss that keeps altitude and drops fire.
//!
//! The original (`UrGhastEntity`) is a flying body: it hovers above the player
//! and charges fireballs. A flying body has no ground navigation, so the
//! engine refuses the ground goals for it; what it keeps is the target
//! selector and the look goals, and its own vanilla flight does the rest. This
//! module adds only what a flying body accepts, so the refusal path is not hit
//! at all.

use mod_api::{MobFilter, MobRef, ServerHost};

use super::{PRIORITY_ATTACK, PRIORITY_LOOK};

/// Adds the Ur-Ghast's goals: watch the player from above.
///
/// No `MeleeAttack`, `Float` or `LeapAtTarget`: a ghast body is no
/// `PathfinderMob`, so the engine refuses those, and adding them would only
/// fill the log with refusals.
pub(super) fn goals(host: &mut dyn ServerHost, mob: MobRef) -> bool {
    let mut ok = true;
    ok &= mob.add_target_goal(
        host,
        PRIORITY_ATTACK,
        &mod_api::GoalSpec::NearestTarget {
            prey: MobFilter::Player,
            must_see: true,
            // It does not path to its target: it flies at it.
            must_reach: false,
            interval: 10,
        },
    );
    ok &= mob.add_goal(
        host,
        PRIORITY_LOOK,
        &mod_api::GoalSpec::LookAtPlayer {
            range: 32.0,
            probability: 0.02,
            only_horizontal: false,
            mobs: false,
            only: None,
        },
    );
    ok &= mob.add_goal(host, PRIORITY_LOOK, &mod_api::GoalSpec::RandomLookAround);
    ok
}
