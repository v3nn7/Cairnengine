use super::{Probe, SIDE};
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_1_PI, FRAC_PI_2};

/// Cosines of the inner and outer half angle of a spot light, as in `shader.wgsl`.
const SPOT_CONE: (f32, f32) = (0.906_308, 0.819_152);
/// Radius of the lamp bodies that do not shadow their own light, in meters.
const LAMP_SHADE: f32 = 0.35;

/// The nearest *opaque* hit on a unit-length world-space ray. The geometric
/// normal points out of the surface, even when hit from the back.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub distance: f32,
    pub normal: Vec3,
    /// Linear diffuse reflectance, including the material's (1 - metallic).
    pub diffuse: Vec3,
    /// Linear outgoing radiance from an emitter.
    pub emission: Vec3,
}

pub trait Scene {
    fn trace(&self, origin: Vec3, direction: Vec3) -> Option<Hit>;
    /// Sky radiance excluding the sun disk.
    fn sky(&self, direction: Vec3) -> Vec3;

    /// Override with a faster any-hit query when available.
    fn occluded(&self, origin: Vec3, direction: Vec3) -> bool {
        self.trace(origin, direction).is_some()
    }

    /// Whether something stands within `distance` along the unit-length direction.
    fn blocked(&self, origin: Vec3, direction: Vec3, distance: f32) -> bool {
        self.trace(origin, direction)
            .is_some_and(|hit| hit.distance < distance)
    }

    /// Diffuse light (irradiance divided by pi) that earlier bounces bring to a surface.
    fn bounced(&self, _position: Vec3, _normal: Vec3) -> Vec3 {
        Vec3::ZERO
    }

    /// Override for closed geometry. Open surfaces can use the default.
    fn inside_solid(&self, _origin: Vec3) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Sun {
    /// Points *toward* the sun (negate CameraUniform.sun_dir.xyz).
    pub direction: Vec3,
    /// Normal-incidence irradiance in linear RGB.
    pub irradiance: Vec3,
    /// Apparent angular radius in radians. Zero selects a single hard ray.
    pub radius: f32,
}

/// A point or spot light with the falloff of the forward shader.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub position: Vec3,
    /// Color times intensity.
    pub power: Vec3,
    pub range: f32,
    /// Unit direction of a spot light.
    pub axis: Option<Vec3>,
}

impl Lamp {
    /// Irradiance of a surface that faces the lamp, without shadows.
    fn irradiance(&self, to_lamp: Vec3, distance_sq: f32) -> Vec3 {
        let relative = distance_sq / (self.range * self.range).max(1e-4);
        let window = (1.0 - relative * relative).clamp(0.0, 1.0);
        let cone = self.axis.map_or(1.0, |axis| {
            let (inner, outer) = SPOT_CONE;
            let t = ((-to_lamp.dot(axis) - outer) / (inner - outer)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        });
        // Probes are far apart, so a surface right at a lamp must not dominate one of them.
        self.power * (cone * window * window / distance_sq.max(0.25))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Quality {
    Preview,
    Fine,
}

struct Ray {
    dir: Vec3,
    area: f32,
    sky_local: Vec3,
}

/// Precomputed quadrature. Reuse across captures for a fixed sun and quality.
pub struct Baker {
    rays: Vec<Ray>,
    sun_rays: Vec<(Vec3, Vec3)>,
    sky_diffuse_bounce: bool,
    lamps: Vec<Lamp>,
}

impl Baker {
    /// Returns None for an invalid sun. Pass no sun for sky and emitters only.
    pub fn new(quality: Quality, sun: Option<Sun>) -> Option<Self> {
        let (strata, taps) = match quality {
            Quality::Preview => (2, 4),
            Quality::Fine => (4, 12),
        };
        let mut sun_rays = Vec::new();
        if let Some(sun) = sun {
            let axis = sun.direction.try_normalize()?;
            if !sun.irradiance.is_finite()
                || sun.irradiance.min_element() < 0.0
                || !(0.0..FRAC_PI_2).contains(&sun.radius)
            {
                return None;
            }
            let (u, v) = axis.any_orthonormal_pair();
            let count = if sun.radius == 0.0 { 1 } else { taps };
            for i in 0..count {
                // Uniform projected disk. Divide by z to integrate solid angle,
                // keeping normal-incidence flux fixed as the radius changes.
                let r = sun.radius.sin() * ((i as f32 + 0.5) / count as f32).sqrt();
                let (s, c) = (i as f32 * 2.399_963_1).sin_cos();
                let z = (1.0 - r * r).sqrt();
                let l = axis * z + (u * c + v * s) * r;
                sun_rays.push((l, sun.irradiance * (FRAC_1_PI / (z * count as f32))));
            }
        }

        // Keep each octahedral texel's samples contiguous. Every direction has
        // coverage, including the folded -Z corners of the map.
        let count = SIDE * SIDE * strata * strata;
        let mut rays = Vec::with_capacity(count);
        for bin in 0..SIDE * SIDE {
            let cell = Vec2::new((bin % SIDE) as f32, (bin / SIDE) as f32);
            for sub in 0..strata * strata {
                let offset = Vec2::new((sub % strata) as f32, (sub / strata) as f32);
                let uv = (cell + (offset + 0.5) / strata as f32) / SIDE as f32;
                rays.push(octahedral_ray(uv * 2.0 - 1.0));
            }
        }
        Some(Self {
            rays,
            sun_rays,
            sky_diffuse_bounce: false,
            lamps: Vec::new(),
        })
    }

    /// Lamps whose light bounces off the first surface that a probe sees.
    pub fn with_lamps(mut self, lamps: &[Lamp]) -> Self {
        self.set_lamps(lamps);
        self
    }

    pub fn set_lamps(&mut self, lamps: &[Lamp]) {
        self.lamps = lamps.to_vec();
    }

    /// Optional direct environment reflection at the first diffuse hit.
    /// The original cache does not include that term. One deterministic
    /// secondary ray per primary hit with nonzero diffuse is the strict cap.
    pub fn with_sky_diffuse_bounce(mut self, enabled: bool) -> Self {
        self.set_sky_diffuse_bounce(enabled);
        self
    }

    pub fn set_sky_diffuse_bounce(&mut self, enabled: bool) {
        if enabled && !self.sky_diffuse_bounce {
            let count = self.rays.len() as u32;
            for (i, ray) in self.rays.iter_mut().enumerate() {
                ray.sky_local = secondary_cosine_sample(i as u32, count);
            }
        }
        self.sky_diffuse_bounce = enabled;
    }

    fn incoming(
        &self,
        scene: &impl Scene,
        origin: Vec3,
        ray: &Ray,
        step: f32,
    ) -> Option<(Vec3, f32, bool)> {
        let dir = ray.dir;
        let Some(hit) = scene.trace(origin, dir) else {
            return Some((scene.sky(dir), 1.0, false));
        };
        if !hit.distance.is_finite()
            || hit.distance <= 0.0
            || !hit.diffuse.is_finite()
            || !hit.emission.is_finite()
        {
            return None;
        }
        let n = hit.normal.try_normalize()?;
        let depth = (0.5 * hit.distance / step).min(1.0);
        if n.dot(dir) >= 0.0 {
            // An opaque backface still blocks light and contributes depth.
            return Some((Vec3::ZERO, depth, true));
        }
        let p = origin + dir * hit.distance + n * (0.001 * step);
        if !p.is_finite() {
            return None;
        }
        let mut reflected = Vec3::ZERO;
        let diffuse = hit.diffuse.clamp(Vec3::ZERO, Vec3::ONE);
        if diffuse != Vec3::ZERO {
            reflected += scene.bounced(p, n).max(Vec3::ZERO);
            if self.sky_diffuse_bounce {
                let (u, v) = n.any_orthonormal_pair();
                let l = u * ray.sky_local.x + v * ray.sky_local.y + n * ray.sky_local.z;
                let sky = scene.sky(l);
                if !sky.is_finite() {
                    return None;
                }
                let sky = sky.max(Vec3::ZERO);
                // Cosine-weighted hemisphere PDF cancels the Lambertian
                // cosine and pi. This term excludes the solar disk.
                if sky != Vec3::ZERO && !scene.occluded(p, l) {
                    reflected += sky;
                }
            }
            for &(l, flux_over_pi) in &self.sun_rays {
                let cosine = n.dot(l);
                if cosine > 0.0 && !scene.occluded(p, l) {
                    reflected += flux_over_pi * cosine;
                }
            }
            for lamp in &self.lamps {
                let delta = lamp.position - p;
                let distance_sq = delta.length_squared();
                if distance_sq < 1e-6 || distance_sq >= lamp.range * lamp.range {
                    continue;
                }
                let distance = distance_sq.sqrt();
                let l = delta / distance;
                let light = lamp.irradiance(l, distance_sq) * (n.dot(l) * FRAC_1_PI);
                // The shade around a bulb would hide it from everything, so the ray ends before it.
                if light.max_element() > 1e-5 && !scene.blocked(p, l, distance - LAMP_SHADE) {
                    reflected += light;
                }
            }
        }
        let light = hit.emission.max(Vec3::ZERO) + diffuse * reflected;
        Some((light, depth, false))
    }

    pub(super) fn capture(&self, scene: &impl Scene, origin: Vec3, step: f32) -> Option<Probe> {
        if scene.inside_solid(origin) {
            return None;
        }
        let mut cube = [Vec3::ZERO; 6];
        let mut weights = [0.0; 6];
        let mut depth = [0; SIDE * SIDE];
        let (mut behind, mut all) = (0.0, 0.0);
        let samples = self.rays.len() / depth.len();
        for (bin, rays) in self.rays.chunks_exact(samples).enumerate() {
            let mut moments = Vec3::ZERO;
            for ray in rays {
                let (li, distance, back) = self.incoming(scene, origin, ray, step)?;
                all += ray.area;
                behind += if back { ray.area } else { 0.0 };
                if !li.is_finite() {
                    return None;
                }
                moments += Vec3::new(distance, distance * distance, 1.0) * ray.area;
                for axis in 0..3 {
                    let component = ray.dir[axis];
                    let face = 2 * axis + usize::from(component < 0.0);
                    let weight = component.abs() * ray.area;
                    cube[face] += li.max(Vec3::ZERO) * weight;
                    weights[face] += weight;
                }
            }
            let mean = moments.x / moments.z;
            let sigma = (moments.y / moments.z - mean * mean).max(0.0).sqrt();
            depth[bin] = unorm16(mean) | (unorm16(sigma) << 16);
        }
        let mut faces = [[0.0; 4]; 6];
        for i in 0..6 {
            let color = cube[i] / weights[i];
            if !color.is_finite() {
                return None;
            }
            faces[i] = color.extend(0.0).to_array();
        }
        // A probe behind a wall sees the backs of faces. It is ready, but hardly counts.
        let hidden = ((behind / all - 0.1) / 0.25_f32).clamp(0.0, 1.0);
        faces[0][3] = 1.0 - 0.49 * hidden;
        Some(Probe { faces, depth })
    }
}

fn unorm16(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 65535.0).round() as u32
}

fn octahedral_ray(p: Vec2) -> Ray {
    let mut v = p.extend(1.0 - p.x.abs() - p.y.abs());
    if v.z < 0.0 {
        v.x = (1.0 - p.y.abs()) * p.x.signum();
        v.y = (1.0 - p.x.abs()) * p.y.signum();
    }
    // Jacobian of projecting an octahedron face onto the unit sphere.
    // Common area factors cancel in both normalized weighted averages.
    let inv = v.length_recip();
    Ray {
        dir: v * inv,
        area: inv * inv * inv,
        sky_local: Vec3::ZERO,
    }
}

fn secondary_cosine_sample(index: u32, count: u32) -> Vec3 {
    // Primary count is a power of two (256 or 1024). An odd multiply
    // permutes the low-discrepancy strata across primary octahedral directions.
    let i = index.wrapping_mul(151).wrapping_add(53) & (count - 1);
    let r = ((i as f32 + 0.5) / count as f32).sqrt();
    let angle = (i.reverse_bits() >> 8) as f32 * (std::f32::consts::TAU / 16_777_216.0);
    let (s, c) = angle.sin_cos();
    Vec3::new(r * c, r * s, (1.0 - r * r).sqrt())
}

#[cfg(test)]
#[path = "sky_bounce_tests.rs"]
mod sky_bounce_tests;
