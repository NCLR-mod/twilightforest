// Generated from data/twilightforest/horizon/entity_type and the Java registerGoals tables.
// Ids are without the twilightforest: namespace and sorted for binary_search.

pub const ALL: &[&str] = &[
    "adherent", "alpha_yeti", "armored_giant", "bighorn_sheep", "block_and_chain_goblin", "boar", "carminite_broodling", "carminite_ghastguard", "carminite_ghastling", "carminite_golem",
    "death_tome", "deer", "dwarf_rabbit", "fire_beetle", "giant_miner", "hedge_spider", "helmet_crab", "hostile_wolf", "hydra", "ice_crystal",
    "king_spider", "knight_phantom", "kobold", "lich", "lich_minion", "lower_goblin_knight", "maze_slime", "minoshroom", "minotaur", "mist_wolf",
    "mosquito_swarm", "naga", "naga_segment", "penguin", "pinch_beetle", "quest_ram", "raven", "redcap", "redcap_sapper", "rising_zombie",
    "skeleton_druid", "slime_beetle", "snow_guardian", "snow_queen", "squirrel", "stable_ice_core", "swarm_spider", "tiny_bird", "towerwood_borer", "troll",
    "unstable_ice_core", "upper_goblin_knight", "ur_ghast", "winter_wolf", "wraith", "yeti",
];

pub const HOSTILE: &[&str] = &[
    "adherent", "armored_giant", "block_and_chain_goblin", "carminite_broodling", "carminite_ghastguard", "carminite_ghastling", "carminite_golem", "death_tome", "fire_beetle", "giant_miner",
    "hedge_spider", "helmet_crab", "hostile_wolf", "ice_crystal", "king_spider", "kobold", "lower_goblin_knight", "maze_slime", "minotaur", "mist_wolf",
    "mosquito_swarm", "pinch_beetle", "redcap", "redcap_sapper", "rising_zombie", "skeleton_druid", "slime_beetle", "snow_guardian", "stable_ice_core", "swarm_spider",
    "towerwood_borer", "troll", "unstable_ice_core", "upper_goblin_knight", "winter_wolf", "wraith",
];

pub const ANIMAL: &[&str] = &[
    "bighorn_sheep", "boar", "deer", "dwarf_rabbit", "penguin", "quest_ram", "raven", "squirrel", "tiny_bird",
];

pub const NPC: &[&str] = &[];

/// Bosses and multi-part bodies keep their dedicated scripts in boss.rs / naga_segments_tick.
pub const EXCLUDED: &[&str] = &[
    "alpha_yeti", "hydra", "knight_phantom", "lich", "lich_minion", "minoshroom", "naga", "naga_segment", "snow_queen", "ur_ghast", "yeti",
];
