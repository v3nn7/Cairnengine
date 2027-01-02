//! Depth-limited, scene-linear cloud scattering. See README.md for pass ordering.

mod pass;

pub use pass::CloudVolumePass;

use crate::cloud_layer::CloudLayerParams;
use bytemuck::{Pod, Zeroable};

pub const CLOUD_WGSL: &str = include_str!("cloud.wgsl");
const NOISE_WGSL: &str = include_str!("noise.wgsl");
const MAX_DISTANCE_M: f32 = 60_000.0;

/// Fixed upper bounds on the nested loops, adjustable without rebuilding a pipeline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CloudQuality {
    Off,
    Low,
    #[default]
    Medium,
    High,
    Ultra,
}

impl CloudQuality {
    /// Primary ray samples and shadow samples per nonempty primary sample.
    pub const fn steps(self) -> (u32, u32) {
        match self {
            Self::Off => (0, 0),
            Self::Low => (20, 2),
            Self::Medium => (36, 4),
            Self::High => (64, 6),
            Self::Ultra => (96, 8),
        }
    }
}

/// GPU parameters for a single view. The atmosphere and camera remain host-owned.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct CloudFrame {
    // Base, reciprocal thickness, planet radius, effective extinction (all SI).
    layer: [f32; 4],
    // Coverage, erosion, scattering asymmetry, powder.
    shape: [f32; 4],
    // Wind displacement in noise periods, reciprocal weather scale, view range.
    weather: [f32; 4],
    // Nonempty altitude interval, view and light step limits.
    march: [f32; 4],
    // The existing CPU profiles have breakpoints at integer percentages.
    profile: [[f32; 4]; 26],
    // Landscape cloud profile, rain fraction, reserved.
    landscape: [f32; 4],
}

impl CloudFrame {
    /// Pass simulation seconds, including paused/replayed time. None skips the
    /// entire pass and permits deferred allocation of all GPU resources.
    #[must_use]
    pub fn new(layer: &CloudLayerParams, quality: CloudQuality, seconds: f64) -> Option<Self> {
        let (view, light) = quality.steps();
        if view == 0 {
            return None;
        }
        let p = layer.sanitized();
        let sigma = p.extinction_coeff * p.density_multiplier;
        let thickness = p.thickness();
        // Reject inputs that would overflow the WGSL ray and optical depth arithmetic.
        let extent = p.planet_radius + p.base_altitude.abs().max(p.top_altitude.abs());
        if p.coverage <= 0.0
            || !(extent * extent * 4.0).is_finite()
            || !(sigma * (3.0 * thickness).max(MAX_DISTANCE_M)).is_finite()
            || sigma <= 0.0
            || thickness < 1e-3
            || !thickness.is_finite()
            || (p.planet_radius > 0.0 && p.planet_radius + p.base_altitude <= 0.0)
        {
            return None;
        }

        // Sample the shared profile rather than maintaining four sets of WGSL constants.
        let mut profile = [[0.0; 4]; 26];
        let mut first = 100;
        let mut last = 0;
        for i in 0..=100 {
            let value = p.cloud_type.altitude_profile(i as f32 / 100.0);
            profile[i / 4][i % 4] = value;
            if value > 0.0 {
                first = first.min(i);
                last = i;
            }
        }
        if first > last {
            return None;
        }
        let altitude = |i: usize| p.base_altitude + (i as f32 / 100.0) * thickness;
        // Both the base field and the oblique weather lookup repeat after ten
        // weather periods. Reduce before f32 conversion, independently per axis.
        let drift = |speed: f32| {
            let cycles = seconds * (f64::from(speed) / f64::from(p.weather_scale));
            if cycles.is_finite() {
                cycles.rem_euclid(10.0) as f32
            } else {
                0.0
            }
        };

        Some(Self {
            layer: [p.base_altitude, thickness.recip(), p.planet_radius, sigma],
            shape: [
                p.coverage,
                p.detail_erosion,
                p.scattering_asymmetry.clamp(-0.95, 0.95),
                p.powder_strength,
            ],
            weather: [
                drift(p.wind_velocity.x),
                drift(p.wind_velocity.y),
                p.weather_scale.recip(),
                MAX_DISTANCE_M,
            ],
            march: [
                altitude(first.saturating_sub(1)),
                altitude((last + 1).min(100)),
                view as f32,
                light as f32,
            ],
            profile,
            landscape: [0.; 4],
        })
    }

    /// Shallow convective layer. Keep primary samples closer together at
    /// low elevations without increasing the selected quality budget.
    pub(crate) fn woodland(
        quality: CloudQuality,
        seconds: f64,
        forest: cairn_scene::ForestSettings,
    ) -> Option<Self> {
        let f = forest.bounded();
        let mut layer = CloudLayerParams::scattered_cumulus();
        layer.base_altitude = 1250.;
        layer.top_altitude = 2170.;
        layer.coverage = f.cloud_cover.unwrap_or_else(|| f.rain_cloud_cover());
        layer.detail_erosion = 0.52;
        layer.weather_scale = 6850.;
        layer.density_multiplier = 0.096;
        layer.wind_velocity *= f.wind;
        let mut frame = Self::new(&layer, quality, seconds)?;
        let fair = f.landform == cairn_scene::Landform::Highland;
        frame.landscape = [1., f.rain, u32::from(fair) as f32, 0.];
        Some(frame)
    }

    /// Only sky misses can see the layer if the entire frustum lies
    /// inside the inner sphere. A bounding ball also covers camera pitch.
    pub(crate) fn distant(&self, camera: &cairn_scene::FlyCamera, aspect: f32) -> bool {
        if self.landscape[0] == 0.
            || self.march[2] > 36.
            || camera.is_2d
            || self.layer[2] <= 0.
            || camera.far <= 0.
        {
            return false;
        }
        let t = (0.5 * camera.fov_y_radians).tan();
        let corner = camera.far * (1. + t * t * (1. + aspect * aspect)).sqrt();
        let p = camera.position;
        // Bound altitude without subtracting two large Earth radii.
        let side = glam::vec2(p.x, p.z).length() + corner;
        let height = p.y + corner;
        let radius = self.layer[2] + height;
        radius > 0. && height + side * side / (2. * radius) < self.march[0] - 1.
    }

    fn for_water(mut self) -> Self {
        // Perturbed water normals and the reduced target already filter
        // small billows. Keep the same wind, shape, opacity and lighting.
        self.march[2] = (self.march[2] * 0.55).max(16.);
        self.march[2] = self.march[2].round();
        self.march[3] = (self.march[3] * 0.5).max(2.);
        self
    }
}

#[cfg(test)]
mod headless;
#[cfg(test)]
mod tests;
