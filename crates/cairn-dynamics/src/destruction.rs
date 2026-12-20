//! AABB and Voronoi-style cell fracture splitter for destructible box volumes.
//!
//! Produces non-overlapping, volume-conserving axis-aligned fragment boxes with
//! deterministic outward linear and angular impulse velocities driven by an
//! impact point.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Axis-aligned bounding box used for fracture input and output fragments.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FractureAabb {
    /// Component-wise minimum corner.
    pub min: Vec3,
    /// Component-wise maximum corner.
    pub max: Vec3,
}

impl FractureAabb {
    /// Constructs a normalized AABB so that `min <= max` on every axis.
    pub fn new(a: Vec3, b: Vec3) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// Constructs an AABB from a center point and half-extents (absolute values).
    pub fn from_center_half_extents(center: Vec3, half_extents: Vec3) -> Self {
        let he = half_extents.abs();
        Self {
            min: center - he,
            max: center + he,
        }
    }

    /// Returns the center point of the box.
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Returns the full edge lengths along `(x, y, z)`.
    pub fn size(&self) -> Vec3 {
        (self.max - self.min).max(Vec3::ZERO)
    }

    /// Returns the half-extents along `(x, y, z)`.
    pub fn half_extents(&self) -> Vec3 {
        self.size() * 0.5
    }

    /// Returns the volume of the box (`0.0` if degenerate).
    pub fn volume(&self) -> f32 {
        let s = self.size();
        s.x * s.y * s.z
    }

    /// Returns `true` if all coordinates are finite and volume is strictly positive.
    pub fn is_valid(&self) -> bool {
        self.min.is_finite()
            && self.max.is_finite()
            && self.max.x > self.min.x
            && self.max.y > self.min.y
            && self.max.z > self.min.z
    }

    /// Returns `true` if `point` lies inside or on the boundary of this box.
    pub fn contains(&self, point: Vec3) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
            && point.z >= self.min.z
            && point.z <= self.max.z
    }

    /// Returns `true` if this box strictly overlaps `other` (touching faces return `false`).
    pub fn overlaps_strict(&self, other: &Self) -> bool {
        const EPS: f32 = 1e-5;
        self.min.x + EPS < other.max.x
            && self.max.x - EPS > other.min.x
            && self.min.y + EPS < other.max.y
            && self.max.y - EPS > other.min.y
            && self.min.z + EPS < other.max.z
            && self.max.z - EPS > other.min.z
    }
}

/// Errors returned by validated fracture entry points.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FractureError {
    /// Input bounds are non-finite or have zero volume.
    EmptyBounds,
    /// Configured density is non-finite or negative.
    InvalidDensity,
    /// Requested cell count or site slice is empty.
    ZeroCells,
}

impl fmt::Display for FractureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyBounds => write!(f, "fracture bounds must be finite with positive volume"),
            Self::InvalidDensity => write!(f, "fracture density must be finite and non-negative"),
            Self::ZeroCells => write!(f, "fracture requires at least one cell or site"),
        }
    }
}

impl std::error::Error for FractureError {}

/// Configuration controlling cell generation and outward impulse response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FractureConfig {
    /// Target number of Voronoi cells/fragments to generate.
    pub cell_count: usize,
    /// Deterministic PRNG seed for site placement, jitter, and angular spin.
    pub seed: u64,
    /// Material density in mass units per cubic meter.
    pub density: f32,
    /// Base outward velocity magnitude imparted to fragments near the impact.
    pub impulse_strength: f32,
    /// Distance attenuation factor (`1.0 / (1.0 + radial_falloff * distance)`).
    pub radial_falloff: f32,
    /// Upward directional bias added before normalizing outward impulse directions.
    pub upward_bias: f32,
    /// Maximum magnitude of deterministic random angular velocity (rad/s).
    pub angular_speed: f32,
    /// Minimum thickness below which a box will not be split along that axis.
    pub min_fragment_extent: f32,
    /// Optional site clustering bias `[0.0, 1.0]` toward the impact point.
    pub impact_clustering: f32,
}

impl Default for FractureConfig {
    fn default() -> Self {
        Self {
            cell_count: 8,
            seed: 0xCA17_0001,
            density: 1.0,
            impulse_strength: 6.0,
            radial_falloff: 0.35,
            upward_bias: 0.25,
            angular_speed: 4.0,
            min_fragment_extent: 0.02,
            impact_clustering: 0.0,
        }
    }
}

/// A single fractured box fragment with physics-ready initial velocities.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FractureFragment {
    /// Zero-based sequential fragment identifier within a fracture result.
    pub id: u32,
    /// World- or local-space bounding box of this fragment.
    pub bounds: FractureAabb,
    /// Center of mass (geometric center of `bounds`).
    pub center: Vec3,
    /// Half-extents of `bounds`.
    pub half_extents: Vec3,
    /// Mass computed as `bounds.volume() * density`.
    pub mass: f32,
    /// Initial outward linear velocity.
    pub linear_velocity: Vec3,
    /// Initial random angular velocity (rad/s).
    pub angular_velocity: Vec3,
    /// Voronoi cell site associated with this fragment.
    pub site: Vec3,
}

/// Complete output of a fracture operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FractureResult {
    /// Original unfractured bounding box.
    pub source_bounds: FractureAabb,
    /// Impact point from which outward impulses radiate.
    pub impact_point: Vec3,
    /// Resulting non-overlapping fragment boxes.
    pub fragments: Vec<FractureFragment>,
}

impl FractureResult {
    /// Sum of the volumes of all generated fragments.
    pub fn total_volume(&self) -> f32 {
        self.fragments.iter().map(|f| f.bounds.volume()).sum()
    }

    /// Sum of the masses of all generated fragments.
    pub fn total_mass(&self) -> f32 {
        self.fragments.iter().map(|f| f.mass).sum()
    }

    /// Total linear momentum across all fragments (`sum(m_i * v_i)`).
    pub fn total_momentum(&self) -> Vec3 {
        self.fragments
            .iter()
            .fold(Vec3::ZERO, |acc, f| acc + f.linear_velocity * f.mass)
    }
}

/// Simple deterministic SplitMix64 PRNG so the module has zero external RNG deps.
#[derive(Clone, Debug)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Returns a uniform float in `[0.0, 1.0)`.
    fn next_f32(&mut self) -> f32 {
        // Use the top 24 bits for exact uniform precision in f32.
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) / ((1u32 << 24) as f32)
    }

    /// Returns a uniform float in `[-1.0, 1.0)`.
    fn next_signed_f32(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }

    /// Returns a deterministic unit direction vector.
    fn next_unit_vec3(&mut self) -> Vec3 {
        let z = self.next_signed_f32();
        let angle = self.next_f32() * std::f32::consts::TAU;
        let r = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(r * angle.cos(), r * angle.sin(), z)
    }
}

fn axis_component(v: Vec3, axis: usize) -> f32 {
    match axis {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

fn set_axis_component(v: &mut Vec3, axis: usize, value: f32) {
    match axis {
        0 => v.x = value,
        1 => v.y = value,
        _ => v.z = value,
    }
}

/// Generates deterministic Voronoi cell sites strictly inside `bounds`.
///
/// When `impact_point` is provided and `clustering > 0.0`, generated sites are
/// pulled toward `impact_point` (clamped inside `bounds`) to produce smaller
/// fragments near the strike zone.
pub fn generate_voronoi_sites(
    bounds: FractureAabb,
    count: usize,
    seed: u64,
    impact_point: Option<Vec3>,
    clustering: f32,
) -> Vec<Vec3> {
    if count == 0 || !bounds.is_valid() {
        return Vec::new();
    }
    let mut rng = SplitMix64::new(seed);
    let size = bounds.size();
    let cluster = clustering.clamp(0.0, 1.0);
    let mut sites = Vec::with_capacity(count);

    for _ in 0..count {
        let mut p = Vec3::new(
            bounds.min.x + rng.next_f32() * size.x,
            bounds.min.y + rng.next_f32() * size.y,
            bounds.min.z + rng.next_f32() * size.z,
        );
        if let Some(impact) = impact_point
            && cluster > 0.0
        {
            let clamped_impact = impact.clamp(bounds.min, bounds.max);
            // Bias a fraction of the move toward the impact using a squared sample
            // so sites cluster densely near the strike while still covering the volume.
            let pull = rng.next_f32() * cluster;
            p = p.lerp(clamped_impact, pull);
        }
        sites.push(p);
    }

    sites
}

/// Computes an outward linear impulse velocity for a fragment centered at
/// `fragment_center` relative to `impact_point`.
pub fn compute_outward_impulse(
    fragment_center: Vec3,
    impact_point: Vec3,
    mass: f32,
    config: &FractureConfig,
    fallback_dir: Vec3,
) -> Vec3 {
    let offset = fragment_center - impact_point;
    let dist = offset.length();
    let mut dir = if dist > 1e-5 {
        offset / dist
    } else {
        fallback_dir.normalize_or_zero()
    };

    if dir.length_squared() < 1e-6 {
        dir = Vec3::Y;
    }

    dir += Vec3::Y * config.upward_bias;
    let dir = dir.normalize_or_zero();
    if dir.length_squared() < 1e-6 {
        return Vec3::ZERO;
    }

    let falloff = 1.0 + config.radial_falloff.max(0.0) * dist;
    let mass_scale = 1.0 / mass.max(0.05).powf(0.15);
    let speed = config.impulse_strength / falloff * mass_scale;
    dir * speed
}

/// Fractures `bounds` into Voronoi-style axis-aligned cells using
/// `config.cell_count` generated sites.
///
/// Validates inputs and returns a [`FractureError`] on invalid bounds, density,
/// or zero cells.
pub fn try_fracture_aabb_voronoi(
    bounds: FractureAabb,
    impact_point: Vec3,
    config: &FractureConfig,
) -> Result<FractureResult, FractureError> {
    if !bounds.is_valid() {
        return Err(FractureError::EmptyBounds);
    }
    if !config.density.is_finite() || config.density < 0.0 {
        return Err(FractureError::InvalidDensity);
    }
    if config.cell_count == 0 {
        return Err(FractureError::ZeroCells);
    }

    let sites = generate_voronoi_sites(
        bounds,
        config.cell_count,
        config.seed,
        Some(impact_point),
        config.impact_clustering,
    );
    Ok(fracture_aabb_with_sites(
        bounds,
        &sites,
        impact_point,
        config,
    ))
}

/// Convenience wrapper around [`try_fracture_aabb_voronoi`] that returns an empty
/// fragment list if bounds are degenerate.
pub fn fracture_aabb_voronoi(
    bounds: FractureAabb,
    impact_point: Vec3,
    config: &FractureConfig,
) -> FractureResult {
    try_fracture_aabb_voronoi(bounds, impact_point, config).unwrap_or(FractureResult {
        source_bounds: bounds,
        impact_point,
        fragments: Vec::new(),
    })
}

/// Splits `bounds` around caller-supplied Voronoi `sites` via recursive
/// bisector partitioning.
///
/// Each recursive step chooses the axis with the greatest site spread (falling
/// back to the longest box axis) and splits at the midpoint between the median
/// pair of sites. This produces strictly non-overlapping, volume-conserving
/// fragment AABBs that approximate a Voronoi cell decomposition.
pub fn fracture_aabb_with_sites(
    bounds: FractureAabb,
    sites: &[Vec3],
    impact_point: Vec3,
    config: &FractureConfig,
) -> FractureResult {
    if !bounds.is_valid() || sites.is_empty() {
        return FractureResult {
            source_bounds: bounds,
            impact_point,
            fragments: Vec::new(),
        };
    }

    let clamped_sites: Vec<Vec3> = sites
        .iter()
        .map(|s| s.clamp(bounds.min, bounds.max))
        .collect();

    let min_extent = config.min_fragment_extent.max(1e-4);
    let mut leaves: Vec<(FractureAabb, Vec3)> = Vec::with_capacity(clamped_sites.len());
    partition_voronoi_cell(bounds, clamped_sites, min_extent, &mut leaves);

    let mut rng = SplitMix64::new(config.seed ^ 0xA5A5_5A5A_1234_5678);
    let density = if config.density.is_finite() && config.density >= 0.0 {
        config.density
    } else {
        0.0
    };
    let max_spin = config.angular_speed.max(0.0);

    let fragments = leaves
        .into_iter()
        .enumerate()
        .map(|(i, (cell_bounds, site))| {
            let center = cell_bounds.center();
            let half_extents = cell_bounds.half_extents();
            let mass = cell_bounds.volume() * density;
            let fallback_dir = rng.next_unit_vec3();
            let linear_velocity =
                compute_outward_impulse(center, impact_point, mass, config, fallback_dir);
            let spin_speed = rng.next_f32() * max_spin;
            let angular_velocity = rng.next_unit_vec3() * spin_speed;
            FractureFragment {
                id: i as u32,
                bounds: cell_bounds,
                center,
                half_extents,
                mass,
                linear_velocity,
                angular_velocity,
                site,
            }
        })
        .collect();

    FractureResult {
        source_bounds: bounds,
        impact_point,
        fragments,
    }
}

fn partition_voronoi_cell(
    bounds: FractureAabb,
    mut sites: Vec<Vec3>,
    min_extent: f32,
    out: &mut Vec<(FractureAabb, Vec3)>,
) {
    if sites.len() <= 1 {
        let site = sites.first().copied().unwrap_or_else(|| bounds.center());
        out.push((bounds, site));
        return;
    }

    let size = bounds.size();
    let mut best_axis: Option<usize> = None;
    let mut best_spread = -1.0_f32;

    for axis in 0..3 {
        if axis_component(size, axis) < min_extent * 2.0 {
            continue;
        }
        let mut s_min = f32::INFINITY;
        let mut s_max = f32::NEG_INFINITY;
        for &site in &sites {
            let v = axis_component(site, axis);
            if v < s_min {
                s_min = v;
            }
            if v > s_max {
                s_max = v;
            }
        }
        let spread = s_max - s_min;
        if spread > best_spread {
            best_spread = spread;
            best_axis = Some(axis);
        }
    }

    let Some(axis) = best_axis else {
        out.push((bounds, sites[0]));
        return;
    };

    sites.sort_by(|a, b| {
        axis_component(*a, axis)
            .partial_cmp(&axis_component(*b, axis))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mid_idx = sites.len() / 2;
    let lo_bound = axis_component(bounds.min, axis) + min_extent;
    let hi_bound = axis_component(bounds.max, axis) - min_extent;
    let raw_split = if best_spread > 1e-5 {
        0.5 * (axis_component(sites[mid_idx - 1], axis) + axis_component(sites[mid_idx], axis))
    } else {
        0.5 * (axis_component(bounds.min, axis) + axis_component(bounds.max, axis))
    };
    let split = raw_split.clamp(lo_bound, hi_bound);

    let mut left_max = bounds.max;
    set_axis_component(&mut left_max, axis, split);
    let mut right_min = bounds.min;
    set_axis_component(&mut right_min, axis, split);

    let left_bounds = FractureAabb {
        min: bounds.min,
        max: left_max,
    };
    let right_bounds = FractureAabb {
        min: right_min,
        max: bounds.max,
    };

    let right_sites = sites.split_off(mid_idx);
    partition_voronoi_cell(left_bounds, sites, min_extent, out);
    partition_voronoi_cell(right_bounds, right_sites, min_extent, out);
}

/// Splits `bounds` into a regular `divisions = [nx, ny, nz]` grid of
/// non-overlapping fragment boxes with outward impulse velocities.
pub fn fracture_aabb_grid(
    bounds: FractureAabb,
    divisions: [usize; 3],
    impact_point: Vec3,
    config: &FractureConfig,
) -> FractureResult {
    let [nx, ny, nz] = divisions;
    if !bounds.is_valid() || nx == 0 || ny == 0 || nz == 0 {
        return FractureResult {
            source_bounds: bounds,
            impact_point,
            fragments: Vec::new(),
        };
    }

    let size = bounds.size();
    let step = Vec3::new(size.x / nx as f32, size.y / ny as f32, size.z / nz as f32);
    let density = if config.density.is_finite() && config.density >= 0.0 {
        config.density
    } else {
        0.0
    };
    let max_spin = config.angular_speed.max(0.0);
    let mut rng = SplitMix64::new(config.seed ^ 0x517C_C1B7_2722_0A95);
    let mut fragments = Vec::with_capacity(nx * ny * nz);
    let mut id = 0u32;

    for ix in 0..nx {
        for iy in 0..ny {
            for iz in 0..nz {
                let min = Vec3::new(
                    bounds.min.x + step.x * ix as f32,
                    bounds.min.y + step.y * iy as f32,
                    bounds.min.z + step.z * iz as f32,
                );
                let max = Vec3::new(
                    if ix + 1 == nx {
                        bounds.max.x
                    } else {
                        min.x + step.x
                    },
                    if iy + 1 == ny {
                        bounds.max.y
                    } else {
                        min.y + step.y
                    },
                    if iz + 1 == nz {
                        bounds.max.z
                    } else {
                        min.z + step.z
                    },
                );
                let cell_bounds = FractureAabb { min, max };
                let center = cell_bounds.center();
                let half_extents = cell_bounds.half_extents();
                let mass = cell_bounds.volume() * density;
                let fallback_dir = rng.next_unit_vec3();
                let linear_velocity =
                    compute_outward_impulse(center, impact_point, mass, config, fallback_dir);
                let spin_speed = rng.next_f32() * max_spin;
                let angular_velocity = rng.next_unit_vec3() * spin_speed;
                fragments.push(FractureFragment {
                    id,
                    bounds: cell_bounds,
                    center,
                    half_extents,
                    mass,
                    linear_velocity,
                    angular_velocity,
                    site: center,
                });
                id += 1;
            }
        }
    }

    FractureResult {
        source_bounds: bounds,
        impact_point,
        fragments,
    }
}

/// Applies an additional radial blast impulse to fragments within `radius` of
/// `origin`, mutating their `linear_velocity` in place.
pub fn apply_radial_blast(
    fragments: &mut [FractureFragment],
    origin: Vec3,
    strength: f32,
    radius: f32,
) {
    if radius <= 0.0 || strength == 0.0 {
        return;
    }
    for frag in fragments {
        let offset = frag.center - origin;
        let dist = offset.length();
        if dist >= radius {
            continue;
        }
        let dir = if dist > 1e-5 { offset / dist } else { Vec3::Y };
        let attenuation = 1.0 - (dist / radius);
        let mass_scale = 1.0 / frag.mass.max(0.05).powf(0.15);
        frag.linear_velocity += dir * (strength * attenuation * mass_scale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_box() -> FractureAabb {
        FractureAabb::from_center_half_extents(Vec3::ZERO, Vec3::ONE)
    }

    #[test]
    fn aabb_normalization_and_queries() {
        let b = FractureAabb::new(Vec3::new(1.0, -2.0, 3.0), Vec3::new(-1.0, 2.0, -1.0));
        assert_eq!(b.min, Vec3::new(-1.0, -2.0, -1.0));
        assert_eq!(b.max, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(b.size(), Vec3::new(2.0, 4.0, 4.0));
        assert!((b.volume() - 32.0).abs() < 1e-5);
        assert!(b.is_valid());
        assert!(b.contains(Vec3::ZERO));
        assert!(!b.contains(Vec3::new(10.0, 0.0, 0.0)));
    }

    #[test]
    fn voronoi_fracture_conserves_volume_and_mass() {
        let bounds = unit_box();
        let cfg = FractureConfig {
            cell_count: 16,
            density: 2.5,
            seed: 42,
            ..Default::default()
        };
        let res = fracture_aabb_voronoi(bounds, Vec3::ZERO, &cfg);
        assert_eq!(res.fragments.len(), 16);
        assert!((res.total_volume() - bounds.volume()).abs() < 1e-3);
        assert!((res.total_mass() - bounds.volume() * 2.5).abs() < 1e-2);
    }

    #[test]
    fn voronoi_fragments_do_not_overlap() {
        let bounds =
            FractureAabb::from_center_half_extents(Vec3::new(2.0, 3.0, -1.0), Vec3::splat(2.0));
        let cfg = FractureConfig {
            cell_count: 12,
            seed: 7,
            ..Default::default()
        };
        let res = fracture_aabb_voronoi(bounds, bounds.center(), &cfg);
        for i in 0..res.fragments.len() {
            assert!(res.fragments[i].bounds.is_valid());
            assert!(bounds.contains(res.fragments[i].center));
            for j in (i + 1)..res.fragments.len() {
                assert!(
                    !res.fragments[i]
                        .bounds
                        .overlaps_strict(&res.fragments[j].bounds),
                    "fragments {i} and {j} overlap"
                );
            }
        }
    }

    #[test]
    fn voronoi_fracture_is_deterministic() {
        let bounds = unit_box();
        let cfg = FractureConfig {
            cell_count: 10,
            seed: 123456,
            ..Default::default()
        };
        let a = fracture_aabb_voronoi(bounds, Vec3::new(0.2, 0.0, -0.3), &cfg);
        let b = fracture_aabb_voronoi(bounds, Vec3::new(0.2, 0.0, -0.3), &cfg);
        assert_eq!(a, b);
    }

    #[test]
    fn outward_velocities_point_away_from_impact() {
        let bounds = unit_box();
        let impact = Vec3::ZERO;
        let cfg = FractureConfig {
            cell_count: 8,
            upward_bias: 0.0,
            impulse_strength: 10.0,
            ..Default::default()
        };
        let res = fracture_aabb_voronoi(bounds, impact, &cfg);
        for frag in &res.fragments {
            let outward = frag.center - impact;
            if outward.length() > 1e-4 {
                assert!(
                    frag.linear_velocity.dot(outward) > 0.0,
                    "fragment {} velocity {:?} does not point away from impact",
                    frag.id,
                    frag.linear_velocity
                );
            }
        }
    }

    #[test]
    fn invalid_inputs_return_expected_errors() {
        let cfg = FractureConfig::default();
        let flat = FractureAabb::new(Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0));
        assert_eq!(
            try_fracture_aabb_voronoi(flat, Vec3::ZERO, &cfg),
            Err(FractureError::EmptyBounds)
        );

        let nan_box = FractureAabb::new(Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ONE);
        assert_eq!(
            try_fracture_aabb_voronoi(nan_box, Vec3::ZERO, &cfg),
            Err(FractureError::EmptyBounds)
        );

        let bad_density = FractureConfig {
            density: -1.0,
            ..Default::default()
        };
        assert_eq!(
            try_fracture_aabb_voronoi(unit_box(), Vec3::ZERO, &bad_density),
            Err(FractureError::InvalidDensity)
        );

        let zero_cells = FractureConfig {
            cell_count: 0,
            ..Default::default()
        };
        assert_eq!(
            try_fracture_aabb_voronoi(unit_box(), Vec3::ZERO, &zero_cells),
            Err(FractureError::ZeroCells)
        );
    }

    #[test]
    fn single_cell_returns_original_box() {
        let bounds = unit_box();
        let cfg = FractureConfig {
            cell_count: 1,
            ..Default::default()
        };
        let res = fracture_aabb_voronoi(bounds, Vec3::new(0.0, -1.0, 0.0), &cfg);
        assert_eq!(res.fragments.len(), 1);
        assert_eq!(res.fragments[0].bounds, bounds);
    }

    #[test]
    fn min_fragment_extent_stops_over_splitting() {
        let thin = FractureAabb::from_center_half_extents(Vec3::ZERO, Vec3::new(0.05, 0.05, 0.05));
        let cfg = FractureConfig {
            cell_count: 64,
            min_fragment_extent: 0.04,
            ..Default::default()
        };
        let res = fracture_aabb_voronoi(thin, Vec3::ZERO, &cfg);
        assert!(res.fragments.len() < 64);
        assert!((res.total_volume() - thin.volume()).abs() < 1e-5);
    }

    #[test]
    fn grid_fracture_exact_count_and_volume() {
        let bounds = FractureAabb::from_center_half_extents(Vec3::ZERO, Vec3::new(2.0, 1.0, 3.0));
        let cfg = FractureConfig::default();
        let res = fracture_aabb_grid(bounds, [2, 3, 4], Vec3::ZERO, &cfg);
        assert_eq!(res.fragments.len(), 24);
        assert!((res.total_volume() - bounds.volume()).abs() < 1e-3);

        let empty = fracture_aabb_grid(bounds, [2, 0, 4], Vec3::ZERO, &cfg);
        assert!(empty.fragments.is_empty());
    }

    #[test]
    fn custom_sites_and_coincident_sites_handled() {
        let bounds = unit_box();
        let sites = vec![Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::new(0.5, 0.5, 0.5)];
        let cfg = FractureConfig::default();
        let res = fracture_aabb_with_sites(bounds, &sites, Vec3::ZERO, &cfg);
        assert_eq!(res.fragments.len(), 4);
        assert!((res.total_volume() - bounds.volume()).abs() < 1e-3);
    }

    #[test]
    fn radial_blast_accelerates_only_fragments_inside_radius() {
        let bounds = FractureAabb::from_center_half_extents(Vec3::ZERO, Vec3::new(5.0, 1.0, 1.0));
        let cfg = FractureConfig {
            impulse_strength: 0.0,
            angular_speed: 0.0,
            ..Default::default()
        };
        let mut res = fracture_aabb_grid(bounds, [4, 1, 1], Vec3::ZERO, &cfg);
        apply_radial_blast(&mut res.fragments, Vec3::new(-4.0, 0.0, 0.0), 10.0, 3.0);

        // Near fragment should gain velocity; far fragment beyond radius stays zero.
        let near = res
            .fragments
            .iter()
            .min_by(|a, b| a.center.x.partial_cmp(&b.center.x).unwrap())
            .unwrap();
        let far = res
            .fragments
            .iter()
            .max_by(|a, b| a.center.x.partial_cmp(&b.center.x).unwrap())
            .unwrap();
        assert!(near.linear_velocity.length() > 0.0);
        assert_eq!(far.linear_velocity, Vec3::ZERO);
    }

    #[test]
    fn serde_json_roundtrip() {
        let cfg = FractureConfig {
            cell_count: 4,
            seed: 99,
            ..Default::default()
        };
        let res = fracture_aabb_voronoi(unit_box(), Vec3::new(0.0, 0.0, 1.0), &cfg);
        let json = serde_json::to_string(&res).expect("serialize FractureResult");
        let back: FractureResult = serde_json::from_str(&json).expect("deserialize FractureResult");
        assert_eq!(res, back);
    }
}
