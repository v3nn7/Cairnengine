//! Froxel-based volumetric fog utilities.
//!
//! Provides 3D froxel grid indexing, exponential (and blended linear/exponential)
//! depth slicing, the Henyey-Greenstein phase function, and energy-conserving
//! Beer-Lambert front-to-back integration.

use std::f32::consts::PI;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Minimum allowed near-plane distance to avoid division by zero or `ln(0)`.
const MIN_NEAR: f32 = 1e-4;
/// Minimum allowed span between near and far planes.
const MIN_DEPTH_SPAN: f32 = 1e-3;
/// Clamping bound for Henyey-Greenstein anisotropy to avoid singularities at `g = ±1`.
const MAX_HG_ANISOTROPY: f32 = 0.999;
/// Threshold below which slice extinction uses the linear limit to avoid `0 / 0`.
const EXTINCTION_EPSILON: f32 = 1e-6;
/// Number of bisection iterations used to invert hybrid linear/exponential slicing.
const HYBRID_INVERSE_ITERS: u32 = 32;

/// Configuration for a screen-aligned 3D froxel grid.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FroxelGridConfig {
    /// Number of horizontal tiles across the viewport.
    pub width: u32,
    /// Number of vertical tiles across the viewport.
    pub height: u32,
    /// Number of depth slices between `near` and `far`.
    pub depth: u32,
    /// Near view-space distance of the grid (always `>= 1e-4`).
    pub near: f32,
    /// Far view-space distance of the grid (always `> near`).
    pub far: f32,
    /// Blend between linear (`0.0`) and exponential (`1.0`) depth slicing.
    pub depth_distribution: f32,
}

impl Default for FroxelGridConfig {
    fn default() -> Self {
        Self {
            width: 160,
            height: 90,
            depth: 64,
            near: 0.1,
            far: 128.0,
            depth_distribution: 1.0,
        }
    }
}

impl FroxelGridConfig {
    /// Creates a new configuration, clamping dimensions to at least `1`,
    /// `near` to `>= 1e-4`, `far` to `> near`, and `depth_distribution` to `[0, 1]`.
    pub fn new(
        width: u32,
        height: u32,
        depth: u32,
        near: f32,
        far: f32,
        depth_distribution: f32,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let depth = depth.max(1);
        let near = if near.is_finite() {
            near.max(MIN_NEAR)
        } else {
            0.1
        };
        let far = if far.is_finite() {
            far.max(near + MIN_DEPTH_SPAN)
        } else {
            near + 128.0
        };
        let depth_distribution = if depth_distribution.is_finite() {
            depth_distribution.clamp(0.0, 1.0)
        } else {
            1.0
        };

        Self {
            width,
            height,
            depth,
            near,
            far,
            depth_distribution,
        }
    }

    /// Returns the total number of froxels in the grid.
    pub fn froxel_count(&self) -> usize {
        (self.width as usize) * (self.height as usize) * (self.depth as usize)
    }

    /// Returns `true` if `coord` lies within `[0, width) x [0, height) x [0, depth)`.
    pub fn in_bounds(&self, coord: FroxelCoord) -> bool {
        coord.x < self.width && coord.y < self.height && coord.z < self.depth
    }

    /// Converts a 3D froxel coordinate into a flat row-major slice index
    /// (`x + y * width + z * width * height`), returning `None` if out of bounds.
    pub fn to_index(&self, coord: FroxelCoord) -> Option<usize> {
        if !self.in_bounds(coord) {
            return None;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        Some(coord.x as usize + coord.y as usize * w + coord.z as usize * w * h)
    }

    /// Converts a flat index back into a 3D [`FroxelCoord`], returning `None` if out of bounds.
    pub fn from_index(&self, index: usize) -> Option<FroxelCoord> {
        if index >= self.froxel_count() {
            return None;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let layer_size = w * h;
        let z = index / layer_size;
        let rem = index % layer_size;
        let y = rem / w;
        let x = rem % w;
        Some(FroxelCoord {
            x: x as u32,
            y: y as u32,
            z: z as u32,
        })
    }

    /// Clamps signed integer coordinates into valid grid bounds.
    pub fn clamp_coord(&self, x: i32, y: i32, z: i32) -> FroxelCoord {
        FroxelCoord {
            x: x.clamp(0, self.width as i32 - 1) as u32,
            y: y.clamp(0, self.height as i32 - 1) as u32,
            z: z.clamp(0, self.depth as i32 - 1) as u32,
        }
    }

    /// Evaluates view-space depth for a normalized slice coordinate `t` in `[0, 1]`.
    ///
    /// When `depth_distribution == 1.0`, this is pure exponential slicing:
    /// `near * (far / near)^t`. When `depth_distribution == 0.0`, it is linear.
    pub fn depth_from_normalized(&self, t: f32) -> f32 {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let z_lin = self.near + (self.far - self.near) * t;
        if self.depth_distribution == 0.0 {
            return z_lin;
        }
        let z_exp = self.near * (self.far / self.near).powf(t);
        if self.depth_distribution == 1.0 {
            return z_exp;
        }
        z_lin + (z_exp - z_lin) * self.depth_distribution
    }

    /// Evaluates the inverse mapping from view-space depth to normalized slice coordinate `[0, 1]`.
    pub fn normalized_from_depth(&self, view_depth: f32) -> f32 {
        if !view_depth.is_finite() || view_depth <= self.near {
            return 0.0;
        }
        if view_depth >= self.far {
            return 1.0;
        }
        if self.depth_distribution == 0.0 {
            return (view_depth - self.near) / (self.far - self.near);
        }
        if self.depth_distribution == 1.0 {
            return (view_depth / self.near).ln() / (self.far / self.near).ln();
        }

        // Strictly monotonic on [0, 1], so bisection converges cleanly.
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..HYBRID_INVERSE_ITERS {
            let mid = 0.5 * (lo + hi);
            if self.depth_from_normalized(mid) < view_depth {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    }

    /// Returns the view-space depth at continuous slice coordinate `slice` in `[0, depth]`.
    pub fn depth_from_slice(&self, slice: f32) -> f32 {
        let t = if slice.is_finite() {
            (slice / self.depth as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.depth_from_normalized(t)
    }

    /// Returns the continuous slice coordinate in `[0, depth]` for a view-space depth.
    pub fn slice_from_depth(&self, view_depth: f32) -> f32 {
        self.normalized_from_depth(view_depth) * self.depth as f32
    }

    /// Returns the integer slice index in `0..depth` containing `view_depth`.
    pub fn slice_index_from_depth(&self, view_depth: f32) -> u32 {
        let s = self.slice_from_depth(view_depth).floor();
        if !s.is_finite() || s <= 0.0 {
            0
        } else {
            (s as u32).min(self.depth - 1)
        }
    }

    /// Returns the `(near_depth, far_depth)` view-space bounds of `slice`.
    pub fn slice_depth_bounds(&self, slice: u32) -> (f32, f32) {
        let clamped = slice.min(self.depth - 1);
        let z0 = self.depth_from_slice(clamped as f32);
        let z1 = self.depth_from_slice((clamped + 1) as f32);
        (z0, z1)
    }

    /// Returns the view-space thickness of `slice`.
    pub fn slice_thickness(&self, slice: u32) -> f32 {
        let (z0, z1) = self.slice_depth_bounds(slice);
        (z1 - z0).max(0.0)
    }

    /// Returns the view-space depth at the center of `slice`.
    pub fn slice_center_depth(&self, slice: u32) -> f32 {
        let clamped = slice.min(self.depth - 1);
        self.depth_from_slice(clamped as f32 + 0.5)
    }

    /// Maps normalized screen UV `(u, v)` and view-space depth to an integer [`FroxelCoord`].
    pub fn uv_depth_to_froxel(&self, u: f32, v: f32, view_depth: f32) -> FroxelCoord {
        let u = if u.is_finite() {
            u.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let v = if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let x = ((u * self.width as f32).floor() as i32).clamp(0, self.width as i32 - 1) as u32;
        let y = ((v * self.height as f32).floor() as i32).clamp(0, self.height as i32 - 1) as u32;
        let z = self.slice_index_from_depth(view_depth);
        FroxelCoord { x, y, z }
    }

    /// Maps a [`FroxelCoord`] to its center normalized screen UV and view-space depth.
    pub fn froxel_to_uv_depth(&self, coord: FroxelCoord) -> (Vec2, f32) {
        let clamped = self.clamp_coord(coord.x as i32, coord.y as i32, coord.z as i32);
        let u = (clamped.x as f32 + 0.5) / self.width as f32;
        let v = (clamped.y as f32 + 0.5) / self.height as f32;
        let z = self.slice_center_depth(clamped.z);
        (Vec2::new(u, v), z)
    }
}

/// Integer 3D coordinate inside a [`FroxelGrid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct FroxelCoord {
    pub x: u32,
    pub y: u32,
    pub z: u32,
}

impl FroxelCoord {
    /// Creates a new froxel coordinate.
    pub const fn new(x: u32, y: u32, z: u32) -> Self {
        Self { x, y, z }
    }
}

/// Unintegrated participating-media properties stored in a single froxel.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct FroxelSample {
    /// Volumetric in-scattered radiance per unit distance (`sigma_s * L_in`).
    pub in_scatter: Vec3,
    /// Total extinction coefficient (`sigma_t = sigma_a + sigma_s`, in `1 / distance`).
    pub extinction: f32,
}

impl FroxelSample {
    /// Creates a new froxel sample, clamping negative or non-finite values to zero.
    pub fn new(in_scatter: Vec3, extinction: f32) -> Self {
        Self {
            in_scatter: sanitize_non_negative_vec3(in_scatter),
            extinction: sanitize_non_negative_f32(extinction),
        }
    }

    /// Creates a sanitized sample from separate scattering/absorption coefficients and radiance.
    pub fn from_medium(scattering: f32, absorption: f32, incident_radiance: Vec3) -> Self {
        let sigma_s = sanitize_non_negative_f32(scattering);
        let sigma_a = sanitize_non_negative_f32(absorption);
        let radiance = sanitize_non_negative_vec3(incident_radiance);
        Self {
            in_scatter: radiance * sigma_s,
            extinction: sigma_s + sigma_a,
        }
    }
}

/// Cumulative integrated scattering and transmittance up to the far edge of a froxel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IntegratedFroxel {
    /// Accumulated RGB in-scattered radiance along the view ray.
    pub in_scatter: Vec3,
    /// Remaining transmittance in `[0.0, 1.0]` along the view ray.
    pub transmittance: f32,
}

impl Default for IntegratedFroxel {
    fn default() -> Self {
        Self {
            in_scatter: Vec3::ZERO,
            transmittance: 1.0,
        }
    }
}

impl IntegratedFroxel {
    /// Creates a new integrated froxel value.
    pub const fn new(in_scatter: Vec3, transmittance: f32) -> Self {
        Self {
            in_scatter,
            transmittance,
        }
    }
}

/// Evaluates the Henyey-Greenstein phase function `p(cos_theta, g)`.
///
/// `g` is the anisotropy parameter in `(-1, 1)`:
/// - `g = 0` yields isotropic scattering (`1 / (4 * PI)`).
/// - `g > 0` yields forward scattering (peak at `cos_theta = 1`).
/// - `g < 0` yields backward scattering (peak at `cos_theta = -1`).
///
/// Inputs are safely clamped (`cos_theta` to `[-1, 1]`, `g` to `[-0.999, 0.999]`)
/// to avoid singularities and `NaN`s.
pub fn henyey_greenstein(cos_theta: f32, g: f32) -> f32 {
    let cos_theta = if cos_theta.is_finite() {
        cos_theta.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let g = if g.is_finite() {
        g.clamp(-MAX_HG_ANISOTROPY, MAX_HG_ANISOTROPY)
    } else {
        0.0
    };

    let g2 = g * g;
    let denom = (1.0 + g2 - 2.0 * g * cos_theta).max(1e-8);
    (1.0 - g2) / (4.0 * PI * denom * denom.sqrt())
}

/// Evaluates the Henyey-Greenstein phase function from incoming and outgoing travel directions.
///
/// `incoming_dir` is the direction the light travels into the scattering point,
/// and `outgoing_dir` is the direction the scattered photon travels (toward the camera).
/// Returns the isotropic value `1 / (4 * PI)` if either vector has near-zero length.
pub fn henyey_greenstein_vecs(incoming_dir: Vec3, outgoing_dir: Vec3, g: f32) -> f32 {
    let in_len_sq = incoming_dir.length_squared();
    let out_len_sq = outgoing_dir.length_squared();
    if in_len_sq <= 1e-12
        || out_len_sq <= 1e-12
        || !in_len_sq.is_finite()
        || !out_len_sq.is_finite()
    {
        return henyey_greenstein(0.0, 0.0);
    }
    let cos_theta = incoming_dir.dot(outgoing_dir) / (in_len_sq.sqrt() * out_len_sq.sqrt());
    henyey_greenstein(cos_theta, g)
}

/// Evaluates a normalized blend of two Henyey-Greenstein lobes (commonly a forward
/// lobe and a backward lobe for clouds or atmospheric haze).
pub fn dual_lobe_henyey_greenstein(
    cos_theta: f32,
    g_forward: f32,
    g_backward: f32,
    blend: f32,
) -> f32 {
    let blend = if blend.is_finite() {
        blend.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let forward = henyey_greenstein(cos_theta, g_forward);
    let backward = henyey_greenstein(cos_theta, g_backward);
    backward + (forward - backward) * blend
}

/// Numerically integrates the Henyey-Greenstein phase function over the unit sphere
/// using the midpoint rule in `cos_theta`. For any valid `g`, this approaches `1.0`.
pub fn integrate_phase_over_sphere(g: f32, samples: u32) -> f32 {
    let n = samples.max(1);
    let d_cos = 2.0 / n as f32;
    let mut sum = 0.0_f32;
    for i in 0..n {
        let cos_theta = -1.0 + (i as f32 + 0.5) * d_cos;
        sum += henyey_greenstein(cos_theta, g) * d_cos;
    }
    sum * 2.0 * PI
}

/// Evaluates Beer-Lambert transmittance `exp(-extinction * distance)`.
///
/// Negative or non-finite inputs are clamped to `0.0`, so the returned value is always
/// within `[0.0, 1.0]`.
pub fn beer_lambert_transmittance(extinction: f32, distance: f32) -> f32 {
    let sigma_t = sanitize_non_negative_f32(extinction);
    let d = sanitize_non_negative_f32(distance);
    (-sigma_t * d).exp().clamp(0.0, 1.0)
}

/// Integrates a single froxel slice front-to-back using the analytical, energy-conserving
/// Beer-Lambert formulation (Hillaire / Frostbite):
///
/// ```text
/// T_slice = exp(-sigma_t * step_length)
/// S_slice = in_scatter * (1 - T_slice) / sigma_t   (limit: in_scatter * step_length as sigma_t -> 0)
/// accum.in_scatter    += accum.transmittance * S_slice
/// accum.transmittance *= T_slice
/// ```
pub fn integrate_slice_energy_conserving(
    accum: IntegratedFroxel,
    sample: FroxelSample,
    step_length: f32,
) -> IntegratedFroxel {
    let sigma_t = sanitize_non_negative_f32(sample.extinction);
    let in_scatter = sanitize_non_negative_vec3(sample.in_scatter);
    let step = sanitize_non_negative_f32(step_length);

    let slice_transmittance = (-sigma_t * step).exp().clamp(0.0, 1.0);
    let slice_scatter = if sigma_t > EXTINCTION_EPSILON {
        in_scatter * ((1.0 - slice_transmittance) / sigma_t)
    } else {
        in_scatter * step
    };

    IntegratedFroxel {
        in_scatter: accum.in_scatter + accum.transmittance * slice_scatter,
        transmittance: (accum.transmittance * slice_transmittance).clamp(0.0, 1.0),
    }
}

/// Composites an integrated volumetric fog sample onto a scene radiance color.
pub fn apply_fog(scene_color: Vec3, fog: IntegratedFroxel) -> Vec3 {
    scene_color * fog.transmittance.clamp(0.0, 1.0) + fog.in_scatter
}

/// CPU-side 3D froxel grid storing participating-media samples and integrated results.
#[derive(Debug, Clone)]
pub struct FroxelGrid {
    config: FroxelGridConfig,
    samples: Vec<FroxelSample>,
    integrated: Vec<IntegratedFroxel>,
}

impl FroxelGrid {
    /// Allocates an empty froxel grid initialized to zero scattering and unit transmittance.
    pub fn new(config: FroxelGridConfig) -> Self {
        let count = config.froxel_count();
        Self {
            config,
            samples: vec![FroxelSample::default(); count],
            integrated: vec![IntegratedFroxel::default(); count],
        }
    }

    /// Returns the grid configuration.
    pub fn config(&self) -> &FroxelGridConfig {
        &self.config
    }

    /// Clears all raw samples to zero and resets integrated values to unit transmittance.
    pub fn clear(&mut self) {
        self.samples.fill(FroxelSample::default());
        self.integrated.fill(IntegratedFroxel::default());
    }

    /// Fills every froxel in the grid with a copy of `sample`.
    pub fn fill_uniform(&mut self, sample: FroxelSample) {
        let sanitized = FroxelSample::new(sample.in_scatter, sample.extinction);
        self.samples.fill(sanitized);
    }

    /// Returns the raw sample at `coord`, or `None` if out of bounds.
    pub fn get_sample(&self, coord: FroxelCoord) -> Option<FroxelSample> {
        let idx = self.config.to_index(coord)?;
        Some(self.samples[idx])
    }

    /// Sets the raw sample at `coord`. Returns `false` if out of bounds.
    pub fn set_sample(&mut self, coord: FroxelCoord, sample: FroxelSample) -> bool {
        let Some(idx) = self.config.to_index(coord) else {
            return false;
        };
        self.samples[idx] = FroxelSample::new(sample.in_scatter, sample.extinction);
        true
    }

    /// Additively accumulates `delta` into the raw sample at `coord`.
    /// Returns `false` if out of bounds.
    pub fn accumulate_sample(&mut self, coord: FroxelCoord, delta: FroxelSample) -> bool {
        let Some(idx) = self.config.to_index(coord) else {
            return false;
        };
        let sanitized = FroxelSample::new(delta.in_scatter, delta.extinction);
        self.samples[idx].in_scatter += sanitized.in_scatter;
        self.samples[idx].extinction += sanitized.extinction;
        true
    }

    /// Returns the integrated result at `coord`, or `None` if out of bounds.
    pub fn get_integrated(&self, coord: FroxelCoord) -> Option<IntegratedFroxel> {
        let idx = self.config.to_index(coord)?;
        Some(self.integrated[idx])
    }

    /// Runs Beer-Lambert front-to-back integration across all depth columns.
    pub fn integrate_front_to_back(&mut self) {
        self.integrate_front_to_back_with_early_out(0.0);
    }

    /// Runs Beer-Lambert front-to-back integration, stopping slice accumulation along
    /// a ray once transmittance falls at or below `min_transmittance`.
    pub fn integrate_front_to_back_with_early_out(&mut self, min_transmittance: f32) {
        let threshold = if min_transmittance.is_finite() {
            min_transmittance.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let w = self.config.width;
        let h = self.config.height;
        let d = self.config.depth;

        // Precompute view-space thickness for every depth slice.
        let thicknesses: Vec<f32> = (0..d).map(|z| self.config.slice_thickness(z)).collect();

        for y in 0..h {
            for x in 0..w {
                let mut accum = IntegratedFroxel::default();
                let mut saturated = false;
                for (z, &step_length) in thicknesses.iter().enumerate() {
                    let idx = x as usize + y as usize * w as usize + z * w as usize * h as usize;
                    if !saturated {
                        accum = integrate_slice_energy_conserving(
                            accum,
                            self.samples[idx],
                            step_length,
                        );
                        if threshold > 0.0 && accum.transmittance <= threshold {
                            accum.transmittance = 0.0;
                            saturated = true;
                        }
                    }
                    self.integrated[idx] = accum;
                }
            }
        }
    }

    /// Nearest-neighbor lookup into the integrated volumetric grid.
    pub fn sample_integrated_nearest(&self, u: f32, v: f32, view_depth: f32) -> IntegratedFroxel {
        let coord = self.config.uv_depth_to_froxel(u, v, view_depth);
        self.get_integrated(coord).unwrap_or_default()
    }

    /// Trilinearly interpolates the integrated volumetric grid using center-aligned coordinates.
    pub fn sample_integrated_trilinear(&self, u: f32, v: f32, view_depth: f32) -> IntegratedFroxel {
        let u = if u.is_finite() {
            u.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let v = if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        };

        let fx = (u * self.config.width as f32 - 0.5).clamp(0.0, (self.config.width - 1) as f32);
        let fy = (v * self.config.height as f32 - 0.5).clamp(0.0, (self.config.height - 1) as f32);
        let fz = (self.config.slice_from_depth(view_depth) - 0.5)
            .clamp(0.0, (self.config.depth - 1) as f32);

        let x0 = fx.floor() as u32;
        let y0 = fy.floor() as u32;
        let z0 = fz.floor() as u32;
        let x1 = (x0 + 1).min(self.config.width - 1);
        let y1 = (y0 + 1).min(self.config.height - 1);
        let z1 = (z0 + 1).min(self.config.depth - 1);

        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let tz = fz - z0 as f32;

        let fetch = |x: u32, y: u32, z: u32| -> IntegratedFroxel {
            self.get_integrated(FroxelCoord::new(x, y, z))
                .unwrap_or_default()
        };

        let c000 = fetch(x0, y0, z0);
        let c100 = fetch(x1, y0, z0);
        let c010 = fetch(x0, y1, z0);
        let c110 = fetch(x1, y1, z0);
        let c001 = fetch(x0, y0, z1);
        let c101 = fetch(x1, y0, z1);
        let c011 = fetch(x0, y1, z1);
        let c111 = fetch(x1, y1, z1);

        let c00 = lerp_integrated(c000, c100, tx);
        let c10 = lerp_integrated(c010, c110, tx);
        let c01 = lerp_integrated(c001, c101, tx);
        let c11 = lerp_integrated(c011, c111, tx);

        let c0 = lerp_integrated(c00, c10, ty);
        let c1 = lerp_integrated(c01, c11, ty);

        lerp_integrated(c0, c1, tz)
    }
}

fn sanitize_non_negative_f32(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn sanitize_non_negative_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_non_negative_f32(v.x),
        sanitize_non_negative_f32(v.y),
        sanitize_non_negative_f32(v.z),
    )
}

fn lerp_integrated(a: IntegratedFroxel, b: IntegratedFroxel, t: f32) -> IntegratedFroxel {
    IntegratedFroxel {
        in_scatter: a.in_scatter.lerp(b.in_scatter, t),
        transmittance: a.transmittance + (b.transmittance - a.transmittance) * t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn config_clamps_invalid_inputs() {
        let cfg = FroxelGridConfig::new(0, 0, 0, -5.0, -10.0, 2.5);
        assert_eq!(cfg.width, 1);
        assert_eq!(cfg.height, 1);
        assert_eq!(cfg.depth, 1);
        assert!(cfg.near >= MIN_NEAR);
        assert!(cfg.far > cfg.near);
        assert_eq!(cfg.depth_distribution, 1.0);

        let nan_cfg = FroxelGridConfig::new(4, 3, 2, f32::NAN, f32::INFINITY, f32::NAN);
        assert!(nan_cfg.near.is_finite() && nan_cfg.near >= MIN_NEAR);
        assert!(nan_cfg.far.is_finite() && nan_cfg.far > nan_cfg.near);
        assert_eq!(nan_cfg.depth_distribution, 1.0);
    }

    #[test]
    fn froxel_index_roundtrip_and_bounds() {
        let cfg = FroxelGridConfig::new(4, 3, 5, 0.1, 100.0, 1.0);
        assert_eq!(cfg.froxel_count(), 60);

        let mut seen = vec![false; cfg.froxel_count()];
        for z in 0..cfg.depth {
            for y in 0..cfg.height {
                for x in 0..cfg.width {
                    let coord = FroxelCoord::new(x, y, z);
                    let idx = cfg.to_index(coord).expect("valid coord");
                    assert!(!seen[idx], "duplicate index {idx}");
                    seen[idx] = true;
                    assert_eq!(cfg.from_index(idx), Some(coord));
                }
            }
        }
        assert!(seen.into_iter().all(|v| v));

        assert_eq!(cfg.to_index(FroxelCoord::new(4, 0, 0)), None);
        assert_eq!(cfg.to_index(FroxelCoord::new(0, 3, 0)), None);
        assert_eq!(cfg.to_index(FroxelCoord::new(0, 0, 5)), None);
        assert_eq!(cfg.from_index(60), None);
        assert_eq!(cfg.clamp_coord(-3, 99, 2), FroxelCoord::new(0, 2, 2));
    }

    #[test]
    fn uv_depth_mapping_roundtrip_and_clamping() {
        let cfg = FroxelGridConfig::new(8, 6, 16, 0.2, 64.0, 1.0);
        for z in [0, 1, 7, 15] {
            let coord = FroxelCoord::new(3, 4, z);
            let (uv, depth) = cfg.froxel_to_uv_depth(coord);
            assert_eq!(cfg.uv_depth_to_froxel(uv.x, uv.y, depth), coord);
        }

        assert_eq!(
            cfg.uv_depth_to_froxel(-1.0, 2.0, 0.01),
            FroxelCoord::new(0, 5, 0)
        );
        assert_eq!(
            cfg.uv_depth_to_froxel(1.5, -0.5, 999.0),
            FroxelCoord::new(7, 0, 15)
        );
    }

    #[test]
    fn exponential_and_hybrid_depth_slicing() {
        for distribution in [0.0_f32, 0.5, 1.0] {
            let cfg = FroxelGridConfig::new(4, 4, 32, 0.1, 128.0, distribution);
            let (first_near, _) = cfg.slice_depth_bounds(0);
            let (_, last_far) = cfg.slice_depth_bounds(cfg.depth - 1);
            assert!(approx_eq(first_near, cfg.near, 1e-4));
            assert!(approx_eq(last_far, cfg.far, 1e-3));

            for s in 0..cfg.depth {
                let d = cfg.depth_from_slice(s as f32 + 0.5);
                let inv = cfg.slice_from_depth(d);
                assert!(
                    approx_eq(inv, s as f32 + 0.5, 1e-3),
                    "dist={distribution}, s={s}, inv={inv}"
                );
                assert_eq!(cfg.slice_index_from_depth(d), s);
            }
        }

        let exp_cfg = FroxelGridConfig::new(1, 1, 16, 0.1, 100.0, 1.0);
        for s in 0..(exp_cfg.depth - 1) {
            assert!(exp_cfg.slice_thickness(s + 1) > exp_cfg.slice_thickness(s));
        }

        let lin_cfg = FroxelGridConfig::new(1, 1, 16, 0.1, 100.1, 0.0);
        let expected_step = 100.0 / 16.0;
        for s in 0..lin_cfg.depth {
            assert!(approx_eq(lin_cfg.slice_thickness(s), expected_step, 1e-4));
        }
    }

    #[test]
    fn henyey_greenstein_properties_and_energy_conservation() {
        let iso = 1.0 / (4.0 * PI);
        for c in [-1.0_f32, -0.5, 0.0, 0.5, 1.0] {
            assert!(approx_eq(henyey_greenstein(c, 0.0), iso, 1e-6));
        }

        // Forward scattering peaks along cos_theta = 1; backward peaks along -1.
        assert!(henyey_greenstein(1.0, 0.7) > henyey_greenstein(-1.0, 0.7));
        assert!(henyey_greenstein(-1.0, -0.7) > henyey_greenstein(1.0, -0.7));

        // Symmetry: p(cos_theta, g) == p(-cos_theta, -g).
        assert!(approx_eq(
            henyey_greenstein(0.35, 0.6),
            henyey_greenstein(-0.35, -0.6),
            1e-6
        ));

        // Integral over the unit sphere equals 1.
        for g in [-0.7_f32, -0.3, 0.0, 0.3, 0.7] {
            let integral = integrate_phase_over_sphere(g, 4096);
            assert!(approx_eq(integral, 1.0, 1e-3), "g={g}, integral={integral}");
        }

        // Singularities and non-finite inputs remain finite.
        assert!(henyey_greenstein(1.0, 1.0).is_finite());
        assert!(henyey_greenstein(-1.0, -1.0).is_finite());
        assert!(henyey_greenstein(f32::NAN, 0.5).is_finite());
        assert!(henyey_greenstein(0.5, f32::NAN).is_finite());

        // Vector variant handles zero-length vectors gracefully.
        assert!(approx_eq(
            henyey_greenstein_vecs(Vec3::ZERO, Vec3::Z, 0.8),
            iso,
            1e-6
        ));
        assert!(approx_eq(
            henyey_greenstein_vecs(Vec3::Z * 2.0, Vec3::Z * 5.0, 0.5),
            henyey_greenstein(1.0, 0.5),
            1e-6
        ));

        // Dual-lobe endpoints match single lobes.
        assert!(approx_eq(
            dual_lobe_henyey_greenstein(0.2, 0.75, -0.35, 0.0),
            henyey_greenstein(0.2, -0.35),
            1e-6
        ));
        assert!(approx_eq(
            dual_lobe_henyey_greenstein(0.2, 0.75, -0.35, 1.0),
            henyey_greenstein(0.2, 0.75),
            1e-6
        ));
    }

    #[test]
    fn beer_lambert_transmittance_laws() {
        assert_eq!(beer_lambert_transmittance(0.0, 10.0), 1.0);
        assert_eq!(beer_lambert_transmittance(0.5, 0.0), 1.0);
        assert_eq!(beer_lambert_transmittance(-1.0, 5.0), 1.0);
        assert_eq!(beer_lambert_transmittance(f32::NAN, 5.0), 1.0);

        let t_a = beer_lambert_transmittance(0.25, 3.0);
        let t_b = beer_lambert_transmittance(0.25, 7.0);
        let t_ab = beer_lambert_transmittance(0.25, 10.0);
        assert!(approx_eq(t_a * t_b, t_ab, 1e-6));
    }

    #[test]
    fn uniform_fog_matches_analytical_closed_form() {
        let cfg = FroxelGridConfig::new(2, 2, 48, 0.1, 80.1, 1.0);
        let mut grid = FroxelGrid::new(cfg);

        let in_scatter = Vec3::new(0.4, 0.6, 0.9);
        let sigma_t = 0.05;
        grid.fill_uniform(FroxelSample::new(in_scatter, sigma_t));
        grid.integrate_front_to_back();

        let total_dist = cfg.far - cfg.near;
        let expected_t = (-sigma_t * total_dist).exp();
        let expected_s = in_scatter * ((1.0 - expected_t) / sigma_t);

        let end = grid
            .get_integrated(FroxelCoord::new(1, 0, cfg.depth - 1))
            .unwrap();
        assert!(approx_eq(end.transmittance, expected_t, 1e-5));
        assert!(approx_eq(end.in_scatter.x, expected_s.x, 1e-4));
        assert!(approx_eq(end.in_scatter.y, expected_s.y, 1e-4));
        assert!(approx_eq(end.in_scatter.z, expected_s.z, 1e-4));
    }

    #[test]
    fn zero_extinction_emissive_medium_integrates_linearly() {
        let cfg = FroxelGridConfig::new(1, 1, 16, 1.0, 21.0, 1.0);
        let mut grid = FroxelGrid::new(cfg);

        let emission = Vec3::new(0.2, 0.3, 0.5);
        grid.fill_uniform(FroxelSample::new(emission, 0.0));
        grid.integrate_front_to_back();

        let end = grid
            .get_integrated(FroxelCoord::new(0, 0, cfg.depth - 1))
            .unwrap();
        assert_eq!(end.transmittance, 1.0);
        let expected = emission * (cfg.far - cfg.near);
        assert!((end.in_scatter - expected).length() < 1e-3);
    }

    #[test]
    fn front_layer_occludes_back_layer_and_early_out_works() {
        let cfg = FroxelGridConfig::new(1, 1, 4, 0.1, 4.1, 0.0);
        let mut grid = FroxelGrid::new(cfg);

        // Slice 0 is heavily opaque with red glow; slice 2 is bright blue glow.
        grid.set_sample(
            FroxelCoord::new(0, 0, 0),
            FroxelSample::new(Vec3::new(10.0, 0.0, 0.0), 10.0),
        );
        grid.set_sample(
            FroxelCoord::new(0, 0, 2),
            FroxelSample::new(Vec3::new(0.0, 0.0, 100.0), 0.5),
        );

        grid.integrate_front_to_back_with_early_out(1e-3);
        let s0 = grid.get_integrated(FroxelCoord::new(0, 0, 0)).unwrap();
        let s2 = grid.get_integrated(FroxelCoord::new(0, 0, 2)).unwrap();
        assert_eq!(s0.transmittance, 0.0);
        assert_eq!(s2.transmittance, 0.0);
        // Because slice 0 saturated transmittance, slice 2 adds zero blue radiance.
        assert_eq!(s2.in_scatter, s0.in_scatter);
        assert!(s2.in_scatter.z == 0.0);

        // apply_fog check with partial transmittance.
        let scene = Vec3::new(2.0, 4.0, 6.0);
        let fog = IntegratedFroxel::new(Vec3::new(1.0, 1.0, 1.0), 0.25);
        assert_eq!(apply_fog(scene, fog), Vec3::new(1.5, 2.0, 2.5));
    }

    #[test]
    fn trilinear_sampling_matches_froxel_centers_and_interpolates() {
        let cfg = FroxelGridConfig::new(2, 2, 2, 0.1, 2.1, 0.0);
        let mut grid = FroxelGrid::new(cfg);

        grid.set_sample(
            FroxelCoord::new(0, 0, 0),
            FroxelSample::new(Vec3::new(0.0, 0.0, 0.0), 0.0),
        );
        grid.set_sample(
            FroxelCoord::new(0, 0, 1),
            FroxelSample::new(Vec3::new(2.0, 0.0, 0.0), 0.0),
        );
        grid.integrate_front_to_back();

        let (uv0, d0) = cfg.froxel_to_uv_depth(FroxelCoord::new(0, 0, 0));
        let (uv1, d1) = cfg.froxel_to_uv_depth(FroxelCoord::new(0, 0, 1));
        let v0 = grid.sample_integrated_trilinear(uv0.x, uv0.y, d0);
        let v1 = grid.sample_integrated_trilinear(uv1.x, uv1.y, d1);
        let vm = grid.sample_integrated_trilinear(uv0.x, uv0.y, 0.5 * (d0 + d1));

        assert!((v0.in_scatter - Vec3::ZERO).length() < 1e-5);
        assert!((v1.in_scatter - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-5);
        assert!((vm.in_scatter - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn serde_roundtrip_types() {
        let cfg = FroxelGridConfig::default();
        let cfg_json = serde_json::to_string(&cfg).unwrap();
        let cfg_back: FroxelGridConfig = serde_json::from_str(&cfg_json).unwrap();
        assert_eq!(cfg, cfg_back);

        let sample = FroxelSample::new(Vec3::new(0.1, 0.2, 0.3), 0.05);
        let sample_json = serde_json::to_string(&sample).unwrap();
        let sample_back: FroxelSample = serde_json::from_str(&sample_json).unwrap();
        assert_eq!(sample, sample_back);

        let coord = FroxelCoord::new(12, 34, 56);
        let coord_json = serde_json::to_string(&coord).unwrap();
        let coord_back: FroxelCoord = serde_json::from_str(&coord_json).unwrap();
        assert_eq!(coord, coord_back);

        let integrated = IntegratedFroxel::new(Vec3::new(0.5, 0.6, 0.7), 0.42);
        let integrated_json = serde_json::to_string(&integrated).unwrap();
        let integrated_back: IntegratedFroxel = serde_json::from_str(&integrated_json).unwrap();
        assert_eq!(integrated, integrated_back);
    }
}
