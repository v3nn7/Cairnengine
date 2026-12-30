//! Reject a generated river only when every possible line of sight to it
//! crosses opaque terrain. No previous-frame depth, GPU readback or camera lag.
use super::CullingFrustum;
use cairn_scene::forest::{HALF_SIZE, RIVER_LEVEL, STEP};
use glam::{Mat4, Vec2, Vec3, Vec3Swizzles};

const SIDE: usize = (HALF_SIZE * 2 / STEP) as usize;
const TOP: f32 = RIVER_LEVEL + 0.5;
const MARGIN: f32 = 0.1;

#[derive(Default)]
pub(super) struct Terrain {
    // Outward-rounded centimetres. One pair for each 2 m terrain tile.
    heights: Vec<[i16; 2]>,
    wet: Vec<Vec2>,
}

impl Terrain {
    pub fn new() -> Self {
        Self {
            heights: vec![[i16::MIN, i16::MAX]; SIDE * SIDE],
            wet: Vec::new(),
        }
    }

    pub fn record(&mut self, x: i32, z: i32, samples: impl Iterator<Item = f32>) {
        let (lo, hi) = samples.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), y| {
            (lo.min(y), hi.max(y))
        });
        let i = (z + HALF_SIZE) / STEP * SIDE as i32 + (x + HALF_SIZE) / STEP;
        if lo >= -327. && hi <= 327. {
            self.heights[i as usize] = [(lo * 100.).floor() as i16, (hi * 100.).ceil() as i16];
        }
        // Include all horizontal displacement at the four sides of the patch.
        if (24..80).contains(&x) && (-164..164).contains(&z) && lo <= TOP + MARGIN {
            self.wet.push(Vec2::new(x as f32, z as f32));
        }
    }

    fn covers(&self, lo: Vec2, hi: Vec2, test: impl Fn([i16; 2]) -> bool) -> bool {
        let tile = |p: Vec2| ((p + HALF_SIZE as f32) / STEP as f32).floor().as_ivec2();
        let a = tile(lo);
        let b = tile(hi);
        if a.min_element() < 0 || b.max_element() >= SIDE as i32 {
            return false;
        }
        (a.y..=b.y).all(|z| {
            let start = z as usize * SIDE;
            self.heights[start + a.x as usize..=start + b.x as usize]
                .iter()
                .copied()
                .all(&test)
        })
    }

    pub fn hidden(&self, eye: Vec3, vp: Mat4) -> bool {
        if self.wet.is_empty() || !eye.is_finite() || eye.y <= TOP || !vp.is_finite() {
            return false;
        }
        // The entire near plane must start in air, inside the terrain.
        // An underground camera or a large near clip must still draw water.
        let inv = vp.inverse();
        let mut radius = 0.0_f32;
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let d = inv.project_point3(Vec3::new(x, y, 0.)).distance(eye);
                if !d.is_finite() || d > 1. {
                    return false;
                }
                radius = radius.max(d);
            }
        }
        let r = radius + MARGIN;
        if !self.covers(eye.xz() - r, eye.xz() + r, |[_, high]| {
            (high as f32) < (eye.y - r) * 100.
        }) {
            return false;
        }

        let frustum = CullingFrustum::from_view_proj(vp);
        self.wet.iter().all(|&origin| {
            let end = origin + STEP as f32;
            let min = Vec3::new(origin.x, RIVER_LEVEL - 0.5, origin.y);
            let max = Vec3::new(end.x, TOP, end.y);
            if !frustum.intersects_aabb(min - MARGIN, max + MARGIN) {
                return true;
            }
            // At a fixed fraction along every ray to this tile, the whole
            // ray bundle is inside a smaller rectangle. Only a lower bound
            // above the highest ray proves blockage. Missing a hill here
            // costs a draw but cannot punch a hole in the water.
            [0.25, 0.5, 0.75, 0.125, 0.375, 0.625, 0.875, 0.9375]
                .into_iter()
                .any(|t| {
                    let y = eye.y + (TOP - eye.y) * t;
                    let a = eye.xz().lerp(origin, t);
                    let b = eye.xz().lerp(end, t);
                    self.covers(a - 0.01, b + 0.01, |[low, _]| {
                        low as f32 > (y + MARGIN) * 100.
                    })
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::ForestSettings;

    fn view(eye: Vec3, aim: Vec3, near: f32) -> Mat4 {
        Mat4::perspective_rh(1.0, 16. / 9., near, 500.) * Mat4::look_at_rh(eye, aim, Vec3::Y)
    }

    #[test]
    fn keeps_an_open_channel_even_when_the_rest_is_hidden() {
        let mut terrain = Terrain::new();
        let eye = Vec3::new(1., 1.6, 1.);
        let vp = view(eye, Vec3::new(50., -10., 1.), 0.1);
        // Flat plateau above a single patch of open water.
        terrain.heights.fill([0, 0]);
        terrain.record(50, 0, [-11., -10.].into_iter());
        assert!(terrain.hidden(eye, vp));
        // A narrow cut at just one end is sufficient to retain the pass.
        for x in (2..50).step_by(2) {
            terrain.record(x, 0, [-11., 0.].into_iter());
        }
        assert!(!terrain.hidden(eye, vp));
    }

    #[test]
    fn channel_visible_from_above_and_unsafe_near_plane_never_culled() {
        let settings = ForestSettings {
            density: 0.,
            understory: 0.,
            relief: 0.65,
            river: true,
            ..Default::default()
        };
        let mut field = super::super::geometry::Mesh::build(settings);
        field.release_upload_data();
        let terrain = field.occluders.unwrap();
        let river = Vec3::new(55., -10., 0.);
        for z in (-140..=140).step_by(10) {
            let surface = Vec3::new(cairn_scene::forest::river_center(z as f32), -10., z as f32);
            let above = surface + Vec3::new(0.5, 65., 0.25);
            assert!(!terrain.hidden(above, view(above, surface, 0.1)));
        }
        let eye = Vec3::new(0., 1.6, 0.);
        assert!(!terrain.hidden(eye, view(eye, river, 2.)));
        assert!(!terrain.hidden(eye, Mat4::ZERO));
        assert!(!terrain.hidden(river, view(river, eye, 0.1)));
        let below = Vec3::new(0., -1., 0.);
        assert!(!terrain.hidden(below, view(below, river, 0.1)));
    }

    #[test]
    fn generated_wave_displacements_fit_within_the_culling_slab() {
        let (surface, _) =
            crate::experimental_water::authored_patch(RIVER_LEVEL, [52., 0.], [54., 326.]);
        let vertical: f32 = surface.waves.iter().map(|w| w.amplitude.abs()).sum();
        let lateral: f32 = surface
            .waves
            .iter()
            .map(|w| (w.amplitude * w.steepness).abs())
            .sum();
        assert!(vertical < 0.5 && lateral < 1.);
    }
}
