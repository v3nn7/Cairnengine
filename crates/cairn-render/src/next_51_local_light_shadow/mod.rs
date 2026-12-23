//! Local light shadow maps for the four forward camera slots.
//! See README.md for bindings, invalidation and the per-view recording contract.

mod gpu;
mod plan;

pub use gpu::{LocalShadows, layout_entries};
pub use plan::{Budget, Filter, Light, Report, Shape, atlas_config};

pub const RECEIVER_WGSL: &str = include_str!("receive.wgsl");
pub const CASTER_WGSL: &str = include_str!("caster.wgsl");

/// Fallback for renderers without per-face caster epochs. Hash the actual
/// opaque submissions, including movable instances and replacement buffers.
/// Advance content_epoch for in-place vertex/index edits (including animation).
pub fn caster_revision(
    instances: &[crate::mesh::InstanceRaw],
    draws: impl IntoIterator<Item = impl std::hash::Hash>,
    content_epoch: u64,
) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let mut state = DefaultHasher::new();
    content_epoch.hash(&mut state);
    instances.len().hash(&mut state);
    for instance in instances {
        state.write(bytemuck::bytes_of(&instance.model));
    }
    for draw in draws {
        draw.hash(&mut state);
    }
    state.finish()
}

/// Matches CameraUniform packing, including zero-intensity slots. The caller
/// can override defaults by entity ID without changing the order of this list.
/// Advance caster_revision on geometry changes, including removal or reload.
pub fn scene_lights(scene: &cairn_scene::Scene, caster_revision: u64) -> Vec<Light> {
    use cairn_scene::LightKind;
    use glam::Vec3;

    scene
        .entities
        .iter()
        .filter_map(|entity| {
            let light = entity.light.as_ref()?;
            if light.kind == LightKind::Directional || !scene.is_effectively_visible(entity.id) {
                return None;
            }
            let shape = match light.kind {
                LightKind::Spot => Shape::Spot {
                    direction: scene.world_matrix(entity.id).transform_vector3(Vec3::NEG_Z),
                    inner_radians: 25.0_f32.to_radians(),
                    outer_radians: 35.0_f32.to_radians(),
                },
                _ => Shape::Point,
            };
            let mut request = Light::new(
                entity.id,
                scene.world_position(entity.id),
                light.range.max(0.1),
                shape,
            );
            request.priority = light.intensity.max(0.0);
            if request.priority == 0.0 {
                request.resolution = 0;
            }
            request.caster_revisions = [caster_revision; 6];
            Some(request)
        })
        .take(plan::SLOTS)
        .collect()
}

#[cfg(test)]
mod gpu_test;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_and_mesh_edits_invalidate_even_when_material_edits_do_not() {
        let mut instance = crate::mesh::InstanceRaw {
            model: glam::Mat4::IDENTITY.to_cols_array_2d(),
            color: [1.0; 4],
            pbr: [0.0; 4],
        };
        let before = caster_revision(&[instance], [17_u64], 0);
        instance.color[0] = 0.25;
        assert_eq!(before, caster_revision(&[instance], [17_u64], 0));
        assert_ne!(before, caster_revision(&[instance], [18_u64], 0));
        assert_ne!(before, caster_revision(&[instance], [17_u64], 1));
        instance.model[3][0] = 1.0;
        assert_ne!(before, caster_revision(&[instance], [17_u64], 0));
    }

    #[test]
    fn shaders_parse_with_the_existing_forward_shader() {
        let forward = format!("{}\n{RECEIVER_WGSL}", include_str!("../shader.wgsl"));
        crate::validate_wgsl_source(&forward, "forward + local shadows").unwrap();
        crate::validate_wgsl_source(CASTER_WGSL, "local shadow depth").unwrap();
    }
}
