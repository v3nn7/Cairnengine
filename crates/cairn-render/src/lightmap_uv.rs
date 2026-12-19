//! Surface-area weighted UV chart sizing, padding, and deterministic shelf packing
//! for baked lightmap atlases.
//!
//! Each input [`LightmapChartInput`] describes a chart's world-space surface area and
//! local UV bounding box. Charts are sized proportionally to `sqrt(world_surface_area)`
//! so texel density remains uniform across geometry while preserving aspect ratio.
//! Charts are then placed into a square atlas using a deterministic best-fit shelf
//! packer with configurable inter-chart and border texel padding.

use std::collections::HashSet;
use std::fmt;

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Input description of a single lightmap UV chart prior to atlas packing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LightmapChartInput {
    /// Stable caller-assigned chart identifier.
    ///
    /// Used both to correlate packed output back to source geometry and as the final
    /// deterministic tie-breaker during packing. Must be unique within a pack call.
    pub id: u32,
    /// Total world-space surface area covered by this chart (must be finite and `>= 0.0`).
    pub world_surface_area: f32,
    /// Minimum corner of the chart's local UV bounding box.
    pub uv_min: Vec2,
    /// Maximum corner of the chart's local UV bounding box.
    pub uv_max: Vec2,
}

impl LightmapChartInput {
    /// Creates a chart input from explicit local UV bounds.
    #[must_use]
    pub const fn from_bounds(id: u32, world_surface_area: f32, uv_min: Vec2, uv_max: Vec2) -> Self {
        Self {
            id,
            world_surface_area,
            uv_min,
            uv_max,
        }
    }

    /// Creates a chart input anchored at `(0.0, 0.0)` with the given local UV extent.
    #[must_use]
    pub const fn from_extent(id: u32, world_surface_area: f32, uv_extent: Vec2) -> Self {
        Self {
            id,
            world_surface_area,
            uv_min: Vec2::ZERO,
            uv_max: uv_extent,
        }
    }

    /// Returns the local UV bounding-box extent `(width, height)`.
    #[must_use]
    pub fn uv_extent(&self) -> Vec2 {
        self.uv_max - self.uv_min
    }

    /// Returns the local UV bounding-box area.
    #[must_use]
    pub fn uv_area(&self) -> f32 {
        let extent = self.uv_extent();
        (extent.x.max(0.0)) * (extent.y.max(0.0))
    }
}

/// Configuration controlling lightmap chart sizing, padding, and shelf packing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LightmapPackConfig {
    /// Target square atlas resolution in texels (width and height).
    pub atlas_resolution: u32,
    /// Desired linear texel density in texels per world unit.
    pub texels_per_unit: f32,
    /// Gutter padding in texels between adjacent charts and around atlas borders.
    pub padding_texels: u32,
    /// Minimum width and height in texels assigned to any chart.
    pub min_chart_texels: u32,
    /// Optional upper bound on any single chart's width or height in texels.
    pub max_chart_texels: Option<u32>,
    /// Whether to iteratively reduce texel density when charts overflow the atlas.
    pub allow_auto_downscale: bool,
    /// Maximum binary-search iterations used when auto-downscaling.
    pub max_downscale_iterations: u32,
    /// Whether tall charts (`height > width`) may be rotated 90 degrees clockwise
    /// to reduce shelf height and improve packing efficiency.
    pub allow_rotation_90: bool,
}

impl Default for LightmapPackConfig {
    fn default() -> Self {
        Self {
            atlas_resolution: 1024,
            texels_per_unit: 8.0,
            padding_texels: 2,
            min_chart_texels: 2,
            max_chart_texels: None,
            allow_auto_downscale: true,
            max_downscale_iterations: 24,
            allow_rotation_90: true,
        }
    }
}

/// A single chart placed inside a packed [`LightmapAtlas`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PackedChart {
    /// Chart identifier copied from [`LightmapChartInput::id`].
    pub id: u32,
    /// Minimum texel corner `[x, y]` inside the atlas.
    pub origin_texels: [u32; 2],
    /// Packed integer chart size `[width, height]` in texels.
    pub size_texels: [u32; 2],
    /// `true` if the chart was rotated 90 degrees clockwise in UV space.
    pub rotated_90: bool,
    /// Normalized `[0.0, 1.0]` minimum UV corner in the atlas.
    pub uv_min: Vec2,
    /// Normalized `[0.0, 1.0]` maximum UV corner in the atlas.
    pub uv_max: Vec2,
    /// Original local UV minimum corner before packing.
    pub source_uv_min: Vec2,
    /// Original local UV maximum corner before packing.
    pub source_uv_max: Vec2,
    /// World-space surface area copied from [`LightmapChartInput`].
    pub world_surface_area: f32,
    /// Achieved linear texel density (`sqrt(packed_area / world_surface_area)`),
    /// or `0.0` if `world_surface_area == 0.0`.
    pub effective_texel_density: f32,
}

impl PackedChart {
    /// Maps a local UV coordinate inside `[source_uv_min, source_uv_max]` into
    /// normalized atlas UV space `[uv_min, uv_max]`.
    ///
    /// When `rotated_90` is `true`, a proper 90-degree clockwise rotation
    /// `(u, v) -> (v, 1.0 - u)` is applied in normalized chart coordinates so
    /// UV triangle winding handedness is preserved.
    #[must_use]
    pub fn transform_uv(&self, local_uv: Vec2) -> Vec2 {
        let src_extent = self.source_uv_max - self.source_uv_min;
        let t_u = if src_extent.x > 0.0 {
            (local_uv.x - self.source_uv_min.x) / src_extent.x
        } else {
            0.5
        };
        let t_v = if src_extent.y > 0.0 {
            (local_uv.y - self.source_uv_min.y) / src_extent.y
        } else {
            0.5
        };

        let atlas_t = if self.rotated_90 {
            Vec2::new(t_v, 1.0 - t_u)
        } else {
            Vec2::new(t_u, t_v)
        };

        self.uv_min + atlas_t * (self.uv_max - self.uv_min)
    }

    /// Returns the exclusive texel bounds `(min_x, min_y, max_x, max_y)`.
    #[must_use]
    pub fn texel_rect(&self) -> (u32, u32, u32, u32) {
        let x0 = self.origin_texels[0];
        let y0 = self.origin_texels[1];
        (
            x0,
            y0,
            x0.saturating_add(self.size_texels[0]),
            y0.saturating_add(self.size_texels[1]),
        )
    }

    /// Returns `true` if this chart overlaps `other` or violates `min_gap_texels`
    /// separation along both axes.
    #[must_use]
    pub fn overlaps(&self, other: &Self, min_gap_texels: u32) -> bool {
        let (ax0, ay0, ax1, ay1) = self.texel_rect();
        let (bx0, by0, bx1, by1) = other.texel_rect();
        let gap = u64::from(min_gap_texels);

        let separated_x = u64::from(ax1) + gap <= u64::from(bx0)
            || u64::from(bx1) + gap <= u64::from(ax0);
        let separated_y = u64::from(ay1) + gap <= u64::from(by0)
            || u64::from(by1) + gap <= u64::from(ay0);

        !(separated_x || separated_y)
    }
}

/// Result of packing a set of charts into a square lightmap atlas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightmapAtlas {
    /// Square atlas resolution in texels.
    pub resolution: u32,
    /// Padding enforced between charts and atlas borders in texels.
    pub padding_texels: u32,
    /// Originally requested linear texel density.
    pub requested_texels_per_unit: f32,
    /// Applied linear texel density after any auto-downscale.
    pub applied_texels_per_unit: f32,
    /// Multiplier applied to `requested_texels_per_unit` (`(0.0, 1.0]` for non-empty
    /// area-weighted atlases).
    pub scale_factor: f32,
    /// Packed charts, sorted deterministically by ascending `id`.
    pub charts: Vec<PackedChart>,
    /// Total texel area occupied by chart interiors (excluding padding).
    pub used_texel_area: u64,
    /// Fraction of total atlas texels occupied by chart interiors (`[0.0, 1.0]`).
    pub coverage: f32,
    /// Number of horizontal shelves created during packing.
    pub shelf_count: usize,
    /// Highest occupied Y coordinate including bottom border padding.
    pub max_used_height: u32,
}

impl LightmapAtlas {
    /// Looks up a packed chart by its identifier.
    #[must_use]
    pub fn find_chart(&self, id: u32) -> Option<&PackedChart> {
        self.charts
            .binary_search_by_key(&id, |chart| chart.id)
            .ok()
            .map(|idx| &self.charts[idx])
    }

    /// Validates that every chart lies within border padding bounds and that no pair
    /// of charts violates the configured `padding_texels` gutter.
    #[must_use]
    pub fn validate_no_overlaps(&self) -> bool {
        let pad = u64::from(self.padding_texels);
        let max_coord = u64::from(self.resolution).saturating_sub(pad);

        for (i, a) in self.charts.iter().enumerate() {
            let (ax0, ay0, ax1, ay1) = a.texel_rect();
            if u64::from(ax0) < pad
                || u64::from(ay0) < pad
                || u64::from(ax1) > max_coord
                || u64::from(ay1) > max_coord
                || a.size_texels[0] == 0
                || a.size_texels[1] == 0
            {
                return false;
            }
            for b in &self.charts[(i + 1)..] {
                if a.overlaps(b, self.padding_texels) {
                    return false;
                }
            }
        }
        true
    }
}

/// Error returned when lightmap chart inputs or packing configuration are invalid,
/// or when charts cannot fit into the requested atlas resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LightmapPackError {
    /// `atlas_resolution` was zero.
    InvalidResolution { resolution: u32 },
    /// `2 * padding_texels >= atlas_resolution`, leaving no usable interior texels.
    PaddingTooLarge {
        resolution: u32,
        padding_texels: u32,
    },
    /// `texels_per_unit` was non-finite or `<= 0.0`.
    InvalidTexelDensity,
    /// `min_chart_texels` was zero.
    InvalidMinChartTexels,
    /// A chart had invalid surface area or UV bounds.
    InvalidChart { id: u32, reason: &'static str },
    /// Two or more input charts shared the same `id`.
    DuplicateChartId { id: u32 },
    /// Charts could not fit into the atlas without violating constraints.
    AtlasOverflow {
        chart_count: usize,
        resolution: u32,
    },
}

impl fmt::Display for LightmapPackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidResolution { resolution } => {
                write!(f, "invalid atlas resolution: {resolution} (must be > 0)")
            }
            Self::PaddingTooLarge {
                resolution,
                padding_texels,
            } => write!(
                f,
                "padding {padding_texels} is too large for atlas resolution {resolution}"
            ),
            Self::InvalidTexelDensity => {
                write!(f, "texels_per_unit must be finite and greater than 0.0")
            }
            Self::InvalidMinChartTexels => {
                write!(f, "min_chart_texels must be at least 1")
            }
            Self::InvalidChart { id, reason } => {
                write!(f, "invalid lightmap chart {id}: {reason}")
            }
            Self::DuplicateChartId { id } => {
                write!(f, "duplicate lightmap chart id: {id}")
            }
            Self::AtlasOverflow {
                chart_count,
                resolution,
            } => write!(
                f,
                "failed to pack {chart_count} charts into {resolution}x{resolution} atlas"
            ),
        }
    }
}

impl std::error::Error for LightmapPackError {}

/// Intermediate sized chart used by the shelf packer.
#[derive(Debug, Clone, Copy)]
struct SizedChart {
    input: LightmapChartInput,
    width: u32,
    height: u32,
    rotated_90: bool,
}

/// Active horizontal shelf inside the atlas.
#[derive(Debug, Clone, Copy)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

/// Computes the target integer `[width, height]` in texels for a chart at a given
/// linear `texels_per_unit` density, weighting area by `world_surface_area` and
/// preserving local UV aspect ratio.
#[must_use]
pub fn compute_chart_texel_size(
    chart: &LightmapChartInput,
    texels_per_unit: f32,
    min_chart_texels: u32,
    max_chart_texels: Option<u32>,
) -> [u32; 2] {
    let min_tex = min_chart_texels.max(1);
    let max_tex = max_chart_texels.map(|m| m.max(min_tex));

    let extent = chart.uv_extent();
    let du = extent.x.max(0.0);
    let dv = extent.y.max(0.0);

    let (raw_w, raw_h) = if chart.world_surface_area <= 0.0 || !texels_per_unit.is_finite() {
        (min_tex as f32, min_tex as f32)
    } else if du <= 0.0 || dv <= 0.0 {
        let linear = chart.world_surface_area.sqrt() * texels_per_unit.max(0.0);
        if du <= 0.0 && dv <= 0.0 {
            (min_tex as f32, min_tex as f32)
        } else if du <= 0.0 {
            (min_tex as f32, linear.max(min_tex as f32))
        } else {
            (linear.max(min_tex as f32), min_tex as f32)
        }
    } else {
        // Solve w * h = world_surface_area * density^2 and w / h = du / dv.
        let linear = chart.world_surface_area.sqrt() * texels_per_unit.max(0.0);
        let aspect = (du / dv).max(f32::EPSILON);
        let sqrt_aspect = aspect.sqrt();
        (linear * sqrt_aspect, linear / sqrt_aspect)
    };

    let clamp_dim = |val: f32| -> u32 {
        let rounded = if val.is_finite() && val > 0.0 {
            val.ceil()
        } else {
            min_tex as f32
        };
        let mut dim = rounded.clamp(min_tex as f32, u32::MAX as f32) as u32;
        if let Some(limit) = max_tex {
            dim = dim.min(limit);
        }
        dim
    };

    [clamp_dim(raw_w), clamp_dim(raw_h)]
}

/// Validates inputs and packs charts into a square lightmap atlas using surface-area
/// weighted sizing and deterministic best-fit shelf packing.
///
/// The resulting [`LightmapAtlas::charts`] vector is sorted by ascending `id`, so
/// output is identical regardless of input slice ordering.
pub fn pack_lightmap_charts(
    charts: &[LightmapChartInput],
    config: &LightmapPackConfig,
) -> Result<LightmapAtlas, LightmapPackError> {
    validate_config_and_charts(charts, config)?;

    if charts.is_empty() {
        return Ok(LightmapAtlas {
            resolution: config.atlas_resolution,
            padding_texels: config.padding_texels,
            requested_texels_per_unit: config.texels_per_unit,
            applied_texels_per_unit: config.texels_per_unit,
            scale_factor: 1.0,
            charts: Vec::new(),
            used_texel_area: 0,
            coverage: 0.0,
            shelf_count: 0,
            max_used_height: 0,
        });
    }

    if let Some(atlas) = try_pack_at_scale(charts, config, 1.0) {
        return Ok(atlas);
    }

    if !config.allow_auto_downscale {
        return Err(LightmapPackError::AtlasOverflow {
            chart_count: charts.len(),
            resolution: config.atlas_resolution,
        });
    }

    // Verify that the minimum possible chart sizing (scale = 0.0) fits at all.
    let mut best_atlas =
        try_pack_at_scale(charts, config, 0.0).ok_or(LightmapPackError::AtlasOverflow {
            chart_count: charts.len(),
            resolution: config.atlas_resolution,
        })?;

    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..config.max_downscale_iterations {
        let mid = 0.5 * (lo + hi);
        if mid <= lo || mid >= hi {
            break;
        }
        if let Some(atlas) = try_pack_at_scale(charts, config, mid) {
            best_atlas = atlas;
            lo = mid;
        } else {
            hi = mid;
        }
    }

    Ok(best_atlas)
}

fn validate_config_and_charts(
    charts: &[LightmapChartInput],
    config: &LightmapPackConfig,
) -> Result<(), LightmapPackError> {
    if config.atlas_resolution == 0 {
        return Err(LightmapPackError::InvalidResolution {
            resolution: config.atlas_resolution,
        });
    }
    let total_padding = u64::from(config.padding_texels).saturating_mul(2);
    if total_padding >= u64::from(config.atlas_resolution) {
        return Err(LightmapPackError::PaddingTooLarge {
            resolution: config.atlas_resolution,
            padding_texels: config.padding_texels,
        });
    }
    if !config.texels_per_unit.is_finite() || config.texels_per_unit <= 0.0 {
        return Err(LightmapPackError::InvalidTexelDensity);
    }
    if config.min_chart_texels == 0 {
        return Err(LightmapPackError::InvalidMinChartTexels);
    }

    let mut seen_ids = HashSet::with_capacity(charts.len());
    for chart in charts {
        if !seen_ids.insert(chart.id) {
            return Err(LightmapPackError::DuplicateChartId { id: chart.id });
        }
        if !chart.world_surface_area.is_finite() || chart.world_surface_area < 0.0 {
            return Err(LightmapPackError::InvalidChart {
                id: chart.id,
                reason: "world_surface_area must be finite and >= 0.0",
            });
        }
        if !chart.uv_min.is_finite() || !chart.uv_max.is_finite() {
            return Err(LightmapPackError::InvalidChart {
                id: chart.id,
                reason: "UV bounds must be finite",
            });
        }
        if chart.uv_max.x < chart.uv_min.x || chart.uv_max.y < chart.uv_min.y {
            return Err(LightmapPackError::InvalidChart {
                id: chart.id,
                reason: "uv_max must be >= uv_min on both axes",
            });
        }
    }

    Ok(())
}

fn try_pack_at_scale(
    charts: &[LightmapChartInput],
    config: &LightmapPackConfig,
    scale: f32,
) -> Option<LightmapAtlas> {
    let applied_density = config.texels_per_unit * scale;
    let resolution = config.atlas_resolution;
    let padding = config.padding_texels;
    let usable_max = resolution.checked_sub(padding)?;

    let mut sized = Vec::with_capacity(charts.len());
    for &input in charts {
        let [mut w, mut h] = compute_chart_texel_size(
            &input,
            applied_density,
            config.min_chart_texels,
            config.max_chart_texels,
        );
        let mut rotated_90 = false;
        if config.allow_rotation_90 && h > w {
            std::mem::swap(&mut w, &mut h);
            rotated_90 = true;
        }
        sized.push(SizedChart {
            input,
            width: w,
            height: h,
            rotated_90,
        });
    }

    // Deterministic sort: tallest first, then widest, then lowest chart id.
    sized.sort_unstable_by(|a, b| {
        b.height
            .cmp(&a.height)
            .then_with(|| b.width.cmp(&a.width))
            .then_with(|| a.input.id.cmp(&b.input.id))
    });

    let inv_res = 1.0 / (resolution as f32);
    let mut shelves: Vec<Shelf> = Vec::new();
    let mut packed = Vec::with_capacity(sized.len());
    let mut used_texel_area: u64 = 0;

    for chart in sized {
        // Choose the existing shelf with the smallest remaining horizontal waste.
        let mut best_shelf: Option<(usize, u32, u32)> = None;
        for (idx, shelf) in shelves.iter().enumerate() {
            if chart.height > shelf.height {
                continue;
            }
            let Some(cand_x) = shelf.cursor_x.checked_add(padding) else {
                continue;
            };
            let Some(cand_end) = cand_x.checked_add(chart.width) else {
                continue;
            };
            if cand_end <= usable_max {
                let waste = usable_max - cand_end;
                let replace = match best_shelf {
                    None => true,
                    Some((_, _, best_waste)) => waste < best_waste,
                };
                if replace {
                    best_shelf = Some((idx, cand_x, waste));
                }
            }
        }

        let (origin_x, origin_y) = if let Some((shelf_idx, cand_x, _)) = best_shelf {
            let shelf = &mut shelves[shelf_idx];
            shelf.cursor_x = cand_x + chart.width;
            (cand_x, shelf.y)
        } else {
            let shelf_y = match shelves.last() {
                None => padding,
                Some(last) => last.y.checked_add(last.height)?.checked_add(padding)?,
            };
            let x_end = padding.checked_add(chart.width)?;
            let y_end = shelf_y.checked_add(chart.height)?;
            if x_end > usable_max || y_end > usable_max {
                return None;
            }
            shelves.push(Shelf {
                y: shelf_y,
                height: chart.height,
                cursor_x: x_end,
            });
            (padding, shelf_y)
        };

        let chart_texel_area = u64::from(chart.width) * u64::from(chart.height);
        used_texel_area = used_texel_area.saturating_add(chart_texel_area);

        let effective_texel_density = if chart.input.world_surface_area > 0.0 {
            ((chart_texel_area as f32) / chart.input.world_surface_area).sqrt()
        } else {
            0.0
        };

        let uv_min = Vec2::new(origin_x as f32 * inv_res, origin_y as f32 * inv_res);
        let uv_max = Vec2::new(
            (origin_x + chart.width) as f32 * inv_res,
            (origin_y + chart.height) as f32 * inv_res,
        );

        packed.push(PackedChart {
            id: chart.input.id,
            origin_texels: [origin_x, origin_y],
            size_texels: [chart.width, chart.height],
            rotated_90: chart.rotated_90,
            uv_min,
            uv_max,
            source_uv_min: chart.input.uv_min,
            source_uv_max: chart.input.uv_max,
            world_surface_area: chart.input.world_surface_area,
            effective_texel_density,
        });
    }

    // Sort output deterministically by ascending chart ID for order independence.
    packed.sort_unstable_by_key(|c| c.id);

    let max_used_height = shelves
        .last()
        .map_or(0, |s| s.y.saturating_add(s.height).saturating_add(padding));
    let total_texels = u64::from(resolution) * u64::from(resolution);
    let coverage = (used_texel_area as f32) / (total_texels as f32);

    Some(LightmapAtlas {
        resolution,
        padding_texels: padding,
        requested_texels_per_unit: config.texels_per_unit,
        applied_texels_per_unit: applied_density,
        scale_factor: scale,
        charts: packed,
        used_texel_area,
        coverage,
        shelf_count: shelves.len(),
        max_used_height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn empty_input_produces_empty_valid_atlas() {
        let config = LightmapPackConfig::default();
        let atlas = pack_lightmap_charts(&[], &config).expect("empty input should succeed");
        assert!(atlas.charts.is_empty());
        assert_eq!(atlas.used_texel_area, 0);
        assert_eq!(atlas.coverage, 0.0);
        assert_eq!(atlas.shelf_count, 0);
        assert_eq!(atlas.max_used_height, 0);
        assert!(atlas.validate_no_overlaps());
    }

    #[test]
    fn single_chart_respects_border_padding_and_uv_transform() {
        let config = LightmapPackConfig {
            atlas_resolution: 128,
            texels_per_unit: 8.0,
            padding_texels: 4,
            min_chart_texels: 2,
            max_chart_texels: None,
            allow_auto_downscale: false,
            max_downscale_iterations: 8,
            allow_rotation_90: false,
        };
        let chart = LightmapChartInput::from_bounds(
            7,
            16.0,
            Vec2::new(0.2, 0.1),
            Vec2::new(0.6, 0.5),
        );
        let atlas = pack_lightmap_charts(&[chart], &config).expect("single chart should fit");
        assert_eq!(atlas.charts.len(), 1);
        assert!(atlas.validate_no_overlaps());

        let packed = atlas.find_chart(7).expect("chart 7 present");
        assert_eq!(packed.origin_texels, [4, 4]);
        assert_eq!(packed.size_texels, [32, 32]);
        assert!(!packed.rotated_90);
        assert!(approx_eq(packed.uv_min.x, 4.0 / 128.0, 1e-6));
        assert!(approx_eq(packed.uv_min.y, 4.0 / 128.0, 1e-6));
        assert!(approx_eq(packed.uv_max.x, 36.0 / 128.0, 1e-6));
        assert!(approx_eq(packed.uv_max.y, 36.0 / 128.0, 1e-6));

        let mapped_min = packed.transform_uv(chart.uv_min);
        let mapped_max = packed.transform_uv(chart.uv_max);
        assert!(mapped_min.distance(packed.uv_min) < 1e-6);
        assert!(mapped_max.distance(packed.uv_max) < 1e-6);
    }

    #[test]
    fn surface_area_weighting_scales_quadratically_with_linear_texels() {
        let small = LightmapChartInput::from_extent(1, 4.0, Vec2::ONE);
        let large = LightmapChartInput::from_extent(2, 16.0, Vec2::ONE);

        let small_sz = compute_chart_texel_size(&small, 10.0, 2, None);
        let large_sz = compute_chart_texel_size(&large, 10.0, 2, None);

        assert_eq!(small_sz, [20, 20]);
        assert_eq!(large_sz, [40, 40]);
    }

    #[test]
    fn aspect_ratio_is_preserved_during_sizing() {
        let chart = LightmapChartInput::from_extent(1, 16.0, Vec2::new(4.0, 1.0));
        let [w, h] = compute_chart_texel_size(&chart, 8.0, 2, None);
        // sqrt(16) * 8 = 32, aspect 4:1 => 64 x 16 = 1024 texels.
        assert_eq!([w, h], [64, 16]);
    }

    #[test]
    fn rotation_90_rotates_tall_charts_and_preserves_transform_corners() {
        let tall = LightmapChartInput::from_extent(1, 16.0, Vec2::new(1.0, 4.0));
        let mut config = LightmapPackConfig {
            atlas_resolution: 256,
            texels_per_unit: 8.0,
            padding_texels: 2,
            allow_rotation_90: true,
            ..Default::default()
        };

        let atlas_rot = pack_lightmap_charts(&[tall], &config).expect("should pack rotated");
        let p_rot = &atlas_rot.charts[0];
        assert!(p_rot.rotated_90);
        assert_eq!(p_rot.size_texels, [64, 16]);

        // Proper 90-degree clockwise mapping:
        // (0,0) -> (0,1), (1,0) -> (0,0), (1,1) -> (1,0), (0,1) -> (1,1) in normalized atlas rect.
        let c00 = p_rot.transform_uv(Vec2::new(0.0, 0.0));
        let c10 = p_rot.transform_uv(Vec2::new(1.0, 0.0));
        let c11 = p_rot.transform_uv(Vec2::new(1.0, 4.0));
        let c01 = p_rot.transform_uv(Vec2::new(0.0, 4.0));
        assert!(c00.distance(Vec2::new(p_rot.uv_min.x, p_rot.uv_max.y)) < 1e-6);
        assert!(c10.distance(Vec2::new(p_rot.uv_min.x, p_rot.uv_min.y)) < 1e-6);
        assert!(c11.distance(Vec2::new(p_rot.uv_max.x, p_rot.uv_min.y)) < 1e-6);
        assert!(c01.distance(Vec2::new(p_rot.uv_max.x, p_rot.uv_max.y)) < 1e-6);

        config.allow_rotation_90 = false;
        let atlas_unrot = pack_lightmap_charts(&[tall], &config).expect("should pack unrotated");
        let p_unrot = &atlas_unrot.charts[0];
        assert!(!p_unrot.rotated_90);
        assert_eq!(p_unrot.size_texels, [16, 64]);
    }

    #[test]
    fn packing_is_deterministic_regardless_of_input_order() {
        let charts = vec![
            LightmapChartInput::from_extent(10, 9.0, Vec2::new(2.0, 1.0)),
            LightmapChartInput::from_extent(3, 25.0, Vec2::new(1.0, 3.0)),
            LightmapChartInput::from_extent(7, 4.0, Vec2::new(1.0, 1.0)),
            LightmapChartInput::from_extent(1, 16.0, Vec2::new(3.0, 2.0)),
            LightmapChartInput::from_extent(5, 9.0, Vec2::new(1.0, 2.0)),
            LightmapChartInput::from_extent(9, 1.0, Vec2::new(4.0, 1.0)),
        ];
        let mut reversed = charts.clone();
        reversed.reverse();

        let config = LightmapPackConfig {
            atlas_resolution: 256,
            texels_per_unit: 8.0,
            padding_texels: 3,
            ..Default::default()
        };

        let atlas_a = pack_lightmap_charts(&charts, &config).expect("pack a");
        let atlas_b = pack_lightmap_charts(&reversed, &config).expect("pack b");

        assert_eq!(atlas_a, atlas_b);
        assert!(atlas_a.validate_no_overlaps());
        assert_eq!(atlas_a.charts.iter().map(|c| c.id).collect::<Vec<_>>(), vec![1, 3, 5, 7, 9, 10]);
    }

    #[test]
    fn auto_downscale_fits_overflowing_charts_when_enabled() {
        let charts: Vec<LightmapChartInput> = (0..12)
            .map(|id| LightmapChartInput::from_extent(id, 25.0, Vec2::new(1.5, 1.0)))
            .collect();

        let mut config = LightmapPackConfig {
            atlas_resolution: 128,
            texels_per_unit: 16.0,
            padding_texels: 2,
            min_chart_texels: 2,
            allow_auto_downscale: false,
            ..Default::default()
        };

        let err = pack_lightmap_charts(&charts, &config).unwrap_err();
        assert_eq!(
            err,
            LightmapPackError::AtlasOverflow {
                chart_count: 12,
                resolution: 128,
            }
        );

        config.allow_auto_downscale = true;
        let atlas = pack_lightmap_charts(&charts, &config).expect("auto-downscale should succeed");
        assert!(atlas.scale_factor < 1.0);
        assert!(atlas.scale_factor > 0.0);
        assert!(atlas.applied_texels_per_unit < atlas.requested_texels_per_unit);
        assert!(atlas.validate_no_overlaps());
    }

    #[test]
    fn degenerate_and_zero_area_charts_clamp_to_min_texels() {
        let charts = vec![
            LightmapChartInput::from_extent(1, 0.0, Vec2::ONE),
            LightmapChartInput::from_extent(2, 10.0, Vec2::ZERO),
            LightmapChartInput::from_extent(3, 10.0, Vec2::new(0.0, 2.0)),
        ];
        let config = LightmapPackConfig {
            atlas_resolution: 128,
            texels_per_unit: 4.0,
            padding_texels: 2,
            min_chart_texels: 3,
            allow_rotation_90: false,
            ..Default::default()
        };
        let atlas = pack_lightmap_charts(&charts, &config).expect("degenerate charts handled");
        assert!(atlas.validate_no_overlaps());
        assert_eq!(atlas.find_chart(1).unwrap().size_texels, [3, 3]);
        assert_eq!(atlas.find_chart(1).unwrap().effective_texel_density, 0.0);
        assert_eq!(atlas.find_chart(2).unwrap().size_texels, [3, 3]);
        assert_eq!(atlas.find_chart(3).unwrap().size_texels[0], 3);
    }

    #[test]
    fn max_chart_texels_clamps_oversized_chart() {
        let chart = LightmapChartInput::from_extent(1, 1000.0, Vec2::new(4.0, 1.0));
        let [w, h] = compute_chart_texel_size(&chart, 16.0, 2, Some(64));
        assert!(w <= 64);
        assert!(h <= 64);
        assert_eq!(w, 64);
        assert_eq!(h, 64);
    }

    #[test]
    fn rejects_invalid_configurations_and_inputs() {
        let valid = [LightmapChartInput::from_extent(1, 4.0, Vec2::ONE)];

        assert_eq!(
            pack_lightmap_charts(
                &valid,
                &LightmapPackConfig {
                    atlas_resolution: 0,
                    ..Default::default()
                }
            )
            .unwrap_err(),
            LightmapPackError::InvalidResolution { resolution: 0 }
        );

        assert_eq!(
            pack_lightmap_charts(
                &valid,
                &LightmapPackConfig {
                    atlas_resolution: 16,
                    padding_texels: 8,
                    ..Default::default()
                }
            )
            .unwrap_err(),
            LightmapPackError::PaddingTooLarge {
                resolution: 16,
                padding_texels: 8,
            }
        );

        assert_eq!(
            pack_lightmap_charts(
                &valid,
                &LightmapPackConfig {
                    texels_per_unit: 0.0,
                    ..Default::default()
                }
            )
            .unwrap_err(),
            LightmapPackError::InvalidTexelDensity
        );

        assert_eq!(
            pack_lightmap_charts(
                &valid,
                &LightmapPackConfig {
                    min_chart_texels: 0,
                    ..Default::default()
                }
            )
            .unwrap_err(),
            LightmapPackError::InvalidMinChartTexels
        );

        let dup = [
            LightmapChartInput::from_extent(42, 4.0, Vec2::ONE),
            LightmapChartInput::from_extent(42, 9.0, Vec2::ONE),
        ];
        assert_eq!(
            pack_lightmap_charts(&dup, &LightmapPackConfig::default()).unwrap_err(),
            LightmapPackError::DuplicateChartId { id: 42 }
        );

        let inverted = [LightmapChartInput::from_bounds(
            5,
            4.0,
            Vec2::new(0.8, 0.2),
            Vec2::new(0.2, 0.9),
        )];
        assert!(matches!(
            pack_lightmap_charts(&inverted, &LightmapPackConfig::default()).unwrap_err(),
            LightmapPackError::InvalidChart { id: 5, .. }
        ));

        let neg_area = [LightmapChartInput::from_extent(6, -1.0, Vec2::ONE)];
        assert!(matches!(
            pack_lightmap_charts(&neg_area, &LightmapPackConfig::default()).unwrap_err(),
            LightmapPackError::InvalidChart { id: 6, .. }
        ));
    }

    #[test]
    fn overflow_even_at_min_chart_size_returns_error() {
        let charts: Vec<LightmapChartInput> = (0..10)
            .map(|id| LightmapChartInput::from_extent(id, 1.0, Vec2::ONE))
            .collect();
        let config = LightmapPackConfig {
            atlas_resolution: 16,
            texels_per_unit: 4.0,
            padding_texels: 2,
            min_chart_texels: 6,
            allow_auto_downscale: true,
            ..Default::default()
        };
        assert_eq!(
            pack_lightmap_charts(&charts, &config).unwrap_err(),
            LightmapPackError::AtlasOverflow {
                chart_count: 10,
                resolution: 16,
            }
        );
    }

    #[test]
    fn serde_json_roundtrip_preserves_atlas_and_config() {
        let config = LightmapPackConfig {
            atlas_resolution: 128,
            texels_per_unit: 6.0,
            padding_texels: 2,
            ..Default::default()
        };
        let charts = [
            LightmapChartInput::from_extent(1, 9.0, Vec2::new(2.0, 1.0)),
            LightmapChartInput::from_extent(2, 4.0, Vec2::ONE),
        ];
        let atlas = pack_lightmap_charts(&charts, &config).expect("pack");

        let cfg_json = serde_json::to_string(&config).expect("serialize config");
        let cfg_back: LightmapPackConfig = serde_json::from_str(&cfg_json).expect("deserialize config");
        assert_eq!(config, cfg_back);

        let atlas_json = serde_json::to_string(&atlas).expect("serialize atlas");
        let atlas_back: LightmapAtlas = serde_json::from_str(&atlas_json).expect("deserialize atlas");
        assert_eq!(atlas, atlas_back);
    }
}
