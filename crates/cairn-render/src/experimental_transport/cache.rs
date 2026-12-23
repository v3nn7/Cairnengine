//! Budgeted, CPU-side cache for a fixed world-space probe grid.
use super::{Baker, Grid, GridError, Hit, Probe, Quality, Scene, Sun, Triangle, TriangleScene};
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
}

// Keep the sky separate so lighting edits can reuse the same acceleration structure.
impl Scene for Snapshot {
    fn trace(&self, p: Vec3, d: Vec3) -> Option<Hit> {
        self.geometry.trace(p, d)
    }

    fn occluded(&self, p: Vec3, d: Vec3) -> bool {
        self.geometry.occluded(p, d)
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
    snapshot: Option<Snapshot>,
    next: usize,
    clear_until: usize,
}

impl StaticSceneTransport {
    pub fn new(mut grid: Grid, quality: Quality) -> Self {
        grid.probes.fill(Probe::zeroed());
        Self {
            grid,
            quality,
            snapshot: None,
            next: 0,
            clear_until: 0,
        }
    }

    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    pub fn remaining(&self) -> usize {
        if self.snapshot.is_some() {
            self.grid.probe_count() - self.next
        } else {
            0
        }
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
            old.baker = Baker::new(self.quality, sun).ok_or(CacheError::InvalidSun)?;
            old.sky = sky;
            old.sun = sun;
        } else {
            let baker = Baker::new(self.quality, sun).ok_or(CacheError::InvalidSun)?;
            let triangles = build().ok_or(CacheError::MissingGeometry)?;
            self.snapshot = Some(Snapshot {
                revision,
                geometry: TriangleScene::new(triangles, |_| Vec3::ZERO),
                sky,
                sun,
                baker,
            });
        }

        // The unvisited suffix is already blank. Retain pending invalidation
        // even if several edits arrive before the next upload.
        self.grid.probes[..self.next].fill(Probe::zeroed());
        self.clear_until = self.clear_until.max(self.next);
        self.next = 0;
        Ok(true)
    }

    /// Trace at most max_probes records. Upload the returned range once, even
    /// when max_probes is zero, to propagate clears after invalidation.
    /// BVH construction in sync and upload bandwidth are outside this budget.
    pub fn tick(&mut self, max_probes: usize) -> Result<Range<usize>, GridError> {
        let Some(snapshot) = &self.snapshot else {
            return Ok(0..0);
        };
        let start = self.next;
        let end = start + max_probes.min(self.remaining());
        if end != start {
            self.grid.update(start..end, &snapshot.baker, snapshot)?;
            self.next = end;
        }
        Ok(start..end.max(std::mem::take(&mut self.clear_until)))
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
        assert_eq!(c.tick(1).unwrap(), 0..8);
        assert_eq!(c.remaining(), 7);
        assert_eq!(c.grid().probes[0].faces[0], [1.0, 0.0, 0.0, 1.0]);
        assert!(
            c.grid()
                .probe_bytes(1..8)
                .unwrap()
                .1
                .iter()
                .all(|&b| b == 0)
        );
        assert!(c.sync(2, Vec3::X, Some(sun), || Some(vec![])).unwrap());
        assert_eq!(c.tick(0).unwrap(), 0..1);
        assert_eq!(c.remaining(), 8);
        assert_eq!(c.tick(2).unwrap(), 0..2);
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
