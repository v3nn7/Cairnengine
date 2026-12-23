use super::MAX_STOPS;
use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Vec3, Vec4};

/// Build an emitter at the call site, where CpuParticleSystem is in scope.
/// No dependency from cairn-render to cairn-gameplay or snapshot serialization.
/// Returns an error for gradients that require the CPU fallback.
#[macro_export]
macro_rules! cairn_gpu_emitter {
    ($system:expr) => {{
        let system = &$system;
        let c = &system.config;
        $crate::next_10_gpu_particles::Gradient::new(
            c.color_gradient
                .stops
                .iter()
                .map(|stop| (stop.t, stop.color)),
        )
        .map(|gradient| $crate::next_10_gpu_particles::Emitter {
            origin: c.origin,
            emission_rate: c.emission_rate,
            max_particles: c.max_particles.min(65_536), // particles_cpu::MAX_CPU_PARTICLES
            min_lifetime: c.min_lifetime,
            max_lifetime: c.max_lifetime,
            min_speed: c.min_speed,
            max_speed: c.max_speed,
            direction: c.direction,
            spread_radians: c.spread_radians,
            gravity: c.gravity,
            drag: c.drag,
            start_size: c.start_size,
            end_size: c.end_size,
            fade_out: c.fade_out,
            gradient,
            seed: system.seed(),
            emitting: system.is_emitting(),
            spawn_half_extents: system.spawn_half_extents,
            wind_velocity: system.environment.wind_velocity,
            ground: system.environment.ground.map(|p| (p.height, p.restitution)),
            burst: 0,
            restart: $crate::next_10_gpu_particles::Restart::Continue,
        })
    }};
}

/// Exact piecewise-linear stops, including duplicate times. Empty means solid white.
#[derive(Clone, Copy, Debug)]
pub struct Gradient {
    colors: [[f32; 4]; MAX_STOPS],
    times: [f32; MAX_STOPS],
    len: usize,
}

impl Gradient {
    pub fn new(stops: impl IntoIterator<Item = (f32, Vec4)>) -> Result<Self> {
        let mut result = Self::default();
        let mut previous = 0.0;
        for (i, (t, color)) in stops.into_iter().enumerate() {
            ensure!(i < MAX_STOPS, "GPU gradient exceeds {MAX_STOPS} stops");
            ensure!(
                (previous..=1.0).contains(&t) && color.is_finite(),
                "invalid or unsorted GPU gradient"
            );
            result.times[i] = t;
            result.colors[i] = color.to_array();
            result.len = i + 1;
            previous = t;
        }
        Ok(result)
    }
}

impl Default for Gradient {
    fn default() -> Self {
        Self {
            colors: [[1.0; 4]; MAX_STOPS],
            times: [0.0; MAX_STOPS],
            len: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Restart {
    #[default]
    Continue,
    /// Discard the slot's live particles and fractional credit.
    Clear,
    /// Also rewind the seeded spawn sequence. Use this when reassigning a slot.
    Reset,
}

/// One stable emitter slot. Burst and restart are commands for a single encoded step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Emitter {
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
    pub fade_out: bool,
    pub gradient: Gradient,
    pub seed: u64,
    pub emitting: bool,
    pub spawn_half_extents: Vec3,
    pub wind_velocity: Vec3,
    /// World-space height and restitution. Nonfinite values disable the plane.
    pub ground: Option<(f32, f32)>,
    pub burst: usize,
    pub restart: Restart,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct PackedEmitter {
    pub origin_life: [f32; 4],
    pub extents_life: [f32; 4],
    pub forward_cos: [f32; 4],
    pub gravity_drag: [f32; 4],
    pub wind_speed: [f32; 4],
    pub sizes_speed_fade: [f32; 4],
    pub plane: [f32; 4],
    pub limits: [u32; 4],
    pub random: [u32; 4],
    pub colors: [[f32; 4]; MAX_STOPS],
    pub times: [f32; MAX_STOPS],
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Clock {
    pub fraction: f32,
    pub sequence: u32,
}

fn finite(v: Vec3) -> Vec3 {
    if v.is_finite() { v } else { Vec3::ZERO }
}

fn at_least(v: f32, lower: f32) -> f32 {
    if v.is_finite() { v.max(lower) } else { lower }
}

impl Clock {
    /// Count demand only. Admission happens after the GPU has expired particles.
    /// Consume even rejected requests so a full pool cannot build up a backlog.
    pub fn pack(&mut self, e: &Emitter, dt: f32) -> PackedEmitter {
        if e.restart != Restart::Continue {
            self.fraction = 0.0;
        }
        if e.restart == Restart::Reset {
            self.sequence = 0;
        }
        let mut requests = e.burst.min(u32::MAX as usize) as u32;
        if e.emitting && e.emission_rate > 0.0 && e.emission_rate.is_finite() {
            let total = self.fraction + e.emission_rate * dt;
            requests = requests.saturating_add(total.floor() as u32);
            self.fraction = if total.is_finite() {
                total.fract()
            } else {
                0.0
            };
        }
        let sequence = self.sequence;
        self.sequence = sequence.wrapping_add(requests);

        let min_life = at_least(e.min_lifetime, 1e-4);
        let min_speed = at_least(e.min_speed, 0.0);
        let spread = at_least(e.spread_radians, 0.0).min(std::f32::consts::PI);
        let (height, bounce) = e
            .ground
            .filter(|(h, b)| h.is_finite() && b.is_finite())
            .map(|(h, b)| (h, b.clamp(0.0, 1.0)))
            .unwrap_or((0.0, -1.0));
        PackedEmitter {
            origin_life: finite(e.origin).extend(min_life).to_array(),
            extents_life: finite(e.spawn_half_extents)
                .max(Vec3::ZERO)
                .extend(at_least(e.max_lifetime, min_life))
                .to_array(),
            forward_cos: e
                .direction
                .normalize_or(Vec3::Y)
                .extend(spread.cos())
                .to_array(),
            gravity_drag: finite(e.gravity).extend(at_least(e.drag, 0.0)).to_array(),
            wind_speed: finite(e.wind_velocity).extend(min_speed).to_array(),
            sizes_speed_fade: [
                at_least(e.start_size, 0.0),
                at_least(e.end_size, 0.0),
                at_least(e.max_speed, min_speed),
                u32::from(e.fade_out) as f32,
            ],
            plane: [height, bounce, 0.0, 0.0],
            limits: [
                e.max_particles.min(super::MAX_PARTICLES as usize) as u32,
                requests,
                u32::from(e.restart != Restart::Continue),
                e.gradient.len as u32,
            ],
            random: [e.seed as u32, (e.seed >> 32) as u32, sequence, 0],
            colors: e.gradient.colors,
            times: e.gradient.times,
        }
    }
}
