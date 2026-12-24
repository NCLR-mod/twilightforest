//! The sizes the Twilight Forest bosses really have.
//!
//! Every one of these types copies `minecraft:zombie` as its template, and a
//! template's size is the start of the attribute copy, not something the
//! content file can override: `EntityType` there takes no `width`/`height`.
//! So a hydra stands in a zombie's 0.6 x 1.95 box while its model is sixteen
//! blocks wide, and the player fights empty air around it.
//!
//! `entity_size` is the surface that fixes that: the server asks it for each
//! mob when the mob's pose or vanilla size changes, and an answer becomes the
//! mob's box and eyes. The numbers are the original's own, read from
//! `EntityType.Builder.sized(w, h)` in its registration bytecode.
//!
//! The eye height is set too: a changed width or height leaves it where the
//! template's was, which would put a fourteen-block ghast's eyes at a zombie's
//! 1.74.

use mod_api::{EntitySizeEvent, Host};

/// A boss's real box: width, height and eye height, in blocks.
///
/// The height is the entity's own; the eye height is the same fraction of it
/// the original's entity class keeps (vanilla's `EntityDimensions` default is
/// 0.85 of the height, which is what TF uses for all of these).
const SIZES: &[(&str, [f32; 3])] = &[
    ("twilightforest:naga", [2.0, 3.0, 2.55]),
    ("twilightforest:hydra", [16.0, 12.0, 10.2]),
    ("twilightforest:lich", [0.8, 2.5, 2.125]),
    ("twilightforest:ur_ghast", [14.0, 18.0, 15.3]),
    ("twilightforest:snow_queen", [0.7, 2.5, 2.125]),
    ("twilightforest:minoshroom", [1.49, 2.5, 2.125]),
    ("twilightforest:alpha_yeti", [3.8, 5.0, 4.25]),
    ("twilightforest:yeti", [1.4, 2.4, 2.04]),
];

/// The box `kind` has, or none for a type that keeps its template's.
fn size_of(kind: &str) -> Option<[f32; 3]> {
    SIZES
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, size)| *size)
}

/// Gives a boss its real box when the server asks.
///
/// The answer is only written when the type is ours and its vanilla box is not
/// already what we want: an unchanged answer is dropped by the engine, and
/// writing one anyway would keep the mob's box pinned against a later
/// `minecraft:scale` change.
pub(crate) fn on_entity_size(host: &dyn Host, event: &mut EntitySizeEvent<'_>) {
    let Some(kind) = event.entity.kind(host) else {
        return;
    };
    let Some(size) = size_of(&kind.id(host)) else {
        return;
    };
    if *event.size == size {
        return;
    }
    *event.size = size;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_boss_has_the_box_the_original_registers() {
        // The numbers as `TFEntities` passes them to `sized(w, h)`.
        assert_eq!(size_of("twilightforest:naga"), Some([2.0, 3.0, 2.55]));
        assert_eq!(size_of("twilightforest:hydra"), Some([16.0, 12.0, 10.2]));
        assert_eq!(size_of("twilightforest:lich"), Some([0.8, 2.5, 2.125]));
        assert_eq!(size_of("twilightforest:ur_ghast"), Some([14.0, 18.0, 15.3]));
        assert_eq!(
            size_of("twilightforest:snow_queen"),
            Some([0.7, 2.5, 2.125])
        );
        assert_eq!(
            size_of("twilightforest:minoshroom"),
            Some([1.49, 2.5, 2.125])
        );
        assert_eq!(
            size_of("twilightforest:alpha_yeti"),
            Some([3.8, 5.0, 4.25])
        );
        assert_eq!(size_of("twilightforest:yeti"), Some([1.4, 2.4, 2.04]));
    }

    #[test]
    fn ordinary_mobs_keep_their_own_box() {
        assert_eq!(size_of("minecraft:zombie"), None);
        assert_eq!(size_of("twilightforest:boar"), None);
        assert_eq!(size_of("twilightforest:lich_minion"), None);
    }

    #[test]
    fn every_size_is_finite_positive_and_within_the_engines_bound() {
        // The engine drops an answer that is not finite, negative, or above 32.
        for (kind, size) in SIZES {
            for value in size {
                assert!(value.is_finite() && *value > 0.0 && *value <= 32.0, "{kind}");
            }
            // Eyes are inside the box: above the feet, below the crown.
            assert!(size[2] > 0.0 && size[2] < size[1], "{kind}");
        }
    }
}
