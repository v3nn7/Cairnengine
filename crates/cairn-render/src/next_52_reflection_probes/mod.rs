//! Local, scene-linear specular radiance for Cairn's Shaded forward pass.
//! The same radiance feeds the optional SSR fallback attachment. See INTEGRATION.md.

use crate::{probes::ReflectionProbe, ssr};
use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;

mod gpu;
pub use gpu::{ProbeAtlas, layout_entries};

pub const MAX_PROBES: usize = 16;
pub const BIND_GROUP: u32 = 1;
pub const PARAMS_BINDING: u32 = 10;
pub const MAPS_BINDING: u32 = 11;
pub const SAMPLER_BINDING: u32 = 12;
pub const RECEIVER_WGSL: &str = concat!(
    include_str!("params.wgsl"),
    "\n",
    include_str!("receiver.wgsl")
);
pub const PREFILTER_WGSL: &str = concat!(
    include_str!("params.wgsl"),
    "\n",
    include_str!("prefilter.wgsl")
);

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C, align(16))]
struct Record {
    origin_radius: [f32; 4],
    lower_fade: [f32; 4],
    upper_box: [f32; 4],
    gain_lod: [f32; 4],
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C, align(16))]
struct Params {
    counts: [u32; 4],
    records: [Record; MAX_PROBES],
}

/// A validated, dense mapping. Cube i occupies array layers 6*i through 6*i+5.
#[derive(Clone)]
pub struct ProbeSet(Params);

/// A 90-degree capture camera. Use one uniform buffer region per recorded
/// face. The horizontal flip changes the front face from Ccw to Cw.
#[derive(Clone, Copy, Debug)]
pub struct CaptureFace {
    pub layer: u32,
    pub eye: Vec3,
    pub view_proj: glam::Mat4,
}

impl ProbeSet {
    /// Matrices for the raw WebGPU cube array in +X, -X, +Y, -Y, +Z, -Z order.
    pub fn capture_faces(&self, near: f32, far: f32) -> Result<Vec<CaptureFace>> {
        use glam::Mat4;
        ensure!(
            near > 0.0 && far.is_finite() && far > near,
            "invalid capture depth range"
        );
        let directions = [
            (Vec3::X, Vec3::Y),
            (Vec3::NEG_X, Vec3::Y),
            (Vec3::Y, Vec3::NEG_Z),
            (Vec3::NEG_Y, Vec3::Z),
            (Vec3::Z, Vec3::Y),
            (Vec3::NEG_Z, Vec3::Y),
        ];
        // A right-handed camera looking along +X has +Z on its right.
        // WebGPU's +X face needs -Z there. Keep the engine's [0,1] depth.
        let projection = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0))
            * Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, near, far);
        let mut faces = Vec::with_capacity(6 * self.len());
        for p in &self.0.records[..self.len()] {
            let eye = Vec3::from_slice(&p.origin_radius);
            for (look, up) in directions {
                let view_proj = projection * Mat4::look_to_rh(eye, look, up);
                ensure!(view_proj.is_finite(), "capture matrix out of range");
                faces.push(CaptureFace {
                    layer: faces.len() as u32,
                    eye,
                    view_proj,
                });
            }
        }
        Ok(faces)
    }

    /// Preserve input order, including disabled slots. No nearest-probe truncation.
    pub fn new(probes: &[ReflectionProbe]) -> Result<Self> {
        ensure!(
            probes.len() <= MAX_PROBES,
            "at most {MAX_PROBES} local probes per set"
        );
        let mut data = Params::zeroed();
        data.counts[0] = probes.len() as u32;
        for (i, p) in probes.iter().enumerate() {
            ensure!(
                p.position.is_finite()
                    && p.radius.is_finite()
                    && p.radius > 0.0
                    && p.blend_distance.is_finite()
                    && p.blend_distance >= 0.0,
                "invalid influence volume at probe {i}"
            );
            let gain = p.tint * p.intensity;
            ensure!(
                p.intensity >= 0.0
                    && p.tint.min_element() >= 0.0
                    && gain.is_finite()
                    && gain.max_element() <= 65504.0
                    && (1..=32).contains(&p.mip_count),
                "invalid gain or mip count at probe {i}"
            );
            let (lo, hi, boxed) = match (p.box_min, p.box_max) {
                (None, None) => (Vec3::ZERO, Vec3::ZERO, 0.0),
                (Some(lo), Some(hi))
                    if lo.is_finite()
                        && hi.is_finite()
                        && lo.cmplt(p.position).all()
                        && p.position.cmplt(hi).all() =>
                {
                    (lo, hi, 1.0)
                }
                _ => anyhow::bail!("probe {i} needs a complete box containing its capture point"),
            };
            data.records[i] = Record {
                origin_radius: p.position.extend(p.radius).to_array(),
                lower_fade: lo.extend(p.blend_distance.min(p.radius)).to_array(),
                upper_box: hi.extend(boxed).to_array(),
                gain_lod: gain.extend((p.mip_count - 1) as f32).to_array(),
            };
            data.counts[1] = data.counts[1].max(p.mip_count);
        }
        Ok(Self(data))
    }

    pub fn len(&self) -> usize {
        self.0.counts[0] as usize
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// CPU reference for testing, baking tools and non-GPU shading. All colors are
    /// linear incident radiance. A missing sample contributes no coverage.
    /// Pass None for SSR to obtain the exact input to the material response.
    pub fn resolve(
        &self,
        world: Vec3,
        outgoing: Vec3,
        roughness: f32,
        environment: Vec3,
        hit: Option<(Vec3, f32)>,
        mut sample: impl FnMut(usize, Vec3, f32) -> Option<Vec3>,
    ) -> Vec3 {
        let (screen, confidence) = hit
            .filter(|(rgb, c)| rgb.is_finite() && c.is_finite())
            .unwrap_or((Vec3::ZERO, 0.0));
        if confidence >= 1.0 {
            return screen;
        }
        let mut sum = Vec3::ZERO;
        let mut coverage = 0.0_f32;
        if let Some(ray) = outgoing
            .try_normalize()
            .filter(|_| world.is_finite() && roughness.is_finite())
        {
            for (index, record) in self.0.records[..self.len()].iter().enumerate() {
                let Some((direction, weight)) = record.project(world, ray) else {
                    continue;
                };
                let lod = roughness.clamp(0.0, 1.0) * record.gain_lod[3];
                let Some(rgb) = sample(index, direction, lod).filter(|c| c.is_finite()) else {
                    continue;
                };
                let radiance = rgb * Vec3::from_slice(&record.gain_lod);
                sum += radiance.clamp(Vec3::ZERO, Vec3::splat(65504.0)) * weight;
                coverage += weight;
            }
        }
        // Preserve the environment in the fade band even for a single probe.
        let fallback = environment * (1.0 - coverage).max(0.0) + sum / coverage.max(1.0);
        ssr::blend_with_fallback(screen, fallback, confidence)
    }
}

impl Record {
    fn project(&self, world: Vec3, ray: Vec3) -> Option<(Vec3, f32)> {
        let origin = Vec3::from_slice(&self.origin_radius);
        let gain = Vec3::from_slice(&self.gain_lod);
        let mut clearance = self.origin_radius[3] - world.distance(origin);
        if clearance <= 0.0 || gain == Vec3::ZERO {
            return None;
        }
        let mut direction = ray;
        if self.upper_box[3] != 0.0 {
            // Strictly interior rays only. Parallel axes have no exit plane.
            let low = world - Vec3::from_slice(&self.lower_fade);
            let high = Vec3::from_slice(&self.upper_box) - world;
            clearance = clearance.min(low.min(high).min_element());
            if clearance <= 0.0 {
                return None;
            }
            let mut exit = f32::MAX;
            for axis in 0..3 {
                if ray[axis] > 0.0 {
                    exit = exit.min(high[axis] / ray[axis]);
                }
                if ray[axis] < 0.0 {
                    exit = exit.min(-low[axis] / ray[axis]);
                }
            }
            let offset = (world - origin) + ray * exit;
            direction = offset.try_normalize().unwrap_or(ray);
        }
        let fade = self.lower_fade[3];
        let x = if fade > 0.0 {
            (clearance / fade).min(1.0)
        } else {
            1.0
        };
        Some((direction, x * x * (3.0 - 2.0 * x)))
    }
}

/// Compose in memory before building the Shaded pipeline, optionally before
/// task 07's opaque_variant. Leave indirect diffuse and the existing BRDF intact.
pub fn forward_variant(source: &str) -> Result<String> {
    const ANCHOR: &str = "let ibl_spec = env_radiance * mirror_fresnel * ibl_strength * ibl_ao;";
    ensure!(
        source.matches(ANCHOR).count() == 1 && !source.contains("rp52_environment"),
        "expected one unmodified Cairn forward IBL response"
    );
    let injection = "if (camera.debug_flags.x < 0.5) {
        env_radiance = rp52_environment(in.world_pos, refl, roughness, env_radiance);
        // Captured light needs no artistic limit: weigh it with the response of the material.
        mirror_fresnel = mix(mirror_fresnel, rp52_response(f0, roughness, ndotv), rp52_covered);
        ibl_strength = mix(ibl_strength, 1.0, rp52_covered);
    }
    ";
    let mut result = source.replacen(ANCHOR, &format!("{injection}{ANCHOR}"), 1);
    result.push('\n');
    result.push_str(RECEIVER_WGSL);
    crate::validate_wgsl_source(&result, "local specular probes")?;
    Ok(result)
}

#[cfg(test)]
mod gpu_test;
#[cfg(test)]
mod tests;
