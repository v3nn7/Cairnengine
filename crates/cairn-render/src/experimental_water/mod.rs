//! Standalone, above-water raster pass. See README.md for scheduling and costs.

mod pass;
pub use pass::{WaterInput, WaterPass};

use crate::water_surface::WaterSurface;
use bytemuck::{Pod, Zeroable};

pub const WATER_WGSL: &str = concat!(
    include_str!("../experimental_atmosphere/atmosphere.wgsl"),
    "\n",
    include_str!("water.wgsl")
);
pub const GRID_SEGMENTS: u16 = 128;
pub const MAX_WAVES: usize = 8;

/// All distances in meters. Colors are linear, with no gamma encoding.
#[derive(Debug, Clone, Copy)]
pub struct WaterSettings {
    pub center_xz: [f32; 2],
    pub extent_xz: [f32; 2],
    /// Extinction coefficient in inverse meters for red, green and blue.
    pub extinction: [f32; 3],
    /// Asymptotic deep-water tint under unit illumination.
    pub scatter: [f32; 3],
    pub ior: f32,
    pub roughness: f32,
    pub ripple_strength: f32,
    /// Strength of the projected normal offset used for screen-space refraction.
    pub refraction: f32,
    pub shore_width: f32,
    pub shore_foam: f32,
    /// True if both the input colors and the output are scene-linear HDR.
    /// Leave false for the current forward renderer's tone-mapped targets.
    pub linear_hdr: bool,
    /// Column-major world to mirrored clip space. Required for planar reflections.
    pub reflection_view_proj: [[f32; 4]; 4],
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            center_xz: [0.0; 2],
            extent_xz: [48.0; 2],
            extinction: [0.43, 0.145, 0.095],
            scatter: [0.017, 0.115, 0.142],
            ior: 1.333,
            roughness: 0.17,
            ripple_strength: 1.0,
            refraction: 0.38,
            shore_width: 0.32,
            shore_foam: 0.62,
            linear_hdr: false,
            // w = 0 falls back to the sky until a mirror camera is supplied.
            reflection_view_proj: [[0.0; 4]; 4],
        }
    }
}

/// Scene markers are finite bodies of water. Estimate wind fetch from the smaller
/// span: a sheltered pool must not inherit half-meter ocean swell at its banks.
/// This selects the visual spectrum only; gameplay's WaterSurface stays unchanged.
pub(crate) fn authored_patch(
    height: f32,
    center_xz: [f32; 2],
    extent_xz: [f32; 2],
) -> (WaterSurface, WaterSettings) {
    let span = extent_xz[0].min(extent_xz[1]).max(0.01);
    let fetch = (span / 160.0).clamp(0.035, 1.0);
    let mut surface = WaterSurface::calm_ocean(height);
    for wave in &mut surface.waves {
        wave.amplitude *= fetch;
        wave.wavelength *= fetch.sqrt();
    }
    let settings = WaterSettings {
        center_xz,
        extent_xz,
        linear_hdr: true,
        shore_foam: 0.13 + 0.49 * fetch,
        shore_width: 0.10 + 0.22 * fetch,
        ripple_strength: 0.72 + 0.28 * fetch,
        ..Default::default()
    };
    (surface, settings)
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Wave {
    // Direction XZ, wavenumber, angular phase at the origin.
    phase: [f32; 4],
    // Vertical and horizontal amplitudes in meters, two unused lanes.
    amplitude: [f32; 4],
}

/// Uniform at group 0, binding 1. All members occupy whole 16-byte slots.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct WaterUniform {
    patch_xz: [f32; 4],
    geometry: [f32; 4],
    optics: [f32; 4],
    extinction_shore: [f32; 4],
    scatter_foam: [f32; 4],
    crest_hdr: [f32; 4],
    ripple_a: [f32; 4],
    ripple_b: [f32; 4],
    reflection_view_proj: [[f32; 4]; 4],
    waves: [Wave; MAX_WAVES],
}

// Reduce temporal phase before converting to f32. No periodic time reset in WGSL.
fn phase(time: f64, omega: f32, offset: f32) -> f32 {
    (f64::from(offset) - time * f64::from(omega)).rem_euclid(std::f64::consts::TAU) as f32
}

fn finite(x: f32, fallback: f32) -> f32 {
    if x.is_finite() { x } else { fallback }
}

impl WaterUniform {
    /// Uploads the first eight valid waves in order. Caps total horizontal
    /// compression at 0.98 to avoid folds on a single-sided raster mesh.
    pub fn new(surface: &WaterSurface, settings: &WaterSettings, seconds: f64) -> Self {
        let time = if seconds.is_finite() { seconds } else { 0.0 };
        let mut waves = [Wave::zeroed(); MAX_WAVES];
        let mut count = 0;
        let mut compression = 0.0;
        for wave in &surface.waves {
            let (Some(dir), Some(k), Some(omega)) = (
                wave.normalized_direction(),
                wave.wavenumber(),
                wave.angular_frequency(surface.gravity),
            ) else {
                continue;
            };
            let amp = wave.amplitude;
            let horizontal = amp * finite(wave.steepness, 0.0).max(0.0);
            if amp <= 0.0
                || !(k * amp).is_finite()
                || !omega.is_finite()
                || !(compression + k * horizontal).is_finite()
            {
                continue;
            }
            compression += k * horizontal;
            waves[count] = Wave {
                phase: [
                    dir.x,
                    dir.y,
                    k,
                    phase(time, omega, finite(wave.phase_offset, 0.0)),
                ],
                amplitude: [amp, horizontal, 0.0, 0.0],
            };
            count += 1;
            if count == MAX_WAVES {
                break;
            }
        }
        if compression > 0.98 {
            for wave in &mut waves[..count] {
                wave.amplitude[1] *= 0.98 / compression;
            }
        }

        let s = settings;
        let [x, z] = s.center_xz.map(|v| finite(v, 0.0));
        let [width, depth] = s.extent_xz.map(|v| finite(v, 48.0).max(0.01));
        let [r, g, b] = s.extinction.map(|v| finite(v, 0.0).max(0.0));
        let [sr, sg, sb] = s.scatter.map(|v| finite(v, 0.0).max(0.0));
        let ior = finite(s.ior, 1.333).clamp(1.0, 2.0);
        let f0 = ((ior - 1.0) / (ior + 1.0)).powi(2);
        let foam = surface.foam;
        let ripple = |omega| phase(time, omega, 0.0);
        Self {
            patch_xz: [x, z, width, depth],
            geometry: [
                finite(surface.base_height, 0.0),
                count as f32,
                f32::from(GRID_SEGMENTS),
                ior.recip(),
            ],
            optics: [
                f0,
                finite(s.roughness, 0.17).clamp(0.08, 1.0),
                finite(s.ripple_strength, 1.0).clamp(0.0, 4.0),
                finite(s.refraction, 0.0).clamp(0.0, 1.0),
            ],
            extinction_shore: [r, g, b, finite(s.shore_width, 0.0).max(0.0)],
            scatter_foam: [sr, sg, sb, finite(s.shore_foam, 0.0).clamp(0.0, 1.0)],
            crest_hdr: [
                finite(foam.threshold, 0.0).max(0.0),
                finite(foam.sharpness, 1.0).max(1.0e-6),
                finite(foam.intensity, 0.0).clamp(0.0, 1.0),
                if s.linear_hdr { 1.0 } else { 0.0 },
            ],
            ripple_a: [8.2, 10.7, 13.9, 16.6].map(ripple),
            ripple_b: [21.7, 28.6, 1.9, 2.6].map(ripple),
            reflection_view_proj: s
                .reflection_view_proj
                .map(|col| col.map(|v| finite(v, 0.0))),
            waves,
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod headless;
