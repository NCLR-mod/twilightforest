//! Draws the Twilight Forest mobs from their own models and sheets.
//!
//! The mod's models live in Java bytecode, not data (no GeckoLib `.geo.json` in
//! the package), so `gen_cubes.py` decodes every `CubeListBuilder.texOffs(u,
//! v).addBox(x, y, z, w, h, d)` out of the compiled classes and writes
//! `cubes.rs`. Each box is in the mod's units: texels, 16 to a block, y pointing
//! down from a pivot 24 texels above the feet.
//!
//! The sheet offset is the vanilla box UV origin, so the six faces are cut the
//! way `ModelPart.Cube` cuts them: down the right, front, left and back, then the
//! top and bottom caps under them.

use crate::cubes::{Cube, Mob, MOBS};
use mod_api::{
    BlockEntityDrawContext, CubeFace, EntityRenderState, EntityRenderer,
    RegisterEntityRenderersEvent,
};
use std::sync::Arc;

/// The six face offsets of a vanilla box, in texels, from its `(u, v)` corner.
fn box_faces(u: f32, v: f32, w: f32, h: f32, d: f32) -> [[f32; 4]; 6] {
    [
        [u, v + d, u + d, v + d + h],
        [u + d + w, v + d, u + d + w + d, v + d + h],
        [u + d, v + d, u + d + w, v + d + h],
        [u + d + w + d, v + d, u + d + w + d + w, v + d + h],
        [u + d, v, u + d + w, v + d],
        [u + d + w, v, u + d + w + d, v + d],
    ]
}

/// A face of `mob`'s sheet at `uv`, given in texels. `texture` is the sheet a
/// box wears when it differs from the mob's own (the Naga's body segments).
fn face(
    mob: &Mob,
    uv: [f32; 4],
    texture: Option<&'static str>,
) -> Option<CubeFace<'static>> {
    let sx = 16.0 / mob.width;
    let sy = 16.0 / mob.height;
    Some(CubeFace::new(texture.unwrap_or(mob.texture)).with_uv([
        uv[0] * sx,
        uv[1] * sy,
        uv[2] * sx,
        uv[3] * sy,
    ]))
}

struct Body {
    mob: &'static Mob,
}

impl EntityRenderer for Body {
    fn submit(
        &self,
        entity: &EntityRenderState,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Result<(), String> {
        draw.push();
        // The pose starts at the feet, unturned: the model turns itself.
        let rot = entity
            .living
            .as_ref()
            .map_or(entity.yaw, |living| living.body_rot);
        draw.rotate_about([0.0, 1.0, 0.0], -rot, [0.0, 0.0, 0.0]);
        let living = entity.living.as_ref();
        if let Some(living) = living {
            let scale = living.scale * living.age_scale;
            draw.scale([scale, scale, scale]);
            // `LivingEntity.deathTime`: tip the body over the first 20 ticks.
            if living.death_time > 0.0 {
                draw.rotate_about([1.0, 0.0, 0.0], (living.death_time / 20.0 * 90.0).min(90.0), [0.0, 0.0, 0.0]);
            }
            // Dinnerbone / Grumm: stand upside down.
            if living.is_upside_down {
                draw.rotate_about([0.0, 0.0, 1.0], 180.0, [0.0, 1.0, 0.0]);
            }
            // Sleeping: lay the body flat.
            if living.pose == mod_api::Pose::Sleeping {
                draw.rotate_about([1.0, 0.0, 0.0], 90.0, [0.0, 0.0, 0.0]);
            }
        }
        // The model's own scale, which the original's renderer applies too: a
        // ghast's cage is one block and its body is fourteen.
        if self.mob.scale != 1.0 {
            let s = self.mob.scale;
            draw.scale([s, s, s]);
        }
        // Then up, in the model's own texels, so its lowest box stands on the
        // feet: a box is placed from the model's pivot, which is not always
        // its base, and the ghasts hang entirely below theirs.
        if self.mob.lift != 0.0 {
            draw.translate([0.0, self.mob.lift / 16.0, 0.0]);
        }
        // Walk cycle, head turn and breathing from `LivingEntityRenderState`:
        // cubes near the bottom swing like legs, cubes near the top turn with
        // the head, and the whole body breathes gently while idle.
        let walk = living.map_or(0.0, |l| l.walk_animation_pos * 0.6662);
        let speed = living.map_or(0.0, |l| l.walk_animation_speed);
        let head_yaw = living.map_or(0.0, |l| l.y_rot);
        let head_pitch = living.map_or(0.0, |l| l.x_rot);
        let breath = (entity.age * 0.08).sin() * 0.015;
        if breath.abs() > 0.001 {
            draw.translate([0.0, breath, 0.0]);
        }
        for cube in self.mob.cubes {
            // y grows downward from the pivot 24 texels above the feet.
            let top = cube.y;
            let bottom = cube.y + cube.h;
            let leg = speed > 0.01 && bottom > 17.0;
            let head = top < 9.0 && (head_yaw.abs() > 0.5 || head_pitch.abs() > 0.5);
            if leg || head {
                draw.push();
                let pivot = [
                    ((cube.x + cube.w * 0.5) / 16.0) as f32,
                    ((24.0 - cube.y - cube.h * 0.5) / 16.0) as f32,
                    ((cube.z + cube.d * 0.5) / 16.0) as f32,
                ];
                if leg {
                    let swing = walk.sin() * speed * 28.0;
                    draw.rotate_about([1.0, 0.0, 0.0], swing, pivot);
                }
                if head {
                    draw.rotate_about([0.0, 1.0, 0.0], head_yaw, pivot);
                    draw.rotate_about([1.0, 0.0, 0.0], head_pitch, pivot);
                }
                draw_cube(draw, self.mob, cube);
                draw.pop();
            } else {
                draw_cube(draw, self.mob, cube);
            }
        }

        draw.pop();
        Ok(())
    }
}

/// One box, converted from the mod's texel space to blocks above the feet.
fn draw_cube(draw: &mut dyn BlockEntityDrawContext, mob: &Mob, cube: &Cube) {
    let x0 = cube.x / 16.0;
    let x1 = (cube.x + cube.w) / 16.0;
    let z0 = cube.z / 16.0;
    let z1 = (cube.z + cube.d) / 16.0;
    // The model's y grows downward from a pivot 24 texels up, so a box's top is
    // `24 - y` and its bottom `24 - y - h`.
    let y1 = (24.0 - cube.y) / 16.0;
    let y0 = (24.0 - (cube.y + cube.h)) / 16.0;

    let faces = box_faces(cube.u, cube.v, cube.w, cube.h, cube.d);
    let quads = [
        face(mob, faces[0], cube.texture),
        face(mob, faces[1], cube.texture),
        face(mob, faces[2], cube.texture),
        face(mob, faces[3], cube.texture),
        face(mob, faces[4], cube.texture),
        face(mob, faces[5], cube.texture),
    ];
    draw.cube([x0, y0, z0], [x1, y1, z1], quads, mob.tint);
}

/// Registers one renderer per decoded model.
pub fn register_renderers(event: &mut RegisterEntityRenderersEvent<'_>) {
    for mob in MOBS {
        event.renderers.register(
            format!("twilightforest:{}", mob.name),
            Arc::new(Body { mob }),
        );
    }
}
