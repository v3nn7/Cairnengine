//! Budgeted, CPU-side cache for a fixed world-space probe grid.
use super::field::Field;
use super::{
    Baker, Grid, GridError, Hit, Lamp, Probe, Quality, Scene, Sun, Triangle, TriangleScene,
};
use bytemuck::Zeroable;
use glam::Vec3;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheError {
    InvalidSky,
    InvalidSun,
    MissingGeometry,
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidSky => "expected finite nonnegative sky radiance",
            Self::InvalidSun => "invalid sun direction, irradiance or radius",
            Self::MissingGeometry => "static triangle snapshot unavailable",
        })
    }
}

impl std::error::Error for CacheError {}

struct Snapshot {
    revision: u64,
    geometry: TriangleScene<fn(Vec3) -> Vec3>,
    sky: Vec3,
    sun: Option<Sun>,
    baker: Baker,
    /// The previous sweep, which lights the surfaces of this one.
    field: Option<Field>,
}

// Keep the sky separate so lighting edits can reuse the same acceleration structure.
impl Scene for Snapshot {
    fn trace(&self, p: Vec3, d: Vec3) -> Option<Hit> {
        self.geometry.trace(p, d)
    }

    fn occluded(&self, p: Vec3, d: Vec3) -> bool {
        self.geometry.occluded(p, d)
    }

    fn blocked(&self, p: Vec3, d: Vec3, distance: f32) -> bool {
        self.geometry.blocked(p, d, distance)
    }

    fn bounced(&self, p: Vec3, n: Vec3) -> Vec3 {
        self.field.as_ref().map_or(Vec3::ZERO, |f| f.diffuse(p, n))
    }

    fn inside_solid(&self, p: Vec3) -> bool {
        self.geometry.inside_solid(p)
    }

    fn sky(&self, _: Vec3) -> Vec3 {
        self.sky
    }
}

/// Keep this across frames. Initialize the GPU buffer from grid() after construction.
/// Change the revision for geometry, transforms, diffuse material or emission edits.
/// Camera motion, AO and direct shadow updates do not affect this cache.
pub struct StaticSceneTransport {
    grid: Grid,
    quality: Quality,
    sky_diffuse_bounce: bool,
    lamps: Vec<Lamp>,
    /// Sweeps after the first one. Each adds a bounce.
    bounces: usize,
    sweeps_left: usize,
    snapshot: Option<Snapshot>,
    // Keep the cursor under lighting edits. Never rewind until geometry changes.
    next: usize,
    // Number of probes still owed to the latest lighting state. Unlike a
    // prefix this can cross the end of the grid during a rolling refresh.
    pending: usize,
    // Upper bound of records written since the last geometry rebuild.
    initialized_end: usize,
    clear_until: usize,
}

impl StaticSceneTransport {
    pub fn new(mut grid: Grid, quality: Quality) -> Self {
        grid.probes.fill(Probe::zeroed());
        Self {
            grid,
            quality,
            sky_diffuse_bounce: false,
            lamps: Vec::new(),
            bounces: 0,
            sweeps_left: 0,
            snapshot: None,
            next: 0,
            pending: 0,
            initialized_end: 0,
            clear_until: 0,
        }
    }

    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    pub fn remaining(&self) -> usize {
        self.pending + self.sweeps_left * self.grid.probe_count()
    }

    /// Number of bounces after the first one. Applies from the next change on.
    pub fn with_bounces(mut self, bounces: usize) -> Self {
        self.bounces = bounces;
        self
    }

    fn restart(&mut self) {
        self.pending = self.grid.probe_count();
        self.sweeps_left = self.bounces;
    }

    /// Explicit transport quality edit. Invalidate old lighting immediately
    /// but reuse the geometry BVH. Never leave bounced sky behind when disabled.
    pub fn set_sky_diffuse_bounce(&mut self, enabled: bool) {
        if enabled == self.sky_diffuse_bounce {
            return;
        }
        self.sky_diffuse_bounce = enabled;
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.baker.set_sky_diffuse_bounce(enabled);
            self.invalidate_initialized();
            self.restart();
        }
    }

    /// Replaces the point and spot lights. Like an edit of the sun, this keeps the old estimate
    /// until the new one is ready.
    pub fn set_lamps(&mut self, lamps: Vec<Lamp>) {
        if lamps == self.lamps {
            return;
        }
        self.lamps = lamps;
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.baker.set_lamps(&self.lamps);
            self.restart();
        }
    }

    fn invalidate_initialized(&mut self) {
        self.grid.probes[..self.initialized_end].fill(Probe::zeroed());
        self.clear_until = self.clear_until.max(self.initialized_end);
        self.initialized_end = 0;
        self.next = 0;
    }

    /// Returns true if a new bake was scheduled. The closure supplies world-space
    /// triangles only for a new revision. Some(empty) means an unobstructed sky.
    /// Errors leave the previous snapshot, probe data and cursor intact.
    pub fn sync(
        &mut self,
        revision: u64,
        sky: Vec3,
        sun: Option<Sun>,
        build: impl FnOnce() -> Option<Vec<Triangle>>,
    ) -> Result<bool, CacheError> {
        if !sky.is_finite() || sky.min_element() < 0.0 {
            return Err(CacheError::InvalidSky);
        }
        let key = |s: Sun| (s.direction, s.irradiance, s.radius);
        if let Some(old) = &mut self.snapshot
            && old.revision == revision
        {
            if old.sky == sky && old.sun.map(key) == sun.map(key) {
                return Ok(false);
            }
            // Sky-only edits do not change the quadrature or directional rays.
            if old.sun.map(key) != sun.map(key) {
                old.baker = Baker::new(self.quality, sun)
                    .ok_or(CacheError::InvalidSun)?
                    .with_lamps(&self.lamps)
                    .with_sky_diffuse_bounce(self.sky_diffuse_bounce);
            }
            old.sky = sky;
            old.sun = sun;
        } else {
            let baker = Baker::new(self.quality, sun)
                .ok_or(CacheError::InvalidSun)?
                .with_lamps(&self.lamps)
                .with_sky_diffuse_bounce(self.sky_diffuse_bounce);
            let triangles = build().ok_or(CacheError::MissingGeometry)?;
            self.snapshot = Some(Snapshot {
                revision,
                geometry: TriangleScene::new(triangles, |_| Vec3::ZERO),
                sky,
                sun,
                baker,
                field: None,
            });
            // Changing geometry can unblock/occlude light. Never display
            // irradiance or visibility from the old geometry after the upload.
            self.invalidate_initialized();
        }
        // Lighting-only edits retain the last valid diffuse estimate until
        // its replacement is ready. Restarting at cell zero here would starve
        // the far end of the volume when an animated sun changes every frame.
        self.restart();
        Ok(true)
    }

    /// Trace at most max_probes records. Upload the returned range once, even
    /// when max_probes is zero, to propagate clears after invalidation.
    /// BVH construction in sync and upload bandwidth are outside this budget.
    pub fn tick(&mut self, max_probes: usize) -> Result<Range<usize>, GridError> {
        let Some(snapshot) = &self.snapshot else {
            return Ok(0..0);
        };
        let count = self.grid.probe_count();
        let mut start = self.next;
        if self.pending != 0 && start == count {
            start = 0;
        }
        // Keep one contiguous upload per interactive frame. The explicit
        // full-grid budget used for screenshots must finish even mid-sweep.
        let work = if max_probes >= count && self.pending > count - start {
            start = 0;
            count
        } else {
            max_probes.min(self.pending).min(count - start)
        };
        let end = start + work;
        if work != 0 {
            self.grid.update(start..end, &snapshot.baker, snapshot)?;
            self.next = end;
            self.pending = self.pending.saturating_sub(work);
            self.initialized_end = self.initialized_end.max(end);
            if self.pending == 0 && self.sweeps_left > 0 {
                self.sweeps_left -= 1;
                self.pending = count;
                if let Some(snapshot) = &mut self.snapshot {
                    snapshot.field = Some(Field::new(&self.grid));
                }
            }
        }
        let clear = std::mem::take(&mut self.clear_until);
        Ok(if clear == 0 {
            start..end
        } else {
            0..end.max(clear)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::UVec3;

    fn cache() -> StaticSceneTransport {
        let grid = Grid::new(Vec3::ZERO, 1.0, UVec3::splat(2), 4096).unwrap();
        StaticSceneTransport::new(grid, Quality::Preview)
    }

    #[test]
    fn budget_and_light_changes_reuse_geometry() {
        let mut c = cache();
        let unchanged = || -> Option<Vec<Triangle>> { panic!("unnecessary geometry rebuild") };
        assert_eq!(c.tick(1).unwrap(), 0..0);
        assert!(c.sync(1, Vec3::ONE, None, || Some(vec![])).unwrap());
        assert_eq!(c.tick(2).unwrap(), 0..2);
        assert_eq!(c.remaining(), 6);
        assert!(!c.sync(1, Vec3::ONE, None, unchanged).unwrap());
        assert_eq!(c.tick(usize::MAX).unwrap(), 2..8);
        assert_eq!(c.tick(5).unwrap(), 8..8);
        assert!(c.sync(1, Vec3::X, None, unchanged).unwrap());
        let sun = Sun {
            direction: Vec3::Y,
            irradiance: Vec3::ONE,
            radius: 0.01,
        };
        assert!(c.sync(1, Vec3::X, Some(sun), unchanged).unwrap());
        assert_eq!(c.tick(1).unwrap(), 0..1);
        assert_eq!(c.remaining(), 7);
        assert_eq!(c.grid().probes[0].faces[0], [1.0, 0.0, 0.0, 1.0]);
        for probe in &c.grid().probes[1..8] {
            assert_eq!(probe.faces[0], [1.0; 4]); // no fallback flash
        }
        assert!(c.sync(2, Vec3::X, Some(sun), || Some(vec![])).unwrap());
        assert_eq!(c.tick(0).unwrap(), 0..8);
        assert!(
            c.grid()
                .probe_bytes(0..8)
                .unwrap()
                .1
                .iter()
                .all(|&b| b == 0)
        );
        assert_eq!(c.remaining(), 8);
        assert_eq!(c.tick(2).unwrap(), 0..2);
    }

    #[test]
    fn sky_bounce_edit_clears_previous_generation_without_rebuilding_geometry() {
        let mut c = cache();
        c.sync(1, Vec3::ONE, None, || Some(vec![])).unwrap();
        c.tick(8).unwrap();
        let initial = c.grid().probe_bytes(0..8).unwrap().1.to_vec();
        let no_rebuild =
            || -> Option<Vec<Triangle>> { panic!("lighting quality edit rebuilt geometry") };
        for enabled in [true, false] {
            c.set_sky_diffuse_bounce(enabled);
            assert_eq!(c.remaining(), 8);
            assert!(!c.sync(1, Vec3::ONE, None, no_rebuild).unwrap());
            assert_eq!(c.tick(0).unwrap(), 0..8);
            assert!(
                c.grid()
                    .probe_bytes(0..8)
                    .unwrap()
                    .1
                    .iter()
                    .all(|&b| b == 0)
            );
            assert_eq!(c.tick(8).unwrap(), 0..8);
            // Empty geometry has no bounce: sky must not be added twice.
            assert_eq!(c.grid().probe_bytes(0..8).unwrap().1, initial.as_slice());
            c.set_sky_diffuse_bounce(enabled);
            assert_eq!(c.remaining(), 0);
        }
    }

    #[test]
    fn every_sweep_adds_a_bounce_in_a_closed_room() {
        // A gray box around the grid with a lamp in the middle.
        let corner = |i: usize| {
            Vec3::new(i as f32 % 2.0, (i / 2) as f32 % 2.0, (i / 4) as f32) * 5.0 - Vec3::splat(2.0)
        };
        let walls = || {
            let quads = [
                [0, 2, 6, 4],
                [1, 5, 7, 3],
                [0, 4, 5, 1],
                [2, 3, 7, 6],
                [0, 1, 3, 2],
                [4, 6, 7, 5],
            ];
            let inward = |[a, b, c]: [usize; 3]| {
                let p = [a, b, c].map(corner);
                let out = (p[1] - p[0]).cross(p[2] - p[0]);
                let toward = Vec3::splat(0.5) - p[0];
                let p = if out.dot(toward) > 0.0 {
                    p
                } else {
                    [p[0], p[2], p[1]]
                };
                Triangle::new(p, Vec3::splat(0.5), Vec3::ZERO).unwrap()
            };
            let halves = quads
                .into_iter()
                .flat_map(|[a, b, c, d]| [[a, b, c], [a, c, d]]);
            Some(halves.map(inward).collect())
        };
        let light = |bounces| {
            // The grid has to reach past the walls, because surfaces outside of it stay dark.
            let grid = Grid::new(Vec3::splat(-2.25), 1.1, UVec3::splat(6), 1 << 20).unwrap();
            let count = grid.probe_count();
            let mut c = StaticSceneTransport::new(grid, Quality::Preview).with_bounces(bounces);
            c.set_lamps(vec![Lamp {
                position: Vec3::splat(0.5),
                power: Vec3::splat(10.0),
                range: 100.0,
                axis: None,
            }]);
            c.sync(1, Vec3::ZERO, None, walls).unwrap();
            assert_eq!(c.remaining(), count * (bounces + 1));
            while c.remaining() > 0 {
                c.tick(count).unwrap();
            }
            // Above a probe near the middle of the room.
            c.grid().probes[2 + 6 * (2 + 6 * 2)].faces[2][0]
        };
        let [one, two, many] = [0, 1, 8].map(light);
        println!("bounces {one} {two} {many}");
        // Half of the light returns each time, so the sum tends to twice the first bounce.
        assert!(one > 0.0);
        assert!((1.35..1.6).contains(&(two / one)), "{}", two / one);
        assert!((1.7..2.1).contains(&(many / one)), "{}", many / one);
    }

    #[test]
    fn rejected_snapshot_preserves_data_and_progress() {
        let mut c = cache();
        c.sync(7, Vec3::ONE, None, || Some(vec![])).unwrap();
        c.tick(3).unwrap();
        let prior = c.grid().probe_bytes(0..8).unwrap().1.to_vec();
        assert_eq!(
            c.sync(8, Vec3::ZERO, None, || None),
            Err(CacheError::MissingGeometry)
        );
        assert_eq!(
            c.sync(7, Vec3::NAN, None, || None),
            Err(CacheError::InvalidSky)
        );
        let sun = Sun {
            direction: Vec3::ZERO,
            irradiance: Vec3::ONE,
            radius: 0.01,
        };
        assert_eq!(
            c.sync(7, Vec3::X, Some(sun), || None),
            Err(CacheError::InvalidSun)
        );
        assert!(!c.sync(7, Vec3::ONE, None, || None).unwrap());
        assert_eq!(c.grid().probe_bytes(0..8).unwrap().1, prior.as_slice());
        assert_eq!(c.tick(1).unwrap(), 3..4);
    }
}

#[cfg(test)]
#[path = "rolling_room.rs"]
mod rolling_room;
