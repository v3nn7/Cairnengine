//! Screen-space ambient occlusion (SSAO) hemisphere evaluator and bilateral edge-preserving blur.
//!
//! Operates on CPU-side linear depth and view-space normal buffers to evaluate tangent-space
//! hemisphere occlusion and filter noise without bleeding across depth or normal discontinuities.

use glam::{Mat3, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_3, TAU};

const DEFAULT_SAMPLE_COUNT: u32 = 16;
const DEFAULT_RADIUS: f32 = 0.5;
const DEFAULT_BIAS: f32 = 0.025;
const DEFAULT_INTENSITY: f32 = 1.0;
const DEFAULT_POWER: f32 = 1.0;
const DEFAULT_BLUR_RADIUS: u32 = 2;
const DEFAULT_DEPTH_SIGMA: f32 = 0.1;
const DEFAULT_NORMAL_SIGMA: f32 = 0.25;
const DEFAULT_SPATIAL_SIGMA: f32 = 2.0;
const DEFAULT_NOISE_SIZE: u32 = 4;

const DEFAULT_FOV_Y_RADIANS: f32 = FRAC_PI_3;
const DEFAULT_NEAR: f32 = 0.1;
const DEFAULT_FAR: f32 = 100.0;

const KERNEL_SEED: u64 = 0x51A0_CE32_B79F_1021;
const NOISE_SEED: u64 = 0x9E37_79B9_7F4A_7C15;
const KERNEL_MIN_SCALE: f32 = 0.1;
const KERNEL_MAX_SCALE: f32 = 1.0;
const MIN_VEC_LENGTH_SQ: f32 = 1.0e-6;
const MIN_SIGMA: f32 = 1.0e-4;

/// Configuration parameters for the SSAO evaluation and bilateral blur passes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SsaoPassConfig {
    /// Number of hemisphere kernel samples taken per pixel.
    pub sample_count: u32,
    /// View-space sampling radius around each shading point.
    pub radius: f32,
    /// View-space depth bias to suppress self-occlusion on flat surfaces.
    pub bias: f32,
    /// Linear multiplier applied to raw accumulated occlusion before inversion.
    pub intensity: f32,
    /// Contrast exponent applied to the final `[0.0, 1.0]` ambient occlusion factor.
    pub power: f32,
    /// Half-width (in pixels) of the square bilateral blur kernel.
    pub blur_radius: u32,
    /// Depth similarity standard deviation for the bilateral blur.
    pub depth_sigma: f32,
    /// Normal similarity standard deviation (`1.0 - dot(n0, n1)`) for the bilateral blur.
    pub normal_sigma: f32,
    /// Spatial Gaussian standard deviation (in pixels) for the bilateral blur.
    pub spatial_sigma: f32,
    /// Edge length (in pixels) of the square tangent-space rotation noise tile.
    pub noise_size: u32,
}

impl Default for SsaoPassConfig {
    fn default() -> Self {
        Self {
            sample_count: DEFAULT_SAMPLE_COUNT,
            radius: DEFAULT_RADIUS,
            bias: DEFAULT_BIAS,
            intensity: DEFAULT_INTENSITY,
            power: DEFAULT_POWER,
            blur_radius: DEFAULT_BLUR_RADIUS,
            depth_sigma: DEFAULT_DEPTH_SIGMA,
            normal_sigma: DEFAULT_NORMAL_SIGMA,
            spatial_sigma: DEFAULT_SPATIAL_SIGMA,
            noise_size: DEFAULT_NOISE_SIZE,
        }
    }
}

impl SsaoPassConfig {
    /// Returns a copy with finite, non-negative/positive bounds enforced.
    pub fn sanitized(&self) -> Self {
        let finite_non_neg = |v: f32, fallback: f32| {
            if v.is_finite() { v.max(0.0) } else { fallback }
        };
        let finite_sigma = |v: f32, fallback: f32| {
            if v.is_finite() && v > 0.0 {
                v.max(MIN_SIGMA)
            } else {
                fallback
            }
        };

        Self {
            sample_count: self.sample_count.max(1),
            radius: finite_non_neg(self.radius, DEFAULT_RADIUS),
            bias: finite_non_neg(self.bias, DEFAULT_BIAS),
            intensity: finite_non_neg(self.intensity, DEFAULT_INTENSITY),
            power: finite_non_neg(self.power, DEFAULT_POWER),
            blur_radius: self.blur_radius,
            depth_sigma: finite_sigma(self.depth_sigma, DEFAULT_DEPTH_SIGMA),
            normal_sigma: finite_sigma(self.normal_sigma, DEFAULT_NORMAL_SIGMA),
            spatial_sigma: finite_sigma(self.spatial_sigma, DEFAULT_SPATIAL_SIGMA),
            noise_size: self.noise_size.max(1),
        }
    }
}

/// Camera projection parameters used to reconstruct view-space positions and project samples.
///
/// Uses a right-handed view-space convention where the camera sits at the origin and looks
/// down the `-Z` axis (`linear_depth = -view_pos.z > 0.0`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SsaoCameraParams {
    /// Vertical field of view in radians.
    pub fov_y_radians: f32,
    /// Near clipping plane distance (positive view-space units).
    pub near: f32,
    /// Far clipping plane distance (positive view-space units).
    pub far: f32,
}

impl Default for SsaoCameraParams {
    fn default() -> Self {
        Self {
            fov_y_radians: DEFAULT_FOV_Y_RADIANS,
            near: DEFAULT_NEAR,
            far: DEFAULT_FAR,
        }
    }
}

impl SsaoCameraParams {
    /// Computes the aspect ratio (`width / height`), returning `1.0` for zero dimensions.
    pub fn aspect(&self, width: u32, height: u32) -> f32 {
        if width == 0 || height == 0 {
            1.0
        } else {
            width as f32 / height as f32
        }
    }

    /// Reconstructs a view-space position from normalized UV coordinates (`[0, 1]^2`) and
    /// positive linear depth.
    ///
    /// `u = 0` is left, `u = 1` is right, `v = 0` is top, `v = 1` is bottom.
    pub fn reconstruct_view_pos(&self, u: f32, v: f32, linear_depth: f32, aspect: f32) -> Vec3 {
        let tan_half_fov = (self
            .fov_y_radians
            .clamp(1.0e-3, std::f32::consts::PI - 1.0e-3)
            * 0.5)
            .tan();
        let ndc_x = u * 2.0 - 1.0;
        let ndc_y = 1.0 - v * 2.0;
        Vec3::new(
            ndc_x * tan_half_fov * aspect.max(1.0e-4) * linear_depth,
            ndc_y * tan_half_fov * linear_depth,
            -linear_depth,
        )
    }

    /// Projects a view-space position into normalized screen UV coordinates (`[0, 1]^2`).
    ///
    /// Returns `None` if the point lies on or behind the camera plane (`view_pos.z >= -near`).
    pub fn project_to_uv(&self, view_pos: Vec3, aspect: f32) -> Option<Vec2> {
        let depth = -view_pos.z;
        if !depth.is_finite() || depth <= self.near.max(1.0e-5) {
            return None;
        }
        let tan_half_fov = (self
            .fov_y_radians
            .clamp(1.0e-3, std::f32::consts::PI - 1.0e-3)
            * 0.5)
            .tan();
        let safe_aspect = aspect.max(1.0e-4);
        let ndc_x = view_pos.x / (depth * tan_half_fov * safe_aspect);
        let ndc_y = view_pos.y / (depth * tan_half_fov);
        let u = ndc_x * 0.5 + 0.5;
        let v = 0.5 - ndc_y * 0.5;
        if u.is_finite() && v.is_finite() {
            Some(Vec2::new(u, v))
        } else {
            None
        }
    }
}

/// CPU-side linear depth and view-space normal buffer consumed by SSAO.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DepthNormalBuffer {
    /// Buffer width in pixels.
    pub width: u32,
    /// Buffer height in pixels.
    pub height: u32,
    /// Row-major positive linear view-space depths. Non-positive or non-finite values denote sky.
    pub depths: Vec<f32>,
    /// Row-major view-space surface normals.
    pub normals: Vec<Vec3>,
}

impl DepthNormalBuffer {
    /// Allocates a buffer filled with sky depth (`0.0`) and forward-facing normals (`+Z`).
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            depths: vec![0.0; len],
            normals: vec![Vec3::Z; len],
        }
    }

    /// Constructs a buffer from existing row-major depth and normal arrays if their lengths match
    /// `width * height`.
    pub fn from_vecs(
        width: u32,
        height: u32,
        depths: Vec<f32>,
        normals: Vec<Vec3>,
    ) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?;
        if depths.len() != expected || normals.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            depths,
            normals,
        })
    }

    /// Returns the total pixel count (`width * height`).
    pub fn pixel_count(&self) -> usize {
        self.depths.len()
    }

    /// Converts `(x, y)` coordinates to a linear slice index when in bounds.
    pub fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x < self.width && y < self.height {
            Some((y as usize) * (self.width as usize) + (x as usize))
        } else {
            None
        }
    }

    /// Writes the depth and normal for pixel `(x, y)` if in bounds.
    pub fn set_pixel(&mut self, x: u32, y: u32, depth: f32, normal: Vec3) {
        if let Some(idx) = self.index(x, y) {
            self.depths[idx] = depth;
            self.normals[idx] = normal;
        }
    }

    /// Returns the linear depth at `(x, y)` if in bounds.
    pub fn get_depth(&self, x: u32, y: u32) -> Option<f32> {
        self.index(x, y).map(|idx| self.depths[idx])
    }

    /// Returns the view-space normal at `(x, y)` if in bounds.
    pub fn get_normal(&self, x: u32, y: u32) -> Option<Vec3> {
        self.index(x, y).map(|idx| self.normals[idx])
    }

    /// Returns `true` if `depth` represents valid scene geometry within `(0.0, max_depth]`.
    pub fn is_valid_depth(depth: f32, max_depth: f32) -> bool {
        depth.is_finite() && depth > 0.0 && depth <= max_depth
    }

    /// Returns the normalized normal at `(x, y)` or `Vec3::Z` if degenerate/out of bounds.
    pub fn get_unit_normal(&self, x: u32, y: u32) -> Vec3 {
        self.get_normal(x, y)
            .and_then(|n| {
                if n.is_finite() && n.length_squared() > MIN_VEC_LENGTH_SQ {
                    Some(n.normalize())
                } else {
                    None
                }
            })
            .unwrap_or(Vec3::Z)
    }

    /// Reconstructs the view-space position at pixel center `(x + 0.5, y + 0.5)`.
    pub fn reconstruct_view_pos(&self, x: u32, y: u32, camera: &SsaoCameraParams) -> Option<Vec3> {
        let depth = self.get_depth(x, y)?;
        if !Self::is_valid_depth(depth, camera.far) {
            return None;
        }
        let u = (x as f32 + 0.5) / self.width as f32;
        let v = (y as f32 + 0.5) / self.height as f32;
        Some(camera.reconstruct_view_pos(u, v, depth, camera.aspect(self.width, self.height)))
    }
}

/// Single-channel ambient occlusion buffer with values in `[0.0, 1.0]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AoBuffer {
    /// Buffer width in pixels.
    pub width: u32,
    /// Buffer height in pixels.
    pub height: u32,
    /// Row-major occlusion values (`1.0` = unoccluded, `0.0` = fully occluded).
    pub values: Vec<f32>,
}

impl AoBuffer {
    /// Allocates an AO buffer filled with `fill` clamped to `[0.0, 1.0]`.
    pub fn new(width: u32, height: u32, fill: f32) -> Self {
        let clamped = if fill.is_finite() {
            fill.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            values: vec![clamped; len],
        }
    }

    /// Reads the AO value at `(x, y)` if in bounds.
    pub fn get(&self, x: u32, y: u32) -> Option<f32> {
        if x < self.width && y < self.height {
            Some(self.values[(y as usize) * (self.width as usize) + (x as usize)])
        } else {
            None
        }
    }

    /// Writes the AO value at `(x, y)` clamped to `[0.0, 1.0]` if in bounds.
    pub fn set(&mut self, x: u32, y: u32, value: f32) {
        if x < self.width && y < self.height {
            let clamped = if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                1.0
            };
            self.values[(y as usize) * (self.width as usize) + (x as usize)] = clamped;
        }
    }

    /// Computes the arithmetic mean AO value, returning `1.0` for an empty buffer.
    pub fn mean(&self) -> f32 {
        if self.values.is_empty() {
            return 1.0;
        }
        let sum: f32 = self.values.iter().copied().sum();
        sum / self.values.len() as f32
    }

    /// Returns `(min, max)` AO values, or `None` if the buffer is empty.
    pub fn min_max(&self) -> Option<(f32, f32)> {
        let mut iter = self.values.iter().copied();
        let first = iter.next()?;
        let mut min_v = first;
        let mut max_v = first;
        for v in iter {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
        Some((min_v, max_v))
    }
}

/// Summary metrics for an SSAO evaluation + bilateral blur pass.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SsaoPassStats {
    /// Width of the evaluated frame in pixels.
    pub width: u32,
    /// Height of the evaluated frame in pixels.
    pub height: u32,
    /// Number of pixels with valid scene geometry depth.
    pub valid_pixels: usize,
    /// Mean AO value of the raw hemisphere evaluation buffer.
    pub raw_mean_ao: f32,
    /// Mean AO value of the bilaterally blurred output buffer.
    pub blurred_mean_ao: f32,
}

/// Combined output of [`run_ssao_pass`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SsaoPassResult {
    /// Unfiltered hemisphere SSAO evaluation output.
    pub raw: AoBuffer,
    /// Edge-preserving bilaterally blurred SSAO output.
    pub blurred: AoBuffer,
    /// Aggregate summary statistics.
    pub stats: SsaoPassStats,
}

/// Deterministic SplitMix64 generator for reproducible kernel and rotation noise tables.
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

    fn next_f32(&mut self) -> f32 {
        let bits = self.next_u64() >> 40;
        (bits as f32) * (1.0 / (1u32 << 24) as f32)
    }

    fn next_signed_f32(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() <= 1.0e-8 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Generates a deterministic tangent-space SSAO kernel in the `+Z` unit hemisphere.
///
/// Every vector satisfies `0.0 < v.length() <= 1.0` and `v.z >= 0.0`.
/// Sample magnitudes follow a quadratic accelerating curve so more samples cluster near the origin.
pub fn generate_hemisphere_kernel(sample_count: u32) -> Vec<Vec3> {
    if sample_count == 0 {
        return Vec::new();
    }

    let mut rng = SplitMix64::new(KERNEL_SEED);
    let mut kernel = Vec::with_capacity(sample_count as usize);

    for i in 0..sample_count {
        let dir = loop {
            let candidate = Vec3::new(rng.next_signed_f32(), rng.next_signed_f32(), rng.next_f32());
            if candidate.length_squared() > MIN_VEC_LENGTH_SQ {
                break candidate.normalize();
            }
        };
        let t = i as f32 / sample_count as f32;
        let scale = lerp(KERNEL_MIN_SCALE, KERNEL_MAX_SCALE, t * t);
        let mag = rng.next_f32().max(0.05) * scale;
        kernel.push(dir * mag.clamp(1.0e-3, 1.0));
    }

    kernel
}

/// Generates a deterministic `noise_size x noise_size` tile of unit XY-plane rotation vectors.
pub fn generate_rotation_noise(noise_size: u32) -> Vec<Vec3> {
    if noise_size == 0 {
        return Vec::new();
    }

    let mut rng = SplitMix64::new(NOISE_SEED);
    let count = (noise_size as usize).saturating_mul(noise_size as usize);
    let mut noise = Vec::with_capacity(count);

    for _ in 0..count {
        let angle = rng.next_f32() * TAU;
        noise.push(Vec3::new(angle.cos(), angle.sin(), 0.0));
    }

    noise
}

/// Constructs an orthonormal right-handed TBN matrix whose `+Z` axis is aligned with `normal`.
///
/// Uses Gram-Schmidt orthonormalization against `random_vec` with a deterministic fallback axis
/// when `random_vec` is nearly collinear with `normal`.
pub fn build_tbn(normal: Vec3, random_vec: Vec3) -> Mat3 {
    let n = if normal.is_finite() && normal.length_squared() > MIN_VEC_LENGTH_SQ {
        normal.normalize()
    } else {
        Vec3::Z
    };

    let proj = random_vec - n * random_vec.dot(n);
    let tangent = if proj.is_finite() && proj.length_squared() > MIN_VEC_LENGTH_SQ {
        proj.normalize()
    } else {
        let fallback = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
        (fallback - n * fallback.dot(n)).normalize()
    };

    let bitangent = n.cross(tangent).normalize();
    Mat3::from_cols(tangent, bitangent, n)
}

/// Evaluates hemisphere SSAO at a single pixel `(x, y)`.
///
/// Returns `1.0` for out-of-bounds pixels, sky/background pixels, or zero-radius configurations.
pub fn evaluate_pixel_ssao(
    buffer: &DepthNormalBuffer,
    x: u32,
    y: u32,
    camera: &SsaoCameraParams,
    config: &SsaoPassConfig,
    kernel: &[Vec3],
    noise: &[Vec3],
) -> f32 {
    let cfg = config.sanitized();
    let Some(origin_depth) = buffer.get_depth(x, y) else {
        return 1.0;
    };
    if !DepthNormalBuffer::is_valid_depth(origin_depth, camera.far)
        || kernel.is_empty()
        || cfg.radius <= 0.0
    {
        return 1.0;
    }

    let aspect = camera.aspect(buffer.width, buffer.height);
    let u = (x as f32 + 0.5) / buffer.width as f32;
    let v = (y as f32 + 0.5) / buffer.height as f32;
    let origin = camera.reconstruct_view_pos(u, v, origin_depth, aspect);
    let normal = buffer.get_unit_normal(x, y);

    let random_vec = if noise.is_empty() {
        Vec3::X
    } else {
        let nx = x % cfg.noise_size;
        let ny = y % cfg.noise_size;
        let idx = (ny as usize) * (cfg.noise_size as usize) + (nx as usize);
        noise.get(idx).copied().unwrap_or(Vec3::X)
    };

    let tbn = build_tbn(normal, random_vec);
    let mut occlusion = 0.0_f32;

    for &sample in kernel {
        let sample_pos = origin + tbn * (sample * cfg.radius);
        let sample_pos_depth = -sample_pos.z;
        let Some(sample_uv) = camera.project_to_uv(sample_pos, aspect) else {
            continue;
        };
        if !(0.0..=1.0).contains(&sample_uv.x) || !(0.0..=1.0).contains(&sample_uv.y) {
            continue;
        }

        let sx = ((sample_uv.x * buffer.width as f32).floor() as i64)
            .clamp(0, buffer.width as i64 - 1) as u32;
        let sy = ((sample_uv.y * buffer.height as f32).floor() as i64)
            .clamp(0, buffer.height as i64 - 1) as u32;

        let Some(scene_depth) = buffer.get_depth(sx, sy) else {
            continue;
        };
        if !DepthNormalBuffer::is_valid_depth(scene_depth, camera.far) {
            continue;
        }

        let range_check = smoothstep(
            0.0,
            1.0,
            cfg.radius / (origin_depth - scene_depth).abs().max(1.0e-6),
        );
        if scene_depth < sample_pos_depth - cfg.bias {
            occlusion += range_check;
        }
    }

    let normalized = (occlusion / kernel.len() as f32) * cfg.intensity;
    let ao = (1.0 - normalized).clamp(0.0, 1.0);
    ao.powf(cfg.power).clamp(0.0, 1.0)
}

/// Evaluates the full-frame raw SSAO buffer using hemisphere sampling.
pub fn evaluate_ssao(
    buffer: &DepthNormalBuffer,
    camera: &SsaoCameraParams,
    config: &SsaoPassConfig,
) -> AoBuffer {
    let cfg = config.sanitized();
    let mut output = AoBuffer::new(buffer.width, buffer.height, 1.0);
    if buffer.width == 0 || buffer.height == 0 {
        return output;
    }

    let kernel = generate_hemisphere_kernel(cfg.sample_count);
    let noise = generate_rotation_noise(cfg.noise_size);

    for y in 0..buffer.height {
        for x in 0..buffer.width {
            let ao = evaluate_pixel_ssao(buffer, x, y, camera, &cfg, &kernel, &noise);
            output.set(x, y, ao);
        }
    }

    output
}

/// Applies an edge-preserving joint bilateral blur to an AO buffer guided by depth and normals.
pub fn bilateral_blur(
    ao: &AoBuffer,
    gbuffer: &DepthNormalBuffer,
    camera: &SsaoCameraParams,
    config: &SsaoPassConfig,
) -> AoBuffer {
    let cfg = config.sanitized();
    if ao.width != gbuffer.width
        || ao.height != gbuffer.height
        || ao.width == 0
        || ao.height == 0
        || cfg.blur_radius == 0
    {
        return ao.clone();
    }

    let mut out = AoBuffer::new(ao.width, ao.height, 1.0);
    let inv_two_spatial_sq = 0.5 / (cfg.spatial_sigma * cfg.spatial_sigma);
    let inv_two_depth_sq = 0.5 / (cfg.depth_sigma * cfg.depth_sigma);
    let inv_two_normal_sq = 0.5 / (cfg.normal_sigma * cfg.normal_sigma);
    let r = cfg.blur_radius as i32;
    let max_x = ao.width as i32 - 1;
    let max_y = ao.height as i32 - 1;

    for y in 0..ao.height {
        for x in 0..ao.width {
            let center_ao = ao.get(x, y).unwrap_or(1.0);
            let center_depth = gbuffer.get_depth(x, y).unwrap_or(0.0);
            if !DepthNormalBuffer::is_valid_depth(center_depth, camera.far) {
                out.set(x, y, center_ao);
                continue;
            }
            let center_normal = gbuffer.get_unit_normal(x, y);

            let mut weighted_sum = 0.0_f32;
            let mut weight_total = 0.0_f32;

            for dy in -r..=r {
                let ny = y as i32 + dy;
                if ny < 0 || ny > max_y {
                    continue;
                }
                for dx in -r..=r {
                    let nx = x as i32 + dx;
                    if nx < 0 || nx > max_x {
                        continue;
                    }
                    let ux = nx as u32;
                    let uy = ny as u32;
                    let neighbor_depth = gbuffer.get_depth(ux, uy).unwrap_or(0.0);
                    if !DepthNormalBuffer::is_valid_depth(neighbor_depth, camera.far) {
                        continue;
                    }

                    let neighbor_normal = gbuffer.get_unit_normal(ux, uy);
                    let dist_sq = (dx * dx + dy * dy) as f32;
                    let depth_diff = neighbor_depth - center_depth;
                    let normal_diff = 1.0 - center_normal.dot(neighbor_normal).clamp(-1.0, 1.0);

                    let w_spatial = (-dist_sq * inv_two_spatial_sq).exp();
                    let w_depth = (-(depth_diff * depth_diff) * inv_two_depth_sq).exp();
                    let w_normal = (-(normal_diff * normal_diff) * inv_two_normal_sq).exp();
                    let weight = w_spatial * w_depth * w_normal;

                    weighted_sum += ao.get(ux, uy).unwrap_or(center_ao) * weight;
                    weight_total += weight;
                }
            }

            if weight_total > 1.0e-8 {
                out.set(x, y, weighted_sum / weight_total);
            } else {
                out.set(x, y, center_ao);
            }
        }
    }

    out
}

/// Runs the full SSAO pass (hemisphere evaluation + bilateral blur) and returns stats.
pub fn run_ssao_pass(
    buffer: &DepthNormalBuffer,
    camera: &SsaoCameraParams,
    config: &SsaoPassConfig,
) -> SsaoPassResult {
    let raw = evaluate_ssao(buffer, camera, config);
    let blurred = bilateral_blur(&raw, buffer, camera, config);
    let valid_pixels = buffer
        .depths
        .iter()
        .filter(|&&d| DepthNormalBuffer::is_valid_depth(d, camera.far))
        .count();

    let stats = SsaoPassStats {
        width: buffer.width,
        height: buffer.height,
        valid_pixels,
        raw_mean_ao: raw.mean(),
        blurred_mean_ao: blurred.mean(),
    };

    SsaoPassResult {
        raw,
        blurred,
        stats,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_buffer(width: u32, height: u32, depth: f32, normal: Vec3) -> DepthNormalBuffer {
        let mut buf = DepthNormalBuffer::new(width, height);
        for y in 0..height {
            for x in 0..width {
                buf.set_pixel(x, y, depth, normal);
            }
        }
        buf
    }

    #[test]
    fn config_sanitized_clamps_invalid_values() {
        let bad = SsaoPassConfig {
            sample_count: 0,
            radius: f32::NAN,
            bias: -1.0,
            intensity: f32::INFINITY,
            power: -2.0,
            blur_radius: 0,
            depth_sigma: 0.0,
            normal_sigma: f32::NEG_INFINITY,
            spatial_sigma: -3.0,
            noise_size: 0,
        };
        let clean = bad.sanitized();
        assert_eq!(clean.sample_count, 1);
        assert_eq!(clean.radius, DEFAULT_RADIUS);
        assert_eq!(clean.bias, 0.0);
        assert_eq!(clean.intensity, DEFAULT_INTENSITY);
        assert_eq!(clean.power, 0.0);
        assert_eq!(clean.blur_radius, 0);
        assert_eq!(clean.depth_sigma, DEFAULT_DEPTH_SIGMA);
        assert_eq!(clean.normal_sigma, DEFAULT_NORMAL_SIGMA);
        assert_eq!(clean.spatial_sigma, DEFAULT_SPATIAL_SIGMA);
        assert_eq!(clean.noise_size, 1);
    }

    #[test]
    fn hemisphere_kernel_is_deterministic_and_valid() {
        let a = generate_hemisphere_kernel(32);
        let b = generate_hemisphere_kernel(32);
        assert_eq!(a.len(), 32);
        assert_eq!(a, b);
        for v in a {
            assert!(v.is_finite());
            assert!(v.z >= 0.0);
            let len = v.length();
            assert!(len > 0.0 && len <= 1.0 + 1.0e-5);
        }
        assert!(generate_hemisphere_kernel(0).is_empty());
    }

    #[test]
    fn rotation_noise_vectors_are_unit_xy() {
        let noise = generate_rotation_noise(4);
        assert_eq!(noise.len(), 16);
        for v in noise {
            assert!((v.length() - 1.0).abs() < 1.0e-5);
            assert_eq!(v.z, 0.0);
        }
        assert!(generate_rotation_noise(0).is_empty());
    }

    #[test]
    fn build_tbn_is_orthonormal_even_when_collinear() {
        let tbn = build_tbn(Vec3::Z, Vec3::Z);
        let t = tbn.col(0);
        let b = tbn.col(1);
        let n = tbn.col(2);
        assert!((t.length() - 1.0).abs() < 1.0e-5);
        assert!((b.length() - 1.0).abs() < 1.0e-5);
        assert!((n.length() - 1.0).abs() < 1.0e-5);
        assert!(t.dot(b).abs() < 1.0e-5);
        assert!(t.dot(n).abs() < 1.0e-5);
        assert!(b.dot(n).abs() < 1.0e-5);
        assert!((tbn.determinant() - 1.0).abs() < 1.0e-5);
    }

    #[test]
    fn camera_reconstruct_and_project_round_trip() {
        let cam = SsaoCameraParams::default();
        let aspect = cam.aspect(64, 32);
        let u = 0.25;
        let v = 0.7;
        let depth = 7.5;
        let pos = cam.reconstruct_view_pos(u, v, depth, aspect);
        let uv = cam.project_to_uv(pos, aspect).expect("in front of camera");
        assert!((uv.x - u).abs() < 1.0e-5);
        assert!((uv.y - v).abs() < 1.0e-5);
        assert!(
            cam.project_to_uv(Vec3::new(0.0, 0.0, 1.0), aspect)
                .is_none()
        );
    }

    #[test]
    fn flat_surface_is_unoccluded_and_sky_returns_one() {
        let cam = SsaoCameraParams::default();
        let cfg = SsaoPassConfig {
            sample_count: 16,
            radius: 0.5,
            bias: 0.05,
            ..SsaoPassConfig::default()
        };
        let mut buf = flat_buffer(16, 16, 5.0, Vec3::Z);
        buf.set_pixel(0, 0, 0.0, Vec3::Z); // sky pixel

        let ao = evaluate_ssao(&buf, &cam, &cfg);
        assert_eq!(ao.get(0, 0), Some(1.0));
        assert!(ao.get(8, 8).unwrap() > 0.98);
    }

    #[test]
    fn depth_step_crease_is_more_occluded_than_open_wall() {
        let cam = SsaoCameraParams::default();
        let cfg = SsaoPassConfig {
            sample_count: 32,
            radius: 1.5,
            bias: 0.02,
            intensity: 1.5,
            ..SsaoPassConfig::default()
        };
        let width = 32;
        let height = 32;
        let mut buf = flat_buffer(width, height, 6.0, Vec3::Z);
        // Raise left half much closer to camera, casting occlusion onto the right-side crease.
        for y in 0..height {
            for x in 0..16 {
                buf.set_pixel(x, y, 4.7, Vec3::Z);
            }
        }

        let ao = evaluate_ssao(&buf, &cam, &cfg);
        let crease_ao = ao.get(16, 16).unwrap();
        let open_ao = ao.get(28, 16).unwrap();
        assert!(
            crease_ao < open_ao - 0.1,
            "expected crease ({crease_ao}) < open ({open_ao})"
        );
    }

    #[test]
    fn bilateral_blur_smooths_flat_noise() {
        let cam = SsaoCameraParams::default();
        let cfg = SsaoPassConfig {
            blur_radius: 2,
            spatial_sigma: 2.0,
            depth_sigma: 0.1,
            normal_sigma: 0.25,
            ..SsaoPassConfig::default()
        };
        let gbuf = flat_buffer(16, 16, 5.0, Vec3::Z);
        let mut raw = AoBuffer::new(16, 16, 1.0);
        for y in 0..16 {
            for x in 0..16 {
                raw.set(x, y, if (x + y) % 2 == 0 { 0.2 } else { 0.8 });
            }
        }

        let blurred = bilateral_blur(&raw, &gbuf, &cam, &cfg);
        let center = blurred.get(8, 8).unwrap();
        assert!((center - 0.5).abs() < 0.08, "expected ~0.5, got {center}");
    }

    #[test]
    fn bilateral_blur_preserves_depth_edge() {
        let cam = SsaoCameraParams::default();
        let cfg = SsaoPassConfig {
            blur_radius: 2,
            spatial_sigma: 2.0,
            depth_sigma: 0.05,
            normal_sigma: 0.25,
            ..SsaoPassConfig::default()
        };
        let mut gbuf = flat_buffer(16, 16, 2.0, Vec3::Z);
        let mut raw = AoBuffer::new(16, 16, 0.1);
        for y in 0..16 {
            for x in 8..16 {
                gbuf.set_pixel(x, y, 8.0, Vec3::Z);
                raw.set(x, y, 0.95);
            }
        }

        let blurred = bilateral_blur(&raw, &gbuf, &cam, &cfg);
        assert!(blurred.get(7, 8).unwrap() < 0.15);
        assert!(blurred.get(8, 8).unwrap() > 0.90);
    }

    #[test]
    fn bilateral_blur_preserves_normal_edge() {
        let cam = SsaoCameraParams::default();
        let cfg = SsaoPassConfig {
            blur_radius: 2,
            spatial_sigma: 2.0,
            depth_sigma: 0.2,
            normal_sigma: 0.1,
            ..SsaoPassConfig::default()
        };
        let mut gbuf = flat_buffer(16, 16, 5.0, Vec3::X);
        let mut raw = AoBuffer::new(16, 16, 0.15);
        for y in 0..16 {
            for x in 8..16 {
                gbuf.set_pixel(x, y, 5.0, Vec3::Y);
                raw.set(x, y, 0.95);
            }
        }

        let blurred = bilateral_blur(&raw, &gbuf, &cam, &cfg);
        assert!(blurred.get(7, 8).unwrap() < 0.20);
        assert!(blurred.get(8, 8).unwrap() > 0.90);
    }

    #[test]
    fn run_ssao_pass_and_serde_round_trip() {
        let cam = SsaoCameraParams::default();
        let cfg = SsaoPassConfig::default();
        let mut buf = flat_buffer(8, 8, 5.0, Vec3::Z);
        buf.set_pixel(0, 0, 0.0, Vec3::Z);

        let result = run_ssao_pass(&buf, &cam, &cfg);
        assert_eq!(result.stats.width, 8);
        assert_eq!(result.stats.height, 8);
        assert_eq!(result.stats.valid_pixels, 63);

        let json = serde_json::to_string(&result).expect("serialize");
        let decoded: SsaoPassResult = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, result);
    }
}
