//! The yetis and the Lich's minions: the plain chase-and-bite body.
//!
//! Three ids share this shape. A yeti and an alpha yeti are the same fight at
//! two scales (the alpha hits harder and leaps further); a lich minion is a
//! small body that runs at whoever the Lich is fighting. All three are the
//! vanilla melee set with the boss's own speed, so one function carries them
//! and an argument says which.

use mod_api::{MobFilter, MobRef, ServerHost};

use super::{PRIORITY_ATTACK, PRIORITY_FLOAT, PRIORITY_LEAP, PRIORITY_LOOK, PRIORITY_STROLL};

/// Adds the chase-and-bite goals of a yeti, an alpha yeti or a lich minion.
///
/// `alpha` picks the bigger body's numbers: a faster charge, a higher leap and
/// a wider sight. A minion takes the small ones.
pub(super) fn goals(host: &mut dyn ServerHost, mob: MobRef, alpha: bool) -> bool {
    let (speed, leap, sight) = if alpha {
        (1.3, 0.5, 16.0)
    } else {
        (1.1, 0.4, 10.0)
    };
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
            speed,
            follow_unseen: true,
        },
    );
    ok &= mob.add_goal(host, PRIORITY_LEAP, &mod_api::GoalSpec::LeapAtTarget { yd: leap });
    ok &= mob.add_goal(
        host,
        PRIORITY_LOOK,
        &mod_api::GoalSpec::LookAtPlayer {
            range: sight,
            probability: 0.02,
            only_horizontal: false,
            mobs: false,
            only: None,
        },
    );
    ok &= mob.add_goal(host, PRIORITY_STROLL, &mod_api::GoalSpec::RandomLookAround);
    ok
}
