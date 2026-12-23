//! Scene-view axis constraints. Keep one Drag from mouse-down to release.
//! See INTEGRATION.md for the editor's single-snapshot undo contract.

mod drag;
pub mod guide;

use cairn_scene::{Entity, Scene};
use glam::{DMat3, DQuat, DVec3, EulerRot, Mat4, Vec3};

pub use drag::Drag;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    MoveWorld,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Local translation mode awaits editor axis-space control"
        )
    )]
    MoveLocal,
    RotateLocal,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "World rotation mode awaits editor axis-space control"
        )
    )]
    RotateWorld,
    ScaleLocal,
}

/// Independent steps. A nonpositive or nonfinite step disables that constraint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    pub move_snap: f32,
    pub rotate_snap_deg: f32,
    pub scale_snap: f32,
}

impl Snap {
    pub const OFF: Self = Self {
        move_snap: 0.0,
        rotate_snap_deg: 0.0,
        scale_snap: 0.0,
    };
}

impl Default for Snap {
    fn default() -> Self {
        Self {
            move_snap: 0.25,
            rotate_snap_deg: 15.0,
            scale_snap: 0.1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    position: Vec3,
    rotation_deg: Vec3,
    scale: Vec3,
}

impl Pose {
    fn read(entity: &Entity) -> Self {
        Self {
            position: entity.position,
            rotation_deg: entity.rotation_deg,
            scale: entity.scale,
        }
    }

    fn finite(self) -> bool {
        self.position.is_finite() && self.rotation_deg.is_finite() && self.scale.is_finite()
    }

    fn rotation(self) -> DQuat {
        let r = self.rotation_deg.as_dvec3();
        DQuat::from_euler(
            EulerRot::YXZ,
            r.y.to_radians(),
            r.x.to_radians(),
            r.z.to_radians(),
        )
    }
}

/// The entity was removed, reparented or edited by another operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conflict;

#[derive(Clone, Copy, Debug)]
struct Target {
    id: u64,
    parent: Option<u64>,
    parent_world: Mat4,
}

impl Target {
    fn parent_matches(&self, scene: &Scene) -> bool {
        self.parent.is_none_or(|id| {
            scene.entities.iter().any(|e| e.id == id) && scene.world_matrix(id) == self.parent_world
        })
    }

    // Only replace the exact preview or edit recorded for this ID and parent.
    fn replace(&self, scene: &mut Scene, expected: Pose, next: Pose) -> Result<(), Conflict> {
        let e = scene
            .entities
            .iter_mut()
            .find(|e| e.id == self.id)
            .ok_or(Conflict)?;
        if e.parent_id != self.parent || Pose::read(e) != expected {
            return Err(Conflict);
        }
        e.position = next.position;
        e.rotation_deg = next.rotation_deg;
        e.scale = next.scale;
        Ok(())
    }
}

/// One local TRS change. No scene clone and no separate history stack.
#[derive(Debug)]
#[must_use = "finish restores the original pose. Record the snapshot and apply this edit"]
pub struct Edit {
    target: Target,
    before: Pose,
    after: Pose,
}

impl Edit {
    pub fn apply(&self, scene: &mut Scene) -> Result<(), Conflict> {
        if !self.target.parent_matches(scene) {
            return Err(Conflict);
        }
        self.target.replace(scene, self.before, self.after)
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Edit reversal API is covered by tests pending undo host integration"
        )
    )]
    pub fn revert(&self, scene: &mut Scene) -> Result<(), Conflict> {
        if !self.target.parent_matches(scene) {
            return Err(Conflict);
        }
        self.target.replace(scene, self.after, self.before)
    }
}

/// World-space geometry for the existing projection, picking and draw-list code.
/// A ring point is pivot + u * cos(theta) + v * sin(theta).
#[derive(Clone, Copy, Debug)]
pub enum Geometry {
    Axis { direction: Vec3, length: f32 },
    Ring { u: Vec3, v: Vec3 },
}

/// The interaction frame is frozen on press, independent of subsequent preview poses.
#[derive(Clone, Copy, Debug)]
pub struct Gizmo {
    target: Target,
    before: Pose,
    mode: Mode,
    pivot: DVec3,
    linear: DMat3,
    inverse: DMat3,
    rotation: DQuat,
    length: f64,
}

const AXES: [DVec3; 3] = [DVec3::X, DVec3::Y, DVec3::Z];

impl Gizmo {
    pub fn new(scene: &Scene, id: u64, mode: Mode, axis_length: f32) -> Option<Self> {
        let entity = scene.entities.iter().find(|e| e.id == id)?;
        let before = Pose::read(entity);
        if !before.finite()
            || !axis_length.is_finite()
            || axis_length <= 0.0
            || !scene.is_effectively_visible(id)
        {
            return None;
        }
        let parent = entity.parent_id;
        let parent_world = parent.map_or(Mat4::IDENTITY, |id| scene.world_matrix(id));
        let matrix = parent_world.as_dmat4();
        let linear = DMat3::from_mat4(matrix);
        // Reject singular/ill-conditioned frames before calling glam's inverse.
        let max_axis = AXES
            .map(|a| (linear * a).length())
            .into_iter()
            .fold(0.0, f64::max);
        if !matrix.is_finite() || linear.determinant().abs() <= 1e-12 * max_axis.powi(3) {
            return None;
        }
        let pivot = matrix.transform_point3(before.position.as_dvec3());
        if !pivot.as_vec3().is_finite() {
            return None;
        }
        Some(Self {
            target: Target {
                id,
                parent,
                parent_world,
            },
            before,
            mode,
            pivot,
            linear,
            inverse: linear.inverse(),
            rotation: before.rotation(),
            length: f64::from(axis_length),
        })
    }

    pub fn pivot(&self) -> Vec3 {
        self.pivot.as_vec3()
    }

    /// Axis indices match the editor's X/Y/Z ordering. Skip unavailable handles.
    pub fn geometry(&self, axis: usize) -> Option<Geometry> {
        let unit = *AXES.get(axis)?;
        let local = |v| self.linear * (self.rotation * v);
        match self.mode {
            Mode::MoveWorld | Mode::MoveLocal | Mode::ScaleLocal => {
                let direction = if self.mode == Mode::MoveWorld {
                    unit
                } else {
                    local(unit).try_normalize()?
                };
                let mut length = self.length;
                if self.mode == Mode::ScaleLocal {
                    let size = self.before.scale.abs();
                    if size[axis] == 0.0 {
                        return None;
                    }
                    length *=
                        f64::from((size[axis] / size.max_element().max(0.5)).clamp(0.55, 1.85));
                }
                Some(Geometry::Axis {
                    direction: direction.as_vec3(),
                    length: length as f32,
                })
            }
            Mode::RotateLocal | Mode::RotateWorld => {
                let mut u = AXES[(axis + 1) % 3];
                let mut v = AXES[(axis + 2) % 3];
                if self.mode == Mode::RotateLocal {
                    // Keep the actual ellipse, including shear and reflections of the parent.
                    u = local(u);
                    v = local(v);
                } else {
                    // Changing only the child's quaternion is exact iff the conjugated
                    // quarter turn is orthogonal. A nonuniform parent can require shear.
                    let quarter = DMat3::from_axis_angle(unit, std::f64::consts::FRAC_PI_2);
                    let q = self.inverse * quarter * self.linear;
                    if !(q.transpose() * q).abs_diff_eq(DMat3::IDENTITY, 2e-5) {
                        return None;
                    }
                }
                // The longest radius is the largest singular value of [u v].
                // It is invariant under a rotation of the ring's parameter basis.
                let (a, b, c) = (u.length_squared(), u.dot(v), v.length_squared());
                let major = (0.5 * (a + c + (a - c).hypot(2.0 * b))).sqrt();
                let k = self.length * 0.92 / major;
                Some(Geometry::Ring {
                    u: (u * k).as_vec3(),
                    v: (v * k).as_vec3(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests;
