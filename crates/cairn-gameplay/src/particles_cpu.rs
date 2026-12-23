//! Headless CPU particle system model with deterministic stepping, burst/rate
//! emission from a point or box, wind drag, ground contact, and lifetime gradients.

use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// A single RGBA stop along a [`ColorGradient`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorStop {
    /// Normalized lifetime position in `[0.0, 1.0]`.
    pub t: f32,
    /// Linear RGBA color at this stop.
    pub color: Vec4,
}

impl ColorStop {
    pub fn new(t: f32, color: Vec4) -> Self {
        Self {
            t: t.clamp(0.0, 1.0),
            color,
        }
    }
}

/// Piecewise-linear RGBA gradient evaluated over normalized particle lifetime `[0.0, 1.0]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorGradient {
    pub stops: Vec<ColorStop>,
}

impl ColorGradient {
    /// Creates a gradient from the provided stops, sorting them by ascending `t`.
    pub fn new(mut stops: Vec<ColorStop>) -> Self {
        for stop in &mut stops {
            stop.t = stop.t.clamp(0.0, 1.0);
        }
        stops.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
        Self { stops }
    }

    /// Creates a two-stop gradient from `start` (`t = 0.0`) to `end` (`t = 1.0`).
    pub fn from_endpoints(start: Vec4, end: Vec4) -> Self {
        Self {
            stops: vec![ColorStop::new(0.0, start), ColorStop::new(1.0, end)],
        }
    }

    /// Linearly interpolates the gradient at normalized position `t` (clamped to `[0.0, 1.0]`).
    ///
    /// Returns [`Vec4::ONE`] if the gradient contains no stops.
    pub fn sample(&self, t: f32) -> Vec4 {
        let t = t.clamp(0.0, 1.0);
        let Some(first) = self.stops.first() else {
            return Vec4::ONE;
        };
        let Some(last) = self.stops.last() else {
            return Vec4::ONE;
        };
        if t <= first.t {
            return first.color;
        }
        if t >= last.t {
            return last.color;
        }
        for pair in self.stops.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if t >= a.t && t <= b.t {
                let span = b.t - a.t;
                if span <= 1e-6 {
                    return b.color;
                }
                let u = ((t - a.t) / span).clamp(0.0, 1.0);
                return a.color.lerp(b.color, u);
            }
        }
        last.color
    }
}

impl Default for ColorGradient {
    fn default() -> Self {
        Self::from_endpoints(Vec4::ONE, Vec4::new(1.0, 1.0, 1.0, 0.0))
    }
}

/// State of a single simulated CPU particle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CpuParticle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub color: Vec4,
    pub size: f32,
    pub age: f32,
    pub lifetime: f32,
}

impl CpuParticle {
    /// Returns age normalized to `[0.0, 1.0]` over the particle's lifetime.
    pub fn normalized_age(&self) -> f32 {
        if self.lifetime <= 1e-6 {
            1.0
        } else {
            (self.age / self.lifetime).clamp(0.0, 1.0)
        }
    }

    /// Returns `1.0 - normalized_age()`, fading linearly from `1.0` at birth to `0.0` at expiry.
    pub fn lifetime_fade(&self) -> f32 {
        1.0 - self.normalized_age()
    }

    /// Returns `true` if the particle has not exceeded its lifetime.
    pub fn is_alive(&self) -> bool {
        self.age < self.lifetime
    }
}

/// Configuration for a [`CpuParticleSystem`] emitter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmitterConfig {
    pub origin: Vec3,
    pub emission_rate: f32,
    pub max_particles: usize,
    pub min_lifetime: f32,
    pub max_lifetime: f32,
    pub min_speed: f32,
    pub max_speed: f32,
    pub direction: Vec3,
    pub spread_radians: f32,
    pub gravity: Vec3,
    pub drag: f32,
    pub start_size: f32,
    pub end_size: f32,
    /// When `true`, multiplies the sampled gradient alpha by `1.0 - normalized_age`.
    pub fade_out: bool,
    pub color_gradient: ColorGradient,
}

impl Default for EmitterConfig {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            emission_rate: 16.0,
            max_particles: 256,
            min_lifetime: 0.5,
            max_lifetime: 1.5,
            min_speed: 1.0,
            max_speed: 3.0,
            direction: Vec3::Y,
            spread_radians: 0.4,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            drag: 0.0,
            start_size: 0.25,
            end_size: 0.05,
            fade_out: true,
            color_gradient: ColorGradient::default(),
        }
    }
}

/// Maximum number of live particles per CPU system, including restored snapshots.
pub const MAX_CPU_PARTICLES: usize = 65_536;

/// Horizontal contact plane for particle centers in world space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParticleGround {
    pub height: f32,
    /// Fraction of downward speed retained after contact, clamped to `[0, 1]`.
    pub restitution: f32,
}

impl ParticleGround {
    fn constrain(self, particle: &mut CpuParticle) {
        if particle.position.y <= self.height {
            particle.position.y = self.height;
            if particle.velocity.y < 0.0 {
                particle.velocity.y *= -self.restitution;
            }
        }
    }
}

/// Optional effects shared by particles in one CPU system.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParticleEnvironment {
    /// World-space air velocity. Drag moves particle velocity toward this velocity.
    pub wind_velocity: Vec3,
    /// Contact is resolved on birth and after motion. Nonfinite plane parameters disable it.
    pub ground: Option<ParticleGround>,
}

impl ParticleEnvironment {
    fn ground_plane(&self) -> Option<ParticleGround> {
        let mut ground = self
            .ground
            .filter(|plane| plane.height.is_finite() && plane.restitution.is_finite())?;
        ground.restitution = ground.restitution.clamp(0.0, 1.0);
        Some(ground)
    }
}

/// Deterministic headless CPU particle simulation.
///
/// Uses an internal SplitMix64 PRNG seeded at construction so identical seeds and
/// sequences of [`Self::emit_burst`] / [`Self::step`] calls produce bit-exact results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuParticleSystem {
    pub config: EmitterConfig,
    #[serde(deserialize_with = "deserialize_particles")]
    particles: Vec<CpuParticle>,
    emit_accumulator: f32,
    seed: u64,
    rng_state: u64,
    elapsed_time: f32,
    emitting: bool,
    /// Half sizes of a uniform axis-aligned emission box around `config.origin`.
    /// Negative axes collapse to zero. Nonfinite extents select point emission.
    #[serde(default)]
    pub spawn_half_extents: Vec3,
    #[serde(default)]
    pub environment: ParticleEnvironment,
}

// Bound the live buffer while decoding, before an oversized snapshot can allocate it.
fn deserialize_particles<'de, D>(deserializer: D) -> Result<Vec<CpuParticle>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Particles;

    impl<'de> serde::de::Visitor<'de> for Particles {
        type Value = Vec<CpuParticle>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "at most {MAX_CPU_PARTICLES} CPU particles")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let hint = seq.size_hint().unwrap_or(0);
            if hint > MAX_CPU_PARTICLES {
                return Err(serde::de::Error::invalid_length(hint, &self));
            }
            let mut particles = Vec::with_capacity(hint);
            while let Some(p) = seq.next_element()? {
                if particles.len() == MAX_CPU_PARTICLES {
                    return Err(serde::de::Error::invalid_length(
                        MAX_CPU_PARTICLES + 1,
                        &self,
                    ));
                }
                particles.push(p);
            }
            Ok(particles)
        }
    }

    deserializer.deserialize_seq(Particles)
}

impl CpuParticleSystem {
    /// Creates a new particle system with the given emitter configuration and PRNG seed.
    pub fn new(config: EmitterConfig, seed: u64) -> Self {
        Self {
            config,
            particles: Vec::new(),
            emit_accumulator: 0.0,
            seed,
            rng_state: seed,
            elapsed_time: 0.0,
            emitting: true,
            spawn_half_extents: Vec3::ZERO,
            environment: ParticleEnvironment::default(),
        }
    }

    /// Returns a slice of all currently live particles.
    pub fn particles(&self) -> &[CpuParticle] {
        &self.particles
    }

    /// Returns the number of currently live particles.
    pub fn active_count(&self) -> usize {
        self.particles.len()
    }

    /// Returns the total simulated time elapsed in seconds.
    pub fn elapsed_time(&self) -> f32 {
        self.elapsed_time
    }

    /// Returns the initial PRNG seed.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Returns whether continuous rate emission is enabled.
    pub fn is_emitting(&self) -> bool {
        self.emitting
    }

    /// Enables or disables continuous rate emission without affecting live particles.
    pub fn set_emitting(&mut self, emitting: bool) {
        self.emitting = emitting;
    }

    /// Removes all live particles and clears the fractional emission accumulator.
    pub fn clear(&mut self) {
        self.particles.clear();
        self.emit_accumulator = 0.0;
    }

    /// Resets particles, accumulator, elapsed time, and PRNG state back to the initial seed.
    pub fn reset(&mut self) {
        self.particles.clear();
        self.emit_accumulator = 0.0;
        self.elapsed_time = 0.0;
        self.rng_state = self.seed;
    }

    /// Spawns up to `count` particles within `config.max_particles` and [`MAX_CPU_PARTICLES`].
    ///
    /// Returns the actual number of particles spawned.
    pub fn emit_burst(&mut self, count: usize) -> usize {
        let capacity = self
            .config
            .max_particles
            .min(MAX_CPU_PARTICLES)
            .saturating_sub(self.particles.len());
        let to_spawn = count.min(capacity);
        let half_extents = if self.spawn_half_extents.is_finite() {
            self.spawn_half_extents.max(Vec3::ZERO)
        } else {
            Vec3::ZERO
        };
        let ground = self.environment.ground_plane();
        for _ in 0..to_spawn {
            let mut p = self.spawn_particle(half_extents);
            if let Some(plane) = ground {
                plane.constrain(&mut p);
            }
            self.particles.push(p);
        }
        to_spawn
    }

    /// Advances the simulation deterministically by `dt` seconds.
    ///
    /// Non-positive or non-finite `dt` values are ignored.
    pub fn step(&mut self, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        self.elapsed_time += dt;

        let gravity = self.config.gravity;
        let drag_factor = (1.0 - self.config.drag.max(0.0) * dt).max(0.0);
        let wind_delta = if self.environment.wind_velocity.is_finite() {
            self.environment.wind_velocity * (1.0 - drag_factor)
        } else {
            Vec3::ZERO
        };
        let ground = self.environment.ground_plane();
        let start_size = self.config.start_size;
        let end_size = self.config.end_size;
        let fade_out = self.config.fade_out;
        let gradient = &self.config.color_gradient;

        let mut i = 0;
        while i < self.particles.len() {
            let p = &mut self.particles[i];
            p.age += dt;
            if p.age >= p.lifetime {
                self.particles.swap_remove(i);
                continue;
            }
            p.velocity += gravity * dt;
            p.velocity *= drag_factor;
            p.velocity += wind_delta;
            p.position += p.velocity * dt;
            if let Some(plane) = ground {
                plane.constrain(p);
            }

            let u = p.normalized_age();
            let mut color = gradient.sample(u);
            if fade_out {
                color.w *= 1.0 - u;
            }
            p.color = color;
            p.size = start_size + (end_size - start_size) * u;
            i += 1;
        }

        if self.emitting && self.config.emission_rate.is_finite() && self.config.emission_rate > 0.0
        {
            self.emit_accumulator += self.config.emission_rate * dt;
            let spawn_count = self.emit_accumulator.floor();
            if spawn_count >= 1.0 {
                // An overflowing rate * dt still fills the available slots, with no backlog.
                self.emit_accumulator = if spawn_count.is_finite() {
                    self.emit_accumulator - spawn_count
                } else {
                    0.0
                };
                let _ = self.emit_burst(spawn_count as usize);
            }
        }
    }

    /// Advances the simulation by `total_dt` using fixed substeps of at most `fixed_dt`.
    pub fn step_fixed(&mut self, total_dt: f32, fixed_dt: f32) {
        if total_dt <= 0.0 || !total_dt.is_finite() || fixed_dt <= 0.0 || !fixed_dt.is_finite() {
            return;
        }
        let mut remaining = total_dt;
        while remaining > 1e-6 {
            let dt = remaining.min(fixed_dt);
            self.step(dt);
            remaining -= dt;
        }
    }

    fn spawn_particle(&mut self, half_extents: Vec3) -> CpuParticle {
        let min_life = self.config.min_lifetime.max(1e-4);
        let max_life = self.config.max_lifetime.max(min_life);
        let lifetime = self.next_range(min_life, max_life);

        let min_speed = self.config.min_speed.max(0.0);
        let max_speed = self.config.max_speed.max(min_speed);
        let speed = self.next_range(min_speed, max_speed);

        let dir = self.sample_direction();
        let color = self.config.color_gradient.sample(0.0);

        let mut position = self.config.origin;
        if half_extents != Vec3::ZERO {
            let sample = Vec3::new(self.next_f32(), self.next_f32(), self.next_f32());
            position += (sample * 2.0 - Vec3::ONE) * half_extents;
        }

        CpuParticle {
            position,
            velocity: dir * speed,
            color,
            size: self.config.start_size,
            age: 0.0,
            lifetime,
        }
    }

    fn sample_direction(&mut self) -> Vec3 {
        let forward = self.config.direction.normalize_or(Vec3::Y);
        let spread = self.config.spread_radians.clamp(0.0, std::f32::consts::PI);
        if spread <= 1e-6 {
            return forward;
        }

        let cos_max = spread.cos();
        let cos_theta = cos_max + (1.0 - cos_max) * self.next_f32();
        let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
        let phi = self.next_f32() * std::f32::consts::TAU;

        let ref_axis = if forward.y.abs() < 0.99 {
            Vec3::Y
        } else {
            Vec3::X
        };
        let right = forward.cross(ref_axis).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize_or(Vec3::Z);

        (right * (sin_theta * phi.cos()) + up * (sin_theta * phi.sin()) + forward * cos_theta)
            .normalize_or(forward)
    }

    fn next_u64(&mut self) -> u64 {
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        // 24 bits of mantissa precision uniformly distributed in [0.0, 1.0).
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn next_range(&mut self, min: f32, max: f32) -> f32 {
        if max <= min {
            min
        } else {
            min + (max - min) * self.next_f32()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn burst_emit_respects_max_particles() {
        let config = EmitterConfig {
            max_particles: 10,
            emission_rate: 0.0,
            ..Default::default()
        };
        let mut sys = CpuParticleSystem::new(config, 42);

        assert_eq!(sys.emit_burst(6), 6);
        assert_eq!(sys.active_count(), 6);

        assert_eq!(sys.emit_burst(10), 4);
        assert_eq!(sys.active_count(), 10);

        assert_eq!(sys.emit_burst(3), 0);
        assert_eq!(sys.active_count(), 10);
    }

    #[test]
    fn box_emission_replays_for_bursts_and_rate() {
        let config = EmitterConfig {
            origin: Vec3::new(8.0, 3.0, -5.0),
            emission_rate: 4.0,
            gravity: Vec3::ZERO,
            min_speed: 0.0,
            max_speed: 0.0,
            ..Default::default()
        };
        let mut sys = CpuParticleSystem::new(config, 19);
        sys.spawn_half_extents = Vec3::new(2.0, 0.0, 1.0);
        let emit = |s: &mut CpuParticleSystem| {
            s.emit_burst(3);
            s.step(0.25);
        };
        emit(&mut sys);
        let first = sys.particles().to_vec();
        assert_eq!(first.len(), 4);
        assert_ne!(first[0].position, first[1].position);
        for p in &first {
            let offset = (p.position - sys.config.origin).abs();
            assert!(offset.x <= 2.0 && offset.y == 0.0 && offset.z <= 1.0);
        }
        // The rate-emitted particle is the last particle in the buffer.
        assert_ne!(first[3].position, sys.config.origin);
        sys.reset();
        emit(&mut sys);
        assert_eq!(sys.particles(), first);
    }

    #[test]
    fn wind_and_ground_preserve_tangential_motion() {
        let config = EmitterConfig {
            origin: Vec3::Y,
            emission_rate: 0.0,
            min_lifetime: 8.0,
            max_lifetime: 8.0,
            min_speed: 4.0,
            max_speed: 4.0,
            direction: -Vec3::Y,
            spread_radians: 0.0,
            gravity: Vec3::ZERO,
            drag: 0.5,
            ..Default::default()
        };
        let mut sys = CpuParticleSystem::new(config, 3);
        sys.environment.wind_velocity = 6.0 * Vec3::X;
        sys.environment.ground = Some(ParticleGround {
            height: 0.0,
            restitution: 0.5,
        });
        sys.emit_burst(1);
        sys.step(1.0);
        assert_eq!(sys.particles()[0].position, 3.0 * Vec3::X);
        assert_eq!(sys.particles()[0].velocity, Vec3::new(3.0, 1.0, 0.0));
        sys.step(1.0);
        assert_eq!(sys.particles()[0].position, Vec3::new(7.5, 0.5, 0.0));

        sys.clear();
        sys.config.origin = -Vec3::Y;
        sys.config.direction = Vec3::Y;
        sys.emit_burst(1);
        assert_eq!(sys.particles()[0].position, Vec3::ZERO);
        assert_eq!(sys.particles()[0].velocity, 4.0 * Vec3::Y);
    }

    #[test]
    fn extreme_emission_is_bounded_and_recovers() {
        let config = EmitterConfig {
            max_particles: usize::MAX,
            emission_rate: f32::MAX,
            min_lifetime: 1.0,
            max_lifetime: 1.0,
            min_speed: 0.0,
            max_speed: 0.0,
            spread_radians: 0.0,
            ..Default::default()
        };
        let mut sys = CpuParticleSystem::new(config, 1);
        sys.step(2.0);
        assert_eq!(sys.active_count(), MAX_CPU_PARTICLES);
        assert_eq!(sys.emit_burst(usize::MAX), 0);
        sys.config.emission_rate = 1.0;
        sys.step(1.0);
        assert_eq!(sys.active_count(), 1);
    }

    #[test]
    fn oversized_snapshot_is_rejected_before_decoding_particles() {
        use serde::de::value::{Error, SeqDeserializer};

        let entries = std::iter::repeat_n(0u8, MAX_CPU_PARTICLES + 1);
        let sequence = SeqDeserializer::<_, Error>::new(entries);
        let error = deserialize_particles(sequence).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("at most {MAX_CPU_PARTICLES} CPU particles"))
        );
    }

    #[test]
    fn older_snapshot_resumes_point_emission() {
        let mut original = CpuParticleSystem::new(EmitterConfig::default(), 21);
        original.emit_burst(2);
        let mut old = serde_json::to_value(&original).unwrap();
        let fields = old.as_object_mut().unwrap();
        fields.remove("spawn_half_extents");
        fields.remove("environment");
        let mut restored: CpuParticleSystem = serde_json::from_value(old).unwrap();
        original.step(0.25);
        restored.step(0.25);
        assert_eq!(original.particles(), restored.particles());
        assert_eq!(original.rng_state, restored.rng_state);
        // Four draws per default point spawn: lifetime, speed and two direction samples.
        assert_eq!(
            original.rng_state,
            21u64.wrapping_add(24u64.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        );
    }

    #[test]
    fn rate_emit_accumulates_fractional_steps() {
        let config = EmitterConfig {
            emission_rate: 10.0,
            max_particles: 100,
            min_lifetime: 5.0,
            max_lifetime: 5.0,
            ..Default::default()
        };
        let mut sys = CpuParticleSystem::new(config, 1);

        // 0.05s at 10/s = 0.5 particles -> none yet
        sys.step(0.05);
        assert_eq!(sys.active_count(), 0);

        // Another 0.05s = 1.0 particle total -> 1 emitted
        sys.step(0.05);
        assert_eq!(sys.active_count(), 1);

        // 0.25s = 2.5 particles -> 2 emitted, 0.5 retained
        sys.step(0.25);
        assert_eq!(sys.active_count(), 3);

        // Disable emitting and step; count stays the same
        sys.set_emitting(false);
        sys.step(1.0);
        assert_eq!(sys.active_count(), 3);
    }

    #[test]
    fn lifetime_expiry_and_fade_out() {
        let config = EmitterConfig {
            emission_rate: 0.0,
            min_lifetime: 2.0,
            max_lifetime: 2.0,
            min_speed: 0.0,
            max_speed: 0.0,
            gravity: Vec3::ZERO,
            start_size: 1.0,
            end_size: 0.0,
            fade_out: true,
            color_gradient: ColorGradient::from_endpoints(
                Vec4::new(1.0, 0.0, 0.0, 1.0),
                Vec4::new(0.0, 0.0, 1.0, 1.0),
            ),
            ..Default::default()
        };
        let mut sys = CpuParticleSystem::new(config, 7);
        sys.emit_burst(1);

        sys.step(1.0);
        assert_eq!(sys.active_count(), 1);
        let p = sys.particles()[0];
        assert!(approx_eq(p.normalized_age(), 0.5, 1e-5));
        assert!(approx_eq(p.lifetime_fade(), 0.5, 1e-5));
        assert!(approx_eq(p.color.x, 0.5, 1e-5));
        assert!(approx_eq(p.color.z, 0.5, 1e-5));
        assert!(approx_eq(p.color.w, 0.5, 1e-5));
        assert!(approx_eq(p.size, 0.5, 1e-5));

        sys.step(1.0);
        assert_eq!(sys.active_count(), 0);
    }

    #[test]
    fn color_gradient_multi_stop_lerp_and_sorting() {
        let gradient = ColorGradient::new(vec![
            ColorStop::new(1.0, Vec4::new(0.0, 0.0, 1.0, 1.0)),
            ColorStop::new(0.0, Vec4::new(1.0, 0.0, 0.0, 1.0)),
            ColorStop::new(0.5, Vec4::new(0.0, 1.0, 0.0, 0.5)),
        ]);

        assert_eq!(gradient.sample(-0.5), Vec4::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(gradient.sample(0.0), Vec4::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(gradient.sample(0.5), Vec4::new(0.0, 1.0, 0.0, 0.5));
        assert_eq!(gradient.sample(1.5), Vec4::new(0.0, 0.0, 1.0, 1.0));

        let mid = gradient.sample(0.25);
        assert!(approx_eq(mid.x, 0.5, 1e-5));
        assert!(approx_eq(mid.y, 0.5, 1e-5));
        assert!(approx_eq(mid.z, 0.0, 1e-5));
        assert!(approx_eq(mid.w, 0.75, 1e-5));

        let empty = ColorGradient::new(vec![]);
        assert_eq!(empty.sample(0.3), Vec4::ONE);
    }

    #[test]
    fn deterministic_step_and_reset() {
        let config = EmitterConfig {
            emission_rate: 25.0,
            max_particles: 64,
            min_lifetime: 0.4,
            max_lifetime: 1.2,
            min_speed: 1.0,
            max_speed: 5.0,
            spread_radians: 0.8,
            drag: 0.2,
            ..Default::default()
        };

        let mut a = CpuParticleSystem::new(config.clone(), 0xDEAD_BEEF);
        let mut b = CpuParticleSystem::new(config, 0xDEAD_BEEF);

        a.emit_burst(5);
        b.emit_burst(5);
        for _ in 0..20 {
            a.step(1.0 / 60.0);
            b.step(1.0 / 60.0);
        }

        assert_eq!(a.particles(), b.particles());
        assert_eq!(a.elapsed_time(), b.elapsed_time());

        // Reset reproduces the exact same run.
        a.reset();
        assert_eq!(a.active_count(), 0);
        assert_eq!(a.elapsed_time(), 0.0);
        a.emit_burst(5);
        for _ in 0..20 {
            a.step(1.0 / 60.0);
        }
        assert_eq!(a.particles(), b.particles());
    }

    #[test]
    fn gravity_and_zero_dt_guard() {
        let config = EmitterConfig {
            origin: Vec3::new(0.0, 10.0, 0.0),
            emission_rate: 0.0,
            min_lifetime: 5.0,
            max_lifetime: 5.0,
            min_speed: 0.0,
            max_speed: 0.0,
            spread_radians: 0.0,
            gravity: Vec3::new(0.0, -10.0, 0.0),
            drag: 0.0,
            ..Default::default()
        };
        let mut sys = CpuParticleSystem::new(config, 99);
        sys.emit_burst(1);

        sys.step(0.0);
        sys.step(-1.0);
        sys.step(f32::NAN);
        assert_eq!(sys.elapsed_time(), 0.0);
        assert_eq!(sys.particles()[0].position, Vec3::new(0.0, 10.0, 0.0));

        sys.step(1.0);
        let p = sys.particles()[0];
        assert!(approx_eq(p.velocity.y, -10.0, 1e-5));
        assert!(approx_eq(p.position.y, 0.0, 1e-5));
    }

    #[test]
    fn step_fixed_matches_manual_substeps() {
        let config = EmitterConfig {
            emission_rate: 12.0,
            max_particles: 32,
            ..Default::default()
        };
        let mut a = CpuParticleSystem::new(config.clone(), 123);
        let mut b = CpuParticleSystem::new(config, 123);

        a.step_fixed(0.1, 0.025);
        for _ in 0..4 {
            b.step(0.025);
        }
        assert_eq!(a.particles(), b.particles());
    }
}
