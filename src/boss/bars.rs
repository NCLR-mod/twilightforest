//! One boss bar per boss that is in the world.
//!
//! Vanilla's dragon and wither each carry a bar the engine makes for them; a
//! mod's own mobs get none, so this module keeps them: a `BossBarRef` named
//! after the boss's type, made when a boss joins and hidden when it dies or
//! unloads. The name is the type id, so a bar left over from an earlier fight
//! is picked up again rather than piling a second one on top.
//!
//! The bar is per type, not per entity: two nagas share one bar, and it reads
//! the health of whichever joined last. That matches the original, which has
//! one boss bar per boss type in a structure, not per spawn.

use std::cell::RefCell;
use std::collections::HashMap;

use mod_api::{BossBarRef, BossBarColor, BossBarOverlay, EntityRef, ServerHost, Text};

thread_local! {
    // The bar each live boss entity drives, by entity id.
    static BARS: RefCell<HashMap<u32, BossBarRef>> = RefCell::new(HashMap::new());
}
/// The bar a boss type gets: its id, the display name, and how the bar looks.
///
/// The colours follow the original's: a purple boss for the Naga's fight, red
/// for the ones that burn, blue for ice. Only the colour and overlay are ours
/// to pick — vanilla draws the rest.
fn look(kind: &str) -> Option<(&'static str, BossBarColor, BossBarOverlay)> {
    Some(match kind {
        "twilightforest:naga" => ("Naga", BossBarColor::Purple, BossBarOverlay::Progress),
        "twilightforest:hydra" => ("Hydra", BossBarColor::Red, BossBarOverlay::Notched10),
        "twilightforest:lich" => ("Twilight Lich", BossBarColor::Blue, BossBarOverlay::Progress),
        "twilightforest:ur_ghast" => ("Ur-Ghast", BossBarColor::Red, BossBarOverlay::Progress),
        "twilightforest:snow_queen" => (
            "Snow Queen",
            BossBarColor::Blue,
            BossBarOverlay::Notched10,
        ),
        "twilightforest:minoshroom" => {
            ("Minoshroom", BossBarColor::Red, BossBarOverlay::Notched10)
        }
        "twilightforest:alpha_yeti" => ("Alpha Yeti", BossBarColor::White, BossBarOverlay::Progress),
        "twilightforest:knight_phantom" => (
            "Knight Phantom",
            BossBarColor::Blue,
            BossBarOverlay::Notched10,
        ),
        _ => return None,
    })
}

/// Makes the bar for a boss that just joined, or takes over the one its type
/// already has.
pub(crate) fn attach(host: &mut dyn ServerHost, id: u32, kind: &str) {
    if !crate::tf_commands::config().boss_bars { return; }
    let Some((name, color, overlay)) = look(kind) else {
        return;
    };
    let bar = host.boss_bar(kind).or_else(|| {
        host.create_boss_bar(kind, Text::literal(name))
            .ok()
            .flatten()
    });
    let Some(bar) = bar else {
        return;
    };
    bar.set_color(host, color);
    bar.set_overlay(host, overlay);
    bar.set_visible(host, true);
    BARS.with(|bars| {
        bars.borrow_mut().insert(id, bar);
    });
}

/// Follows one boss's health, and hides its bar once the boss is gone.
///
/// Called from the tick sweep for every boss this module still knows about, so
/// a bar never outlives the fight it belongs to.
pub(crate) fn update(host: &mut dyn ServerHost, entity: EntityRef, id: u32) {
    let Some(bar) = BARS.with(|bars| bars.borrow().get(&id).copied()) else {
        return;
    };
    let Some(mob) = host.mob(entity) else {
        // Not a Mob any more, or gone: `forget` hides the bar.
        return;
    };
    let living = mob.living();
    let Some(max) = living.max_health(host).filter(|max| *max > 0.0) else {
        return;
    };
    bar.set_max(host, max.ceil() as i32);
    // Read the health first: `set_value` takes `&mut host`, so an inline
    // `health(host)` in the same call would borrow it both ways.
    let value = living.health(host).unwrap_or(0.0).max(0.0).ceil() as i32;
    bar.set_value(host, value);
}

/// Hides a dead boss's bar and drops it from the table.
pub(crate) fn forget(host: &mut dyn ServerHost, id: u32) {
    let bar = BARS.with(|bars| bars.borrow_mut().remove(&id));
    if let Some(bar) = bar {
        bar.set_visible(host, false);
    }
}

#[cfg(test)]
mod tests {
    use super::super::boss_of;
    #[allow(unused_imports)]
    use super::*;

    /// Whether this module draws a bar for `kind` at all.
    fn has_bar(kind: &str) -> bool {
        boss_of(kind).is_some() && look(kind).is_some()
    }

    #[test]
    fn the_bosses_a_player_fights_have_a_bar() {
        for kind in [
            "twilightforest:naga",
            "twilightforest:hydra",
            "twilightforest:lich",
            "twilightforest:ur_ghast",
            "twilightforest:snow_queen",
            "twilightforest:minoshroom",
            "twilightforest:alpha_yeti",
        ] {
            assert!(has_bar(kind), "{kind} should have a bar");
        }
    }

    #[test]
    fn minions_and_ordinary_mobs_do_not() {
        // A lich minion is a mob this module drives goals for, but it is not a
        // fight a player wins: no bar.
        assert!(!has_bar("twilightforest:lich_minion"));
        assert!(!has_bar("twilightforest:yeti"));
        assert!(!has_bar("minecraft:zombie"));
    }
}
