//! Grid-to-walkable-region navmesh baker with portal adjacency list and nearest-cell lookup.
//!
//! Converts a 2D boolean walkability grid into maximal axis-aligned rectangular regions
//! using greedy decomposition, extracts contiguous shared boundary segments as directed
//! [`NavPortal`]s between adjacent regions, and provides exact nearest-walkable-cell
//! queries in both grid and world space.

use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::fmt;

/// Identifier for a baked walkable [`NavRegion`], indexing directly into
/// [`BakedNavMesh::regions`] and the portal adjacency list.
pub type RegionId = u32;

/// Discrete cell coordinate on a 2D navigation grid (`x` east, `z` south).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NavCellCoord {
    pub x: i32,
    pub z: i32,
}

impl NavCellCoord {
    /// Creates a new grid coordinate.
    #[inline]
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// Returns the squared Euclidean distance in cell units using 64-bit arithmetic.
    #[inline]
    pub const fn distance_sq(self, other: Self) -> i64 {
        let dx = (self.x as i64) - (other.x as i64);
        let dz = (self.z as i64) - (other.z as i64);
        dx * dx + dz * dz
    }
}

/// Errors returned when constructing or validating a [`NavMeshBaker`].
#[derive(Debug, Clone, PartialEq)]
pub enum NavBakeError {
    /// Grid dimensions must both be strictly positive.
    InvalidDimensions { width: i32, height: i32 },
    /// Walkable mask slice length did not match `width * height`.
    MaskLengthMismatch { expected: usize, actual: usize },
    /// Cell size must be finite and strictly positive.
    InvalidCellSize { cell_size: f32 },
}

impl fmt::Display for NavBakeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions { width, height } => {
                write!(
                    f,
                    "invalid grid dimensions ({width}x{height}): must be positive"
                )
            }
            Self::MaskLengthMismatch { expected, actual } => {
                write!(
                    f,
                    "walkable mask length mismatch: expected {expected}, got {actual}"
                )
            }
            Self::InvalidCellSize { cell_size } => {
                write!(
                    f,
                    "invalid cell size ({cell_size}): must be finite and positive"
                )
            }
        }
    }
}

impl std::error::Error for NavBakeError {}

/// Configuration parameters controlling navmesh baking and world-space mapping.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NavBakeConfig {
    /// World-space width and depth of a single grid cell.
    pub cell_size: f32,
    /// World-space coordinate of grid cell `(0, 0)`'s minimum corner.
    pub origin: Vec2,
    /// Optional cap on each baked region's width and depth in cells.
    /// `0` means unbounded greedy rectangular merging.
    pub max_region_extent: i32,
}

impl Default for NavBakeConfig {
    fn default() -> Self {
        Self {
            cell_size: 1.0,
            origin: Vec2::ZERO,
            max_region_extent: 0,
        }
    }
}

impl NavBakeConfig {
    /// Validates configuration invariants.
    pub fn validate(&self) -> Result<(), NavBakeError> {
        if !self.cell_size.is_finite() || self.cell_size <= 0.0 {
            return Err(NavBakeError::InvalidCellSize {
                cell_size: self.cell_size,
            });
        }
        Ok(())
    }
}

/// Cardinal side of a source [`NavRegion`] through which a [`NavPortal`] exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PortalEdge {
    /// East border (`x == region.max_x`).
    PosX,
    /// West border (`x == region.min_x`).
    NegX,
    /// South border (`z == region.max_z`).
    PosZ,
    /// North border (`z == region.min_z`).
    NegZ,
}

impl PortalEdge {
    /// Returns the opposite cardinal direction.
    #[inline]
    pub const fn opposite(self) -> Self {
        match self {
            Self::PosX => Self::NegX,
            Self::NegX => Self::PosX,
            Self::PosZ => Self::NegZ,
            Self::NegZ => Self::PosZ,
        }
    }
}

/// Axis-aligned rectangular walkable region using half-open cell bounds
/// `[min_x, max_x) x [min_z, max_z)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NavRegion {
    pub id: RegionId,
    pub min_x: i32,
    pub min_z: i32,
    pub max_x: i32,
    pub max_z: i32,
}

impl NavRegion {
    /// Width of the region in cells.
    #[inline]
    pub const fn width(&self) -> i32 {
        self.max_x - self.min_x
    }

    /// Depth of the region in cells.
    #[inline]
    pub const fn depth(&self) -> i32 {
        self.max_z - self.min_z
    }

    /// Total number of walkable cells covered by this region.
    #[inline]
    pub const fn cell_count(&self) -> usize {
        (self.width() as usize) * (self.depth() as usize)
    }

    /// Returns `true` if `cell` lies within this region's half-open bounds.
    #[inline]
    pub const fn contains_cell(&self, cell: NavCellCoord) -> bool {
        cell.x >= self.min_x && cell.x < self.max_x && cell.z >= self.min_z && cell.z < self.max_z
    }

    /// World-space minimum corner `(x, z)` of this region.
    #[inline]
    pub fn world_min(&self, config: &NavBakeConfig) -> Vec2 {
        Vec2::new(
            config.origin.x + self.min_x as f32 * config.cell_size,
            config.origin.y + self.min_z as f32 * config.cell_size,
        )
    }

    /// World-space maximum corner `(x, z)` of this region.
    #[inline]
    pub fn world_max(&self, config: &NavBakeConfig) -> Vec2 {
        Vec2::new(
            config.origin.x + self.max_x as f32 * config.cell_size,
            config.origin.y + self.max_z as f32 * config.cell_size,
        )
    }

    /// World-space center `(x, z)` of this region.
    #[inline]
    pub fn world_center(&self, config: &NavBakeConfig) -> Vec2 {
        (self.world_min(config) + self.world_max(config)) * 0.5
    }
}

/// Directed adjacency portal connecting two neighboring walkable regions along a
/// contiguous shared grid edge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NavPortal {
    /// Source region owning this outgoing portal.
    pub from: RegionId,
    /// Destination adjacent region.
    pub to: RegionId,
    /// Side of `from` where the portal sits.
    pub edge: PortalEdge,
    /// Grid line coordinate of the shared boundary (`x` for `PosX`/`NegX`, `z` for `PosZ`/`NegZ`).
    pub boundary_coord: i32,
    /// Inclusive start cell index along the tangent axis.
    pub span_start: i32,
    /// Exclusive end cell index along the tangent axis.
    pub span_end: i32,
    /// World-space midpoint of the shared portal segment.
    pub midpoint: Vec2,
    /// World-space length of the shared portal segment.
    pub width: f32,
    /// Traversal cost between `from` and `to` region centers in world units.
    pub cost: f32,
}

impl NavPortal {
    /// Number of contiguous cells forming this portal opening.
    #[inline]
    pub const fn span_cells(&self) -> i32 {
        self.span_end - self.span_start
    }
}

/// Builder that turns a 2D walkability grid into a [`BakedNavMesh`].
#[derive(Debug, Clone)]
pub struct NavMeshBaker {
    width: i32,
    height: i32,
    walkable: Vec<bool>,
    config: NavBakeConfig,
}

impl NavMeshBaker {
    /// Creates a new baker initialized with all cells walkable.
    pub fn new(width: i32, height: i32, config: NavBakeConfig) -> Result<Self, NavBakeError> {
        if width <= 0 || height <= 0 {
            return Err(NavBakeError::InvalidDimensions { width, height });
        }
        config.validate()?;
        let len = (width as usize) * (height as usize);
        Ok(Self {
            width,
            height,
            walkable: vec![true; len],
            config,
        })
    }

    /// Creates a baker from a row-major (`z * width + x`) walkability slice.
    pub fn from_walkable_mask(
        width: i32,
        height: i32,
        walkable: &[bool],
        config: NavBakeConfig,
    ) -> Result<Self, NavBakeError> {
        if width <= 0 || height <= 0 {
            return Err(NavBakeError::InvalidDimensions { width, height });
        }
        config.validate()?;
        let expected = (width as usize) * (height as usize);
        if walkable.len() != expected {
            return Err(NavBakeError::MaskLengthMismatch {
                expected,
                actual: walkable.len(),
            });
        }
        Ok(Self {
            width,
            height,
            walkable: walkable.to_vec(),
            config,
        })
    }

    /// Grid width in cells.
    #[inline]
    pub const fn width(&self) -> i32 {
        self.width
    }

    /// Grid height (depth along `+Z`) in cells.
    #[inline]
    pub const fn height(&self) -> i32 {
        self.height
    }

    /// Returns `true` if `cell` lies within grid bounds.
    #[inline]
    pub const fn in_bounds(&self, cell: NavCellCoord) -> bool {
        cell.x >= 0 && cell.z >= 0 && cell.x < self.width && cell.z < self.height
    }

    /// Sets walkability for `cell`. Out-of-bounds cells are ignored.
    pub fn set_walkable(&mut self, cell: NavCellCoord, walkable: bool) {
        if let Some(idx) = self.cell_index(cell) {
            self.walkable[idx] = walkable;
        }
    }

    /// Sets walkability for all cells inside the inclusive range `[min_x..=max_x, min_z..=max_z]`.
    pub fn fill_rect(&mut self, min_x: i32, min_z: i32, max_x: i32, max_z: i32, walkable: bool) {
        let x0 = min_x.max(0);
        let z0 = min_z.max(0);
        let x1 = max_x.min(self.width - 1);
        let z1 = max_z.min(self.height - 1);
        if x0 > x1 || z0 > z1 {
            return;
        }
        for z in z0..=z1 {
            let row = (z * self.width) as usize;
            for x in x0..=x1 {
                self.walkable[row + x as usize] = walkable;
            }
        }
    }

    /// Returns `true` if `cell` is in bounds and marked walkable.
    #[inline]
    pub fn is_walkable(&self, cell: NavCellCoord) -> bool {
        self.cell_index(cell).is_some_and(|idx| self.walkable[idx])
    }

    /// Bakes the grid into maximal rectangular [`NavRegion`]s and builds the portal
    /// adjacency list.
    pub fn bake(&self) -> BakedNavMesh {
        let total = (self.width as usize) * (self.height as usize);
        let mut cell_region: Vec<Option<RegionId>> = vec![None; total];
        let mut regions: Vec<NavRegion> = Vec::new();
        let max_extent = if self.config.max_region_extent > 0 {
            self.config.max_region_extent
        } else {
            i32::MAX
        };

        for z in 0..self.height {
            for x in 0..self.width {
                let start_idx = self.raw_index(x, z);
                if !self.walkable[start_idx] || cell_region[start_idx].is_some() {
                    continue;
                }

                // Expand horizontally while cells are walkable and unassigned.
                let mut end_x = x;
                while end_x < self.width && (end_x - x) < max_extent {
                    let idx = self.raw_index(end_x, z);
                    if !self.walkable[idx] || cell_region[idx].is_some() {
                        break;
                    }
                    end_x += 1;
                }

                // Expand vertically while the entire row span stays walkable and unassigned.
                let mut end_z = z + 1;
                while end_z < self.height && (end_z - z) < max_extent {
                    let row_ok = (x..end_x).all(|cx| {
                        let idx = self.raw_index(cx, end_z);
                        self.walkable[idx] && cell_region[idx].is_none()
                    });
                    if !row_ok {
                        break;
                    }
                    end_z += 1;
                }

                let id = regions.len() as RegionId;
                regions.push(NavRegion {
                    id,
                    min_x: x,
                    min_z: z,
                    max_x: end_x,
                    max_z: end_z,
                });

                for rz in z..end_z {
                    let row = (rz * self.width) as usize;
                    for rx in x..end_x {
                        cell_region[row + rx as usize] = Some(id);
                    }
                }
            }
        }

        let centers: Vec<Vec2> = regions
            .iter()
            .map(|r| r.world_center(&self.config))
            .collect();
        let mut portals: Vec<Vec<NavPortal>> = vec![Vec::new(); regions.len()];

        for r in &regions {
            let out = &mut portals[r.id as usize];
            self.collect_vertical_portals(
                r,
                PortalEdge::PosX,
                r.max_x,
                &cell_region,
                &centers,
                out,
            );
            self.collect_vertical_portals(
                r,
                PortalEdge::NegX,
                r.min_x - 1,
                &cell_region,
                &centers,
                out,
            );
            self.collect_horizontal_portals(
                r,
                PortalEdge::PosZ,
                r.max_z,
                &cell_region,
                &centers,
                out,
            );
            self.collect_horizontal_portals(
                r,
                PortalEdge::NegZ,
                r.min_z - 1,
                &cell_region,
                &centers,
                out,
            );
        }

        BakedNavMesh {
            width: self.width,
            height: self.height,
            config: self.config,
            regions,
            portals,
            cell_region,
        }
    }

    fn collect_vertical_portals(
        &self,
        region: &NavRegion,
        edge: PortalEdge,
        neighbor_x: i32,
        cell_region: &[Option<RegionId>],
        centers: &[Vec2],
        out: &mut Vec<NavPortal>,
    ) {
        if neighbor_x < 0 || neighbor_x >= self.width {
            return;
        }
        let boundary_x = match edge {
            PortalEdge::PosX => region.max_x,
            PortalEdge::NegX => region.min_x,
            PortalEdge::PosZ | PortalEdge::NegZ => return,
        };
        let mut z = region.min_z;
        while z < region.max_z {
            let Some(neighbor) = cell_region[self.raw_index(neighbor_x, z)] else {
                z += 1;
                continue;
            };
            if neighbor == region.id {
                z += 1;
                continue;
            }
            let span_start = z;
            z += 1;
            while z < region.max_z && cell_region[self.raw_index(neighbor_x, z)] == Some(neighbor) {
                z += 1;
            }
            let span_end = z;
            let midpoint = Vec2::new(
                self.config.origin.x + boundary_x as f32 * self.config.cell_size,
                self.config.origin.y + (span_start + span_end) as f32 * 0.5 * self.config.cell_size,
            );
            let width = (span_end - span_start) as f32 * self.config.cell_size;
            let cost = centers[region.id as usize].distance(centers[neighbor as usize]);
            out.push(NavPortal {
                from: region.id,
                to: neighbor,
                edge,
                boundary_coord: boundary_x,
                span_start,
                span_end,
                midpoint,
                width,
                cost,
            });
        }
    }

    fn collect_horizontal_portals(
        &self,
        region: &NavRegion,
        edge: PortalEdge,
        neighbor_z: i32,
        cell_region: &[Option<RegionId>],
        centers: &[Vec2],
        out: &mut Vec<NavPortal>,
    ) {
        if neighbor_z < 0 || neighbor_z >= self.height {
            return;
        }
        let boundary_z = match edge {
            PortalEdge::PosZ => region.max_z,
            PortalEdge::NegZ => region.min_z,
            PortalEdge::PosX | PortalEdge::NegX => return,
        };
        let mut x = region.min_x;
        while x < region.max_x {
            let Some(neighbor) = cell_region[self.raw_index(x, neighbor_z)] else {
                x += 1;
                continue;
            };
            if neighbor == region.id {
                x += 1;
                continue;
            }
            let span_start = x;
            x += 1;
            while x < region.max_x && cell_region[self.raw_index(x, neighbor_z)] == Some(neighbor) {
                x += 1;
            }
            let span_end = x;
            let midpoint = Vec2::new(
                self.config.origin.x + (span_start + span_end) as f32 * 0.5 * self.config.cell_size,
                self.config.origin.y + boundary_z as f32 * self.config.cell_size,
            );
            let width = (span_end - span_start) as f32 * self.config.cell_size;
            let cost = centers[region.id as usize].distance(centers[neighbor as usize]);
            out.push(NavPortal {
                from: region.id,
                to: neighbor,
                edge,
                boundary_coord: boundary_z,
                span_start,
                span_end,
                midpoint,
                width,
                cost,
            });
        }
    }

    #[inline]
    fn cell_index(&self, cell: NavCellCoord) -> Option<usize> {
        if self.in_bounds(cell) {
            Some(self.raw_index(cell.x, cell.z))
        } else {
            None
        }
    }

    #[inline]
    const fn raw_index(&self, x: i32, z: i32) -> usize {
        (z * self.width + x) as usize
    }
}

/// Baked region-based navmesh with portal adjacency list and nearest-cell lookup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BakedNavMesh {
    width: i32,
    height: i32,
    config: NavBakeConfig,
    regions: Vec<NavRegion>,
    portals: Vec<Vec<NavPortal>>,
    cell_region: Vec<Option<RegionId>>,
}

impl BakedNavMesh {
    /// Grid width in cells.
    #[inline]
    pub const fn width(&self) -> i32 {
        self.width
    }

    /// Grid height (depth along `+Z`) in cells.
    #[inline]
    pub const fn height(&self) -> i32 {
        self.height
    }

    /// Configuration used when baking this navmesh.
    #[inline]
    pub const fn config(&self) -> &NavBakeConfig {
        &self.config
    }

    /// All baked walkable regions.
    #[inline]
    pub fn regions(&self) -> &[NavRegion] {
        &self.regions
    }

    /// Looks up a region by [`RegionId`].
    #[inline]
    pub fn region(&self, id: RegionId) -> Option<&NavRegion> {
        self.regions.get(id as usize)
    }

    /// Returns all outgoing directed portals for `region`.
    #[inline]
    pub fn portals_from(&self, region: RegionId) -> &[NavPortal] {
        self.portals
            .get(region as usize)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Total number of directed portal entries across all regions.
    pub fn portal_count(&self) -> usize {
        self.portals.iter().map(Vec::len).sum()
    }

    /// Total number of walkable cells represented in this navmesh.
    pub fn total_walkable_cells(&self) -> usize {
        self.regions.iter().map(NavRegion::cell_count).sum()
    }

    /// Returns `true` if `cell` lies within grid bounds.
    #[inline]
    pub const fn in_bounds(&self, cell: NavCellCoord) -> bool {
        cell.x >= 0 && cell.z >= 0 && cell.x < self.width && cell.z < self.height
    }

    /// Returns the [`RegionId`] covering `cell`, or `None` if blocked or out of bounds.
    #[inline]
    pub fn region_at_cell(&self, cell: NavCellCoord) -> Option<RegionId> {
        if !self.in_bounds(cell) {
            return None;
        }
        self.cell_region[(cell.z * self.width + cell.x) as usize]
    }

    /// Converts a world-space `(x, z)` coordinate to its containing grid cell.
    #[inline]
    pub fn cell_from_world(&self, pos: Vec2) -> NavCellCoord {
        let local = (pos - self.config.origin) / self.config.cell_size;
        NavCellCoord::new(local.x.floor() as i32, local.y.floor() as i32)
    }

    /// Returns the world-space center of `cell`.
    #[inline]
    pub fn cell_world_center(&self, cell: NavCellCoord) -> Vec2 {
        Vec2::new(
            self.config.origin.x + (cell.x as f32 + 0.5) * self.config.cell_size,
            self.config.origin.y + (cell.z as f32 + 0.5) * self.config.cell_size,
        )
    }

    /// Returns the [`RegionId`] containing world-space position `pos`.
    #[inline]
    pub fn region_at_world(&self, pos: Vec2) -> Option<RegionId> {
        self.region_at_cell(self.cell_from_world(pos))
    }

    /// Finds the exact nearest walkable cell to `target` using Euclidean distance.
    ///
    /// When `max_radius` is `Some(r)`, candidates must satisfy
    /// `target.distance_sq(cell) <= r * r` (in cells). Ties are broken
    /// deterministically by smaller `z`, then smaller `x`.
    pub fn nearest_walkable_cell(
        &self,
        target: NavCellCoord,
        max_radius: Option<i32>,
    ) -> Option<NavCellCoord> {
        if self.regions.is_empty() {
            return None;
        }
        if let Some(r) = max_radius
            && r < 0
        {
            return None;
        }
        if self.region_at_cell(target).is_some() {
            return Some(target);
        }

        if let Some(r) = max_radius {
            let max_dist_sq = (r as i64) * (r as i64);
            let x0 = target.x.saturating_sub(r).max(0);
            let x1 = target.x.saturating_add(r).min(self.width - 1);
            let z0 = target.z.saturating_sub(r).max(0);
            let z1 = target.z.saturating_add(r).min(self.height - 1);
            if x0 > x1 || z0 > z1 {
                return None;
            }
            let mut best: Option<(i64, NavCellCoord)> = None;
            for z in z0..=z1 {
                let row = (z * self.width) as usize;
                for x in x0..=x1 {
                    if self.cell_region[row + x as usize].is_none() {
                        continue;
                    }
                    let c = NavCellCoord::new(x, z);
                    let d2 = target.distance_sq(c);
                    if d2 <= max_dist_sq && is_better_candidate(best, d2, c) {
                        best = Some((d2, c));
                    }
                }
            }
            return best.map(|(_, c)| c);
        }

        // Unbounded exact search: expand Chebyshev rings from the clamped target point.
        let anchor = NavCellCoord::new(
            target.x.clamp(0, self.width - 1),
            target.z.clamp(0, self.height - 1),
        );
        if self.region_at_cell(anchor).is_some() {
            // Even when `target` is outside the grid, the clamped cell might not be
            // uniquely closest if we didn't check perpendicular distance, though for
            // any axis-aligned rectangle the clamped point strictly minimizes Euclidean
            // distance to all points in the grid!
            return Some(anchor);
        }

        let max_ring = (anchor.x)
            .max(self.width - 1 - anchor.x)
            .max(anchor.z)
            .max(self.height - 1 - anchor.z);
        let mut best: Option<(i64, NavCellCoord)> = None;

        for ring in 1..=max_ring {
            if let Some((best_d2, _)) = best {
                // `anchor` is `target` clamped to `[0, width-1] x [0, height-1]`, so any
                // in-bounds cell at Chebyshev distance >= `ring` from `anchor` is at least
                // `ring` further from `target` along at least one axis.
                let min_dx = (anchor.x as i64 - target.x as i64).abs();
                let min_dz = (anchor.z as i64 - target.z as i64).abs();
                let r = ring as i64;
                let dist_if_x = (min_dx + r) * (min_dx + r) + min_dz * min_dz;
                let dist_if_z = min_dx * min_dx + (min_dz + r) * (min_dz + r);
                if dist_if_x.min(dist_if_z) > best_d2 {
                    break;
                }
            }

            let x0 = (anchor.x - ring).max(0);
            let x1 = (anchor.x + ring).min(self.width - 1);
            let z0 = (anchor.z - ring).max(0);
            let z1 = (anchor.z + ring).min(self.height - 1);

            let top_z = anchor.z - ring;
            let bot_z = anchor.z + ring;
            let left_x = anchor.x - ring;
            let right_x = anchor.x + ring;

            if top_z >= 0 {
                self.scan_row_for_nearest(target, top_z, x0, x1, &mut best);
            }
            if bot_z < self.height && bot_z != top_z {
                self.scan_row_for_nearest(target, bot_z, x0, x1, &mut best);
            }
            let inner_z0 = z0.max(top_z + 1);
            let inner_z1 = z1.min(bot_z - 1);
            if inner_z0 <= inner_z1 {
                if left_x >= 0 {
                    self.scan_col_for_nearest(target, left_x, inner_z0, inner_z1, &mut best);
                }
                if right_x < self.width && right_x != left_x {
                    self.scan_col_for_nearest(target, right_x, inner_z0, inner_z1, &mut best);
                }
            }
        }

        best.map(|(_, c)| c)
    }

    /// Finds the nearest walkable cell to a world-space position `pos`.
    ///
    /// Returns `(cell, region_id, cell_world_center)`. When `max_world_distance` is
    /// `Some(dist)`, cells whose world center is farther than `dist` from `pos` are excluded.
    pub fn nearest_walkable_world(
        &self,
        pos: Vec2,
        max_world_distance: Option<f32>,
    ) -> Option<(NavCellCoord, RegionId, Vec2)> {
        let cell = self.cell_from_world(pos);
        let max_radius = match max_world_distance {
            Some(dist) if dist < 0.0 || !dist.is_finite() => return None,
            Some(dist) => Some((dist / self.config.cell_size).ceil() as i32 + 1),
            None => None,
        };
        let found = self.nearest_walkable_cell(cell, max_radius)?;
        let center = self.cell_world_center(found);
        if let Some(dist) = max_world_distance
            && center.distance(pos) > dist
        {
            return None;
        }
        let region = self.region_at_cell(found)?;
        Some((found, region, center))
    }

    /// Finds a minimum-cost region path from `start` to `goal` using A* over the
    /// portal adjacency list.
    pub fn find_region_path(&self, start: RegionId, goal: RegionId) -> Option<Vec<RegionId>> {
        let start_region = self.region(start)?;
        let goal_region = self.region(goal)?;
        if start == goal {
            return Some(vec![start]);
        }

        let goal_center = goal_region.world_center(&self.config);
        let mut open = BinaryHeap::new();
        let mut came_from: HashMap<RegionId, RegionId> = HashMap::new();
        let mut g_score: HashMap<RegionId, f32> = HashMap::new();

        g_score.insert(start, 0.0);
        open.push(RegionOpenNode {
            region: start,
            f_score: start_region
                .world_center(&self.config)
                .distance(goal_center),
        });

        while let Some(RegionOpenNode { region: cur, .. }) = open.pop() {
            if cur == goal {
                let mut path = vec![cur];
                let mut p = cur;
                while let Some(&prev) = came_from.get(&p) {
                    path.push(prev);
                    p = prev;
                }
                path.reverse();
                return Some(path);
            }
            let cur_g = g_score[&cur];
            for portal in self.portals_from(cur) {
                let next = portal.to;
                let tentative_g = cur_g + portal.cost;
                let prev_best = g_score.get(&next).copied().unwrap_or(f32::INFINITY);
                if tentative_g < prev_best {
                    came_from.insert(next, cur);
                    g_score.insert(next, tentative_g);
                    let h = self.regions[next as usize]
                        .world_center(&self.config)
                        .distance(goal_center);
                    open.push(RegionOpenNode {
                        region: next,
                        f_score: tentative_g + h,
                    });
                }
            }
        }

        None
    }

    fn scan_row_for_nearest(
        &self,
        target: NavCellCoord,
        z: i32,
        x0: i32,
        x1: i32,
        best: &mut Option<(i64, NavCellCoord)>,
    ) {
        let row = (z * self.width) as usize;
        for x in x0..=x1 {
            if self.cell_region[row + x as usize].is_none() {
                continue;
            }
            let c = NavCellCoord::new(x, z);
            let d2 = target.distance_sq(c);
            if is_better_candidate(*best, d2, c) {
                *best = Some((d2, c));
            }
        }
    }

    fn scan_col_for_nearest(
        &self,
        target: NavCellCoord,
        x: i32,
        z0: i32,
        z1: i32,
        best: &mut Option<(i64, NavCellCoord)>,
    ) {
        for z in z0..=z1 {
            if self.cell_region[(z * self.width + x) as usize].is_none() {
                continue;
            }
            let c = NavCellCoord::new(x, z);
            let d2 = target.distance_sq(c);
            if is_better_candidate(*best, d2, c) {
                *best = Some((d2, c));
            }
        }
    }
}

#[inline]
fn is_better_candidate(
    current: Option<(i64, NavCellCoord)>,
    dist_sq: i64,
    cell: NavCellCoord,
) -> bool {
    match current {
        None => true,
        Some((best_d2, best_cell)) => {
            dist_sq < best_d2
                || (dist_sq == best_d2
                    && (cell.z < best_cell.z || (cell.z == best_cell.z && cell.x < best_cell.x)))
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct RegionOpenNode {
    region: RegionId,
    f_score: f32,
}

impl PartialEq for RegionOpenNode {
    fn eq(&self, other: &Self) -> bool {
        self.region == other.region && self.f_score.to_bits() == other.f_score.to_bits()
    }
}

impl Eq for RegionOpenNode {}

impl Ord for RegionOpenNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_score
            .total_cmp(&self.f_score)
            .then_with(|| self.region.cmp(&other.region))
    }
}

impl PartialOrd for RegionOpenNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_grid_merges_into_single_region_without_portals() {
        let baker = NavMeshBaker::new(8, 6, NavBakeConfig::default()).unwrap();
        let mesh = baker.bake();

        assert_eq!(mesh.regions().len(), 1);
        assert_eq!(mesh.portal_count(), 0);
        assert_eq!(mesh.total_walkable_cells(), 48);

        let r = mesh.regions()[0];
        assert_eq!((r.min_x, r.min_z, r.max_x, r.max_z), (0, 0, 8, 6));
        assert_eq!(
            r.world_center(&NavBakeConfig::default()),
            Vec2::new(4.0, 3.0)
        );
    }

    #[test]
    fn all_blocked_grid_produces_empty_navmesh() {
        let baker =
            NavMeshBaker::from_walkable_mask(4, 4, &[false; 16], NavBakeConfig::default()).unwrap();
        let mesh = baker.bake();

        assert!(mesh.regions().is_empty());
        assert_eq!(mesh.total_walkable_cells(), 0);
        assert_eq!(mesh.portal_count(), 0);
        assert_eq!(
            mesh.nearest_walkable_cell(NavCellCoord::new(1, 1), None),
            None
        );
        assert_eq!(mesh.region_at_world(Vec2::new(1.5, 1.5)), None);
        assert_eq!(mesh.find_region_path(0, 0), None);
    }

    #[test]
    fn two_rooms_with_doorway_generate_symmetric_portals() {
        // 7x5 grid: wall at x=3 except doorway at z=2.
        let mut baker = NavMeshBaker::new(7, 5, NavBakeConfig::default()).unwrap();
        baker.fill_rect(3, 0, 3, 4, false);
        baker.set_walkable(NavCellCoord::new(3, 2), true);

        let mesh = baker.bake();
        let left = mesh.region_at_cell(NavCellCoord::new(1, 2)).unwrap();
        let right = mesh.region_at_cell(NavCellCoord::new(5, 2)).unwrap();
        assert_ne!(left, right);

        let path = mesh.find_region_path(left, right).unwrap();
        assert_eq!(path.first().copied(), Some(left));
        assert_eq!(path.last().copied(), Some(right));
        assert!(path.len() >= 2);

        // Every outgoing portal must have a matching reverse portal on its target region.
        for r in mesh.regions() {
            for p in mesh.portals_from(r.id) {
                let has_reverse = mesh.portals_from(p.to).iter().any(|rev| {
                    rev.to == p.from
                        && rev.edge == p.edge.opposite()
                        && rev.boundary_coord == p.boundary_coord
                        && rev.span_start == p.span_start
                        && rev.span_end == p.span_end
                        && (rev.midpoint - p.midpoint).length() < 1e-5
                });
                assert!(has_reverse, "missing reverse portal for {p:?}");
            }
        }
    }

    #[test]
    fn disconnected_islands_have_no_path() {
        let mut baker = NavMeshBaker::new(6, 3, NavBakeConfig::default()).unwrap();
        baker.fill_rect(2, 0, 3, 2, false);

        let mesh = baker.bake();
        assert_eq!(mesh.regions().len(), 2);
        assert_eq!(mesh.portal_count(), 0);

        let a = mesh.region_at_cell(NavCellCoord::new(0, 1)).unwrap();
        let b = mesh.region_at_cell(NavCellCoord::new(5, 1)).unwrap();
        assert_eq!(mesh.find_region_path(a, b), None);
        assert_eq!(mesh.find_region_path(a, a), Some(vec![a]));
    }

    #[test]
    fn max_region_extent_subdivides_open_field_with_portals() {
        let config = NavBakeConfig {
            cell_size: 2.0,
            origin: Vec2::new(-4.0, 1.0),
            max_region_extent: 4,
        };
        let baker = NavMeshBaker::new(8, 8, config).unwrap();
        let mesh = baker.bake();

        assert_eq!(mesh.regions().len(), 4);
        assert_eq!(mesh.total_walkable_cells(), 64);
        for r in mesh.regions() {
            assert!(r.width() <= 4);
            assert!(r.depth() <= 4);
        }
        // 4 regions in a 2x2 grid -> 4 undirected edges -> 8 directed portals.
        assert_eq!(mesh.portal_count(), 8);
        for p in mesh.portals_from(0) {
            assert!((p.width - 8.0).abs() < 1e-5);
        }
    }

    #[test]
    fn nearest_walkable_cell_handles_blocked_out_of_bounds_and_radius() {
        let mut baker = NavMeshBaker::new(6, 6, NavBakeConfig::default()).unwrap();
        baker.fill_rect(1, 1, 4, 4, false);

        let mesh = baker.bake();
        // Already walkable cell returns itself.
        assert_eq!(
            mesh.nearest_walkable_cell(NavCellCoord::new(0, 0), None),
            Some(NavCellCoord::new(0, 0))
        );
        // Inside blocked core: (2, 1) is equidistant (2 cells) from (2, 0)? Wait: 1 cell north to (2, 0).
        assert_eq!(
            mesh.nearest_walkable_cell(NavCellCoord::new(2, 1), None),
            Some(NavCellCoord::new(2, 0))
        );
        // Deep inside blocked core with too-small radius returns None.
        assert_eq!(
            mesh.nearest_walkable_cell(NavCellCoord::new(2, 2), Some(1)),
            None
        );
        // With radius 2 from (2, 2), (2, 0) and (0, 2) tie at d^2 = 4; tie-break prefers smaller z.
        assert_eq!(
            mesh.nearest_walkable_cell(NavCellCoord::new(2, 2), Some(2)),
            Some(NavCellCoord::new(2, 0))
        );
        // Out-of-bounds target clamps cleanly.
        assert_eq!(
            mesh.nearest_walkable_cell(NavCellCoord::new(-3, 2), None),
            Some(NavCellCoord::new(0, 2))
        );
        // Negative radius is rejected.
        assert_eq!(
            mesh.nearest_walkable_cell(NavCellCoord::new(0, 0), Some(-1)),
            None
        );
    }

    #[test]
    fn nearest_walkable_world_respects_origin_and_cell_size() {
        let config = NavBakeConfig {
            cell_size: 2.0,
            origin: Vec2::new(10.0, 20.0),
            max_region_extent: 0,
        };
        let mut baker = NavMeshBaker::new(4, 4, config).unwrap();
        baker.set_walkable(NavCellCoord::new(0, 0), false);
        let mesh = baker.bake();

        // Point inside blocked (0, 0) cell center (11, 21).
        let (cell, region, center) = mesh
            .nearest_walkable_world(Vec2::new(11.0, 21.0), Some(3.0))
            .unwrap();
        assert_eq!(cell.distance_sq(NavCellCoord::new(0, 0)), 1);
        assert_eq!(mesh.region_at_cell(cell), Some(region));
        assert!((center - mesh.cell_world_center(cell)).length() < 1e-5);

        // Tight world distance rejects the neighbor whose center is 2.0 units away.
        assert_eq!(
            mesh.nearest_walkable_world(Vec2::new(11.0, 21.0), Some(1.5)),
            None
        );
    }

    #[test]
    fn validation_and_serde_round_trip() {
        assert_eq!(
            NavMeshBaker::new(0, 4, NavBakeConfig::default()).unwrap_err(),
            NavBakeError::InvalidDimensions {
                width: 0,
                height: 4
            }
        );
        assert_eq!(
            NavMeshBaker::from_walkable_mask(2, 2, &[true; 3], NavBakeConfig::default())
                .unwrap_err(),
            NavBakeError::MaskLengthMismatch {
                expected: 4,
                actual: 3
            }
        );
        assert_eq!(
            NavMeshBaker::new(
                2,
                2,
                NavBakeConfig {
                    cell_size: 0.0,
                    ..Default::default()
                }
            )
            .unwrap_err(),
            NavBakeError::InvalidCellSize { cell_size: 0.0 }
        );

        let mut baker = NavMeshBaker::new(5, 5, NavBakeConfig::default()).unwrap();
        baker.set_walkable(NavCellCoord::new(2, 2), false);
        let mesh = baker.bake();

        let json = serde_json::to_string(&mesh).unwrap();
        let restored: BakedNavMesh = serde_json::from_str(&json).unwrap();
        assert_eq!(mesh, restored);
    }
}
