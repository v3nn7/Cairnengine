//! Line-of-sight string-pulling and corner-rounding smoother for polyline paths on a 2D grid.
//!
//! This module provides:
//! - Exact supercover DDA grid line-of-sight checks ([`has_line_of_sight_grid`]) that prevent
//!   cutting diagonally across blocked corner pairs.
//! - Greedy line-of-sight string-pulling ([`string_pull_grid`]) to collapse redundant waypoints.
//! - Collinearity simplification ([`remove_collinear`]) and deduplication ([`deduplicate_path`]).
//! - Quadratic Bézier corner rounding ([`round_corners`]) and obstacle-aware rounding
//!   ([`round_corners_checked`]) that automatically shrinks or cancels a fillet when it would
//!   clip a blocked cell.
//! - Chaikin corner-cutting subdivision ([`chaikin_smooth`]) and uniform arc-length resampling
//!   ([`resample_path`]).
//! - A self-contained [`OccupancyGrid`] wrapper with world-space origin and cell size mapping.

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Epsilon used for floating-point tie-breaking during supercover grid traversal.
const DDA_TIE_EPS: f32 = 1.0e-5;

/// Configuration parameters for the combined path smoothing pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PathSmoothConfig {
    /// Maximum fillet trim distance (in grid or world units) along each edge adjacent to a corner.
    ///
    /// Actual trim distance at a corner is clamped to at most `0.45` times the length of each
    /// incident segment so neighboring fillets never overlap. Set to `0.0` to disable rounding.
    pub corner_radius: f32,
    /// Number of line segments used to approximate each rounded corner curve.
    ///
    /// Values of `0` disable corner rounding.
    pub corner_segments: usize,
    /// Consecutive points closer than this distance are collapsed during cleanup.
    pub min_point_distance: f32,
    /// Perpendicular distance / cross-product tolerance for removing nearly collinear vertices.
    pub collinear_epsilon: f32,
    /// Maximum number of halving retries when an obstacle-aware fillet clips a blocked cell.
    pub corner_backoff_steps: usize,
}

impl Default for PathSmoothConfig {
    fn default() -> Self {
        Self {
            corner_radius: 0.35,
            corner_segments: 4,
            min_point_distance: 1.0e-4,
            collinear_epsilon: 1.0e-4,
            corner_backoff_steps: 4,
        }
    }
}

/// A 2D occupancy grid mapping world-space coordinates to walkable/blocked cells.
///
/// Cell `(x, y)` spans `[origin.x + x * cell_size, origin.x + (x + 1) * cell_size)` on X and
/// `[origin.y + y * cell_size, origin.y + (y + 1) * cell_size)` on Y.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OccupancyGrid {
    width: usize,
    height: usize,
    cell_size: f32,
    origin: Vec2,
    walkable: Vec<bool>,
}

impl OccupancyGrid {
    /// Creates a new all-walkable occupancy grid.
    ///
    /// Non-positive or non-finite `cell_size` values are clamped to `1.0`.
    #[must_use]
    pub fn new(width: usize, height: usize, cell_size: f32, origin: Vec2) -> Self {
        let cell_size = if cell_size.is_finite() && cell_size > 0.0 {
            cell_size
        } else {
            1.0
        };
        let origin = if origin.is_finite() {
            origin
        } else {
            Vec2::ZERO
        };
        Self {
            width,
            height,
            cell_size,
            origin,
            walkable: vec![true; width.saturating_mul(height)],
        }
    }

    /// Creates an occupancy grid from a row-major `walkable` buffer of length `width * height`.
    ///
    /// Returns `None` if `walkable.len() != width * height`.
    #[must_use]
    pub fn from_walkable(
        width: usize,
        height: usize,
        cell_size: f32,
        origin: Vec2,
        walkable: Vec<bool>,
    ) -> Option<Self> {
        let expected = width.checked_mul(height)?;
        if walkable.len() != expected {
            return None;
        }
        let cell_size = if cell_size.is_finite() && cell_size > 0.0 {
            cell_size
        } else {
            1.0
        };
        let origin = if origin.is_finite() {
            origin
        } else {
            Vec2::ZERO
        };
        Some(Self {
            width,
            height,
            cell_size,
            origin,
            walkable,
        })
    }

    /// Grid width in cells.
    #[must_use]
    pub fn width(&self) -> usize {
        self.width
    }

    /// Grid height in cells.
    #[must_use]
    pub fn height(&self) -> usize {
        self.height
    }

    /// World-space side length of one cell.
    #[must_use]
    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }

    /// World-space coordinate of cell `(0, 0)`'s minimum corner.
    #[must_use]
    pub fn origin(&self) -> Vec2 {
        self.origin
    }

    /// Returns `true` if cell `(x, y)` lies inside `[0, width) × [0, height)`.
    #[must_use]
    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height
    }

    /// Returns `true` if cell `(x, y)` is in bounds and walkable.
    #[must_use]
    pub fn is_walkable(&self, x: i32, y: i32) -> bool {
        if !self.in_bounds(x, y) {
            return false;
        }
        let idx = (y as usize) * self.width + (x as usize);
        self.walkable[idx]
    }

    /// Sets walkability for cell `(x, y)`. Returns `false` if `(x, y)` is out of bounds.
    pub fn set_walkable(&mut self, x: i32, y: i32, is_walkable: bool) -> bool {
        if !self.in_bounds(x, y) {
            return false;
        }
        let idx = (y as usize) * self.width + (x as usize);
        self.walkable[idx] = is_walkable;
        true
    }

    /// Converts a world-space position into continuous grid-space coordinates.
    #[must_use]
    pub fn world_to_grid(&self, world: Vec2) -> Vec2 {
        (world - self.origin) / self.cell_size
    }

    /// Converts a continuous grid-space position into world-space coordinates.
    #[must_use]
    pub fn grid_to_world(&self, grid: Vec2) -> Vec2 {
        grid * self.cell_size + self.origin
    }

    /// Converts a world-space position into integer cell coordinates `(x, y)`.
    #[must_use]
    pub fn world_to_cell(&self, world: Vec2) -> (i32, i32) {
        let g = self.world_to_grid(world);
        (g.x.floor() as i32, g.y.floor() as i32)
    }

    /// Returns the world-space center of cell `(x, y)`.
    #[must_use]
    pub fn cell_center_world(&self, x: i32, y: i32) -> Vec2 {
        self.grid_to_world(Vec2::new(x as f32 + 0.5, y as f32 + 0.5))
    }

    /// Returns `true` if the straight world-space segment from `a` to `b` passes exclusively
    /// through walkable cells (supercover traversal).
    #[must_use]
    pub fn has_line_of_sight(&self, a: Vec2, b: Vec2) -> bool {
        has_line_of_sight_grid(self.world_to_grid(a), self.world_to_grid(b), |x, y| {
            self.is_walkable(x, y)
        })
    }

    /// Applies greedy line-of-sight string-pulling to a world-space polyline path.
    #[must_use]
    pub fn string_pull(&self, path: &[Vec2]) -> Vec<Vec2> {
        let grid_path: Vec<Vec2> = path.iter().map(|&p| self.world_to_grid(p)).collect();
        string_pull_grid(&grid_path, |x, y| self.is_walkable(x, y))
            .into_iter()
            .map(|p| self.grid_to_world(p))
            .collect()
    }

    /// Runs the full smoothing pipeline (cleanup, string-pulling, collinearity removal,
    /// obstacle-aware corner rounding) on a world-space polyline path.
    ///
    /// `config.corner_radius`, `config.min_point_distance`, and `config.collinear_epsilon`
    /// are interpreted in world units.
    #[must_use]
    pub fn smooth_path(&self, path: &[Vec2], config: &PathSmoothConfig) -> Vec<Vec2> {
        let inv = 1.0 / self.cell_size;
        let grid_config = PathSmoothConfig {
            corner_radius: config.corner_radius * inv,
            corner_segments: config.corner_segments,
            min_point_distance: config.min_point_distance * inv,
            collinear_epsilon: config.collinear_epsilon * inv,
            corner_backoff_steps: config.corner_backoff_steps,
        };
        let grid_path: Vec<Vec2> = path.iter().map(|&p| self.world_to_grid(p)).collect();
        smooth_path_grid(&grid_path, &grid_config, |x, y| self.is_walkable(x, y))
            .into_iter()
            .map(|p| self.grid_to_world(p))
            .collect()
    }
}

/// Checks whether the straight line segment from `a` to `b` in continuous grid-space passes
/// exclusively through walkable cells.
///
/// Uses an exact supercover DDA traversal: when the ray crosses a grid vertex exactly
/// (within a small tie epsilon), both orthogonally adjacent cells are checked so a path
/// cannot squeeze diagonally between two touching blocked cells.
///
/// Returns `false` if either endpoint is non-finite or lies in a blocked cell.
#[must_use]
pub fn has_line_of_sight_grid(a: Vec2, b: Vec2, is_walkable: impl Fn(i32, i32) -> bool) -> bool {
    if !a.is_finite() || !b.is_finite() {
        return false;
    }

    let mut ix = a.x.floor() as i32;
    let mut iy = a.y.floor() as i32;
    let ex = b.x.floor() as i32;
    let ey = b.y.floor() as i32;

    if !is_walkable(ix, iy) {
        return false;
    }
    if ix == ex && iy == ey {
        return true;
    }

    let dx = b.x - a.x;
    let dy = b.y - a.y;

    let step_x: i32 = if dx > 0.0 {
        1
    } else if dx < 0.0 {
        -1
    } else {
        0
    };
    let step_y: i32 = if dy > 0.0 {
        1
    } else if dy < 0.0 {
        -1
    } else {
        0
    };

    let t_delta_x = if step_x != 0 {
        (1.0 / dx).abs()
    } else {
        f32::INFINITY
    };
    let t_delta_y = if step_y != 0 {
        (1.0 / dy).abs()
    } else {
        f32::INFINITY
    };

    let mut t_max_x = if step_x > 0 {
        ((ix + 1) as f32 - a.x) / dx
    } else if step_x < 0 {
        (ix as f32 - a.x) / dx
    } else {
        f32::INFINITY
    };

    let mut t_max_y = if step_y > 0 {
        ((iy + 1) as f32 - a.y) / dy
    } else if step_y < 0 {
        (iy as f32 - a.y) / dy
    } else {
        f32::INFINITY
    };

    let max_steps = (ex.saturating_sub(ix).unsigned_abs() as u64)
        .saturating_add(ey.saturating_sub(iy).unsigned_abs() as u64)
        .saturating_add(2);

    for _ in 0..max_steps {
        if ix == ex && iy == ey {
            return true;
        }

        if step_x != 0 && step_y != 0 && (t_max_x - t_max_y).abs() <= DDA_TIE_EPS {
            // Supercover vertex crossing: both side cells must be walkable.
            let next_x = ix + step_x;
            let next_y = iy + step_y;
            let x_in_range = (step_x > 0 && next_x <= ex) || (step_x < 0 && next_x >= ex);
            let y_in_range = (step_y > 0 && next_y <= ey) || (step_y < 0 && next_y >= ey);
            if !x_in_range && !y_in_range {
                return true;
            }
            if !is_walkable(next_x, iy) || !is_walkable(ix, next_y) {
                return false;
            }
            ix = next_x;
            iy = next_y;
            t_max_x += t_delta_x;
            t_max_y += t_delta_y;
        } else if t_max_x < t_max_y {
            let next_x = ix + step_x;
            if (step_x > 0 && next_x > ex) || (step_x < 0 && next_x < ex) {
                return true;
            }
            ix = next_x;
            t_max_x += t_delta_x;
        } else {
            let next_y = iy + step_y;
            if (step_y > 0 && next_y > ey) || (step_y < 0 && next_y < ey) {
                return true;
            }
            iy = next_y;
            t_max_y += t_delta_y;
        }

        if !is_walkable(ix, iy) {
            return false;
        }
    }

    is_walkable(ex, ey)
}

/// Removes consecutive points closer than `epsilon` while keeping the start and end points.
#[must_use]
pub fn deduplicate_path(path: &[Vec2], epsilon: f32) -> Vec<Vec2> {
    if path.len() <= 1 {
        return path.to_vec();
    }
    let eps = if epsilon.is_finite() && epsilon > 0.0 {
        epsilon
    } else {
        0.0
    };
    let eps_sq = eps * eps;

    let mut out = Vec::with_capacity(path.len());
    out.push(path[0]);
    for &pt in &path[1..path.len() - 1] {
        if out
            .last()
            .is_some_and(|&prev| prev.distance_squared(pt) > eps_sq)
        {
            out.push(pt);
        }
    }
    let last = path[path.len() - 1];
    if out
        .last()
        .is_some_and(|&prev| prev.distance_squared(last) > eps_sq)
    {
        out.push(last);
    } else if out.len() > 1 {
        // Keep exact final endpoint coordinate.
        *out.last_mut().expect("non-empty") = last;
    }
    out
}

/// Removes interior points that are collinear (within `epsilon` perpendicular distance) with
/// their immediate neighbors.
#[must_use]
pub fn remove_collinear(path: &[Vec2], epsilon: f32) -> Vec<Vec2> {
    if path.len() <= 2 {
        return path.to_vec();
    }
    let eps = if epsilon.is_finite() && epsilon > 0.0 {
        epsilon
    } else {
        0.0
    };

    let mut out = Vec::with_capacity(path.len());
    out.push(path[0]);
    for i in 1..path.len() - 1 {
        let prev = *out.last().expect("non-empty");
        let curr = path[i];
        let next = path[i + 1];
        if point_to_line_distance(prev, next, curr) > eps {
            out.push(curr);
        }
    }
    out.push(path[path.len() - 1]);
    out
}

/// Simplifies a grid-space polyline using greedy line-of-sight string-pulling.
///
/// Starting at the first waypoint, each iteration jumps to the farthest later waypoint that
/// has unobstructed line-of-sight according to [`has_line_of_sight_grid`]. If no waypoint
/// beyond the immediate next one is visible, it advances by one step so the original path
/// connectivity is always preserved.
#[must_use]
pub fn string_pull_grid(path: &[Vec2], is_walkable: impl Fn(i32, i32) -> bool) -> Vec<Vec2> {
    if path.len() <= 2 {
        return path.to_vec();
    }

    let mut out = Vec::with_capacity(path.len());
    let mut anchor = 0;
    out.push(path[anchor]);

    while anchor < path.len() - 1 {
        let mut farthest = anchor + 1;
        for candidate in (anchor + 2..path.len()).rev() {
            if has_line_of_sight_grid(path[anchor], path[candidate], &is_walkable) {
                farthest = candidate;
                break;
            }
        }
        out.push(path[farthest]);
        anchor = farthest;
    }

    out
}

/// Rounds interior corners of a polyline using quadratic Bézier fillets.
///
/// Each corner is trimmed back by `min(radius, 0.45 * len_in, 0.45 * len_out)` along both
/// incident segments so neighboring fillets never overlap or invert.
///
/// When `radius <= 0.0` or `segments == 0`, the input polyline is returned unchanged.
#[must_use]
pub fn round_corners(path: &[Vec2], radius: f32, segments: usize) -> Vec<Vec2> {
    if path.len() <= 2 || !radius.is_finite() || radius <= 0.0 || segments == 0 {
        return path.to_vec();
    }

    let mut out = Vec::with_capacity(path.len() * segments.max(1));
    out.push(path[0]);

    for i in 1..path.len() - 1 {
        let prev = path[i - 1];
        let corner = path[i];
        let next = path[i + 1];

        let to_prev = prev - corner;
        let to_next = next - corner;
        let len_prev = to_prev.length();
        let len_next = to_next.length();

        if len_prev <= 1.0e-6 || len_next <= 1.0e-6 {
            continue;
        }

        let trim = radius.min(0.45 * len_prev).min(0.45 * len_next);
        if trim <= 1.0e-6 {
            out.push(corner);
            continue;
        }

        let dir_prev = to_prev / len_prev;
        let dir_next = to_next / len_next;

        // Skip rounding when the corner is essentially straight.
        if dir_prev.dot(dir_next) < -0.9995 {
            out.push(corner);
            continue;
        }

        let entry = corner + dir_prev * trim;
        let exit = corner + dir_next * trim;

        out.push(entry);
        for s in 1..segments {
            let t = s as f32 / segments as f32;
            out.push(quad_bezier(entry, corner, exit, t));
        }
        out.push(exit);
    }

    out.push(path[path.len() - 1]);
    out
}

/// Obstacle-aware quadratic Bézier corner rounding.
///
/// For each interior corner, attempts to place a fillet of radius `radius` with `segments`
/// subdivisions. If any segment of the fillet fails [`has_line_of_sight_grid`], the radius is
/// halved up to `backoff_steps` times; if no safe fillet is found, the original sharp corner
/// is retained.
#[must_use]
pub fn round_corners_checked(
    path: &[Vec2],
    radius: f32,
    segments: usize,
    backoff_steps: usize,
    is_walkable: impl Fn(i32, i32) -> bool,
) -> Vec<Vec2> {
    if path.len() <= 2 || !radius.is_finite() || radius <= 0.0 || segments == 0 {
        return path.to_vec();
    }

    let mut out = Vec::with_capacity(path.len() * segments.max(1));
    out.push(path[0]);

    for i in 1..path.len() - 1 {
        let prev = path[i - 1];
        let corner = path[i];
        let next = path[i + 1];

        let to_prev = prev - corner;
        let to_next = next - corner;
        let len_prev = to_prev.length();
        let len_next = to_next.length();

        if len_prev <= 1.0e-6 || len_next <= 1.0e-6 {
            continue;
        }

        let dir_prev = to_prev / len_prev;
        let dir_next = to_next / len_next;

        if dir_prev.dot(dir_next) < -0.9995 {
            out.push(corner);
            continue;
        }

        let max_trim = radius.min(0.45 * len_prev).min(0.45 * len_next);
        let mut accepted: Option<Vec<Vec2>> = None;
        let mut attempt_trim = max_trim;

        for _ in 0..=backoff_steps {
            if attempt_trim <= 1.0e-6 {
                break;
            }
            let entry = corner + dir_prev * attempt_trim;
            let exit = corner + dir_next * attempt_trim;

            let mut arc = Vec::with_capacity(segments + 1);
            arc.push(entry);
            for s in 1..segments {
                let t = s as f32 / segments as f32;
                arc.push(quad_bezier(entry, corner, exit, t));
            }
            arc.push(exit);

            let clear = arc
                .windows(2)
                .all(|w| has_line_of_sight_grid(w[0], w[1], &is_walkable));
            if clear {
                accepted = Some(arc);
                break;
            }
            attempt_trim *= 0.5;
        }

        if let Some(arc) = accepted {
            out.extend(arc);
        } else {
            out.push(corner);
        }
    }

    out.push(path[path.len() - 1]);
    out
}

/// Applies Chaikin's corner-cutting subdivision for `iterations` passes, preserving the first
/// and last points.
#[must_use]
pub fn chaikin_smooth(path: &[Vec2], iterations: usize) -> Vec<Vec2> {
    if path.len() <= 2 || iterations == 0 {
        return path.to_vec();
    }

    let mut current = path.to_vec();
    for _ in 0..iterations {
        let mut next = Vec::with_capacity(current.len() * 2);
        next.push(current[0]);
        for w in current.windows(2) {
            next.push(w[0].lerp(w[1], 0.25));
            next.push(w[0].lerp(w[1], 0.75));
        }
        next.push(*current.last().expect("non-empty"));
        current = next;
    }
    current
}

/// Resamples a polyline to approximately uniform arc-length `spacing`, preserving the exact
/// start and end points.
///
/// Returns a clone of `path` when `path.len() <= 1`, `spacing <= 0.0`, or `spacing` is non-finite.
#[must_use]
pub fn resample_path(path: &[Vec2], spacing: f32) -> Vec<Vec2> {
    if path.len() <= 1 || !spacing.is_finite() || spacing <= 0.0 {
        return path.to_vec();
    }

    let total = path_length(path);
    if total <= spacing {
        return vec![path[0], path[path.len() - 1]];
    }

    let mut out = Vec::with_capacity((total / spacing).ceil() as usize + 1);
    out.push(path[0]);

    let mut dist_to_next = spacing;
    for w in path.windows(2) {
        let a = w[0];
        let b = w[1];
        let seg_len = a.distance(b);
        if seg_len <= 1.0e-7 {
            continue;
        }
        let dir = (b - a) / seg_len;
        let mut walked = 0.0;
        while walked + dist_to_next <= seg_len {
            walked += dist_to_next;
            out.push(a + dir * walked);
            dist_to_next = spacing;
        }
        dist_to_next -= seg_len - walked;
    }

    let last = path[path.len() - 1];
    if out.last().is_some_and(|&prev| prev.distance(last) > 1.0e-5) {
        out.push(last);
    } else if out.len() > 1 {
        *out.last_mut().expect("non-empty") = last;
    }
    out
}

/// Returns the total Euclidean length of a polyline path.
#[must_use]
pub fn path_length(path: &[Vec2]) -> f32 {
    path.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Runs the full grid-space smoothing pipeline:
/// 1. Deduplicate consecutive coincident points.
/// 2. Greedy line-of-sight string-pulling.
/// 3. Collinearity removal.
/// 4. Obstacle-aware quadratic Bézier corner rounding.
/// 5. Final deduplication.
#[must_use]
pub fn smooth_path_grid(
    path: &[Vec2],
    config: &PathSmoothConfig,
    is_walkable: impl Fn(i32, i32) -> bool,
) -> Vec<Vec2> {
    if path.len() <= 2 {
        return deduplicate_path(path, config.min_point_distance);
    }

    let clean = deduplicate_path(path, config.min_point_distance);
    let pulled = string_pull_grid(&clean, &is_walkable);
    let simplified = remove_collinear(&pulled, config.collinear_epsilon);
    let rounded = round_corners_checked(
        &simplified,
        config.corner_radius,
        config.corner_segments,
        config.corner_backoff_steps,
        &is_walkable,
    );
    deduplicate_path(&rounded, config.min_point_distance)
}

/// Evaluates a quadratic Bézier curve with control points `(p0, p1, p2)` at parameter `t`.
#[inline]
fn quad_bezier(p0: Vec2, p1: Vec2, p2: Vec2, t: f32) -> Vec2 {
    let u = 1.0 - t;
    p0 * (u * u) + p1 * (2.0 * u * t) + p2 * (t * t)
}

/// Perpendicular distance from `point` to the infinite line passing through `a` and `b`.
/// Falls back to `a.distance(point)` when `a` and `b` coincide.
#[inline]
fn point_to_line_distance(a: Vec2, b: Vec2, point: Vec2) -> f32 {
    let ab = b - a;
    let len = ab.length();
    if len <= 1.0e-7 {
        return a.distance(point);
    }
    ab.perp_dot(point - a).abs() / len
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: Vec2, b: Vec2, eps: f32) -> bool {
        a.distance(b) <= eps
    }

    #[test]
    fn occupancy_grid_bounds_and_mapping() {
        let mut grid = OccupancyGrid::new(4, 3, 2.0, Vec2::new(10.0, -4.0));
        assert_eq!(grid.width(), 4);
        assert_eq!(grid.height(), 3);
        assert!(grid.is_walkable(0, 0));
        assert!(grid.is_walkable(3, 2));
        assert!(!grid.is_walkable(-1, 0));
        assert!(!grid.is_walkable(4, 0));
        assert!(!grid.is_walkable(0, 3));

        assert!(grid.set_walkable(2, 1, false));
        assert!(!grid.is_walkable(2, 1));
        assert!(!grid.set_walkable(9, 9, false));

        let center = grid.cell_center_world(2, 1);
        assert!(approx_eq(center, Vec2::new(15.0, -1.0), 1.0e-5));
        assert_eq!(grid.world_to_cell(center), (2, 1));
    }

    #[test]
    fn occupancy_grid_from_walkable_validates_length() {
        assert!(OccupancyGrid::from_walkable(2, 2, 1.0, Vec2::ZERO, vec![true; 3]).is_none());
        let g = OccupancyGrid::from_walkable(2, 2, 1.0, Vec2::ZERO, vec![true, false, true, true])
            .expect("valid dimensions");
        assert!(!g.is_walkable(1, 0));
        assert!(g.is_walkable(0, 1));
    }

    #[test]
    fn los_open_grid_and_blocked_endpoints() {
        let mut grid = OccupancyGrid::new(6, 6, 1.0, Vec2::ZERO);
        assert!(grid.has_line_of_sight(Vec2::new(0.5, 0.5), Vec2::new(5.5, 5.5)));
        assert!(grid.has_line_of_sight(Vec2::new(0.5, 2.5), Vec2::new(5.5, 2.5)));
        assert!(grid.has_line_of_sight(Vec2::new(2.5, 0.5), Vec2::new(2.5, 5.5)));
        assert!(grid.has_line_of_sight(Vec2::new(1.2, 1.2), Vec2::new(1.8, 1.8)));

        grid.set_walkable(3, 3, false);
        assert!(!grid.has_line_of_sight(Vec2::new(0.5, 0.5), Vec2::new(5.5, 5.5)));
        assert!(!grid.has_line_of_sight(Vec2::new(3.5, 3.5), Vec2::new(5.5, 5.5)));
        assert!(!grid.has_line_of_sight(Vec2::new(0.5, 0.5), Vec2::new(3.5, 3.5)));

        // Non-finite inputs must return false.
        assert!(!grid.has_line_of_sight(Vec2::new(f32::NAN, 0.5), Vec2::new(1.5, 1.5)));
        assert!(!grid.has_line_of_sight(Vec2::new(0.5, 0.5), Vec2::new(f32::INFINITY, 1.5)));
    }

    #[test]
    fn los_blocks_diagonal_corner_squeeze() {
        let mut grid = OccupancyGrid::new(4, 4, 1.0, Vec2::ZERO);
        // Diagonal wall pair touching at vertex (2, 2).
        grid.set_walkable(1, 2, false);
        grid.set_walkable(2, 1, false);
        assert!(!grid.has_line_of_sight(Vec2::new(1.5, 1.5), Vec2::new(2.5, 2.5)));
        // Symmetric direction.
        assert!(!grid.has_line_of_sight(Vec2::new(2.5, 2.5), Vec2::new(1.5, 1.5)));
    }

    #[test]
    fn string_pull_collapses_open_staircase() {
        let grid = OccupancyGrid::new(6, 6, 1.0, Vec2::ZERO);
        let path = vec![
            Vec2::new(0.5, 0.5),
            Vec2::new(1.5, 0.5),
            Vec2::new(1.5, 1.5),
            Vec2::new(2.5, 1.5),
            Vec2::new(2.5, 2.5),
            Vec2::new(3.5, 2.5),
            Vec2::new(3.5, 3.5),
        ];
        let pulled = grid.string_pull(&path);
        assert_eq!(pulled.len(), 2);
        assert_eq!(pulled[0], path[0]);
        assert_eq!(pulled[1], path[path.len() - 1]);
    }

    #[test]
    fn string_pull_respects_wall() {
        let mut grid = OccupancyGrid::new(6, 6, 1.0, Vec2::ZERO);
        for y in 0..4 {
            grid.set_walkable(2, y, false);
        }
        let path = vec![
            Vec2::new(0.5, 1.5),
            Vec2::new(1.5, 1.5),
            Vec2::new(1.5, 4.5),
            Vec2::new(3.5, 4.5),
            Vec2::new(3.5, 1.5),
            Vec2::new(4.5, 1.5),
        ];
        let pulled = grid.string_pull(&path);
        assert!(pulled.len() >= 3);
        assert_eq!(pulled[0], path[0]);
        assert_eq!(
            *pulled.last().expect("non-empty"),
            *path.last().expect("non-empty")
        );
        for w in pulled.windows(2) {
            assert!(grid.has_line_of_sight(w[0], w[1]));
        }
    }

    #[test]
    fn deduplicate_and_collinear_edge_cases() {
        assert!(deduplicate_path(&[], 0.01).is_empty());
        assert_eq!(deduplicate_path(&[Vec2::ZERO], 0.01), vec![Vec2::ZERO]);

        let dup = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0001, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 0.0002),
            Vec2::new(1.0, 0.0),
        ];
        let cleaned = deduplicate_path(&dup, 1.0e-3);
        assert_eq!(cleaned, vec![Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0)]);

        let col = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(2.0, 0.0),
            Vec2::new(2.0, 1.0),
            Vec2::new(2.0, 2.0),
        ];
        let simp = remove_collinear(&col, 1.0e-4);
        assert_eq!(
            simp,
            vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(2.0, 0.0),
                Vec2::new(2.0, 2.0),
            ]
        );
    }

    #[test]
    fn round_corners_produces_shorter_smooth_arc() {
        let path = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, 4.0),
        ];
        let rounded = round_corners(&path, 1.0, 4);
        assert!(rounded.len() > path.len());
        assert_eq!(rounded[0], path[0]);
        assert_eq!(*rounded.last().expect("non-empty"), path[2]);
        // Rounding a 90-degree corner strictly shortens the total path length.
        assert!(path_length(&rounded) < path_length(&path));

        // Zero radius / zero segments are no-ops.
        assert_eq!(round_corners(&path, 0.0, 4), path);
        assert_eq!(round_corners(&path, 1.0, 0), path);
    }

    #[test]
    fn round_corners_checked_avoids_obstacle() {
        let mut grid = OccupancyGrid::new(5, 5, 1.0, Vec2::ZERO);
        // Place a pillar right next to the inner corner so a wide arc would clip it.
        grid.set_walkable(1, 1, false);
        let path = vec![
            Vec2::new(0.5, 2.5),
            Vec2::new(2.5, 2.5),
            Vec2::new(2.5, 0.5),
        ];
        let rounded = round_corners_checked(&path, 1.5, 6, 6, |x, y| grid.is_walkable(x, y));
        for w in rounded.windows(2) {
            assert!(
                grid.has_line_of_sight(w[0], w[1]),
                "segment {:?} -> {:?} clipped obstacle",
                w[0],
                w[1]
            );
        }
    }

    #[test]
    fn chaikin_and_resample_preserve_endpoints() {
        let path = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, 4.0),
        ];
        let c = chaikin_smooth(&path, 2);
        assert!(c.len() > path.len());
        assert_eq!(c[0], path[0]);
        assert_eq!(*c.last().expect("non-empty"), path[2]);
        assert!(path_length(&c) < path_length(&path));

        let resampled = resample_path(&path, 1.0);
        assert_eq!(resampled.len(), 9);
        assert!(approx_eq(resampled[0], Vec2::new(0.0, 0.0), 1.0e-5));
        assert!(approx_eq(resampled[4], Vec2::new(4.0, 0.0), 1.0e-5));
        assert!(approx_eq(resampled[8], Vec2::new(4.0, 4.0), 1.0e-5));
    }

    #[test]
    fn smooth_path_pipeline_and_serde_roundtrip() {
        let grid = OccupancyGrid::new(10, 10, 0.5, Vec2::new(-2.0, -2.0));
        let cfg = PathSmoothConfig::default();
        let json = serde_json::to_string(&cfg).expect("serialize");
        let decoded: PathSmoothConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(cfg, decoded);

        let path = vec![
            grid.cell_center_world(0, 0),
            grid.cell_center_world(1, 0),
            grid.cell_center_world(2, 0),
            grid.cell_center_world(2, 1),
            grid.cell_center_world(2, 2),
            grid.cell_center_world(3, 2),
            grid.cell_center_world(4, 2),
        ];
        let smoothed = grid.smooth_path(&path, &cfg);
        assert!(smoothed.len() >= 2);
        assert!(approx_eq(smoothed[0], path[0], 1.0e-4));
        assert!(approx_eq(
            *smoothed.last().expect("non-empty"),
            *path.last().expect("non-empty"),
            1.0e-4
        ));
        assert!(path_length(&smoothed) <= path_length(&path));
    }
}
