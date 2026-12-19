//! CPU-side particle simulation primitives (`Particle` and `ParticleEmitter`).

use glam::Vec3;

/// A single simulated particle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub lifetime: f32,
    pub color: [f32; 4],
    pub size: f32,
}

impl Default for Particle {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            age: 0.0,
            lifetime: 1.0,
            color: [1.0, 1.0, 1.0, 1.0],
            size: 1.0,
        }
    }
}

impl Particle {
    /// Returns `true` while the particle has remaining lifetime.
    pub fn is_alive(&self) -> bool {
        self.lifetime > 0.0 && self.age < self.lifetime
    }

    /// Returns age normalized to `[0.0, 1.0]` relative to `lifetime`.
    pub fn normalized_age(&self) -> f32 {
        if self.lifetime <= 0.0 {
            1.0
        } else {
            (self.age / self.lifetime).clamp(0.0, 1.0)
        }
    }
}

/// Emits and integrates [`Particle`] instances over discrete time steps.
#[derive(Debug, Clone)]
pub struct ParticleEmitter {
    pub origin: Vec3,
    pub emit_rate: f32,
    pub gravity: Vec3,
    pub initial_velocity: Vec3,
    pub particle_lifetime: f32,
    pub particle_color: [f32; 4],
    pub particle_size: f32,
    pub max_particles: usize,
    emit_accumulator: f32,
    particles: Vec<Particle>,
}

impl Default for ParticleEmitter {
    fn default() -> Self {
        Self::new(10.0, Vec3::new(0.0, -9.81, 0.0))
    }
}

impl ParticleEmitter {
    /// Creates an emitter with the given emission rate (particles/sec) and gravity vector.
    pub fn new(emit_rate: f32, gravity: Vec3) -> Self {
        Self {
            origin: Vec3::ZERO,
            emit_rate: emit_rate.max(0.0),
            gravity,
            initial_velocity: Vec3::ZERO,
            particle_lifetime: 2.0,
            particle_color: [1.0, 1.0, 1.0, 1.0],
            particle_size: 1.0,
            max_particles: 1024,
            emit_accumulator: 0.0,
            particles: Vec::new(),
        }
    }

    /// Advances existing particles by `dt` seconds, removes expired ones, and emits new ones.
    pub fn step(&mut self, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }

        for particle in &mut self.particles {
            particle.velocity += self.gravity * dt;
            particle.position += particle.velocity * dt;
            particle.age += dt;
        }
        self.particles.retain(Particle::is_alive);

        if self.emit_rate > 0.0 && self.particle_lifetime > 0.0 {
            self.emit_accumulator += self.emit_rate * dt;
            let to_emit = self.emit_accumulator.floor() as usize;
            if to_emit > 0 {
                self.emit_accumulator -= to_emit as f32;
                self.emit(to_emit);
            }
        }
    }

    /// Immediately spawns up to `count` particles, respecting `max_particles`.
    pub fn emit(&mut self, count: usize) {
        if self.particle_lifetime <= 0.0 {
            return;
        }
        let available = self.max_particles.saturating_sub(self.particles.len());
        let spawn_count = count.min(available);
        for _ in 0..spawn_count {
            self.particles.push(Particle {
                position: self.origin,
                velocity: self.initial_velocity,
                age: 0.0,
                lifetime: self.particle_lifetime,
                color: self.particle_color,
                size: self.particle_size,
            });
        }
    }

    /// Returns the number of currently active particles.
    pub fn active_count(&self) -> usize {
        self.particles.len()
    }

    /// Returns a slice of all currently active particles.
    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    /// Removes all active particles and resets the emission accumulator.
    pub fn clear(&mut self) {
        self.particles.clear();
        self.emit_accumulator = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_particles_according_to_rate() {
        let mut emitter = ParticleEmitter::new(10.0, Vec3::ZERO);
        emitter.step(0.25);
        assert_eq!(emitter.active_count(), 2);

        emitter.step(0.25);
        assert_eq!(emitter.active_count(), 5);
    }

    #[test]
    fn applies_gravity_and_integrates_motion() {
        let mut emitter = ParticleEmitter::new(0.0, Vec3::new(0.0, -10.0, 0.0));
        emitter.origin = Vec3::new(1.0, 5.0, 0.0);
        emitter.initial_velocity = Vec3::new(2.0, 0.0, 0.0);
        emitter.emit(1);

        emitter.step(0.5);
        let p = &emitter.particles()[0];
        assert!((p.velocity - Vec3::new(2.0, -5.0, 0.0)).length() < 1e-5);
        assert!((p.position - Vec3::new(2.0, 2.5, 0.0)).length() < 1e-5);
        assert!((p.age - 0.5).abs() < 1e-5);
    }

    #[test]
    fn expires_particles_after_lifetime() {
        let mut emitter = ParticleEmitter::new(0.0, Vec3::ZERO);
        emitter.particle_lifetime = 1.0;
        emitter.emit(3);
        assert_eq!(emitter.active_count(), 3);

        emitter.step(0.6);
        assert_eq!(emitter.active_count(), 3);

        emitter.step(0.5);
        assert_eq!(emitter.active_count(), 0);
    }

    #[test]
    fn respects_max_particles_cap() {
        let mut emitter = ParticleEmitter::new(100.0, Vec3::ZERO);
        emitter.max_particles = 5;
        emitter.step(1.0);
        assert_eq!(emitter.active_count(), 5);
    }

    #[test]
    fn ignores_non_positive_and_non_finite_dt() {
        let mut emitter = ParticleEmitter::new(10.0, Vec3::new(0.0, -9.81, 0.0));
        emitter.emit(1);
        let before = emitter.particles()[0];

        emitter.step(0.0);
        emitter.step(-1.0);
        emitter.step(f32::NAN);
        emitter.step(f32::INFINITY);

        assert_eq!(emitter.active_count(), 1);
        assert_eq!(emitter.particles()[0], before);
    }

    #[test]
    fn clear_resets_particles_and_accumulator() {
        let mut emitter = ParticleEmitter::new(10.0, Vec3::ZERO);
        emitter.step(0.15);
        assert_eq!(emitter.active_count(), 1);

        emitter.clear();
        assert_eq!(emitter.active_count(), 0);

        emitter.step(0.09);
        assert_eq!(emitter.active_count(), 0);
    }

    #[test]
    fn particle_lifecycle_helpers() {
        let mut p = Particle {
            lifetime: 2.0,
            age: 0.5,
            ..Default::default()
        };
        assert!(p.is_alive());
        assert!((p.normalized_age() - 0.25).abs() < 1e-5);

        p.age = 2.0;
        assert!(!p.is_alive());
        assert!((p.normalized_age() - 1.0).abs() < 1e-5);

        p.lifetime = 0.0;
        assert!(!p.is_alive());
        assert!((p.normalized_age() - 1.0).abs() < 1e-5);
    }
}
