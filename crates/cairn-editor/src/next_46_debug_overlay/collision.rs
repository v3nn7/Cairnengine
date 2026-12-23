use super::{Category, DebugOverlay};
use cairn_components::comp_trigger::{TriggerShape, TriggerVolumeComponent};
use cairn_dynamics::physics_runtime::ContactManifold;
use cairn_render::debug_draw::{DEFAULT_SPHERE_SEGMENTS as SIDES, DebugDrawBatch};
use cairn_scene::Scene;
use glam::{Mat4, Quat, Vec3, Vec4};

impl DebugOverlay {
    /// Explicit physics boxes (including those without a visible mesh) and active
    /// gameplay triggers. One entity can have both components.
    pub fn colliders(&mut self, scene: &Scene) {
        let solids = self.layers.enabled(Category::Collider);
        let triggers = self.layers.enabled(Category::Trigger);
        if !solids && !triggers {
            return;
        }
        for entity in &scene.entities {
            let collider = entity
                .box_collider
                .as_ref()
                .filter(|c| if c.is_trigger { triggers } else { solids });
            let trigger = entity
                .trigger
                .as_ref()
                .filter(|t| triggers && t.enabled && !t.is_spent());
            if collider.is_none() && trigger.is_none() {
                continue;
            }
            if !self.room(12) {
                break;
            }

            let world = if entity.parent_id.is_none() {
                entity.model_matrix()
            } else {
                scene.world_matrix(entity.id)
            };
            if let Some(c) = collider {
                let kind = if c.is_trigger {
                    Category::Trigger
                } else {
                    Category::Collider
                };
                self.emit(kind, 12, |batch, color| {
                    box_edges(batch, world, c.center, c.size.abs() * 0.5, color)
                });
            }
            if let Some(volume) = trigger {
                self.trigger(world, volume);
            }
        }
    }

    fn trigger(&mut self, world: Mat4, volume: &TriggerVolumeComponent) {
        let lines = match volume.shape {
            TriggerShape::Box { .. } => 12,
            TriggerShape::Sphere { .. }
            | TriggerShape::Capsule {
                half_height: 0.0, ..
            } => 3 * SIDES,
            TriggerShape::Capsule { .. } => 4 * SIDES + 4,
        };
        self.emit(Category::Trigger, lines, |batch, color| {
            // PlaySession supplies only position and rotation to TriggerVolumeComponent.
            // Reject singular transforms before asking glam to decompose them.
            let det = world.determinant();
            if !world.is_finite() || !det.is_finite() || det == 0.0 {
                return false;
            }
            let (_, rotation, position) = world.to_scale_rotation_translation();
            let rotation = rotation.normalize();
            if !rotation.is_finite() {
                return false;
            }
            let center = volume.world_center(position, rotation);
            match volume.shape {
                TriggerShape::Box { half_extents } => box_edges(
                    batch,
                    Mat4::from_rotation_translation(rotation, center),
                    Vec3::ZERO,
                    half_extents,
                    color,
                ),
                TriggerShape::Sphere { radius }
                | TriggerShape::Capsule {
                    radius,
                    half_height: 0.0,
                } => batch.sphere(center, radius, SIDES, color),
                TriggerShape::Capsule {
                    radius,
                    half_height,
                } => capsule(batch, center, rotation, radius, half_height, color),
            }
        });
    }

    /// Optional PhysicsRuntime input. PhysicsWorld does not expose manifolds.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Contact overlay awaits live physics manifold input"
        )
    )]
    pub fn contacts(&mut self, contacts: &[ContactManifold], arrow_length: f32) {
        if !self.layers.enabled(Category::Contact) {
            return;
        }
        for contact in contacts {
            if !self.room(5) {
                break;
            }
            self.emit(Category::Contact, 5, |batch, color| {
                let Some(direction) = contact.normal.try_normalize() else {
                    return false;
                };
                if !arrow_length.is_finite() || arrow_length <= 0.0 {
                    return false;
                }
                let start = contact.contact_point;
                batch.arrow(
                    start,
                    start + direction * arrow_length,
                    arrow_length * 0.25,
                    color,
                )
            });
        }
    }
}

fn box_edges(
    batch: &mut DebugDrawBatch,
    world: Mat4,
    center: Vec3,
    half: Vec3,
    color: Vec4,
) -> bool {
    if !half.is_finite() || half.min_element() <= 0.0 || !world.is_finite() {
        return false;
    }
    // Same affine half-edges as dynamics::physics::SceneBox. Keep shear and reflections.
    let c = world.transform_point3(center);
    let x = world.x_axis.truncate() * half.x;
    let y = world.y_axis.truncate() * half.y;
    let z = world.z_axis.truncate() * half.z;
    let corners = [
        c - x - y - z,
        c + x - y - z,
        c + x + y - z,
        c - x + y - z,
        c - x - y + z,
        c + x - y + z,
        c + x + y + z,
        c - x + y + z,
    ];
    batch.frustum_corners(&corners, color)
}

// Two closed rings, two perpendicular half-circles at each end, four generators.
fn capsule(
    batch: &mut DebugDrawBatch,
    center: Vec3,
    rotation: Quat,
    radius: f32,
    half_height: f32,
    color: Vec4,
) -> bool {
    if !radius.is_finite() || radius <= 0.0 || !half_height.is_finite() || half_height < 0.0 {
        return false;
    }
    let axis = rotation * Vec3::Y;
    let x = rotation * Vec3::X * radius;
    let z = rotation * Vec3::Z * radius;
    let step = std::f32::consts::TAU / SIDES as f32;
    let ends = [center - axis * half_height, center + axis * half_height];
    for (end, outward) in [(ends[0], -axis * radius), (ends[1], axis * radius)] {
        let ring: [Vec3; SIDES] = std::array::from_fn(|i| {
            let (s, c) = (i as f32 * step).sin_cos();
            end + c * x + s * z
        });
        if !batch.polyline(&ring, true, color) {
            return false;
        }
        for side in [x, z] {
            let arc: [Vec3; SIDES / 2 + 1] = std::array::from_fn(|i| {
                let (s, c) = (i as f32 * step).sin_cos();
                end + c * side + s * outward
            });
            if !batch.polyline(&arc, false, color) {
                return false;
            }
        }
    }
    [x, -x, z, -z]
        .into_iter()
        .all(|offset| batch.line(ends[0] + offset, ends[1] + offset, color))
}
