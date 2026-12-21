//! CPU particle simulation engine with shaped emitters, gravity, exponential drag,
//! divergence-free curl turbulence, color/size-over-life curves, and camera-facing
//! billboard quad packing.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Default finite-difference step for curl noise evaluation.
const CURL_EPSILON: f32 = 1.0e-3;

/// Deterministic `xorshift64*` PRNG used for reproducible particle spawning.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct RngState {
    state: u64,
}

impl RngState {
    fn new(seed: u64) -> Self {
        // Avoid the absorbing zero state.
        let state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform float in `[0.0, 1.0)`.
    fn next_f32(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) * (1.0 / (1u32 << 24) as f32)
    }

    /// Uniform float in `[min, max]`, safely ordered if `min > max`.
    fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        lo + (hi - lo) * self.next_f32()
    }

    /// Uniformly distributed unit direction vector on the unit sphere.
    fn unit_vec3(&mut self) -> Vec3 {
        let z = self.range_f32(-1.0, 1.0);
        let theta = self.range_f32(0.0, TAU);
        let r = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(r * theta.cos(), r * theta.sin(), z)
    }
}

/// A single RGBA keyframe along a particle's normalized lifetime `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorStop {
    pub t: f32,
    pub color: [f32; 4],
}

/// Piece-wise linear RGBA gradient evaluated over normalized particle age.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorGradient {
    pub stops: Vec<ColorStop>,
}

impl Default for ColorGradient {
    fn default() -> Self {
        Self::linear([1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 0.0])
    }
}

impl ColorGradient {
    /// Creates a gradient from arbitrary stops, sorted by `t`.
    pub fn new(mut stops: Vec<ColorStop>) -> Self {
        stops.sort_by(|a, b| a.t.total_cmp(&b.t));
        Self { stops }
    }

    /// Creates a constant single-color gradient.
    pub fn constant(color: [f32; 4]) -> Self {
        Self {
            stops: vec![ColorStop { t: 0.0, color }],
        }
    }

    /// Creates a two-stop linear gradient from `start` (`t = 0`) to `end` (`t = 1`).
    pub fn linear(start: [f32; 4], end: [f32; 4]) -> Self {
        Self {
            stops: vec![
                ColorStop {
                    t: 0.0,
                    color: start,
                },
                ColorStop { t: 1.0, color: end },
            ],
        }
    }

    /// Evaluates the gradient at normalized age `t` clamped to `[0.0, 1.0]`.
    pub fn sample(&self, t: f32) -> [f32; 4] {
        let t = t.clamp(0.0, 1.0);
        if self.stops.is_empty() {
            return [1.0, 1.0, 1.0, 1.0];
        }
        if self.stops.len() == 1 || t <= self.stops[0].t {
            return self.stops[0].color;
        }
        let last = self.stops[self.stops.len() - 1];
        if t >= last.t {
            return last.color;
        }
        for pair in self.stops.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if t <= b.t {
                let span = b.t - a.t;
                let alpha = if span > f32::EPSILON {
                    ((t - a.t) / span).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                return [
                    lerp(a.color[0], b.color[0], alpha),
                    lerp(a.color[1], b.color[1], alpha),
                    lerp(a.color[2], b.color[2], alpha),
                    lerp(a.color[3], b.color[3], alpha),
                ];
            }
        }
        last.color
    }
}

/// A single scalar keyframe along a particle's normalized lifetime `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SizeStop {
    pub t: f32,
    pub size: f32,
}

/// Piece-wise linear scalar size multiplier curve evaluated over normalized particle age.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SizeCurve {
    pub stops: Vec<SizeStop>,
}

impl Default for SizeCurve {
    fn default() -> Self {
        Self::constant(1.0)
    }
}

impl SizeCurve {
    /// Creates a curve from arbitrary stops, sorted by `t`.
    pub fn new(mut stops: Vec<SizeStop>) -> Self {
        stops.sort_by(|a, b| a.t.total_cmp(&b.t));
        Self { stops }
    }

    /// Creates a constant size curve.
    pub fn constant(size: f32) -> Self {
        Self {
            stops: vec![SizeStop {
                t: 0.0,
                size: size.max(0.0),
            }],
        }
    }

    /// Creates a two-stop linear size curve from `start` (`t = 0`) to `end` (`t = 1`).
    pub fn linear(start: f32, end: f32) -> Self {
        Self {
            stops: vec![
                SizeStop {
                    t: 0.0,
                    size: start.max(0.0),
                },
                SizeStop {
                    t: 1.0,
                    size: end.max(0.0),
                },
            ],
        }
    }

    /// Evaluates the curve at normalized age `t` clamped to `[0.0, 1.0]`.
    pub fn sample(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if self.stops.is_empty() {
            return 1.0;
        }
        if self.stops.len() == 1 || t <= self.stops[0].t {
            return self.stops[0].size.max(0.0);
        }
        let last = self.stops[self.stops.len() - 1];
        if t >= last.t {
            return last.size.max(0.0);
        }
        for pair in self.stops.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if t <= b.t {
                let span = b.t - a.t;
                let alpha = if span > f32::EPSILON {
                    ((t - a.t) / span).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                return lerp(a.size, b.size, alpha).max(0.0);
            }
        }
        last.size.max(0.0)
    }
}

/// Spatial volume from which particles are emitted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum EmitterShape {
    /// Emits from the emitter origin with random unit direction.
    #[default]
    Point,
    /// Emits inside or on the surface of a sphere centered at origin.
    Sphere { radius: f32, surface_only: bool },
    /// Emits uniformly inside an axis-aligned box centered at origin.
    Box { half_extents: Vec3 },
    /// Emits along a +Y cone with the given half-angle (radians) and base radius.
    Cone { angle_radians: f32, radius: f32 },
}

impl EmitterShape {
    /// Samples a world-space spawn position and an initial unit direction.
    fn sample_spawn(self, origin: Vec3, rng: &mut RngState) -> (Vec3, Vec3) {
        match self {
            EmitterShape::Point => (origin, rng.unit_vec3()),
            EmitterShape::Sphere {
                radius,
                surface_only,
            } => {
                let dir = rng.unit_vec3();
                let r = radius.max(0.0);
                let dist = if surface_only {
                    r
                } else {
                    r * rng.next_f32().cbrt()
                };
                (origin + dir * dist, dir)
            }
            EmitterShape::Box { half_extents } => {
                let he = half_extents.abs();
                let offset = Vec3::new(
                    rng.range_f32(-he.x, he.x),
                    rng.range_f32(-he.y, he.y),
                    rng.range_f32(-he.z, he.z),
                );
                (origin + offset, Vec3::Y)
            }
            EmitterShape::Cone {
                angle_radians,
                radius,
            } => {
                let half_angle = angle_radians.clamp(0.0, std::f32::consts::FRAC_PI_2);
                let base_r = radius.max(0.0) * rng.next_f32().sqrt();
                let azimuth = rng.range_f32(0.0, TAU);
                let (sin_a, cos_a) = azimuth.sin_cos();
                let pos = origin + Vec3::new(base_r * cos_a, 0.0, base_r * sin_a);

                let cos_theta_min = half_angle.cos();
                let cos_theta = rng.range_f32(cos_theta_min, 1.0);
                let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
                let phi = rng.range_f32(0.0, TAU);
                let dir = Vec3::new(sin_theta * phi.cos(), cos_theta, sin_theta * phi.sin())
                    .normalize_or_zero();
                (pos, if dir == Vec3::ZERO { Vec3::Y } else { dir })
            }
        }
    }
}

/// Configuration for divergence-free 3D curl turbulence acceleration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurlTurbulence {
    pub enabled: bool,
    /// Acceleration magnitude multiplier.
    pub strength: f32,
    /// Spatial frequency of the noise field (cycles per world unit).
    pub frequency: f32,
    /// Temporal evolution speed of the noise field.
    pub scroll_speed: f32,
    /// Constant phase offset added to time.
    pub time_offset: f32,
}

impl Default for CurlTurbulence {
    fn default() -> Self {
        Self {
            enabled: false,
            strength: 1.0,
            frequency: 0.5,
            scroll_speed: 0.25,
            time_offset: 0.0,
        }
    }
}

impl CurlTurbulence {
    /// Evaluates turbulence acceleration at `position` and simulation `time`.
    pub fn acceleration(&self, position: Vec3, time: f32) -> Vec3 {
        if !self.enabled || self.strength == 0.0 || self.frequency <= 0.0 {
            return Vec3::ZERO;
        }
        let sample_pos = position * self.frequency;
        let sample_time = time * self.scroll_speed + self.time_offset;
        sample_curl_noise(sample_pos, sample_time) * self.strength
    }
}

/// Evaluates a smooth, deterministic, divergence-free 3D curl noise vector at `(position, time)`.
///
/// Computed as central finite differences of a smooth 3D trigonometric vector potential
/// $\mathbf{A}(x, y, z, t)$, so $\nabla \cdot (\nabla \times \mathbf{A}) \approx 0$.
pub fn sample_curl_noise(position: Vec3, time: f32) -> Vec3 {
    let e = CURL_EPSILON;
    let inv_2e = 0.5 / e;

    let dx_p = noise_potential(position + Vec3::X * e, time);
    let dx_n = noise_potential(position - Vec3::X * e, time);
    let dy_p = noise_potential(position + Vec3::Y * e, time);
    let dy_n = noise_potential(position - Vec3::Y * e, time);
    let dz_p = noise_potential(position + Vec3::Z * e, time);
    let dz_n = noise_potential(position - Vec3::Z * e, time);

    let d_az_dy = (dy_p.z - dy_n.z) * inv_2e;
    let d_ay_dz = (dz_p.y - dz_n.y) * inv_2e;

    let d_ax_dz = (dz_p.x - dz_n.x) * inv_2e;
    let d_az_dx = (dx_p.z - dx_n.z) * inv_2e;

    let d_ay_dx = (dx_p.y - dx_n.y) * inv_2e;
    let d_ax_dy = (dy_p.x - dy_n.x) * inv_2e;

    Vec3::new(d_az_dy - d_ay_dz, d_ax_dz - d_az_dx, d_ay_dx - d_ax_dy)
}

/// Smooth two-octave 3D vector potential used to construct curl noise.
fn noise_potential(p: Vec3, t: f32) -> Vec3 {
    let ax = (p.y * 1.13 + p.z * 0.71 + t * 0.63).sin()
        * (p.z * 0.89 - p.x * 0.47 - t * 0.41).cos()
        + 0.5 * (p.x * 2.17 - p.y * 1.53 + t * 1.07).sin();
    let ay = (p.z * 1.09 + p.x * 0.79 - t * 0.57).sin()
        * (p.x * 0.93 - p.y * 0.53 + t * 0.37).cos()
        + 0.5 * (p.y * 2.09 - p.z * 1.61 - t * 0.97).sin();
    let az = (p.x * 1.21 + p.y * 0.67 + t * 0.49).sin()
        * (p.y * 0.83 - p.z * 0.61 + t * 0.53).cos()
        + 0.5 * (p.z * 2.03 - p.x * 1.49 + t * 1.13).sin();
    Vec3::new(ax, ay, az)
}

/// Configuration parameters for [`ParticleSim`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParticleSimConfig {
    pub origin: Vec3,
    pub shape: EmitterShape,
    /// Continuous emission rate in particles per second.
    pub emit_rate: f32,
    /// Hard cap on simultaneously alive particles.
    pub max_particles: usize,
    pub lifetime_min: f32,
    pub lifetime_max: f32,
    pub speed_min: f32,
    pub speed_max: f32,
    /// Constant velocity offset added to the shape's sampled velocity.
    pub initial_velocity: Vec3,
    pub rotation_min: f32,
    pub rotation_max: f32,
    pub angular_velocity_min: f32,
    pub angular_velocity_max: f32,
    /// Constant acceleration (m/s^2), e.g. `(0, -9.81, 0)`.
    pub gravity: Vec3,
    /// Exponential velocity damping coefficient (`>= 0.0`).
    pub drag: f32,
    pub turbulence: CurlTurbulence,
    pub base_size: f32,
    pub color_over_life: ColorGradient,
    pub size_over_life: SizeCurve,
    /// When `true`, `pack_quads` sorts particles back-to-front by camera distance.
    pub sort_back_to_front: bool,
    pub seed: u64,
}

impl Default for ParticleSimConfig {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            shape: EmitterShape::Point,
            emit_rate: 30.0,
            max_particles: 1024,
            lifetime_min: 1.0,
            lifetime_max: 2.0,
            speed_min: 1.0,
            speed_max: 3.0,
            initial_velocity: Vec3::ZERO,
            rotation_min: 0.0,
            rotation_max: 0.0,
            angular_velocity_min: 0.0,
            angular_velocity_max: 0.0,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            drag: 0.25,
            turbulence: CurlTurbulence::default(),
            base_size: 0.25,
            color_over_life: ColorGradient::default(),
            size_over_life: SizeCurve::default(),
            sort_back_to_front: true,
            seed: 1,
        }
    }
}

/// A single simulated particle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SimParticle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub lifetime: f32,
    pub rotation: f32,
    pub angular_velocity: f32,
    pub base_size: f32,
    pub size: f32,
    pub color: [f32; 4],
}

impl SimParticle {
    /// Returns `true` while the particle has positive remaining lifetime.
    pub fn is_alive(&self) -> bool {
        self.lifetime > 0.0 && self.age < self.lifetime
    }

    /// Returns particle age normalized to `[0.0, 1.0]`.
    pub fn normalized_age(&self) -> f32 {
        if self.lifetime <= 0.0 {
            1.0
        } else {
            (self.age / self.lifetime).clamp(0.0, 1.0)
        }
    }
}

/// Interleaved vertex for a camera-facing particle billboard quad.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParticleVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

/// Packed indexed triangle geometry for a batch of billboarded particles.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PackedParticleQuads {
    pub vertices: Vec<ParticleVertex>,
    pub indices: Vec<u32>,
    pub quad_count: usize,
}

impl PackedParticleQuads {
    /// Clears all packed vertices and indices while preserving allocations.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.quad_count = 0;
    }

    /// Returns `true` when no quads are packed.
    pub fn is_empty(&self) -> bool {
        self.quad_count == 0
    }
}

/// Stateful CPU particle simulation engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParticleSim {
    config: ParticleSimConfig,
    particles: Vec<SimParticle>,
    emit_accumulator: f32,
    elapsed_time: f32,
    rng: RngState,
}

impl Default for ParticleSim {
    fn default() -> Self {
        Self::new(ParticleSimConfig::default())
    }
}

impl ParticleSim {
    /// Creates a new simulation from the given configuration.
    pub fn new(config: ParticleSimConfig) -> Self {
        let seed = config.seed;
        Self {
            config,
            particles: Vec::new(),
            emit_accumulator: 0.0,
            elapsed_time: 0.0,
            rng: RngState::new(seed),
        }
    }

    /// Returns a reference to the simulation configuration.
    pub fn config(&self) -> &ParticleSimConfig {
        &self.config
    }

    /// Returns a mutable reference to the simulation configuration.
    pub fn config_mut(&mut self) -> &mut ParticleSimConfig {
        &mut self.config
    }

    /// Returns the currently alive particles.
    pub fn particles(&self) -> &[SimParticle] {
        &self.particles
    }

    /// Returns the number of currently alive particles.
    pub fn active_count(&self) -> usize {
        self.particles.len()
    }

    /// Returns the accumulated simulation time in seconds.
    pub fn elapsed_time(&self) -> f32 {
        self.elapsed_time
    }

    /// Clears all particles and resets simulation time, accumulator, and RNG state.
    pub fn reset(&mut self) {
        self.particles.clear();
        self.emit_accumulator = 0.0;
        self.elapsed_time = 0.0;
        self.rng = RngState::new(self.config.seed);
    }

    /// Immediately spawns up to `count` particles (clamped to `max_particles`).
    pub fn burst(&mut self, count: usize) {
        let available = self
            .config
            .max_particles
            .saturating_sub(self.particles.len());
        let spawn_count = count.min(available);
        self.particles.reserve(spawn_count);
        for _ in 0..spawn_count {
            if let Some(p) = self.spawn_one() {
                self.particles.push(p);
            }
        }
    }

    /// Advances the simulation by `dt` seconds.
    ///
    /// Non-positive or non-finite time steps are ignored.
    pub fn step(&mut self, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }

        self.elapsed_time += dt;
        let drag_factor = if self.config.drag > 0.0 && self.config.drag.is_finite() {
            (-self.config.drag * dt).exp()
        } else {
            1.0
        };

        for p in &mut self.particles {
            let turb_accel = self
                .config
                .turbulence
                .acceleration(p.position, self.elapsed_time);
            let total_accel = self.config.gravity + turb_accel;

            p.velocity += total_accel * dt;
            p.velocity *= drag_factor;
            p.position += p.velocity * dt;

            p.rotation += p.angular_velocity * dt;
            p.age += dt;

            let t = p.normalized_age();
            p.color = self.config.color_over_life.sample(t);
            p.size = (p.base_size * self.config.size_over_life.sample(t)).max(0.0);
        }

        self.particles.retain(SimParticle::is_alive);

        if self.config.emit_rate > 0.0 && self.config.emit_rate.is_finite() {
            self.emit_accumulator += self.config.emit_rate * dt;
            let to_emit = self.emit_accumulator.floor() as usize;
            if to_emit > 0 {
                self.emit_accumulator -= to_emit as f32;
                self.burst(to_emit);
            }
        }
    }

    /// Packs alive particles into camera-facing indexed quads.
    pub fn pack_quads(
        &self,
        camera_pos: Vec3,
        camera_right: Vec3,
        camera_up: Vec3,
    ) -> PackedParticleQuads {
        let mut out = PackedParticleQuads::default();
        self.pack_quads_into(camera_pos, camera_right, camera_up, &mut out);
        out
    }

    /// Packs alive particles into `out`, reusing its allocated buffers.
    pub fn pack_quads_into(
        &self,
        camera_pos: Vec3,
        camera_right: Vec3,
        camera_up: Vec3,
        out: &mut PackedParticleQuads,
    ) {
        out.clear();
        if self.particles.is_empty() {
            return;
        }

        let right = camera_right.normalize_or_zero();
        let up = camera_up.normalize_or_zero();
        let right = if right == Vec3::ZERO { Vec3::X } else { right };
        let up = if up == Vec3::ZERO { Vec3::Y } else { up };

        let mut order: Vec<usize> = (0..self.particles.len()).collect();
        if self.config.sort_back_to_front {
            order.sort_by(|&a, &b| {
                let da = (self.particles[a].position - camera_pos).length_squared();
                let db = (self.particles[b].position - camera_pos).length_squared();
                db.total_cmp(&da)
            });
        }

        out.vertices.reserve(order.len() * 4);
        out.indices.reserve(order.len() * 6);

        const QUAD_UVS: [Vec2; 4] = [
            Vec2::new(0.0, 1.0), // bottom-left
            Vec2::new(1.0, 1.0), // bottom-right
            Vec2::new(1.0, 0.0), // top-right
            Vec2::new(0.0, 0.0), // top-left
        ];
        const QUAD_OFFSETS: [(f32, f32); 4] = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];

        for idx in order {
            let p = &self.particles[idx];
            if !p.is_alive() || p.size <= 0.0 {
                continue;
            }
            let base_vertex = out.vertices.len() as u32;
            let (sin_r, cos_r) = p.rotation.sin_cos();
            let rotated_right = right * cos_r + up * sin_r;
            let rotated_up = -right * sin_r + up * cos_r;

            for ((ox, oy), uv) in QUAD_OFFSETS.into_iter().zip(QUAD_UVS) {
                let corner = p.position + (rotated_right * ox + rotated_up * oy) * p.size;
                out.vertices.push(ParticleVertex {
                    position: corner.to_array(),
                    uv: uv.to_array(),
                    color: p.color,
                });
            }

            out.indices.extend_from_slice(&[
                base_vertex,
                base_vertex + 1,
                base_vertex + 2,
                base_vertex,
                base_vertex + 2,
                base_vertex + 3,
            ]);
            out.quad_count += 1;
        }
    }

    /// Serializes the full simulation state and configuration to JSON.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// Deserializes a simulation state and configuration from JSON.
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    fn spawn_one(&mut self) -> Option<SimParticle> {
        let lifetime = self
            .rng
            .range_f32(self.config.lifetime_min, self.config.lifetime_max);
        if lifetime <= 0.0 || !lifetime.is_finite() {
            return None;
        }

        let (position, dir) = self
            .config
            .shape
            .sample_spawn(self.config.origin, &mut self.rng);
        let speed = self
            .rng
            .range_f32(self.config.speed_min, self.config.speed_max);
        let velocity = dir * speed + self.config.initial_velocity;
        let rotation = self
            .rng
            .range_f32(self.config.rotation_min, self.config.rotation_max);
        let angular_velocity = self.rng.range_f32(
            self.config.angular_velocity_min,
            self.config.angular_velocity_max,
        );
        let base_size = self.config.base_size.max(0.0);
        let color = self.config.color_over_life.sample(0.0);
        let size = (base_size * self.config.size_over_life.sample(0.0)).max(0.0);

        Some(SimParticle {
            position,
            velocity,
            age: 0.0,
            lifetime,
            rotation,
            angular_velocity,
            base_size,
            size,
            color,
        })
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> ParticleSimConfig {
        ParticleSimConfig {
            emit_rate: 0.0,
            max_particles: 256,
            lifetime_min: 1.0,
            lifetime_max: 1.0,
            speed_min: 0.0,
            speed_max: 0.0,
            gravity: Vec3::ZERO,
            drag: 0.0,
            base_size: 2.0,
            ..Default::default()
        }
    }

    #[test]
    fn continuous_emission_and_max_cap() {
        let mut cfg = test_config();
        cfg.emit_rate = 100.0;
        cfg.max_particles = 25;
        cfg.lifetime_min = 5.0;
        cfg.lifetime_max = 5.0;

        let mut sim = ParticleSim::new(cfg);
        sim.step(0.5);
        assert_eq!(sim.active_count(), 25);
        sim.step(1.0);
        assert_eq!(sim.active_count(), 25);
    }

    #[test]
    fn shaped_emitter_bounds() {
        let mut sphere_cfg = test_config();
        sphere_cfg.origin = Vec3::new(1.0, 2.0, 3.0);
        sphere_cfg.shape = EmitterShape::Sphere {
            radius: 2.0,
            surface_only: true,
        };
        let mut sphere_sim = ParticleSim::new(sphere_cfg);
        sphere_sim.burst(64);
        for p in sphere_sim.particles() {
            let dist = (p.position - Vec3::new(1.0, 2.0, 3.0)).length();
            assert!(
                (dist - 2.0).abs() < 1e-4,
                "expected surface dist 2.0, got {dist}"
            );
        }

        let mut box_cfg = test_config();
        box_cfg.shape = EmitterShape::Box {
            half_extents: Vec3::new(1.0, 2.0, 3.0),
        };
        let mut box_sim = ParticleSim::new(box_cfg);
        box_sim.burst(64);
        for p in box_sim.particles() {
            assert!(p.position.x.abs() <= 1.0 + 1e-5);
            assert!(p.position.y.abs() <= 2.0 + 1e-5);
            assert!(p.position.z.abs() <= 3.0 + 1e-5);
        }

        let mut cone_cfg = test_config();
        cone_cfg.shape = EmitterShape::Cone {
            angle_radians: 0.4,
            radius: 0.5,
        };
        cone_cfg.speed_min = 1.0;
        cone_cfg.speed_max = 1.0;
        let mut cone_sim = ParticleSim::new(cone_cfg);
        cone_sim.burst(64);
        let min_cos = 0.4_f32.cos() - 1e-4;
        for p in cone_sim.particles() {
            let dir = p.velocity.normalize();
            assert!(
                dir.y >= min_cos,
                "cone velocity outside half-angle: {dir:?}"
            );
        }
    }

    #[test]
    fn gravity_and_drag_integration() {
        let mut cfg = test_config();
        cfg.gravity = Vec3::new(0.0, -10.0, 0.0);
        cfg.drag = 0.0;
        let mut sim = ParticleSim::new(cfg);
        sim.burst(1);
        sim.step(0.5);
        let p = sim.particles()[0];
        assert!((p.velocity.y - (-5.0)).abs() < 1e-4);
        assert!((p.position.y - (-2.5)).abs() < 1e-4);

        let mut drag_cfg = test_config();
        drag_cfg.initial_velocity = Vec3::new(10.0, 0.0, 0.0);
        drag_cfg.drag = 2.0;
        let mut drag_sim = ParticleSim::new(drag_cfg);
        drag_sim.burst(1);
        drag_sim.step(0.5);
        let expected_vx = 10.0 * (-1.0_f32).exp();
        assert!((drag_sim.particles()[0].velocity.x - expected_vx).abs() < 1e-4);
    }

    #[test]
    fn curl_noise_is_finite_and_nearly_divergence_free() {
        let points = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.3, -0.7, 2.1),
            Vec3::new(-3.2, 4.5, -1.8),
        ];
        let h = 5.0e-3_f32;
        for p in points {
            let v = sample_curl_noise(p, 0.75);
            assert!(v.is_finite());

            let dvx_dx = (sample_curl_noise(p + Vec3::X * h, 0.75).x
                - sample_curl_noise(p - Vec3::X * h, 0.75).x)
                / (2.0 * h);
            let dvy_dy = (sample_curl_noise(p + Vec3::Y * h, 0.75).y
                - sample_curl_noise(p - Vec3::Y * h, 0.75).y)
                / (2.0 * h);
            let dvz_dz = (sample_curl_noise(p + Vec3::Z * h, 0.75).z
                - sample_curl_noise(p - Vec3::Z * h, 0.75).z)
                / (2.0 * h);
            let div = dvx_dx + dvy_dy + dvz_dz;
            assert!(
                div.abs() < 0.1,
                "expected small divergence, got {div} at {p:?}"
            );
        }
    }

    #[test]
    fn turbulence_moves_particles_deterministically() {
        let mut cfg = test_config();
        cfg.turbulence = CurlTurbulence {
            enabled: true,
            strength: 5.0,
            frequency: 0.75,
            scroll_speed: 0.5,
            time_offset: 1.0,
        };
        let mut a = ParticleSim::new(cfg.clone());
        let mut b = ParticleSim::new(cfg);
        a.burst(8);
        b.burst(8);
        for _ in 0..10 {
            a.step(0.05);
            b.step(0.05);
        }
        assert_eq!(a.particles(), b.particles());
        assert!(a.particles().iter().any(|p| p.velocity.length() > 0.01));
    }

    #[test]
    fn color_and_size_over_life_curves() {
        let mut cfg = test_config();
        cfg.lifetime_min = 2.0;
        cfg.lifetime_max = 2.0;
        cfg.base_size = 2.0;
        cfg.color_over_life = ColorGradient::new(vec![
            ColorStop {
                t: 1.0,
                color: [0.0, 0.0, 1.0, 0.0],
            },
            ColorStop {
                t: 0.0,
                color: [1.0, 0.0, 0.0, 1.0],
            },
        ]);
        cfg.size_over_life = SizeCurve::linear(1.0, 3.0);

        let mut sim = ParticleSim::new(cfg);
        sim.burst(1);
        assert_eq!(sim.particles()[0].color, [1.0, 0.0, 0.0, 1.0]);
        assert!((sim.particles()[0].size - 2.0).abs() < 1e-5);

        sim.step(1.0); // normalized age = 0.5
        let p = sim.particles()[0];
        assert!((p.color[0] - 0.5).abs() < 1e-5);
        assert!((p.color[2] - 0.5).abs() < 1e-5);
        assert!((p.color[3] - 0.5).abs() < 1e-5);
        assert!((p.size - 4.0).abs() < 1e-5);

        sim.step(1.0); // expired
        assert_eq!(sim.active_count(), 0);
    }

    #[test]
    fn pack_quads_faces_camera_and_sorts_back_to_front() {
        let mut cfg = test_config();
        cfg.sort_back_to_front = true;
        cfg.base_size = 2.0;

        let mut sim = ParticleSim::new(cfg);
        sim.burst(2);
        sim.particles[0].position = Vec3::new(0.0, 0.0, -2.0); // closer to camera
        sim.particles[0].color = [1.0, 0.0, 0.0, 1.0];
        sim.particles[1].position = Vec3::new(0.0, 0.0, -10.0); // farther from camera
        sim.particles[1].color = [0.0, 1.0, 0.0, 1.0];

        let packed = sim.pack_quads(Vec3::ZERO, Vec3::X, Vec3::Y);
        assert_eq!(packed.quad_count, 2);
        assert_eq!(packed.vertices.len(), 8);
        assert_eq!(packed.indices.len(), 12);

        // Farther green particle must be emitted first.
        assert_eq!(packed.vertices[0].color, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(packed.vertices[4].color, [1.0, 0.0, 0.0, 1.0]);

        // Quad spans [-1, 1] in X and Y around z = -10.
        assert_eq!(packed.vertices[0].position, [-1.0, -1.0, -10.0]);
        assert_eq!(packed.vertices[2].position, [1.0, 1.0, -10.0]);
    }

    #[test]
    fn json_roundtrip_and_invalid_dt_ignored() {
        let mut sim = ParticleSim::new(test_config());
        sim.burst(4);
        sim.step(0.0);
        sim.step(-1.0);
        sim.step(f32::NAN);
        sim.step(f32::INFINITY);
        assert_eq!(sim.active_count(), 4);
        assert_eq!(sim.elapsed_time(), 0.0);

        let json = sim.to_json().expect("serialize particle sim");
        let restored = ParticleSim::from_json(&json).expect("deserialize particle sim");
        assert_eq!(restored.active_count(), sim.active_count());
        assert_eq!(restored.particles(), sim.particles());
    }
}
