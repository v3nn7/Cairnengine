//! Particle emitter component with rate/burst emission, geometric shapes,
//! lifetime curves, looping control, and deterministic spawn sampling.

use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Emission volume shape for a particle emitter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum EmissionShape {
    /// Emits along +Y within a cone opening angle (degrees), optional base
    /// radius, and optional height offset along the cone axis.
    Cone {
        angle_deg: f32,
        radius: f32,
        height: f32,
    },
    /// Emits inside or on the surface of a sphere centered on the emitter.
    Sphere { radius: f32, surface_only: bool },
    /// Emits inside or on the surface of an axis-aligned box centered on the
    /// emitter.
    Box {
        half_extents: Vec3,
        surface_only: bool,
    },
}

impl Default for EmissionShape {
    fn default() -> Self {
        Self::Cone {
            angle_deg: 25.0,
            radius: 0.25,
            height: 0.0,
        }
    }
}

impl EmissionShape {
    /// Samples a local-space `(position_offset, direction)` pair from three
    /// unit-interval random values in `[0.0, 1.0)`.
    ///
    /// The returned direction is normalized (finite unit vector).
    pub fn sample(&self, u1: f32, u2: f32, u3: f32) -> (Vec3, Vec3) {
        let u1 = u1.clamp(0.0, 1.0);
        let u2 = u2.clamp(0.0, 1.0);
        let u3 = u3.clamp(0.0, 1.0);

        match *self {
            Self::Cone {
                angle_deg,
                radius,
                height,
            } => {
                let half_angle = angle_deg.clamp(0.0, 89.9).to_radians();
                let r_max = radius.max(0.0);
                let h = height.max(0.0);

                // Uniform area sampling over the base disk.
                let phi = u1 * TAU;
                let radial = r_max * u2.sqrt();
                let base_x = radial * phi.cos();
                let base_z = radial * phi.sin();

                // Spread direction uniformly over the spherical cap of half-angle.
                let cos_max = half_angle.cos();
                let cos_theta = 1.0 - u3 * (1.0 - cos_max);
                let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
                let dir = Vec3::new(sin_theta * phi.cos(), cos_theta, sin_theta * phi.sin())
                    .normalize_or(Vec3::Y);

                let y = h * u3;
                let offset = Vec3::new(base_x, y, base_z);
                (offset, dir)
            }
            Self::Sphere {
                radius,
                surface_only,
            } => {
                let r_max = radius.max(0.0);
                // Uniform direction on the unit sphere.
                let z = 1.0 - 2.0 * u1;
                let phi = u2 * TAU;
                let sin_theta = (1.0 - z * z).max(0.0).sqrt();
                let dir = Vec3::new(sin_theta * phi.cos(), z, sin_theta * phi.sin())
                    .normalize_or(Vec3::Y);

                let dist = if surface_only {
                    r_max
                } else {
                    r_max * u3.cbrt()
                };
                (dir * dist, dir)
            }
            Self::Box {
                half_extents,
                surface_only,
            } => {
                let hx = half_extents.x.max(0.0);
                let hy = half_extents.y.max(0.0);
                let hz = half_extents.z.max(0.0);

                let sx = u1 * 2.0 - 1.0;
                let sy = u2 * 2.0 - 1.0;
                let sz = u3 * 2.0 - 1.0;

                let offset = if surface_only {
                    let face = (u1 * 6.0).floor() as u32;
                    let a = (u2 * 2.0 - 1.0).clamp(-1.0, 1.0);
                    let b = (u3 * 2.0 - 1.0).clamp(-1.0, 1.0);
                    match face % 6 {
                        0 => Vec3::new(hx, a * hy, b * hz),
                        1 => Vec3::new(-hx, a * hy, b * hz),
                        2 => Vec3::new(a * hx, hy, b * hz),
                        3 => Vec3::new(a * hx, -hy, b * hz),
                        4 => Vec3::new(a * hx, b * hy, hz),
                        _ => Vec3::new(a * hx, b * hy, -hz),
                    }
                } else {
                    Vec3::new(sx * hx, sy * hy, sz * hz)
                };

                let dir = offset.normalize_or(Vec3::Y);
                (offset, dir)
            }
        }
    }
}

/// A timed burst emission event within an emitter cycle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParticleBurst {
    /// Time offset (in seconds) within the emitter cycle.
    pub time: f32,
    /// Number of particles emitted when the burst triggers.
    pub count: u32,
    /// Probability in `[0.0, 1.0]` that this burst triggers when reached.
    pub probability: f32,
    /// Maximum number of cycles in which this burst may trigger (`0` = every cycle).
    pub cycles: u32,
}

impl Default for ParticleBurst {
    fn default() -> Self {
        Self {
            time: 0.0,
            count: 10,
            probability: 1.0,
            cycles: 0,
        }
    }
}

impl ParticleBurst {
    /// Creates a burst at `time` seconds emitting `count` particles with probability `1.0`.
    pub fn new(time: f32, count: u32) -> Self {
        Self {
            time: time.max(0.0),
            count,
            probability: 1.0,
            cycles: 0,
        }
    }
}

/// Simulation coordinate space for emitted particles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ParticleSimulationSpace {
    #[default]
    Local,
    World,
}

/// A single keyframe for a scalar curve over normalized particle lifetime `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScalarCurveKey {
    pub t: f32,
    pub value: f32,
}

impl ScalarCurveKey {
    pub fn new(t: f32, value: f32) -> Self {
        Self {
            t: t.clamp(0.0, 1.0),
            value,
        }
    }
}

/// Piecewise-linear scalar curve evaluated over normalized lifetime `[0.0, 1.0]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScalarCurve {
    pub keys: Vec<ScalarCurveKey>,
}

impl Default for ScalarCurve {
    fn default() -> Self {
        Self::constant(1.0)
    }
}

impl ScalarCurve {
    /// Creates a constant curve returning `value` at all times.
    pub fn constant(value: f32) -> Self {
        Self {
            keys: vec![ScalarCurveKey::new(0.0, value)],
        }
    }

    /// Creates a linear ramp from `start` (t=0) to `end` (t=1).
    pub fn linear(start: f32, end: f32) -> Self {
        Self {
            keys: vec![
                ScalarCurveKey::new(0.0, start),
                ScalarCurveKey::new(1.0, end),
            ],
        }
    }

    /// Creates a curve from arbitrary keyframes, clamped and sorted by `t`.
    pub fn from_keys(mut keys: Vec<ScalarCurveKey>) -> Self {
        for key in &mut keys {
            key.t = key.t.clamp(0.0, 1.0);
        }
        keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        Self { keys }
    }

    /// Evaluates the curve at normalized time `t` (clamped to `[0.0, 1.0]`).
    ///
    /// Returns `1.0` if the curve has no keyframes.
    pub fn evaluate(&self, t: f32) -> f32 {
        if self.keys.is_empty() {
            return 1.0;
        }
        let t = t.clamp(0.0, 1.0);
        let first = self.keys[0];
        if t <= first.t || self.keys.len() == 1 {
            return first.value;
        }
        for pair in self.keys.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if t <= b.t {
                let span = b.t - a.t;
                if span <= f32::EPSILON {
                    return b.value;
                }
                let alpha = (t - a.t) / span;
                return a.value + (b.value - a.value) * alpha;
            }
        }
        self.keys[self.keys.len() - 1].value
    }
}

/// A single keyframe for an RGBA color curve over normalized particle lifetime `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorCurveKey {
    pub t: f32,
    pub color: Vec4,
}

impl ColorCurveKey {
    pub fn new(t: f32, color: Vec4) -> Self {
        Self {
            t: t.clamp(0.0, 1.0),
            color,
        }
    }
}

/// Piecewise-linear RGBA color curve evaluated over normalized lifetime `[0.0, 1.0]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorCurve {
    pub keys: Vec<ColorCurveKey>,
}

impl Default for ColorCurve {
    fn default() -> Self {
        Self::constant(Vec4::ONE)
    }
}

impl ColorCurve {
    /// Creates a constant color curve returning `color` at all times.
    pub fn constant(color: Vec4) -> Self {
        Self {
            keys: vec![ColorCurveKey::new(0.0, color)],
        }
    }

    /// Creates a linear RGBA gradient from `start` (t=0) to `end` (t=1).
    pub fn linear(start: Vec4, end: Vec4) -> Self {
        Self {
            keys: vec![ColorCurveKey::new(0.0, start), ColorCurveKey::new(1.0, end)],
        }
    }

    /// Creates a curve that keeps RGB constant and fades alpha from `color.w` to `0.0`.
    pub fn fade_out(color: Vec4) -> Self {
        Self::linear(color, Vec4::new(color.x, color.y, color.z, 0.0))
    }

    /// Creates a curve from arbitrary keyframes, clamped and sorted by `t`.
    pub fn from_keys(mut keys: Vec<ColorCurveKey>) -> Self {
        for key in &mut keys {
            key.t = key.t.clamp(0.0, 1.0);
        }
        keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        Self { keys }
    }

    /// Evaluates the color curve at normalized time `t` (clamped to `[0.0, 1.0]`).
    ///
    /// Returns opaque white (`Vec4::ONE`) if the curve has no keyframes.
    pub fn evaluate(&self, t: f32) -> Vec4 {
        if self.keys.is_empty() {
            return Vec4::ONE;
        }
        let t = t.clamp(0.0, 1.0);
        let first = self.keys[0];
        if t <= first.t || self.keys.len() == 1 {
            return first.color;
        }
        for pair in self.keys.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if t <= b.t {
                let span = b.t - a.t;
                if span <= f32::EPSILON {
                    return b.color;
                }
                let alpha = (t - a.t) / span;
                return a.color.lerp(b.color, alpha);
            }
        }
        self.keys[self.keys.len() - 1].color
    }
}

/// Spawn description produced by [`ParticleEmitterComponent::update`] or
/// [`ParticleEmitterComponent::trigger_burst`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParticleSpawnRequest {
    pub local_position: Vec3,
    pub local_direction: Vec3,
    pub speed: f32,
    pub lifetime: f32,
    pub size: f32,
    pub color: Vec4,
}

/// Particle emitter component supporting continuous rate emission, timed bursts,
/// Cone/Sphere/Box emission shapes, size and color over lifetime curves, and
/// looping/one-shot playback.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParticleEmitterComponent {
    pub playing: bool,
    pub looping: bool,
    pub duration: f32,
    pub rate_over_time: f32,
    pub bursts: Vec<ParticleBurst>,
    pub shape: EmissionShape,
    pub simulation_space: ParticleSimulationSpace,
    pub start_lifetime: f32,
    pub start_speed: f32,
    pub start_size: f32,
    pub start_color: Vec4,
    pub gravity_modifier: f32,
    pub max_particles: u32,
    pub size_over_lifetime: ScalarCurve,
    pub color_over_lifetime: ColorCurve,
    pub elapsed: f32,
    pub cycle: u32,
    pub emission_accumulator: f32,
    pub seed: u64,
    #[serde(default)]
    burst_fired_in_cycle: Vec<bool>,
}

impl Default for ParticleEmitterComponent {
    fn default() -> Self {
        Self {
            playing: true,
            looping: true,
            duration: 5.0,
            rate_over_time: 10.0,
            bursts: Vec::new(),
            shape: EmissionShape::default(),
            simulation_space: ParticleSimulationSpace::default(),
            start_lifetime: 1.5,
            start_speed: 3.0,
            start_size: 0.25,
            start_color: Vec4::ONE,
            gravity_modifier: 0.0,
            max_particles: 1000,
            size_over_lifetime: ScalarCurve::default(),
            color_over_lifetime: ColorCurve::default(),
            elapsed: 0.0,
            cycle: 0,
            emission_accumulator: 0.0,
            seed: 0x9E37_79B9_7F4A_7C15,
            burst_fired_in_cycle: Vec::new(),
        }
    }
}

impl ParticleEmitterComponent {
    /// Starts or resumes emission.
    pub fn play(&mut self) {
        self.playing = true;
    }

    /// Pauses emission while preserving playback time and burst state.
    pub fn pause(&mut self) {
        self.playing = false;
    }

    /// Stops emission and resets playback state to the beginning of cycle `0`.
    pub fn stop(&mut self) {
        self.playing = false;
        self.reset();
    }

    /// Resets playback clock, cycle count, emission accumulator, and burst flags.
    pub fn reset(&mut self) {
        self.elapsed = 0.0;
        self.cycle = 0;
        self.emission_accumulator = 0.0;
        self.burst_fired_in_cycle.clear();
    }

    /// Returns `true` when a non-looping emitter has reached the end of its duration.
    pub fn is_finished(&self) -> bool {
        !self.looping && self.duration > 0.0 && self.elapsed >= self.duration
    }

    /// Normalized playback time in `[0.0, 1.0]` within the current cycle.
    pub fn normalized_time(&self) -> f32 {
        if self.duration <= 0.0 {
            0.0
        } else {
            (self.elapsed / self.duration).clamp(0.0, 1.0)
        }
    }

    /// Evaluates effective particle size at normalized age `t` (`[0.0, 1.0]`).
    pub fn sample_size(&self, normalized_age: f32) -> f32 {
        (self.start_size * self.size_over_lifetime.evaluate(normalized_age)).max(0.0)
    }

    /// Evaluates effective RGBA particle color at normalized age `t` (`[0.0, 1.0]`).
    pub fn sample_color(&self, normalized_age: f32) -> Vec4 {
        self.start_color * self.color_over_lifetime.evaluate(normalized_age)
    }

    /// Advances the emitter by `dt` seconds and returns the total number of
    /// particles to emit on this step (rate + triggered bursts).
    pub fn emit_count(&mut self, dt: f32) -> u32 {
        if !self.playing || !dt.is_finite() || dt <= 0.0 || self.is_finished() {
            return 0;
        }
        if self.max_particles == 0 {
            self.advance_time_only(dt);
            return 0;
        }

        let duration = self.duration.max(0.0);
        let rate = self.rate_over_time.max(0.0);
        let mut total_emitted: u64 = 0;

        self.sync_burst_flags();

        if duration <= 0.0 {
            // Instantaneous emitter: trigger eligible bursts once per call.
            total_emitted += self.evaluate_bursts(0.0, true) as u64;
            self.emission_accumulator += rate * dt;
            let whole = self.emission_accumulator.floor();
            if whole >= 1.0 {
                self.emission_accumulator -= whole;
                total_emitted += whole as u64;
            }
            if !self.looping {
                self.playing = false;
            }
            return total_emitted.min(self.max_particles as u64) as u32;
        }

        let mut remaining = dt;
        while remaining > 0.0 {
            let time_left = (duration - self.elapsed).max(0.0);
            if remaining < time_left {
                let prev = self.elapsed;
                self.elapsed += remaining;
                self.emission_accumulator += rate * remaining;
                total_emitted += self.evaluate_bursts(prev, false) as u64;
                remaining = 0.0;
            } else {
                let prev = self.elapsed;
                let step = time_left;
                self.elapsed = duration;
                self.emission_accumulator += rate * step;
                total_emitted += self.evaluate_bursts(prev, true) as u64;
                remaining -= step;

                if self.looping {
                    self.elapsed = 0.0;
                    self.cycle = self.cycle.saturating_add(1);
                    self.burst_fired_in_cycle.fill(false);
                } else {
                    self.playing = false;
                    break;
                }
            }
        }

        let whole = self.emission_accumulator.floor();
        if whole >= 1.0 {
            self.emission_accumulator -= whole;
            total_emitted += whole as u64;
        }

        total_emitted.min(self.max_particles as u64) as u32
    }

    /// Advances the emitter by `dt` seconds and returns sampled spawn requests
    /// for every emitted particle.
    pub fn update(&mut self, dt: f32) -> Vec<ParticleSpawnRequest> {
        let count = self.emit_count(dt);
        let mut spawns = Vec::with_capacity(count as usize);
        for _ in 0..count {
            spawns.push(self.sample_spawn());
        }
        spawns
    }

    /// Immediately emits `count` particles using the emitter's shape and start
    /// parameters without advancing the playback clock.
    pub fn trigger_burst(&mut self, count: u32) -> Vec<ParticleSpawnRequest> {
        let capped = count.min(self.max_particles);
        let mut spawns = Vec::with_capacity(capped as usize);
        for _ in 0..capped {
            spawns.push(self.sample_spawn());
        }
        spawns
    }

    /// Samples a single particle spawn request from the current shape and start attributes.
    pub fn sample_spawn(&mut self) -> ParticleSpawnRequest {
        let u1 = self.next_unit_f32();
        let u2 = self.next_unit_f32();
        let u3 = self.next_unit_f32();
        let (local_position, local_direction) = self.shape.sample(u1, u2, u3);
        ParticleSpawnRequest {
            local_position,
            local_direction,
            speed: self.start_speed,
            lifetime: self.start_lifetime.max(0.0),
            size: self.sample_size(0.0),
            color: self.sample_color(0.0),
        }
    }

    /// Returns the next deterministic pseudo-random float in `[0.0, 1.0)`.
    pub fn next_unit_f32(&mut self) -> f32 {
        // xorshift64 with non-zero state guard.
        let mut x = self.seed;
        if x == 0 {
            x = 0x9E37_79B9_7F4A_7C15;
        }
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed = x;
        // Use top 24 bits for exact IEEE 754 f32 mantissa precision in [0, 1).
        ((x >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn sync_burst_flags(&mut self) {
        if self.burst_fired_in_cycle.len() != self.bursts.len() {
            self.burst_fired_in_cycle.resize(self.bursts.len(), false);
        }
    }

    fn advance_time_only(&mut self, dt: f32) {
        if self.duration <= 0.0 {
            if !self.looping {
                self.playing = false;
            }
            return;
        }
        self.elapsed += dt;
        if self.elapsed >= self.duration {
            if self.looping {
                let extra_cycles = (self.elapsed / self.duration).floor() as u32;
                self.cycle = self.cycle.saturating_add(extra_cycles);
                self.elapsed %= self.duration;
                self.burst_fired_in_cycle.fill(false);
            } else {
                self.elapsed = self.duration;
                self.playing = false;
            }
        }
    }

    fn evaluate_bursts(&mut self, prev_elapsed: f32, include_end: bool) -> u32 {
        let mut count = 0u32;
        let current_cycle = self.cycle;
        let elapsed = self.elapsed;

        for idx in 0..self.bursts.len() {
            if self.burst_fired_in_cycle[idx] {
                continue;
            }
            let burst = self.bursts[idx];
            if burst.cycles > 0 && current_cycle >= burst.cycles {
                continue;
            }
            let in_window = if include_end {
                burst.time >= prev_elapsed && burst.time <= elapsed
            } else {
                burst.time >= prev_elapsed && burst.time < elapsed
            };
            if in_window {
                self.burst_fired_in_cycle[idx] = true;
                let prob = burst.probability.clamp(0.0, 1.0);
                if prob >= 1.0 || (prob > 0.0 && self.next_unit_f32() < prob) {
                    count = count.saturating_add(burst.count);
                }
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_emitter_is_sensible() {
        let emitter = ParticleEmitterComponent::default();
        assert!(emitter.playing);
        assert!(emitter.looping);
        assert!(emitter.duration > 0.0);
        assert!(emitter.rate_over_time > 0.0);
        assert!(!emitter.is_finished());
        assert_eq!(emitter.normalized_time(), 0.0);
    }

    #[test]
    fn rate_emission_accumulates_fractional_particles() {
        let mut emitter = ParticleEmitterComponent {
            rate_over_time: 2.5,
            duration: 10.0,
            ..Default::default()
        };

        assert_eq!(emitter.emit_count(0.2), 0); // acc = 0.5
        assert_eq!(emitter.emit_count(0.2), 1); // acc = 1.0 -> emit 1
        assert_eq!(emitter.emit_count(0.4), 1); // acc = 1.0 -> emit 1
        assert_eq!(emitter.emit_count(0.0), 0);
        assert_eq!(emitter.emit_count(-1.0), 0);
        assert_eq!(emitter.emit_count(f32::NAN), 0);
    }

    #[test]
    fn non_looping_emitter_stops_at_duration() {
        let mut emitter = ParticleEmitterComponent {
            looping: false,
            duration: 1.0,
            rate_over_time: 10.0,
            ..Default::default()
        };

        let first = emitter.emit_count(0.6);
        assert_eq!(first, 6);
        assert!(!emitter.is_finished());

        let second = emitter.emit_count(1.0);
        assert_eq!(first + second, 9.max(first + second).min(10));
        assert!(emitter.is_finished());
        assert!(!emitter.playing);

        assert_eq!(emitter.emit_count(1.0), 0);
    }

    #[test]
    fn looping_emitter_wraps_and_retriggers_bursts() {
        let mut emitter = ParticleEmitterComponent {
            looping: true,
            duration: 1.0,
            rate_over_time: 0.0,
            bursts: vec![ParticleBurst::new(0.25, 5)],
            ..Default::default()
        };

        // Advance across 2.5 cycles: cycle 0 (0.25), cycle 1 (0.25), cycle 2 (0.25).
        let spawned = emitter.emit_count(2.5);
        assert_eq!(spawned, 15);
        assert_eq!(emitter.cycle, 2);
        assert!((emitter.elapsed - 0.5).abs() < 1e-4);
    }

    #[test]
    fn burst_respects_max_cycles() {
        let mut emitter = ParticleEmitterComponent {
            looping: true,
            duration: 1.0,
            rate_over_time: 0.0,
            bursts: vec![ParticleBurst {
                time: 0.1,
                count: 4,
                probability: 1.0,
                cycles: 2,
            }],
            ..Default::default()
        };

        assert_eq!(emitter.emit_count(3.5), 8);
    }

    #[test]
    fn max_particles_caps_emission() {
        let mut emitter = ParticleEmitterComponent {
            rate_over_time: 100.0,
            max_particles: 12,
            ..Default::default()
        };

        let spawns = emitter.update(1.0);
        assert_eq!(spawns.len(), 12);
    }

    #[test]
    fn zero_max_particles_emits_nothing() {
        let mut emitter = ParticleEmitterComponent {
            rate_over_time: 50.0,
            max_particles: 0,
            bursts: vec![ParticleBurst::new(0.0, 10)],
            ..Default::default()
        };

        assert!(emitter.update(0.5).is_empty());
    }

    #[test]
    fn cone_shape_samples_within_bounds() {
        let shape = EmissionShape::Cone {
            angle_deg: 30.0,
            radius: 0.5,
            height: 1.0,
        };
        let (pos, dir) = shape.sample(0.25, 0.5, 0.75);
        assert!((dir.length() - 1.0).abs() < 1e-5);
        assert!(dir.y >= 30.0_f32.to_radians().cos() - 1e-5);
        let radial = (pos.x * pos.x + pos.z * pos.z).sqrt();
        assert!(radial <= 0.5 + 1e-5);
        assert!((0.0..=1.0).contains(&pos.y));
    }

    #[test]
    fn sphere_shape_surface_and_volume() {
        let surface = EmissionShape::Sphere {
            radius: 2.0,
            surface_only: true,
        };
        let (pos, dir) = surface.sample(0.3, 0.6, 0.1);
        assert!((pos.length() - 2.0).abs() < 1e-5);
        assert!((dir.length() - 1.0).abs() < 1e-5);

        let volume = EmissionShape::Sphere {
            radius: 2.0,
            surface_only: false,
        };
        let (pos_v, _) = volume.sample(0.3, 0.6, 0.125);
        assert!((pos_v.length() - 1.0).abs() < 1e-5); // 2.0 * cbrt(0.125) == 1.0
    }

    #[test]
    fn box_shape_volume_and_surface_bounds() {
        let half = Vec3::new(1.0, 2.0, 3.0);
        let volume = EmissionShape::Box {
            half_extents: half,
            surface_only: false,
        };
        let (pos, dir) = volume.sample(0.2, 0.8, 0.5);
        assert!(pos.x.abs() <= half.x + 1e-5);
        assert!(pos.y.abs() <= half.y + 1e-5);
        assert!(pos.z.abs() <= half.z + 1e-5);
        assert!((dir.length() - 1.0).abs() < 1e-5);

        let surface = EmissionShape::Box {
            half_extents: half,
            surface_only: true,
        };
        let (pos_s, _) = surface.sample(0.0, 0.4, 0.7);
        assert!((pos_s.x - half.x).abs() < 1e-5);
    }

    #[test]
    fn scalar_curve_interpolates_and_clamps() {
        let curve = ScalarCurve::from_keys(vec![
            ScalarCurveKey::new(1.0, 0.0),
            ScalarCurveKey::new(0.0, 2.0),
            ScalarCurveKey::new(0.5, 4.0),
        ]);
        assert!((curve.evaluate(-0.5) - 2.0).abs() < 1e-5);
        assert!((curve.evaluate(0.25) - 3.0).abs() < 1e-5);
        assert!((curve.evaluate(0.5) - 4.0).abs() < 1e-5);
        assert!((curve.evaluate(0.75) - 2.0).abs() < 1e-5);
        assert!((curve.evaluate(1.5) - 0.0).abs() < 1e-5);

        let empty = ScalarCurve { keys: Vec::new() };
        assert_eq!(empty.evaluate(0.5), 1.0);
    }

    #[test]
    fn color_curve_fade_out_and_sampling() {
        let base = Vec4::new(1.0, 0.5, 0.25, 1.0);
        let curve = ColorCurve::fade_out(base);
        let mid = curve.evaluate(0.5);
        assert!((mid.x - 1.0).abs() < 1e-5);
        assert!((mid.y - 0.5).abs() < 1e-5);
        assert!((mid.z - 0.25).abs() < 1e-5);
        assert!((mid.w - 0.5).abs() < 1e-5);
        assert!((curve.evaluate(1.0).w).abs() < 1e-5);

        let emitter = ParticleEmitterComponent {
            start_color: Vec4::new(0.5, 1.0, 1.0, 1.0),
            color_over_lifetime: curve,
            start_size: 2.0,
            size_over_lifetime: ScalarCurve::linear(0.5, 1.5),
            ..Default::default()
        };
        assert!((emitter.sample_size(0.5) - 2.0).abs() < 1e-5);
        assert!((emitter.sample_color(0.5).x - 0.5).abs() < 1e-5);
    }

    #[test]
    fn pause_stop_and_trigger_burst() {
        let mut emitter = ParticleEmitterComponent {
            rate_over_time: 10.0,
            ..Default::default()
        };
        emitter.pause();
        assert_eq!(emitter.emit_count(1.0), 0);

        emitter.play();
        assert_eq!(emitter.emit_count(0.5), 5);
        emitter.stop();
        assert!(!emitter.playing);
        assert_eq!(emitter.elapsed, 0.0);
        assert_eq!(emitter.cycle, 0);

        let manual = emitter.trigger_burst(3);
        assert_eq!(manual.len(), 3);
    }

    #[test]
    fn serde_json_round_trip() {
        let mut emitter = ParticleEmitterComponent {
            bursts: vec![ParticleBurst::new(0.5, 8)],
            shape: EmissionShape::Box {
                half_extents: Vec3::new(1.0, 0.5, 2.0),
                surface_only: true,
            },
            size_over_lifetime: ScalarCurve::linear(1.0, 0.0),
            color_over_lifetime: ColorCurve::fade_out(Vec4::new(1.0, 0.2, 0.1, 1.0)),
            ..Default::default()
        };
        emitter.emit_count(0.2);

        let json = serde_json::to_string(&emitter).expect("serialize emitter");
        let decoded: ParticleEmitterComponent =
            serde_json::from_str(&json).expect("deserialize emitter");

        assert_eq!(decoded.duration, emitter.duration);
        assert_eq!(decoded.bursts, emitter.bursts);
        assert_eq!(decoded.shape, emitter.shape);
        assert_eq!(decoded.size_over_lifetime, emitter.size_over_lifetime);
        assert_eq!(decoded.color_over_lifetime, emitter.color_over_lifetime);
        assert!((decoded.elapsed - emitter.elapsed).abs() < 1e-5);
    }
}
