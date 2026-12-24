//! Boss AI for the Twilight Forest bosses.
//!
//! A boss here is not a new AI: it is the vanilla goal set a mod adds to the
//! mob's two selectors through `MobRef::add_goal` / `add_target_goal`, which
//! take a [`GoalSpec`] naming one of the goal kinds the engine itself runs.
//! That surface is open to wasm mods (unlike `entity_part` and its
//! `register_goals`, which are native-only), so each boss's fight is the same
//! goals vanilla would register, with the boss's own speeds and ranges.
//!
//! Goals go in at `entity_join_level`, not at construction: a mob's own tick
//! holds its copy of the goal selectors out, so nothing resolves there. The
//! hook fires for a mob from a loaded chunk too, which is what makes a boss
//! that was already in the world get its goals on the first load. Goals are
//! not saved (as in vanilla), so every join re-adds them.
//!
//! A boss keeps its species' own goals as well: these are added beside them,
//! at the priorities below, so an ordinary zombie body still walks, floats and
//! looks around while the boss goals drive the fight.

mod bars;
mod hydra;
mod knight_phantom;
mod lich;
mod minoshroom;
mod naga;
mod sizes;
mod snow_queen;
mod ur_ghast;
mod yeti;

pub(crate) use sizes::on_entity_size;

use mod_api::{MobRef, ServerHost};

thread_local! {
    /// Every boss this module has seen join: its id and its type. The tick
    /// sweep walks this instead of the level's entity list.
    static SEEN: std::cell::RefCell<Vec<(u32, String)>> = std::cell::RefCell::new(Vec::new());
}

/// Records a boss that just joined, so the tick sweep finds it.
pub(crate) fn remember(id: u32, kind: &str) {
    SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        if let Some(entry) = seen.iter_mut().find(|(seen_id, _)| *seen_id == id) {
            entry.1.clear();
            entry.1.push_str(kind);
            return;
        }
        seen.push((id, kind.to_owned()));
    });
}

/// Every boss this module has seen join, as `(id, kind)`.
fn registered() -> Vec<(u32, String)> {
    SEEN.with(|seen| seen.borrow().clone())
}

/// Drops a boss that is gone, so its id cannot be reused with a stale bar.
fn forget(boss: u32) {
    SEEN.with(|seen| seen.borrow_mut().retain(|(id, _)| *id != boss));
}

/// The boss of a type id, or none for an ordinary mob.
///
/// One table for every id this module drives; the per-boss modules hold the
/// goal sets.
pub(crate) fn boss_of(kind: &str) -> Option<Boss> {
    match kind {
        "twilightforest:naga" => Some(Boss::Naga),
        "twilightforest:hydra" => Some(Boss::Hydra),
        "twilightforest:lich" => Some(Boss::Lich),
        "twilightforest:ur_ghast" => Some(Boss::UrGhast),
        "twilightforest:snow_queen" => Some(Boss::SnowQueen),
        "twilightforest:minoshroom" => Some(Boss::Minoshroom),
        "twilightforest:alpha_yeti" => Some(Boss::AlphaYeti),
        "twilightforest:yeti" => Some(Boss::Yeti),
        "twilightforest:lich_minion" => Some(Boss::LichMinion),
        "twilightforest:knight_phantom" => Some(Boss::KnightPhantom),
        _ => None,
    }
}

/// The bosses this module gives goals to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Boss {
    Naga,
    Hydra,
    Lich,
    UrGhast,
    SnowQueen,
    Minoshroom,
    AlphaYeti,
    Yeti,
    LichMinion,
    KnightPhantom,
}

/// Where a goal does not say what it needs: the priority vanilla gives it.
pub(crate) const PRIORITY_ATTACK: i32 = 2;
pub(crate) const PRIORITY_LEAP: i32 = 3;
pub(crate) const PRIORITY_FLOAT: i32 = 0;
pub(crate) const PRIORITY_LOOK: i32 = 8;
pub(crate) const PRIORITY_STROLL: i32 = 7;

/// Adds the goals of `kind` to the mob that just joined.
///
/// Every add is best-effort: a goal the mob's own class does not hold (a
/// `PathfinderMob` goal for a flying body, say) is refused by the engine and
/// leaves the rest of the set intact, so a boss keeps what it can take rather
/// than losing its whole fight to one refusal.
pub(crate) fn install(host: &mut dyn mod_api::ServerHost, mob: MobRef, kind: &str) {
    let Some(boss) = boss_of(kind) else {
        return;
    };
    let _ = match boss {
        Boss::Naga => naga::goals(host, mob),
        Boss::Hydra => hydra::goals(host, mob),
        Boss::Lich => lich::goals(host, mob),
        Boss::UrGhast => ur_ghast::goals(host, mob),
        Boss::SnowQueen => snow_queen::goals(host, mob),
        Boss::Minoshroom => minoshroom::goals(host, mob),
        Boss::AlphaYeti => yeti::goals(host, mob, true),
        Boss::Yeti => yeti::goals(host, mob, false),
        Boss::LichMinion => yeti::goals(host, mob, false),
        Boss::KnightPhantom => knight_phantom::goals(host, mob),
    };
}

/// Gives a joining boss its goals.
///
/// The event carries the entity's id and type; the handle is made from the id
/// because the entity is already in the level's lists when the hook runs.
pub(crate) fn on_join(
    host: &mut dyn mod_api::ServerHost,
    event: &mut mod_api::EntityJoinLevelEvent<'_>,
) -> mod_api::Flow {
    if boss_of(&event.kind).is_none() {
        return mod_api::Flow::Continue;
    }
    let Some(handle) = host.entity(event.entity) else {
        return mod_api::Flow::Continue;
    };
    // `mob` answers a handle only for a Mob; another kind with a boss id is
    // not something this mod should touch.
    let Some(mob) = host.mob(handle) else {
        return mod_api::Flow::Continue;
    };
    install(host, mob, &event.kind);
    // Remember it so `on_server_tick` can find it without sweeping the level,
    // and give it the bar its fight is shown with.
    remember(event.entity, &event.kind);
    bars::attach(host, event.entity, &event.kind);
    mod_api::Flow::Continue
}

/// Runs the boss skills for one server tick.
///
/// Goals cover the walking and the biting; this covers what a goal's
/// parameters cannot say — a summon on a timer, a thrown shot.
///
/// It walks the bosses this module has seen join rather than the level's
/// entity list: a level holds thousands of entities and only a handful are
/// ours, and an id that no longer answers is a boss that died or unloaded, so
/// the sweep forgets it in the same pass. The quarry comes from the boss's own
/// target selector, which `NearestTarget` has already filled, so no player
/// list is read either.
pub(crate) fn on_server_tick(host: &mut dyn ServerHost) {
    // Copy the registered ids out before calling the host: the table is a
    // `RefCell` and the calls below take `&mut dyn ServerHost`.
    let registered = registered();

    for (id, _kind) in registered {
        let Some(entity) = host.entity(id) else {
            // Gone: drop the bar and the remembered id together.
            bars::forget(host, id);
            forget(id);
            continue;
        };
        bars::update(host, entity, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_boss_id_is_recognised() {
        assert_eq!(boss_of("twilightforest:naga"), Some(Boss::Naga));
        assert_eq!(boss_of("twilightforest:hydra"), Some(Boss::Hydra));
        assert_eq!(boss_of("twilightforest:lich"), Some(Boss::Lich));
        assert_eq!(boss_of("twilightforest:ur_ghast"), Some(Boss::UrGhast));
        assert_eq!(boss_of("twilightforest:snow_queen"), Some(Boss::SnowQueen));
        assert_eq!(boss_of("twilightforest:minoshroom"), Some(Boss::Minoshroom));
        assert_eq!(boss_of("twilightforest:alpha_yeti"), Some(Boss::AlphaYeti));
        assert_eq!(boss_of("twilightforest:yeti"), Some(Boss::Yeti));
        assert_eq!(boss_of("twilightforest:lich_minion"), Some(Boss::LichMinion));
    }

    #[test]
    fn ordinary_mobs_are_not_bosses() {
        assert_eq!(boss_of("minecraft:zombie"), None);
        assert_eq!(boss_of("twilightforest:boar"), None);
        assert_eq!(boss_of("twilightforest:deer"), None);
        assert_eq!(boss_of(""), None);
    }
}
