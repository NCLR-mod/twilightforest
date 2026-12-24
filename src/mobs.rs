//! Goal tables for the Twilight Forest creatures, decoded from the Java
//! `registerGoals` constructors in TwilightForest-Fabric 4.10.x.
//!
//! Only behaviours Horizon expresses as a vanilla `GoalSpec` are installed here;
//! the mod-specific goals (TNT lighting, bread stealing, wool eating, stone
//! throwing,...) are approximated by `signature_tick` below with server commands.
//!
//! Every add is best-effort: a goal a mob body does not accept is refused by
//! the engine without disturbing the rest of the selector.

use mod_api::{GoalSpec, MobFilter, MobRef, ServerHost};

struct Goals {
    kind: &'static str,
    goals: &'static [(i32, GoalSpec)],
    targets: &'static [(i32, GoalSpec)],
}

static TABLE: &[Goals] = &[
    Goals { kind: "twilightforest:adherent",
        goals: &[(1, GoalSpec::Float), (2, GoalSpec::RestrictSun), (3, GoalSpec::FleeSun { speed: 1.0 }), (4, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (5, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (6, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (6, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:alpha_yeti",
        goals: &[(0, GoalSpec::Float), (5, GoalSpec::Stroll { speed: 2.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (6, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:boar",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::Panic { speed: 1.25, water_range: None }), (3, GoalSpec::Breed { speed: 1.0 }), (4, GoalSpec::Tempt { speed: 1.2, items: Vec::new(), can_scare: false }), (4, GoalSpec::Tempt { speed: 1.2, items: Vec::new(), can_scare: false }), (5, GoalSpec::FollowParent { speed: 1.1 }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 6.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (8, GoalSpec::RandomLookAround)],
        targets: &[],
    },
    Goals { kind: "twilightforest:carminite_ghastguard",
        goals: &[],
        targets: &[(1, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:carminite_golem",
        goals: &[(1, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (2, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (3, GoalSpec::LookAtPlayer { range: 6.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (3, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:death_tome",
        goals: &[(0, GoalSpec::Float), (4, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (5, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: true }), (6, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (6, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false })],
    },
    Goals { kind: "twilightforest:deer",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::Panic { speed: 2.0, water_range: None }), (2, GoalSpec::Breed { speed: 1.0 }), (3, GoalSpec::Tempt { speed: 1.25, items: Vec::new(), can_scare: false }), (4, GoalSpec::FollowParent { speed: 1.25 }), (4, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 16.0, walk: 1.5, sprint: 1.8 }), (5, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (6, GoalSpec::LookAtPlayer { range: 6.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::RandomLookAround)],
        targets: &[],
    },
    Goals { kind: "twilightforest:dwarf_rabbit",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::Panic { speed: 2.0, water_range: None }), (2, GoalSpec::Breed { speed: 0.8 }), (2, GoalSpec::Tempt { speed: 1.0, items: Vec::new(), can_scare: false }), (3, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 2.0, walk: 0.8, sprint: 1.33 }), (4, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 0.8, sprint: 1.1 }), (4, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 0.8, sprint: 1.1 }), (4, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 0.8, sprint: 1.1 }), (4, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 0.8, sprint: 1.1 }), (5, GoalSpec::Stroll { speed: 0.8, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 6.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (8, GoalSpec::RandomLookAround)],
        targets: &[],
    },
    Goals { kind: "twilightforest:fire_beetle",
        goals: &[(0, GoalSpec::Float), (2, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (3, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false })],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:giant_miner",
        goals: &[(1, GoalSpec::Float), (4, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (5, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (6, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (6, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:hedge_spider",
        goals: &[(4, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true })],
        targets: &[(2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:helmet_crab",
        goals: &[(0, GoalSpec::Float), (2, GoalSpec::LeapAtTarget { yd: 0.28 }), (3, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: None, swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:hostile_wolf",
        goals: &[(1, GoalSpec::Float), (2, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (3, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (4, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (5, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (5, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 }), (3, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 }), (4, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 }), (5, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:ice_crystal",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (2, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (3, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (3, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:knight_phantom",
        goals: &[],
        targets: &[(0, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:kobold",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::Panic { speed: 2.0, water_range: None }), (3, GoalSpec::LeapAtTarget { yd: 0.3 }), (4, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:lich",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::RandomLookAround)],
        targets: &[(2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:lich_minion",
        goals: &[(2, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (7, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false })],
        targets: &[(2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:lower_goblin_knight",
        goals: &[(0, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (1, GoalSpec::Float), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:minoshroom",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (2, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (3, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:minotaur",
        goals: &[(0, GoalSpec::Float), (2, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (3, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:mosquito_swarm",
        goals: &[(0, GoalSpec::Float), (3, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false })],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:naga",
        goals: &[(1, GoalSpec::Float), (2, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true })],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false })],
    },
    Goals { kind: "twilightforest:penguin",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::Panic { speed: 1.75, water_range: None }), (2, GoalSpec::Breed { speed: 1.0 }), (3, GoalSpec::Tempt { speed: 0.75, items: Vec::new(), can_scare: false }), (4, GoalSpec::FollowParent { speed: 1.15 }), (5, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: None, swim: false, flying: false }), (6, GoalSpec::LookAtPlayer { range: 6.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::LookAtPlayer { range: 5.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (8, GoalSpec::RandomLookAround)],
        targets: &[],
    },
    Goals { kind: "twilightforest:pinch_beetle",
        goals: &[(0, GoalSpec::Float), (2, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (4, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (8, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:quest_ram",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::Panic { speed: 1.38, water_range: None }), (3, GoalSpec::Tempt { speed: 1.0, items: Vec::new(), can_scare: false }), (5, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (6, GoalSpec::RandomLookAround)],
        targets: &[],
    },
    Goals { kind: "twilightforest:redcap",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 2.0, walk: 1.0, sprint: 2.0 }), (5, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:slime_beetle",
        goals: &[(0, GoalSpec::Float), (2, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 3.0, walk: 1.25, sprint: 2.0 }), (3, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (8, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:snow_guardian",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (2, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (3, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (3, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:snow_queen",
        goals: &[(6, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (8, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (8, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:squirrel",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::Panic { speed: 1.38, water_range: None }), (2, GoalSpec::Tempt { speed: 1.0, items: Vec::new(), can_scare: false }), (3, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 2.0, walk: 0.8, sprint: 1.4 }), (3, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 0.8, sprint: 1.4 }), (3, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 0.8, sprint: 1.4 }), (3, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 0.8, sprint: 1.4 }), (3, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 0.8, sprint: 1.4 }), (5, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (6, GoalSpec::Stroll { speed: 1.25, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 6.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (8, GoalSpec::RandomLookAround)],
        targets: &[],
    },
    Goals { kind: "twilightforest:stable_ice_core",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (2, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (3, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (3, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:swarm_spider",
        goals: &[(4, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true })],
        targets: &[(2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:tiny_bird",
        goals: &[(4, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 1.0, sprint: 1.25 }), (4, GoalSpec::AvoidEntity { what: MobFilter::Player, max_dist: 8.0, walk: 1.0, sprint: 1.25 })],
        targets: &[],
    },
    Goals { kind: "twilightforest:towerwood_borer",
        goals: &[(1, GoalSpec::Float), (1, GoalSpec::ClimbOnTopOfPowderSnow), (4, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false })],
        targets: &[(2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:troll",
        goals: &[(1, GoalSpec::Float), (2, GoalSpec::RestrictSun), (3, GoalSpec::FleeSun { speed: 1.0 }), (5, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (6, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (6, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:unstable_ice_core",
        goals: &[(0, GoalSpec::Float), (1, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (2, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (3, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (3, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:upper_goblin_knight",
        goals: &[(0, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (1, GoalSpec::Float), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false }), (7, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (7, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:ur_ghast",
        goals: &[],
        targets: &[(1, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:winter_wolf",
        goals: &[(0, GoalSpec::Float), (2, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (3, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: false }), (6, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false })],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:wraith",
        goals: &[(4, GoalSpec::MeleeAttack { speed: 1.0, follow_unseen: true }), (6, GoalSpec::Stroll { speed: 0.0, interval: 120, water_avoiding: None, swim: true, flying: true }), (7, GoalSpec::RandomLookAround)],
        targets: &[(1, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: false, must_reach: false, interval: 10 })],
    },
    Goals { kind: "twilightforest:yeti",
        goals: &[(0, GoalSpec::Float), (2, GoalSpec::RandomLookAround), (3, GoalSpec::LookAtPlayer { range: 8.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }), (4, GoalSpec::Stroll { speed: 1.0, interval: 120, water_avoiding: Some(1.0), swim: false, flying: false })],
        targets: &[(1, GoalSpec::HurtByTarget { alert: false }), (2, GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 })],
    },
];

/// Installs the vanilla goal set of `kind` on a mob that just joined the level.
pub(crate) fn install(host: &mut dyn ServerHost, mob: MobRef, kind: &str) {
    let Some(entry) = TABLE.iter().find(|e| e.kind == kind) else { return };
    for (priority, goal) in entry.goals {
        let mut goal = goal.clone();
        if let GoalSpec::Tempt { items, .. } = &mut goal
            && items.is_empty()
        {
            items.push("minecraft:wheat".to_owned());
        }
        let _ = mob.add_goal(host, *priority, &goal);
    }
    for (priority, goal) in entry.targets {
        let _ = mob.add_target_goal(host, *priority, goal);
    }
}

use mod_api::{LevelRef, PlayerRef};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Signature-behaviour cooldowns, keyed by `(entity id, species)`, in the
/// mod's server tick counter. Every creature acts on its own cadence.
static COOLDOWNS: OnceLock<Mutex<HashMap<(u32, &'static str), u64>>> = OnceLock::new();

fn cooldowns() -> &'static Mutex<HashMap<(u32, &'static str), u64>> {
    COOLDOWNS.get_or_init(Default::default)
}

fn ready(id: u32, kind: &'static str, ticks: u64, period: u64) -> bool {
    let mut map = cooldowns().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, at| ticks.saturating_sub(*at) < 20_000);
    match map.get(&(id, kind)) {
        Some(at) if ticks.saturating_sub(*at) < period => false,
        _ => {
            map.insert((id, kind), ticks);
            true
        }
    }
}

/// Runs a command at `pos` inside the Twilight Forest, since the console's
/// own dimension is the Overworld.
fn run_at(host: &mut dyn ServerHost, pos: [f64; 3], command: &str) {
    let line = format!(
        "execute in {} positioned {:.2} {:.2} {:.2} run {}",
        crate::DIM, pos[0], pos[1], pos[2], command
    );
    let _ = host.commands().run_command(&line);
}

fn nearest_player(host: &dyn mod_api::Host, level: LevelRef, pos: [f64; 3], range: f64) -> Option<PlayerRef> {
    let mut best: Option<(f64, PlayerRef)> = None;
    for player in level.online_players(host)? {
        let Some(p) = player.entity().position(host) else { continue };
        let d = (p[0] - pos[0]).powi(2) + (p[1] - pos[1]).powi(2) + (p[2] - pos[2]).powi(2);
        if d <= range * range && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, player));
        }
    }
    best.map(|(_, p)| p)
}

/// The mod-specific goals Java expresses in code, approximated on the server
/// tick with the same triggers and cadences. Called every 20 ticks.
pub(crate) fn signature_tick(host: &mut dyn ServerHost, tick: u64) {
    let Some(level) = host.level(crate::DIM) else { return };
    let Some(entities) = level.all_entities(host) else { return };
    for entity in entities {
        let (Some(kind), Some(pos)) = (entity.kind(host), entity.position(host)) else { continue };
        let kind = kind.id(host);
        let id = entity.id();
        let mob = host.mob(entity);
        let nearest = nearest_player(host, level, pos, 24.0);
        match kind.as_str() {
            "twilightforest:quest_ram" => {
                // QuestRamEatWoolGoal: eight coloured wools around the ram.
                if ready(id, "quest_ram", tick, 200) {
                    quest_ram(host, level, pos);
                }
            }
            "twilightforest:troll" => {
                // Troll's aiArrowAttack: hurls a cobblestone at a player.
                if let Some(player) = nearest
                    && ready(id, "troll", tick, 100)
                    && let Some(target) = player.entity().position(host)
                {
                    let [vx, vy, vz] = ballistic(pos, [target[0], target[1] + 1.0, target[2]], 0.9);
                    run_at(host, [pos[0], pos[1] + 2.2, pos[2]], &format!(
                        "summon minecraft:falling_block ~ ~ ~ {{BlockState:{{Name:\"minecraft:cobblestone\"}},Motion:[{vx:.3},{vy:.3},{vz:.3}],Time:1}}"
                    ));
                }
            }
            "twilightforest:kobold" => {
                // SeekBreadGoal: steals bread from a nearby player and runs.
                if let Some(player) = nearest
                    && ready(id, "kobold", tick, 300)
                    && steal_bread(host, player)
                {
                    if let Some(mob) = mob {
                        let _ = mob.set_navigation_speed(host, 1.4);
                    }
                    run_at(host, pos, "playsound minecraft:entity.item.pickup neutral @a ~ ~ ~ 1.0 1.0");
                }
            }
            "twilightforest:wraith" => {
                // Wraith's teleport: blinks near its target and hisses.
                if let Some(player) = nearest
                    && ready(id, "wraith", tick, 160)
                    && let Some(target) = player.entity().position(host)
                {
                    let dest = [target[0] + 2.0, target[1] + 1.0, target[2] - 2.0];
                    let _ = entity.teleport_to(host, dest, None);
                    run_at(host, dest, "playsound minecraft:entity.enderman.teleport hostile @a ~ ~ ~ 1.0 0.8");
                }
            }
            "twilightforest:death_tome" => {
                // DeathTome's curse: flies at the player and inflicts wither.
                if let Some(player) = nearest
                    && ready(id, "death_tome", tick, 240)
                    && let Some(mob) = mob
                    && let Some(target) = player.entity().position(host)
                {
                    let _ = mob.move_to(host, [target[0], target[1] + 1.0, target[2]], 1.1);
                    let line = format!("effect give {} minecraft:wither 8 0", player_name(host, player));
                    let _ = host.commands().run_command(&line);
                }
            }
            "twilightforest:minotaur" => {
                // Minotaur's ChargeAttackGoal: a burst of speed toward the target.
                if let Some(player) = nearest
                    && ready(id, "minotaur", tick, 140)
                    && let Some(mob) = mob
                    && let Some(target) = player.entity().position(host)
                {
                    let _ = mob.move_to(host, target, 1.8);
                    run_at(host, pos, "playsound minecraft:entity.ravager.attack hostile @a ~ ~ ~ 1.0 1.0");
                }
            }
            "twilightforest:yeti" => {
                // Yeti's snowball throw (the Alpha Yeti's is in boss_skills).
                if let Some(player) = nearest
                    && ready(id, "yeti", tick, 120)
                    && let Some(target) = player.entity().position(host)
                {
                    let [vx, vy, vz] = ballistic(pos, [target[0], target[1] + 1.0, target[2]], 1.2);
                    run_at(host, [pos[0], pos[1] + 1.5, pos[2]], &format!(
                        "summon minecraft:snowball ~ ~ ~ {{Motion:[{vx:.3},{vy:.3},{vz:.3}]}}"
                    ));
                }
            }
            "twilightforest:skeleton_druid" => {
                if ready(id, "skeleton_druid", tick, 600) {
                    run_at(host, pos, "summon minecraft:wolf ~2 ~ ~ {Tags:[\"nclrf_tf_summon\"]}");
                }
            }
            "twilightforest:mosquito_swarm" => {
                if let Some(player) = nearest
                    && ready(id, "mosquito_swarm", tick, 120)
                {
                    let line = format!("effect give {} minecraft:hunger 4 0", player_name(host, player));
                    let _ = host.commands().run_command(&line);
                }
            }
            "twilightforest:redcap" | "twilightforest:redcap_sapper" => {
                // RedcapShyGoal: backs away from a player looking at it.
                if let Some(player) = nearest
                    && ready(id, "redcap", tick, 60)
                    && let Some(mob) = mob
                    && let Some(target) = player.entity().position(host)
                {
                    let away = [pos[0] + (pos[0] - target[0]) * 0.5, pos[1], pos[2] + (pos[2] - target[2]) * 0.5];
                    let _ = mob.move_to(host, away, 1.1);
                }
            }
            _ => {}
        }
    }
}

fn ballistic(from: [f64; 3], to: [f64; 3], speed: f64) -> [f64; 3] {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1] - 1.5;
    let dz = to[2] - from[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
    [dx / len * speed, dy / len * speed + 0.15, dz / len * speed]
}

fn player_name(host: &dyn mod_api::Host, player: PlayerRef) -> String {
    player.name(host).unwrap_or_default()
}

/// Takes one bread out of the player's inventory, if any.
fn steal_bread(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let Ok(snap) = host.server_player_inventory(player.uuid(), mod_api::PlayerInventoryKind::Player) else {
        return false;
    };
    for (slot, stack) in snap.slots.iter().enumerate() {
        let Some(stack) = stack.as_ref() else { continue };
        if stack.item().id(host) == "minecraft:bread" {
            let next = match stack.count() {
                n if n > 1 => mod_api::ItemStack::new(stack.item(), n - 1),
                _ => None,
            };
            return player.set_inventory_slot(host, slot as u32, next).is_ok();
        }
    }
    false
}

/// The Quest Ram's eight-colour wool reward (QuestRamEatWoolGoal).
fn quest_ram(host: &mut dyn ServerHost, level: LevelRef, pos: [f64; 3]) {
    let [x, y, z] = [pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32];
    const WOOLS: [&str; 8] = [
        "minecraft:white_wool", "minecraft:orange_wool", "minecraft:magenta_wool", "minecraft:light_blue_wool",
        "minecraft:yellow_wool", "minecraft:lime_wool", "minecraft:pink_wool", "minecraft:gray_wool",
    ];
    let mut found = 0;
    for dx in -1..=1 {
        for dz in -1..=1 {
            if dx == 0 && dz == 0 { continue; }
            let Some(state) = level.block_state(host, [x + dx, y, z + dz]) else { continue };
            let id = state.block().id(host);
            if WOOLS.iter().any(|w| *w == id.as_str()) {
                found += 1;
            }
        }
    }
    if found >= 8 {
        run_at(host, pos, "give @p minecraft:diamond 3");
    }
}
