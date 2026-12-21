//! Selection mask builder and Sobel / Jump-Flood silhouette outline compositor.
//!
//! This module provides CPU-side reference implementations for:
//! - Building and combining per-pixel [`SelectionMask`] buffers (from object IDs,
//!   predicates, or geometric primitives).
//! - Computing silhouette edge coverage via either 3x3 Sobel gradient detection
//!   ([`OutlineAlgorithm::Sobel`]) or the Jump Flooding Algorithm distance field
//!   ([`OutlineAlgorithm::JumpFlood`]).
//! - Compositing configurable colored outlines with outside, inside, or centered
//!   placement and optional depth-based occlusion attenuation onto RGBA8 or linear
//!   RGBA `f32` framebuffers.

use std::fmt;

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Edge-detection algorithm used to generate silhouette outline coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum OutlineAlgorithm {
    /// 3x3 Sobel gradient filter on the selection mask, optionally dilated.
    Sobel,
    /// Jump Flooding Algorithm (JFA) Euclidean distance field for smooth,
    /// arbitrary-thickness outlines.
    #[default]
    JumpFlood,
}

/// Where the outline band is positioned relative to the selection boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum OutlinePlacement {
    /// Draw the outline strictly outside the selected silhouette.
    #[default]
    Outside,
    /// Draw the outline strictly inside the selected silhouette.
    Inside,
    /// Center the outline across the silhouette boundary.
    Center,
}

/// Configuration for silhouette outline extraction and compositing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutlineConfig {
    /// Linear RGBA outline color in `[0.0, 1.0]` (HDR values > 1.0 allowed for RGB).
    pub color: [f32; 4],
    /// Outline thickness in pixels.
    pub thickness: f32,
    /// Soft anti-aliasing feather width in pixels (used by [`OutlineAlgorithm::JumpFlood`]).
    pub feather: f32,
    /// Edge extraction algorithm.
    pub algorithm: OutlineAlgorithm,
    /// Placement relative to the selection silhouette.
    pub placement: OutlinePlacement,
    /// Normalized Sobel gradient threshold in `[0.0, 1.0]` (used by [`OutlineAlgorithm::Sobel`]).
    pub sobel_threshold: f32,
    /// Opacity multiplier applied when a pixel is occluded by scene depth.
    pub occluded_alpha: f32,
}

impl Default for OutlineConfig {
    fn default() -> Self {
        Self {
            color: [1.0, 0.55, 0.05, 1.0],
            thickness: 2.0,
            feather: 1.0,
            algorithm: OutlineAlgorithm::JumpFlood,
            placement: OutlinePlacement::Outside,
            sobel_threshold: 0.15,
            occluded_alpha: 1.0,
        }
    }
}

impl OutlineConfig {
    /// Returns a copy with the specified linear RGBA color.
    #[must_use]
    pub fn with_color(mut self, color: [f32; 4]) -> Self {
        self.color = color;
        self
    }

    /// Returns a copy with the specified outline thickness in pixels.
    #[must_use]
    pub fn with_thickness(mut self, thickness: f32) -> Self {
        self.thickness = thickness;
        self
    }

    /// Returns a copy with the specified feather width in pixels.
    #[must_use]
    pub fn with_feather(mut self, feather: f32) -> Self {
        self.feather = feather;
        self
    }

    /// Returns a copy with the specified outline algorithm.
    #[must_use]
    pub fn with_algorithm(mut self, algorithm: OutlineAlgorithm) -> Self {
        self.algorithm = algorithm;
        self
    }

    /// Returns a copy with the specified outline placement.
    #[must_use]
    pub fn with_placement(mut self, placement: OutlinePlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Returns a copy with the specified Sobel threshold.
    #[must_use]
    pub fn with_sobel_threshold(mut self, threshold: f32) -> Self {
        self.sobel_threshold = threshold;
        self
    }

    /// Returns a copy with the specified occluded alpha multiplier.
    #[must_use]
    pub fn with_occluded_alpha(mut self, alpha: f32) -> Self {
        self.occluded_alpha = alpha;
        self
    }

    /// Returns a sanitized configuration with finite, non-negative parameters
    /// clamped to valid ranges.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let color = [
            sanitize_non_negative(self.color[0]),
            sanitize_non_negative(self.color[1]),
            sanitize_non_negative(self.color[2]),
            sanitize_unit(self.color[3]),
        ];
        Self {
            color,
            thickness: sanitize_non_negative(self.thickness),
            feather: sanitize_non_negative(self.feather),
            algorithm: self.algorithm,
            placement: self.placement,
            sobel_threshold: sanitize_unit(self.sobel_threshold),
            occluded_alpha: sanitize_unit(self.occluded_alpha),
        }
    }
}

/// Errors returned when mask or buffer dimensions do not match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutlineError {
    /// A mask or operation was given a zero width or height.
    ZeroDimensions,
    /// Two masks had incompatible pixel counts.
    DimensionMismatch {
        /// Expected element count.
        expected: usize,
        /// Actual element count.
        actual: usize,
    },
    /// A named buffer did not match the expected length.
    SizeMismatch {
        /// Buffer label for diagnostics.
        label: &'static str,
        /// Expected element count.
        expected: usize,
        /// Actual element count.
        actual: usize,
    },
}

impl fmt::Display for OutlineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroDimensions => write!(f, "outline buffer dimensions must be non-zero"),
            Self::DimensionMismatch { expected, actual } => {
                write!(
                    f,
                    "mask dimension mismatch: expected {expected} pixels, got {actual}"
                )
            }
            Self::SizeMismatch {
                label,
                expected,
                actual,
            } => write!(
                f,
                "{label} size mismatch: expected {expected} elements, got {actual}"
            ),
        }
    }
}

impl std::error::Error for OutlineError {}

/// Single-channel 8-bit selection mask (`0` = unselected, `255` = selected).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionMask {
    /// Mask width in pixels.
    pub width: u32,
    /// Mask height in pixels.
    pub height: u32,
    /// Row-major coverage bytes of length `width * height`.
    pub data: Vec<u8>,
}

impl SelectionMask {
    /// Creates an empty (all-zero) selection mask with the given dimensions.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize) * (height as usize);
        Self {
            width,
            height,
            data: vec![0; len],
        }
    }

    /// Creates a selection mask from raw row-major coverage bytes.
    pub fn from_raw(width: u32, height: u32, data: Vec<u8>) -> Result<Self, OutlineError> {
        let expected = (width as usize) * (height as usize);
        if data.len() != expected {
            return Err(OutlineError::DimensionMismatch {
                expected,
                actual: data.len(),
            });
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    /// Builds a binary selection mask from a per-pixel object ID buffer.
    ///
    /// Pixels whose ID appears in `selected_ids` are set to `255`; all others are `0`.
    pub fn from_object_ids(
        width: u32,
        height: u32,
        object_ids: &[u32],
        selected_ids: &[u32],
    ) -> Result<Self, OutlineError> {
        let expected = (width as usize) * (height as usize);
        if object_ids.len() != expected {
            return Err(OutlineError::SizeMismatch {
                label: "object_ids",
                expected,
                actual: object_ids.len(),
            });
        }
        let data = object_ids
            .iter()
            .map(|id| if selected_ids.contains(id) { 255 } else { 0 })
            .collect();
        Ok(Self {
            width,
            height,
            data,
        })
    }

    /// Builds a binary selection mask using a coordinate predicate.
    #[must_use]
    pub fn from_predicate<F>(width: u32, height: u32, predicate: F) -> Self
    where
        F: Fn(u32, u32) -> bool,
    {
        let mut mask = Self::new(width, height);
        for y in 0..height {
            for x in 0..width {
                if predicate(x, y) {
                    mask.set(x, y, 255);
                }
            }
        }
        mask
    }

    /// Clears all pixels in the mask to `0`.
    pub fn clear(&mut self) {
        self.data.fill(0);
    }

    /// Fills an axis-aligned rectangle (clipped to mask bounds) with `value`.
    pub fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, value: u8) {
        let x_end = x.saturating_add(w).min(self.width);
        let y_end = y.saturating_add(h).min(self.height);
        for py in y.min(self.height)..y_end {
            let row = (py as usize) * (self.width as usize);
            for px in x.min(self.width)..x_end {
                self.data[row + px as usize] = value;
            }
        }
    }

    /// Fills a disk centered at `(cx, cy)` with the given `radius` and `value`.
    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, value: u8) {
        if radius < 0.0 || !radius.is_finite() {
            return;
        }
        let r2 = radius * radius;
        let center = Vec2::new(cx, cy);
        for y in 0..self.height {
            let row = (y as usize) * (self.width as usize);
            for x in 0..self.width {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                if p.distance_squared(center) <= r2 {
                    self.data[row + x as usize] = value;
                }
            }
        }
    }

    /// Sets the pixel value at `(x, y)` if within bounds.
    pub fn set(&mut self, x: u32, y: u32, value: u8) {
        if x < self.width && y < self.height {
            let idx = (y as usize) * (self.width as usize) + (x as usize);
            self.data[idx] = value;
        }
    }

    /// Gets the pixel value at `(x, y)`, or `0` if out of bounds.
    #[must_use]
    pub fn get(&self, x: u32, y: u32) -> u8 {
        if x < self.width && y < self.height {
            let idx = (y as usize) * (self.width as usize) + (x as usize);
            self.data[idx]
        } else {
            0
        }
    }

    /// Samples the mask in `[0.0, 1.0]` with coordinates clamped to mask bounds.
    #[must_use]
    pub fn get_clamped(&self, x: i32, y: i32) -> f32 {
        if self.width == 0 || self.height == 0 {
            return 0.0;
        }
        let cx = x.clamp(0, self.width as i32 - 1) as u32;
        let cy = y.clamp(0, self.height as i32 - 1) as u32;
        f32::from(self.get(cx, cy)) / 255.0
    }

    /// Combines two masks using pixel-wise maximum (union).
    pub fn union(&self, other: &Self) -> Result<Self, OutlineError> {
        self.ensure_same_dimensions(other)?;
        let data = self
            .data
            .iter()
            .zip(&other.data)
            .map(|(&a, &b)| a.max(b))
            .collect();
        Ok(Self {
            width: self.width,
            height: self.height,
            data,
        })
    }

    /// Combines two masks using pixel-wise minimum (intersection).
    pub fn intersect(&self, other: &Self) -> Result<Self, OutlineError> {
        self.ensure_same_dimensions(other)?;
        let data = self
            .data
            .iter()
            .zip(&other.data)
            .map(|(&a, &b)| a.min(b))
            .collect();
        Ok(Self {
            width: self.width,
            height: self.height,
            data,
        })
    }

    /// Subtracts `other` from `self` using saturating subtraction.
    pub fn subtract(&self, other: &Self) -> Result<Self, OutlineError> {
        self.ensure_same_dimensions(other)?;
        let data = self
            .data
            .iter()
            .zip(&other.data)
            .map(|(&a, &b)| a.saturating_sub(b))
            .collect();
        Ok(Self {
            width: self.width,
            height: self.height,
            data,
        })
    }

    /// Returns the number of pixels with value greater than `0`.
    #[must_use]
    pub fn selected_pixel_count(&self) -> usize {
        self.data.iter().filter(|&&v| v > 0).count()
    }

    /// Returns `true` if no pixels are selected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.selected_pixel_count() == 0
    }

    /// Returns the inclusive pixel bounding box `[min_x, min_y, max_x, max_y]`
    /// of all non-zero pixels, or `None` if the mask is empty.
    #[must_use]
    pub fn bounding_box(&self) -> Option<[u32; 4]> {
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut found = false;

        for y in 0..self.height {
            let row = (y as usize) * (self.width as usize);
            for x in 0..self.width {
                if self.data[row + x as usize] > 0 {
                    found = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }

        found.then_some([min_x, min_y, max_x, max_y])
    }

    /// Dilates the mask by a circular kernel of the given pixel `radius`.
    #[must_use]
    pub fn dilate(&self, radius: u32) -> Self {
        if radius == 0 || self.width == 0 || self.height == 0 {
            return self.clone();
        }
        let r = radius as i32;
        let r2 = r * r;
        let mut out = Self::new(self.width, self.height);

        for y in 0..self.height as i32 {
            for x in 0..self.width as i32 {
                let mut max_val = 0u8;
                for dy in -r..=r {
                    let ny = y + dy;
                    if ny < 0 || ny >= self.height as i32 {
                        continue;
                    }
                    for dx in -r..=r {
                        if dx * dx + dy * dy > r2 {
                            continue;
                        }
                        let nx = x + dx;
                        if nx < 0 || nx >= self.width as i32 {
                            continue;
                        }
                        max_val = max_val.max(self.get(nx as u32, ny as u32));
                        if max_val == 255 {
                            break;
                        }
                    }
                    if max_val == 255 {
                        break;
                    }
                }
                out.set(x as u32, y as u32, max_val);
            }
        }

        out
    }

    fn ensure_same_dimensions(&self, other: &Self) -> Result<(), OutlineError> {
        if self.width != other.width || self.height != other.height {
            return Err(OutlineError::DimensionMismatch {
                expected: self.data.len(),
                actual: other.data.len(),
            });
        }
        Ok(())
    }
}

/// Nearest-seed coordinate field computed by the Jump Flooding Algorithm (JFA).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JumpFloodField {
    /// Field width in pixels.
    pub width: u32,
    /// Field height in pixels.
    pub height: u32,
    /// Nearest seed coordinate `[x, y]` per pixel, or `[-1, -1]` if unset.
    pub seeds: Vec<[i32; 2]>,
}

const UNSET_SEED: [i32; 2] = [-1, -1];

impl JumpFloodField {
    /// Computes the nearest-seed field to pixels where `mask >= seed_threshold`.
    #[must_use]
    pub fn compute(mask: &SelectionMask, seed_threshold: u8) -> Self {
        Self::compute_with_predicate(mask.width, mask.height, |x, y| {
            mask.get(x, y) >= seed_threshold
        })
    }

    /// Computes the nearest-seed field to pixels where `mask < seed_threshold`.
    #[must_use]
    pub fn compute_inverted(mask: &SelectionMask, seed_threshold: u8) -> Self {
        Self::compute_with_predicate(mask.width, mask.height, |x, y| {
            mask.get(x, y) < seed_threshold
        })
    }

    fn compute_with_predicate<F>(width: u32, height: u32, is_seed: F) -> Self
    where
        F: Fn(u32, u32) -> bool,
    {
        let len = (width as usize) * (height as usize);
        let mut current = vec![UNSET_SEED; len];

        for y in 0..height {
            let row = (y as usize) * (width as usize);
            for x in 0..width {
                if is_seed(x, y) {
                    current[row + x as usize] = [x as i32, y as i32];
                }
            }
        }

        let max_dim = width.max(height);
        if max_dim <= 1 || len == 0 {
            return Self {
                width,
                height,
                seeds: current,
            };
        }

        let mut next = vec![UNSET_SEED; len];
        let mut step = (max_dim.next_power_of_two() / 2).max(1) as i32;
        let w = width as i32;
        let h = height as i32;

        // Standard JFA passes plus one trailing step-1 refinement (JFA+1).
        while step >= 1 {
            jfa_pass(w, h, step, &current, &mut next);
            std::mem::swap(&mut current, &mut next);
            if step == 1 {
                break;
            }
            step /= 2;
        }
        jfa_pass(w, h, 1, &current, &mut next);
        std::mem::swap(&mut current, &mut next);

        Self {
            width,
            height,
            seeds: current,
        }
    }

    /// Returns the nearest seed coordinate for `(x, y)`, if one exists.
    #[must_use]
    pub fn nearest_seed(&self, x: u32, y: u32) -> Option<[u32; 2]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let seed = self.seeds[(y as usize) * (self.width as usize) + (x as usize)];
        if seed == UNSET_SEED {
            None
        } else {
            Some([seed[0] as u32, seed[1] as u32])
        }
    }

    /// Returns the Euclidean distance in pixels from `(x, y)` to its nearest seed.
    ///
    /// Returns `f32::INFINITY` if no seed was present in the field.
    #[must_use]
    pub fn distance_at(&self, x: u32, y: u32) -> f32 {
        match self.nearest_seed(x, y) {
            Some([sx, sy]) => {
                Vec2::new(x as f32, y as f32).distance(Vec2::new(sx as f32, sy as f32))
            }
            None => f32::INFINITY,
        }
    }
}

fn jfa_pass(width: i32, height: i32, step: i32, src: &[[i32; 2]], dst: &mut [[i32; 2]]) {
    let w_usize = width as usize;
    for y in 0..height {
        let row = (y as usize) * w_usize;
        for x in 0..width {
            let mut best = src[row + x as usize];
            let mut best_dist_sq = if best == UNSET_SEED {
                i64::MAX
            } else {
                dist_sq_i64(x, y, best[0], best[1])
            };

            for dy in -1..=1 {
                let ny = y + dy * step;
                if ny < 0 || ny >= height {
                    continue;
                }
                let n_row = (ny as usize) * w_usize;
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x + dx * step;
                    if nx < 0 || nx >= width {
                        continue;
                    }
                    let candidate = src[n_row + nx as usize];
                    if candidate == UNSET_SEED {
                        continue;
                    }
                    let d2 = dist_sq_i64(x, y, candidate[0], candidate[1]);
                    if d2 < best_dist_sq {
                        best_dist_sq = d2;
                        best = candidate;
                    }
                }
            }

            dst[row + x as usize] = best;
        }
    }
}

#[inline]
fn dist_sq_i64(x0: i32, y0: i32, x1: i32, y1: i32) -> i64 {
    let dx = i64::from(x1 - x0);
    let dy = i64::from(y1 - y0);
    dx * dx + dy * dy
}

/// Computes normalized 3x3 Sobel edge magnitudes in `[0.0, 1.0]` for `mask`.
#[must_use]
pub fn compute_sobel_edges(mask: &SelectionMask) -> Vec<f32> {
    let w = mask.width;
    let h = mask.height;
    let len = (w as usize) * (h as usize);
    let mut out = vec![0.0f32; len];

    for y in 0..h as i32 {
        let row = (y as usize) * (w as usize);
        for x in 0..w as i32 {
            let tl = mask.get_clamped(x - 1, y - 1);
            let tc = mask.get_clamped(x, y - 1);
            let tr = mask.get_clamped(x + 1, y - 1);
            let ml = mask.get_clamped(x - 1, y);
            let mr = mask.get_clamped(x + 1, y);
            let bl = mask.get_clamped(x - 1, y + 1);
            let bc = mask.get_clamped(x, y + 1);
            let br = mask.get_clamped(x + 1, y + 1);

            let gx = -tl + tr - 2.0 * ml + 2.0 * mr - bl + br;
            let gy = -tl - 2.0 * tc - tr + bl + 2.0 * bc + br;
            let mag = (gx * gx + gy * gy).sqrt() / 4.0;
            out[row + x as usize] = mag.clamp(0.0, 1.0);
        }
    }

    out
}

/// Computes per-pixel outline coverage in `[0.0, 1.0]` using `config`.
#[must_use]
pub fn compute_outline_coverage(mask: &SelectionMask, config: &OutlineConfig) -> Vec<f32> {
    let cfg = config.sanitized();
    let len = (mask.width as usize) * (mask.height as usize);
    if len == 0 || cfg.thickness <= 0.0 || mask.is_empty() {
        return vec![0.0; len];
    }

    match cfg.algorithm {
        OutlineAlgorithm::Sobel => compute_sobel_coverage(mask, &cfg),
        OutlineAlgorithm::JumpFlood => compute_jump_flood_coverage(mask, &cfg),
    }
}

fn compute_sobel_coverage(mask: &SelectionMask, cfg: &OutlineConfig) -> Vec<f32> {
    let w = mask.width;
    let h = mask.height;
    let edges = compute_sobel_edges(mask);
    let threshold = cfg.sobel_threshold;

    let mut binary: Vec<f32> = edges
        .iter()
        .map(|&e| if e >= threshold { 1.0 } else { 0.0 })
        .collect();

    let extra_radius = (cfg.thickness - 1.0).max(0.0).ceil() as i32;
    if extra_radius > 0 {
        let r2 = extra_radius * extra_radius;
        let mut dilated = vec![0.0f32; binary.len()];
        for y in 0..h as i32 {
            let row = (y as usize) * (w as usize);
            for x in 0..w as i32 {
                let mut val = 0.0f32;
                for dy in -extra_radius..=extra_radius {
                    let ny = y + dy;
                    if ny < 0 || ny >= h as i32 {
                        continue;
                    }
                    let n_row = (ny as usize) * (w as usize);
                    for dx in -extra_radius..=extra_radius {
                        if dx * dx + dy * dy > r2 {
                            continue;
                        }
                        let nx = x + dx;
                        if nx < 0 || nx >= w as i32 {
                            continue;
                        }
                        val = val.max(binary[n_row + nx as usize]);
                        if val >= 1.0 {
                            break;
                        }
                    }
                    if val >= 1.0 {
                        break;
                    }
                }
                dilated[row + x as usize] = val;
            }
        }
        binary = dilated;
    }

    for (i, cov) in binary.iter_mut().enumerate() {
        let inside = mask.data[i] >= 128;
        let allowed = match cfg.placement {
            OutlinePlacement::Outside => !inside,
            OutlinePlacement::Inside => inside,
            OutlinePlacement::Center => true,
        };
        if !allowed {
            *cov = 0.0;
        }
    }

    binary
}

fn compute_jump_flood_coverage(mask: &SelectionMask, cfg: &OutlineConfig) -> Vec<f32> {
    let w = mask.width;
    let h = mask.height;
    let len = (w as usize) * (h as usize);
    let mut coverage = vec![0.0f32; len];

    let outer = matches!(
        cfg.placement,
        OutlinePlacement::Outside | OutlinePlacement::Center
    )
    .then(|| JumpFloodField::compute(mask, 128));

    let inner = matches!(
        cfg.placement,
        OutlinePlacement::Inside | OutlinePlacement::Center
    )
    .then(|| JumpFloodField::compute_inverted(mask, 128));

    let half_thickness = cfg.thickness * 0.5;
    let feather = cfg.feather;

    for y in 0..h {
        let row = (y as usize) * (w as usize);
        for x in 0..w {
            let idx = row + x as usize;
            let is_inside = mask.data[idx] >= 128;

            let dist = match cfg.placement {
                OutlinePlacement::Outside => {
                    if is_inside {
                        f32::INFINITY
                    } else {
                        outer
                            .as_ref()
                            .map_or(f32::INFINITY, |f| f.distance_at(x, y))
                    }
                }
                OutlinePlacement::Inside => {
                    if !is_inside {
                        f32::INFINITY
                    } else {
                        inner
                            .as_ref()
                            .map_or(f32::INFINITY, |f| f.distance_at(x, y))
                    }
                }
                OutlinePlacement::Center => {
                    if is_inside {
                        inner
                            .as_ref()
                            .map_or(f32::INFINITY, |f| f.distance_at(x, y))
                    } else {
                        outer
                            .as_ref()
                            .map_or(f32::INFINITY, |f| f.distance_at(x, y))
                    }
                }
            };

            let limit = match cfg.placement {
                OutlinePlacement::Center => half_thickness,
                OutlinePlacement::Outside | OutlinePlacement::Inside => cfg.thickness,
            };

            if !dist.is_finite() {
                coverage[idx] = 0.0;
            } else if feather <= 0.0 {
                coverage[idx] = if dist <= limit { 1.0 } else { 0.0 };
            } else {
                // Smooth falloff from 1.0 at `limit - feather * 0.5` to 0.0 at `limit + feather * 0.5`.
                let edge0 = (limit - feather * 0.5).max(0.0);
                let edge1 = limit + feather * 0.5;
                coverage[idx] = 1.0 - smoothstep(edge0, edge1, dist);
            }
        }
    }

    coverage
}

/// Summary statistics returned by outline compositing functions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineStats {
    /// Number of non-zero pixels in the input [`SelectionMask`].
    pub selected_pixels: usize,
    /// Number of pixels that received non-zero outline coverage.
    pub outlined_pixels: usize,
    /// Algorithm used to generate the outline.
    pub algorithm: OutlineAlgorithm,
}

/// Composites a silhouette outline onto a tightly-packed 8-bit sRGB/RGBA buffer.
pub fn composite_outline_rgba8(
    color_buffer: &mut [u8],
    mask: &SelectionMask,
    config: &OutlineConfig,
) -> Result<OutlineStats, OutlineError> {
    if mask.width == 0 || mask.height == 0 {
        return Err(OutlineError::ZeroDimensions);
    }
    let pixel_count = (mask.width as usize) * (mask.height as usize);
    let expected_bytes = pixel_count * 4;
    if color_buffer.len() != expected_bytes {
        return Err(OutlineError::SizeMismatch {
            label: "color_buffer",
            expected: expected_bytes,
            actual: color_buffer.len(),
        });
    }

    let cfg = config.sanitized();
    let coverage = compute_outline_coverage(mask, &cfg);
    let mut outlined_pixels = 0usize;

    for (i, &cov) in coverage.iter().enumerate() {
        let alpha = (cov * cfg.color[3]).clamp(0.0, 1.0);
        if alpha <= 0.0 {
            continue;
        }
        outlined_pixels += 1;
        let base = i * 4;
        let inv = 1.0 - alpha;

        let dst_r = f32::from(color_buffer[base]) / 255.0;
        let dst_g = f32::from(color_buffer[base + 1]) / 255.0;
        let dst_b = f32::from(color_buffer[base + 2]) / 255.0;
        let dst_a = f32::from(color_buffer[base + 3]) / 255.0;

        let out_r = cfg.color[0] * alpha + dst_r * inv;
        let out_g = cfg.color[1] * alpha + dst_g * inv;
        let out_b = cfg.color[2] * alpha + dst_b * inv;
        let out_a = alpha + dst_a * inv;

        color_buffer[base] = float_to_u8(out_r);
        color_buffer[base + 1] = float_to_u8(out_g);
        color_buffer[base + 2] = float_to_u8(out_b);
        color_buffer[base + 3] = float_to_u8(out_a);
    }

    Ok(OutlineStats {
        selected_pixels: mask.selected_pixel_count(),
        outlined_pixels,
        algorithm: cfg.algorithm,
    })
}

/// Composites a silhouette outline onto a linear HDR RGBA `f32` framebuffer.
pub fn composite_outline_rgba_f32(
    color_buffer: &mut [[f32; 4]],
    mask: &SelectionMask,
    config: &OutlineConfig,
) -> Result<OutlineStats, OutlineError> {
    if mask.width == 0 || mask.height == 0 {
        return Err(OutlineError::ZeroDimensions);
    }
    let pixel_count = (mask.width as usize) * (mask.height as usize);
    if color_buffer.len() != pixel_count {
        return Err(OutlineError::SizeMismatch {
            label: "color_buffer",
            expected: pixel_count,
            actual: color_buffer.len(),
        });
    }

    let cfg = config.sanitized();
    let coverage = compute_outline_coverage(mask, &cfg);
    let mut outlined_pixels = 0usize;

    for (i, &cov) in coverage.iter().enumerate() {
        let alpha = (cov * cfg.color[3]).clamp(0.0, 1.0);
        if alpha <= 0.0 {
            continue;
        }
        outlined_pixels += 1;
        blend_pixel_f32(&mut color_buffer[i], cfg.color, alpha);
    }

    Ok(OutlineStats {
        selected_pixels: mask.selected_pixel_count(),
        outlined_pixels,
        algorithm: cfg.algorithm,
    })
}

/// Composites a silhouette outline onto a linear RGBA `f32` framebuffer with
/// depth-based occlusion attenuation.
///
/// Wherever `selection_depth[i] > scene_depth[i]`, outline opacity is multiplied
/// by `config.occluded_alpha`.
pub fn composite_outline_rgba_f32_with_depth(
    color_buffer: &mut [[f32; 4]],
    mask: &SelectionMask,
    scene_depth: &[f32],
    selection_depth: &[f32],
    config: &OutlineConfig,
) -> Result<OutlineStats, OutlineError> {
    if mask.width == 0 || mask.height == 0 {
        return Err(OutlineError::ZeroDimensions);
    }
    let pixel_count = (mask.width as usize) * (mask.height as usize);
    if color_buffer.len() != pixel_count {
        return Err(OutlineError::SizeMismatch {
            label: "color_buffer",
            expected: pixel_count,
            actual: color_buffer.len(),
        });
    }
    if scene_depth.len() != pixel_count {
        return Err(OutlineError::SizeMismatch {
            label: "scene_depth",
            expected: pixel_count,
            actual: scene_depth.len(),
        });
    }
    if selection_depth.len() != pixel_count {
        return Err(OutlineError::SizeMismatch {
            label: "selection_depth",
            expected: pixel_count,
            actual: selection_depth.len(),
        });
    }

    let cfg = config.sanitized();
    let coverage = compute_outline_coverage(mask, &cfg);
    let mut outlined_pixels = 0usize;

    for (i, &cov) in coverage.iter().enumerate() {
        let occluded = selection_depth[i] > scene_depth[i];
        let depth_mult = if occluded { cfg.occluded_alpha } else { 1.0 };
        let alpha = (cov * cfg.color[3] * depth_mult).clamp(0.0, 1.0);
        if alpha <= 0.0 {
            continue;
        }
        outlined_pixels += 1;
        blend_pixel_f32(&mut color_buffer[i], cfg.color, alpha);
    }

    Ok(OutlineStats {
        selected_pixels: mask.selected_pixel_count(),
        outlined_pixels,
        algorithm: cfg.algorithm,
    })
}

#[inline]
fn blend_pixel_f32(dst: &mut [f32; 4], color: [f32; 4], alpha: f32) {
    let inv = 1.0 - alpha;
    dst[0] = color[0] * alpha + dst[0] * inv;
    dst[1] = color[1] * alpha + dst[1] * inv;
    dst[2] = color[2] * alpha + dst[2] * inv;
    dst[3] = alpha + dst[3] * inv;
}

#[inline]
fn float_to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() <= f32::EPSILON {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

#[inline]
fn sanitize_unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_mask_from_object_ids() {
        let ids = vec![0, 1, 2, 1, 3, 2, 0, 0, 4];
        let mask = SelectionMask::from_object_ids(3, 3, &ids, &[1, 4]).unwrap();
        assert_eq!(mask.selected_pixel_count(), 3);
        assert_eq!(mask.get(1, 0), 255);
        assert_eq!(mask.get(0, 1), 255);
        assert_eq!(mask.get(2, 2), 255);
        assert_eq!(mask.get(2, 0), 0);
        assert_eq!(mask.bounding_box(), Some([0, 0, 2, 2]));
    }

    #[test]
    fn selection_mask_boolean_ops() {
        let mut a = SelectionMask::new(8, 8);
        let mut b = SelectionMask::new(8, 8);
        a.fill_rect(1, 1, 4, 4, 255);
        b.fill_rect(3, 3, 4, 4, 255);

        let u = a.union(&b).unwrap();
        let i = a.intersect(&b).unwrap();
        let s = a.subtract(&b).unwrap();

        assert_eq!(i.selected_pixel_count(), 4);
        assert_eq!(u.selected_pixel_count(), 16 + 16 - 4);
        assert_eq!(s.selected_pixel_count(), 16 - 4);
    }

    #[test]
    fn selection_mask_circle_and_dilate() {
        let mut mask = SelectionMask::new(16, 16);
        mask.fill_circle(8.0, 8.0, 2.5, 255);
        let base_count = mask.selected_pixel_count();
        assert!(base_count > 0);
        let dilated = mask.dilate(2);
        assert!(dilated.selected_pixel_count() > base_count);
    }

    #[test]
    fn selection_mask_dimension_errors() {
        let err = SelectionMask::from_raw(4, 4, vec![0; 10]).unwrap_err();
        assert!(matches!(err, OutlineError::DimensionMismatch { .. }));

        let err = SelectionMask::from_object_ids(2, 2, &[1, 2], &[1]).unwrap_err();
        assert!(matches!(
            err,
            OutlineError::SizeMismatch {
                label: "object_ids",
                ..
            }
        ));
    }

    #[test]
    fn sobel_detects_rectangle_silhouette() {
        let mut mask = SelectionMask::new(16, 16);
        mask.fill_rect(5, 5, 6, 6, 255);

        let cfg = OutlineConfig::default()
            .with_algorithm(OutlineAlgorithm::Sobel)
            .with_placement(OutlinePlacement::Outside)
            .with_thickness(1.0);
        let cov = compute_outline_coverage(&mask, &cfg);

        // Far outside and deep inside must be zero.
        assert_eq!(cov[0], 0.0);
        assert_eq!(cov[7 * 16 + 7], 0.0);
        // Immediately outside the rectangle edge must be active.
        assert!(cov[5 * 16 + 4] > 0.0);
        assert!(cov[4 * 16 + 7] > 0.0);
    }

    #[test]
    fn jump_flood_exact_distance_single_seed() {
        let mut mask = SelectionMask::new(16, 16);
        mask.set(8, 8, 255);

        let field = JumpFloodField::compute(&mask, 128);
        assert_eq!(field.nearest_seed(8, 8), Some([8, 8]));
        assert!((field.distance_at(8, 8) - 0.0).abs() < 1e-5);
        assert!((field.distance_at(11, 12) - 5.0).abs() < 1e-5);
        assert!((field.distance_at(8, 0) - 8.0).abs() < 1e-5);
    }

    #[test]
    fn jump_flood_placement_modes() {
        let mut mask = SelectionMask::new(24, 24);
        mask.fill_rect(8, 8, 8, 8, 255);

        let outside = compute_outline_coverage(
            &mask,
            &OutlineConfig::default()
                .with_algorithm(OutlineAlgorithm::JumpFlood)
                .with_placement(OutlinePlacement::Outside)
                .with_thickness(2.0)
                .with_feather(0.0),
        );
        assert_eq!(outside[12 * 24 + 12], 0.0);
        assert_eq!(outside[8 * 24 + 8], 0.0);
        assert_eq!(outside[8 * 24 + 7], 1.0);
        assert_eq!(outside[8 * 24 + 6], 1.0);
        assert_eq!(outside[8 * 24 + 5], 0.0);

        let inside = compute_outline_coverage(
            &mask,
            &OutlineConfig::default()
                .with_algorithm(OutlineAlgorithm::JumpFlood)
                .with_placement(OutlinePlacement::Inside)
                .with_thickness(2.0)
                .with_feather(0.0),
        );
        assert_eq!(inside[8 * 24 + 7], 0.0);
        assert_eq!(inside[8 * 24 + 8], 1.0);
        assert_eq!(inside[12 * 24 + 12], 0.0);

        let center = compute_outline_coverage(
            &mask,
            &OutlineConfig::default()
                .with_algorithm(OutlineAlgorithm::JumpFlood)
                .with_placement(OutlinePlacement::Center)
                .with_thickness(3.0)
                .with_feather(0.0),
        );
        assert_eq!(center[8 * 24 + 7], 1.0);
        assert_eq!(center[8 * 24 + 8], 1.0);
        assert_eq!(center[0], 0.0);
    }

    #[test]
    fn empty_and_full_masks_produce_no_outline() {
        let empty = SelectionMask::new(8, 8);
        let cfg = OutlineConfig::default();
        assert!(
            compute_outline_coverage(&empty, &cfg)
                .iter()
                .all(|&c| c == 0.0)
        );

        let mut full = SelectionMask::new(8, 8);
        full.fill_rect(0, 0, 8, 8, 255);
        assert!(
            compute_outline_coverage(&full, &cfg)
                .iter()
                .all(|&c| c == 0.0)
        );
    }

    #[test]
    fn composite_rgba8_blends_outline() {
        let mut mask = SelectionMask::new(16, 16);
        mask.fill_rect(6, 6, 4, 4, 255);
        let mut buf = vec![0u8; 16 * 16 * 4];
        let cfg = OutlineConfig::default()
            .with_color([1.0, 0.0, 0.0, 1.0])
            .with_thickness(2.0)
            .with_feather(0.0);

        let stats = composite_outline_rgba8(&mut buf, &mask, &cfg).unwrap();
        assert_eq!(stats.selected_pixels, 16);
        assert!(stats.outlined_pixels > 0);
        assert_eq!(stats.algorithm, OutlineAlgorithm::JumpFlood);

        // Pixel immediately outside the left edge should be pure red.
        let p = (6 * 16 + 5) * 4;
        assert_eq!(&buf[p..p + 4], &[255, 0, 0, 255]);
        // Corner pixel should remain untouched.
        assert_eq!(&buf[0..4], &[0, 0, 0, 0]);
    }

    #[test]
    fn composite_rgba_f32_with_depth_attenuates_occluded() {
        let mut mask = SelectionMask::new(12, 12);
        mask.fill_rect(4, 4, 4, 4, 255);
        let mut buf = vec![[0.0f32; 4]; 12 * 12];
        let scene_depth = vec![0.5f32; 12 * 12];
        let mut selection_depth = vec![0.2f32; 12 * 12];

        // Mark one border pixel as occluded.
        let occ_idx = 4 * 12 + 3;
        let vis_idx = 4 * 12 + 8;
        selection_depth[occ_idx] = 0.8;

        let cfg = OutlineConfig::default()
            .with_color([0.0, 1.0, 0.0, 1.0])
            .with_thickness(1.5)
            .with_feather(0.0)
            .with_occluded_alpha(0.25);

        let stats = composite_outline_rgba_f32_with_depth(
            &mut buf,
            &mask,
            &scene_depth,
            &selection_depth,
            &cfg,
        )
        .unwrap();
        assert!(stats.outlined_pixels > 0);
        assert!((buf[vis_idx][1] - 1.0).abs() < 1e-5);
        assert!((buf[occ_idx][1] - 0.25).abs() < 1e-5);
    }

    #[test]
    fn composite_rgba_f32_rejects_zero_dims() {
        let mask = SelectionMask::new(0, 4);
        let mut buf = Vec::new();
        let err =
            composite_outline_rgba_f32(&mut buf, &mask, &OutlineConfig::default()).unwrap_err();
        assert_eq!(err, OutlineError::ZeroDimensions);
    }

    #[test]
    fn config_sanitizes_invalid_values_and_roundtrips_json() {
        let dirty = OutlineConfig {
            color: [-1.0, f32::NAN, 0.5, 2.0],
            thickness: -3.0,
            feather: f32::INFINITY,
            algorithm: OutlineAlgorithm::Sobel,
            placement: OutlinePlacement::Center,
            sobel_threshold: -0.5,
            occluded_alpha: 1.5,
        };
        let clean = dirty.sanitized();
        assert_eq!(clean.color, [0.0, 0.0, 0.5, 1.0]);
        assert_eq!(clean.thickness, 0.0);
        assert_eq!(clean.feather, 0.0);
        assert_eq!(clean.sobel_threshold, 0.0);
        assert_eq!(clean.occluded_alpha, 1.0);

        let json = serde_json::to_string(&clean).unwrap();
        let decoded: OutlineConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, clean);
    }
}
