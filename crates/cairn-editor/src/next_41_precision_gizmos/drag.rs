use super::{
    AXES, Conflict, DMat3, DQuat, DVec3, Edit, EulerRot, Geometry, Gizmo, Mode, Pose, Scene, Snap,
    Vec3,
};
use glam::DVec2;
use std::f64::consts::{PI, TAU};

struct Cursor {
    relative: DVec3,
    direction: DVec3,
}

impl Cursor {
    fn new(pivot: DVec3, (origin, direction): (Vec3, Vec3)) -> Option<Self> {
        origin.is_finite().then_some(())?;
        Some(Self {
            relative: origin.as_dvec3() - pivot,
            direction: direction.as_dvec3().try_normalize()?,
        })
    }

    // Intersect in f64 relative to the pivot. A large world origin should not
    // absorb small cursor displacements when computing a hit point.
    fn offset(&self, normal: DVec3) -> Option<DVec3> {
        let denom = self.direction.dot(normal);
        if denom.abs() < 1e-6 {
            return None;
        }
        let distance = -self.relative.dot(normal) / denom;
        (distance >= 0.0 && distance.is_finite()).then(|| self.relative + self.direction * distance)
    }
}

enum Tracker {
    Linear {
        first: DVec3,
        gradient: DVec3,
    },
    Polar {
        inverse: DMat3,
        last: Option<DVec2>,
        total: f64,
    },
}

fn polar(inverse: DMat3, hit: DVec3) -> Option<DVec2> {
    let xy = (inverse * hit).truncate();
    // At the pivot the azimuth is undefined.
    if xy.length_squared() < 1e-4 {
        return None;
    }
    xy.try_normalize()
}

impl Tracker {
    fn sample(&mut self, hit: DVec3) -> Option<f64> {
        match self {
            Self::Linear { first, gradient } => Some((hit - *first).dot(*gradient)),
            Self::Polar {
                inverse,
                last,
                total,
            } => {
                // After crossing the centre there is no unambiguous angular
                // delta. Re-anchor on the first valid sample without a jump.
                let current = polar(*inverse, hit);
                let previous = std::mem::replace(last, current);
                let current = current?;
                if let Some(previous) = previous {
                    *total += previous.perp_dot(current).atan2(previous.dot(current));
                }
                Some(*total)
            }
        }
    }
}

/// Owns the preview in Scene until finish or cancel. Never drop an active drag
/// in response to a tool change or focus loss without calling cancel first.
#[must_use]
pub struct Drag {
    pub(super) frame: Gizmo,
    pub(super) axis: usize,
    pub(super) plane: DVec3,
    pub(super) start_angle: f64,
    pub(super) step: f64,
    pub(super) amount: f64,
    tracker: Tracker,
    preview: Pose,
}

impl Gizmo {
    /// Supply FlyCamera::screen_ray for the pressed handle. No scene mutation.
    pub fn begin(self, axis: usize, ray: (Vec3, Vec3)) -> Option<Drag> {
        let cursor = Cursor::new(self.pivot, ray)?;
        let (plane, start_angle, tracker) = match self.geometry(axis)? {
            Geometry::Axis { direction, length } => {
                let unit = direction.as_dvec3().try_normalize()?;
                // Best-conditioned plane containing the axis for this press ray.
                let normal = cursor.direction - unit * cursor.direction.dot(unit);
                if normal.length_squared() < 1e-6 {
                    return None;
                }
                let normal = normal.normalize();
                let first = cursor.offset(normal)?;
                let gradient = if self.mode == Mode::ScaleLocal {
                    unit / f64::from(length)
                } else {
                    unit
                };
                (normal, 0.0, Tracker::Linear { first, gradient })
            }
            Geometry::Ring { u, v } => {
                let (u, v) = (u.as_dvec3(), v.as_dvec3());
                let normal = u.cross(v).try_normalize()?;
                if normal.dot(cursor.direction).abs() >= 0.08 {
                    // Undo the ring's potentially anisotropic basis before measuring its angle.
                    let inverse = DMat3::from_cols(u, v, normal).inverse();
                    let last = polar(inverse, cursor.offset(normal)?)?;
                    let angle = last.y.atan2(last.x);
                    (
                        normal,
                        angle,
                        Tracker::Polar {
                            inverse,
                            last: Some(last),
                            total: 0.0,
                        },
                    )
                } else {
                    // Seen edge-on, lock a tangent to the near side for the whole
                    // gesture. One projected radius of travel is one radian.
                    let plane = cursor.direction;
                    let near = DVec2::new(-plane.dot(u), -plane.dot(v)).try_normalize()?;
                    let tangent = v * near.x - u * near.y;
                    let screen = tangent - plane * tangent.dot(plane);
                    if screen.length_squared() <= 1e-12 * self.length.powi(2) {
                        return None;
                    }
                    let gradient = screen / screen.length_squared();
                    let first = cursor.offset(plane)?;
                    (
                        plane,
                        near.y.atan2(near.x),
                        Tracker::Linear { first, gradient },
                    )
                }
            }
        };
        Some(Drag {
            frame: self,
            axis,
            plane,
            start_angle,
            tracker,
            step: 0.0,
            amount: 0.0,
            preview: self.before,
        })
    }
}

impl Drag {
    pub fn entity_id(&self) -> u64 {
        self.frame.target.id
    }

    pub fn axis(&self) -> usize {
        self.axis
    }

    /// Signed world metres, unwrapped radians or scale multiplier minus one.
    pub fn amount(&self) -> f64 {
        self.amount
    }

    /// Returns whether the local TRS changed this sample. A bad ray leaves
    /// the last valid preview untouched. Never writes history or dirty flags.
    pub fn update(
        &mut self,
        scene: &mut Scene,
        ray: (Vec3, Vec3),
        snap: Snap,
    ) -> Result<bool, Conflict> {
        let f = self.frame;
        if !f.target.parent_matches(scene) {
            return Err(Conflict);
        }
        let Some(raw) = Cursor::new(f.pivot, ray)
            .and_then(|r| r.offset(self.plane))
            .and_then(|p| self.tracker.sample(p))
            .filter(|d| d.is_finite())
        else {
            return Ok(false);
        };

        let step = match f.mode {
            Mode::MoveWorld | Mode::MoveLocal => f64::from(snap.move_snap),
            Mode::ScaleLocal => f64::from(snap.scale_snap),
            Mode::RotateWorld | Mode::RotateLocal => f64::from(snap.rotate_snap_deg).to_radians(),
        };
        let step = if step.is_finite() && step > 0.0 {
            step
        } else {
            0.0
        };
        let offset = if f.mode == Mode::MoveWorld {
            f.pivot[self.axis]
        } else {
            0.0
        };
        // Snapping is applied to the full unsnapped travel, never to a frame
        // delta. Leave an off-grid object untouched on click or exact return.
        let mut amount = if step == 0.0 || raw == 0.0 {
            raw
        } else {
            ((offset + raw) / step).round() * step - offset
        };
        let mut next = f.before;
        let unit = AXES[self.axis];
        match f.mode {
            Mode::MoveWorld | Mode::MoveLocal => {
                let direction = if f.mode == Mode::MoveWorld {
                    unit
                } else {
                    (f.linear * (f.rotation * unit)).normalize()
                };
                let local_delta = f.inverse * (direction * amount);
                next.position = (next.position.as_dvec3() + local_delta).as_vec3();
            }
            Mode::ScaleLocal => {
                let initial = f64::from(next.scale[self.axis]);
                // Keep reflections and small imported scales intact. Only the
                // active component is clamped, using the editor's 0.05 floor.
                let floor = initial.abs().min(0.05) / initial.abs();
                let factor = (1.0 + amount).max(floor);
                next.scale[self.axis] = (initial * factor) as f32;
                amount = factor - 1.0;
            }
            Mode::RotateLocal | Mode::RotateWorld => {
                let radians = amount % TAU;
                if radians.abs().min(TAU - radians.abs()) > 1e-10 {
                    let q = if f.mode == Mode::RotateLocal {
                        f.rotation * DQuat::from_axis_angle(unit, radians)
                    } else {
                        // Axial vectors change handedness under a reflected parent.
                        let axis = (f.inverse * unit).normalize() * f.linear.determinant().signum();
                        DQuat::from_axis_angle(axis, radians) * f.rotation
                    };
                    next.rotation_deg = nearest_yxz(q.normalize(), self.preview.rotation_deg);
                }
            }
        }
        if !next.finite() || !amount.is_finite() {
            return Ok(false);
        }
        let changed = next != self.preview;
        f.target.replace(scene, self.preview, next)?;
        self.preview = next;
        self.amount = amount;
        self.step = step;
        Ok(changed)
    }

    /// Restore exactly the captured local fields, even if an ancestor moved.
    pub fn cancel(self, scene: &mut Scene) -> Result<(), Conflict> {
        self.frame
            .target
            .replace(scene, self.preview, self.frame.before)
    }

    /// Remove the preview so the editor can snapshot the true pre-drag Scene.
    /// On Some(edit), synchronously call push_undo() then edit.apply(&mut scene).
    pub fn finish(self, scene: &mut Scene) -> Result<Option<Edit>, Conflict> {
        let target = self.frame.target;
        let before = self.frame.before;
        target.replace(scene, self.preview, before)?;
        if !target.parent_matches(scene) {
            return Err(Conflict);
        }
        Ok((self.preview != before).then_some(Edit {
            target,
            before,
            after: self.preview,
        }))
    }
}

// Pick the equivalent Euler branch closest to the previous display. Quaternion
// composition always starts from the press, independent of this representation.
fn nearest_yxz(q: DQuat, previous_deg: Vec3) -> Vec3 {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    let prev = previous_deg.as_dvec3() * (PI / 180.0);
    let near = |a: DVec3| a + ((prev - a) / TAU).round() * TAU;
    let mut best = near(DVec3::new(x, y, z));
    let other = near(DVec3::new(PI - x, y + PI, z + PI));
    if other.distance_squared(prev) < best.distance_squared(prev) {
        best = other;
    }
    if x.cos().abs() < 1e-10 {
        // At pitch +/-90 only yaw - sign(pitch) * roll is observable.
        let sign = x.signum();
        let adjust = ((prev.y - best.y) + sign * (prev.z - best.z)) * 0.5;
        best.y += adjust;
        best.z += sign * adjust;
    }
    (best * (180.0 / PI)).as_vec3()
}
