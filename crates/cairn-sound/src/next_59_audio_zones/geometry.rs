use glam::Vec3;

fn smooth(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A world-space box replacing one ReverbZone's sphere. The fade lies **inside**
/// the walls, so a room cannot bleed into the next floor or through a closed door.
#[derive(Clone, Copy, Debug)]
pub struct RoomBox {
    min: Vec3,
    max: Vec3,
    fade: f32,
}

impl RoomBox {
    /// Reject inverted/flat bounds. Limit the fade so the center has full weight.
    pub fn new(min: Vec3, max: Vec3, fade: f32) -> Option<Self> {
        let size = max - min;
        if !size.is_finite() || size.min_element() <= 0.0 || !fade.is_finite() || fade < 0.0 {
            return None;
        }
        Some(Self {
            min,
            max,
            fade: fade.min(0.5 * size.min_element()),
        })
    }

    /// Half-open bounds assign a shared hard wall to just one of two rooms.
    pub fn weight_at(&self, position: Vec3) -> f32 {
        if !position.cmpge(self.min).all() || !position.cmplt(self.max).all() {
            return 0.0;
        }
        if self.fade == 0.0 {
            return 1.0;
        }
        let margin = (position - self.min).min(self.max - position).min_element();
        smooth(margin / self.fade)
    }
}

/// Oriented rectangular doorway. Only its finite neighborhood affects room reverb.
/// Open/close the door by changing `openness` during play.
#[derive(Clone, Copy, Debug)]
pub struct Portal {
    pub(super) zones: [u64; 2],
    center: Vec3,
    right: Vec3,
    up: Vec3,
    normal: Vec3,
    half_extents: Vec3,
    /// 0 closes the acoustic link, 1 fully opens it. Invalid values close it.
    pub openness: f32,
}

impl Portal {
    /// `normal` points from zones[0] to zones[1]. Local half-extents give
    /// width, height, and transition depth on EACH side of the doorway.
    pub fn new(
        zones: [u64; 2],
        center: Vec3,
        normal: Vec3,
        up: Vec3,
        half_extents: Vec3,
    ) -> Option<Self> {
        if zones[0] == zones[1]
            || !center.is_finite()
            || !half_extents.is_finite()
            || half_extents.min_element() <= 0.0
        {
            return None;
        }
        let normal = normal.try_normalize()?;
        let right = up.try_normalize()?.cross(normal).try_normalize()?;
        Some(Self {
            zones,
            center,
            right,
            up: normal.cross(right),
            normal,
            half_extents,
            openness: 1.0,
        })
    }

    /// Returns (fraction of destination zone, total portal influence).
    pub(super) fn blend_at(&self, position: Vec3) -> Option<(f32, f32)> {
        if !self.openness.is_finite() || self.openness <= 0.0 {
            return None;
        }
        let v = position - self.center;
        let p =
            Vec3::new(v.dot(self.right), v.dot(self.up), v.dot(self.normal)) / self.half_extents;
        if !p.is_finite() || p.abs().max_element() >= 1.0 {
            return None;
        }

        // Soften the outer fifth of the aperture and the outer half of the
        // approach. Both the blend and its slope meet the local room at the rim.
        let rim = smooth((1.0 - p.x.abs()) * 5.0) * smooth((1.0 - p.y.abs()) * 5.0);
        let approach = smooth((1.0 - p.z.abs()) * 2.0);
        let weight = self.openness.min(1.0) * rim * approach;
        Some((smooth(0.5 + 0.5 * p.z), weight))
    }
}
