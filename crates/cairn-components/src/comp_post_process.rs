use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Spatial shape defining whether a [`PostProcessVolumeComponent`] applies
/// globally or within a bounded local region.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum PostProcessVolumeShape {
    /// Applies everywhere regardless of camera position.
    #[default]
    Global,
    /// Axis-aligned box volume centered on the owning entity's position.
    Box {
        /// Half-size of the box along each world axis.
        half_extents: Vec3,
    },
    /// Spherical volume centered on the owning entity's position.
    Sphere {
        /// Radius of the sphere in world units.
        radius: f32,
    },
}

/// Curve that maps scene-linear radiance to the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ToneCurve {
    /// Cairn's own luminance curve with gamut compression.
    #[default]
    Filmic,
    Aces,
    Reinhard,
    AgX,
    /// Clamps without a curve.
    Neutral,
}

impl ToneCurve {
    pub const ALL: [Self; 5] = [
        Self::Filmic,
        Self::Aces,
        Self::Reinhard,
        Self::AgX,
        Self::Neutral,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Filmic => "Filmic",
            Self::Aces => "ACES",
            Self::Reinhard => "Reinhard",
            Self::AgX => "AgX",
            Self::Neutral => "Neutral",
        }
    }
}

/// Post-processing grading and screen-space effect parameters.
///
/// Every field added after the first release is neutral by default, so older scenes keep
/// their look.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostProcessSettings {
    /// Exposure adjustment in EV stops (`0.0` = neutral, `+1.0` = 2x brighter).
    pub exposure: f32,
    /// Bloom intensity multiplier (`>= 0.0`).
    pub bloom_intensity: f32,
    /// Luminance threshold above which pixels contribute to bloom (`>= 0.0`).
    pub bloom_threshold: f32,
    /// Vignette edge darkening strength in `[0.0, 1.0]`.
    pub vignette_intensity: f32,
    /// Vignette falloff softness in `[0.0, 1.0]`.
    pub vignette_smoothness: f32,
    /// Color saturation multiplier (`0.0` = grayscale, `1.0` = neutral).
    pub saturation: f32,
    /// Contrast multiplier around mid-gray (`1.0` = neutral).
    pub contrast: f32,
    /// Ambient occlusion blend factor in `[0.0, 1.0]`.
    pub ao_blend: f32,
    /// Neural network ambient occlusion instead of the horizon search.
    pub neural_ao: bool,
    /// Share of the wide bloom scales in `[0.0, 1.0]`.
    pub bloom_scatter: f32,
    /// Adapts exposure to the image; `exposure` then acts as compensation.
    pub auto_exposure: bool,
    /// Display curve. Switches at half weight, because curves cannot be mixed.
    pub tone_curve: ToneCurve,
    /// White balance from cold (`-1.0`) to warm (`1.0`).
    pub temperature: f32,
    /// White balance from green (`-1.0`) to magenta (`1.0`).
    pub tint: f32,
    /// Hue rotation in degrees.
    pub hue_shift: f32,
    /// Linear multiplier per color channel.
    pub color_filter: [f32; 3],
    /// Shadow offset (`0.0` = neutral).
    pub lift: f32,
    /// Midtone power (`1.0` = neutral, higher is brighter).
    pub gamma: f32,
    /// Highlight multiplier (`1.0` = neutral).
    pub gain: f32,
    /// Contrast-adaptive sharpening in `[0.0, 1.0]`.
    pub sharpen: f32,
    /// Film grain strength in `[0.0, 1.0]`.
    pub film_grain: f32,
    /// Color fringing towards the screen edges in `[0.0, 1.0]`.
    pub chromatic_aberration: f32,
    /// Barrel (`> 0`) or pincushion (`< 0`) distortion in `[-1.0, 1.0]`.
    pub lens_distortion: f32,
    /// Sun lens flare strength in `[0.0, 2.0]`.
    pub lens_flare: f32,
    /// Depth of field strength in `[0.0, 1.0]`; zero turns it off.
    pub dof_strength: f32,
    /// Distance from the camera to the sharp plane, in meters.
    pub focus_distance: f32,
    /// Half-depth of the fully sharp zone around the focus distance, in meters.
    pub focus_range: f32,
    /// Camera motion blur in `[0.0, 1.0]`; `1.0` blurs over a whole frame.
    pub motion_blur: f32,
}

impl Default for PostProcessSettings {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            bloom_intensity: 0.2,
            bloom_threshold: 1.0,
            vignette_intensity: 0.0,
            vignette_smoothness: 0.5,
            saturation: 1.0,
            contrast: 1.0,
            ao_blend: 1.0,
            neural_ao: false,
            bloom_scatter: 0.7,
            auto_exposure: false,
            tone_curve: ToneCurve::Filmic,
            temperature: 0.0,
            tint: 0.0,
            hue_shift: 0.0,
            color_filter: [1.0; 3],
            lift: 0.0,
            gamma: 1.0,
            gain: 1.0,
            sharpen: 0.0,
            film_grain: 0.0,
            chromatic_aberration: 0.0,
            lens_distortion: 0.0,
            lens_flare: 0.0,
            dof_strength: 0.0,
            focus_distance: 10.0,
            focus_range: 3.0,
            motion_blur: 0.0,
        }
    }
}

impl PostProcessSettings {
    /// Converts the EV `exposure` stop offset into a linear brightness multiplier.
    #[must_use]
    pub fn exposure_multiplier(&self) -> f32 {
        let ev = if self.exposure.is_finite() {
            self.exposure.clamp(-16.0, 16.0)
        } else {
            0.0
        };
        2.0_f32.powf(ev)
    }

    /// Linearly interpolates between `self` and `other` using `t` clamped to `[0.0, 1.0]`.
    #[must_use]
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let nearest = if t < 0.5 { self } else { other };
        Self {
            exposure: mix(self.exposure, other.exposure),
            bloom_intensity: mix(self.bloom_intensity, other.bloom_intensity),
            bloom_threshold: mix(self.bloom_threshold, other.bloom_threshold),
            vignette_intensity: mix(self.vignette_intensity, other.vignette_intensity),
            vignette_smoothness: mix(self.vignette_smoothness, other.vignette_smoothness),
            saturation: mix(self.saturation, other.saturation),
            contrast: mix(self.contrast, other.contrast),
            ao_blend: mix(self.ao_blend, other.ao_blend),
            bloom_scatter: mix(self.bloom_scatter, other.bloom_scatter),
            auto_exposure: nearest.auto_exposure,
            neural_ao: nearest.neural_ao,
            tone_curve: nearest.tone_curve,
            temperature: mix(self.temperature, other.temperature),
            tint: mix(self.tint, other.tint),
            hue_shift: mix(self.hue_shift, other.hue_shift),
            color_filter: std::array::from_fn(|i| mix(self.color_filter[i], other.color_filter[i])),
            lift: mix(self.lift, other.lift),
            gamma: mix(self.gamma, other.gamma),
            gain: mix(self.gain, other.gain),
            sharpen: mix(self.sharpen, other.sharpen),
            film_grain: mix(self.film_grain, other.film_grain),
            chromatic_aberration: mix(self.chromatic_aberration, other.chromatic_aberration),
            lens_distortion: mix(self.lens_distortion, other.lens_distortion),
            lens_flare: mix(self.lens_flare, other.lens_flare),
            dof_strength: mix(self.dof_strength, other.dof_strength),
            focus_distance: mix(self.focus_distance, other.focus_distance),
            focus_range: mix(self.focus_range, other.focus_range),
            motion_blur: mix(self.motion_blur, other.motion_blur),
        }
    }

    /// Clamps parameters to valid ranges and replaces non-finite values with defaults.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        self.exposure = sanitize_clamped(self.exposure, defaults.exposure, -16.0, 16.0);
        self.bloom_intensity = sanitize_min(self.bloom_intensity, defaults.bloom_intensity, 0.0);
        self.bloom_threshold = sanitize_min(self.bloom_threshold, defaults.bloom_threshold, 0.0);
        self.vignette_intensity = sanitize_clamped(
            self.vignette_intensity,
            defaults.vignette_intensity,
            0.0,
            1.0,
        );
        self.vignette_smoothness = sanitize_clamped(
            self.vignette_smoothness,
            defaults.vignette_smoothness,
            0.0,
            1.0,
        );
        self.saturation = sanitize_min(self.saturation, defaults.saturation, 0.0);
        self.contrast = sanitize_min(self.contrast, defaults.contrast, 0.0);
        self.ao_blend = sanitize_clamped(self.ao_blend, defaults.ao_blend, 0.0, 1.0);
        for (value, fallback, min, max) in [
            (&mut self.bloom_scatter, defaults.bloom_scatter, 0.0, 1.0),
            (&mut self.temperature, 0.0, -1.0, 1.0),
            (&mut self.tint, 0.0, -1.0, 1.0),
            (&mut self.hue_shift, 0.0, -180.0, 180.0),
            (&mut self.lift, 0.0, -1.0, 1.0),
            (&mut self.gamma, 1.0, 0.2, 5.0),
            (&mut self.gain, 1.0, 0.0, 4.0),
            (&mut self.sharpen, 0.0, 0.0, 1.0),
            (&mut self.film_grain, 0.0, 0.0, 1.0),
            (&mut self.chromatic_aberration, 0.0, 0.0, 1.0),
            (&mut self.lens_distortion, 0.0, -1.0, 1.0),
            (&mut self.lens_flare, 0.0, 0.0, 2.0),
            (&mut self.dof_strength, 0.0, 0.0, 1.0),
            (
                &mut self.focus_distance,
                defaults.focus_distance,
                0.05,
                10_000.0,
            ),
            (&mut self.focus_range, defaults.focus_range, 0.0, 10_000.0),
            (&mut self.motion_blur, 0.0, 0.0, 1.0),
        ] {
            *value = sanitize_clamped(*value, fallback, min, max);
        }
        for channel in &mut self.color_filter {
            *channel = sanitize_clamped(*channel, 1.0, 0.0, 4.0);
        }
    }
}

/// Component defining a global or local post-processing volume with priority and blending.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostProcessVolumeComponent {
    /// Whether this volume currently contributes to final post-processing.
    pub enabled: bool,
    /// Global or local spatial bounds of the volume.
    pub shape: PostProcessVolumeShape,
    /// Priority used when sorting overlapping volumes (higher values override lower ones).
    pub priority: i32,
    /// World-space falloff distance outside local bounds over which the volume blends in.
    pub blend_distance: f32,
    /// Overall contribution multiplier in `[0.0, 1.0]`.
    pub weight: f32,
    /// Post-processing settings applied by this volume.
    pub settings: PostProcessSettings,
}

impl Default for PostProcessVolumeComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            shape: PostProcessVolumeShape::Global,
            priority: 0,
            blend_distance: 0.0,
            weight: 1.0,
            settings: PostProcessSettings::default(),
        }
    }
}

impl PostProcessVolumeComponent {
    /// Creates an enabled global post-process volume with the given priority and settings.
    #[must_use]
    pub fn new_global(priority: i32, settings: PostProcessSettings) -> Self {
        let mut volume = Self {
            enabled: true,
            shape: PostProcessVolumeShape::Global,
            priority,
            blend_distance: 0.0,
            weight: 1.0,
            settings,
        };
        volume.sanitize();
        volume
    }

    /// Creates an enabled local axis-aligned box post-process volume.
    #[must_use]
    pub fn new_box(
        half_extents: Vec3,
        blend_distance: f32,
        priority: i32,
        settings: PostProcessSettings,
    ) -> Self {
        let mut volume = Self {
            enabled: true,
            shape: PostProcessVolumeShape::Box { half_extents },
            priority,
            blend_distance,
            weight: 1.0,
            settings,
        };
        volume.sanitize();
        volume
    }

    /// Creates an enabled local spherical post-process volume.
    #[must_use]
    pub fn new_sphere(
        radius: f32,
        blend_distance: f32,
        priority: i32,
        settings: PostProcessSettings,
    ) -> Self {
        let mut volume = Self {
            enabled: true,
            shape: PostProcessVolumeShape::Sphere { radius },
            priority,
            blend_distance,
            weight: 1.0,
            settings,
        };
        volume.sanitize();
        volume
    }

    /// Returns `true` if this volume affects the entire scene.
    #[must_use]
    pub fn is_global(&self) -> bool {
        matches!(self.shape, PostProcessVolumeShape::Global)
    }

    /// Returns `true` if this volume is bounded to a local region.
    #[must_use]
    pub fn is_local(&self) -> bool {
        !self.is_global()
    }

    /// Switches this volume to global mode.
    pub fn set_global(&mut self) {
        self.shape = PostProcessVolumeShape::Global;
        self.blend_distance = 0.0;
    }

    /// Switches this volume to a local box shape with clamped non-negative dimensions.
    pub fn set_local_box(&mut self, half_extents: Vec3, blend_distance: f32) {
        self.shape = PostProcessVolumeShape::Box { half_extents };
        self.blend_distance = blend_distance;
        self.sanitize();
    }

    /// Switches this volume to a local sphere shape with clamped non-negative dimensions.
    pub fn set_local_sphere(&mut self, radius: f32, blend_distance: f32) {
        self.shape = PostProcessVolumeShape::Sphere { radius };
        self.blend_distance = blend_distance;
        self.sanitize();
    }

    /// Clamps volume bounds, blend distance, weight, and settings to valid finite values.
    pub fn sanitize(&mut self) {
        self.blend_distance = sanitize_min(self.blend_distance, 0.0, 0.0);
        self.weight = sanitize_clamped(self.weight, 1.0, 0.0, 1.0);
        match &mut self.shape {
            PostProcessVolumeShape::Global => {}
            PostProcessVolumeShape::Box { half_extents } => {
                half_extents.x = sanitize_min(half_extents.x, 0.0, 0.0);
                half_extents.y = sanitize_min(half_extents.y, 0.0, 0.0);
                half_extents.z = sanitize_min(half_extents.z, 0.0, 0.0);
            }
            PostProcessVolumeShape::Sphere { radius } => {
                *radius = sanitize_min(*radius, 0.0, 0.0);
            }
        }
        self.settings.sanitize();
    }

    /// Computes the signed distance from `sample_point` to the volume boundary.
    ///
    /// Negative values are inside the volume, `0.0` is on the surface, and
    /// positive values are outside. Global volumes always return `f32::NEG_INFINITY`.
    #[must_use]
    pub fn signed_distance(&self, volume_center: Vec3, sample_point: Vec3) -> f32 {
        match self.shape {
            PostProcessVolumeShape::Global => f32::NEG_INFINITY,
            PostProcessVolumeShape::Box { half_extents } => {
                let clamped_extents = half_extents.max(Vec3::ZERO);
                let q = (sample_point - volume_center).abs() - clamped_extents;
                let outside = q.max(Vec3::ZERO).length();
                let inside = q.x.max(q.y).max(q.z).min(0.0);
                outside + inside
            }
            PostProcessVolumeShape::Sphere { radius } => {
                (sample_point - volume_center).length() - radius.max(0.0)
            }
        }
    }

    /// Computes the effective blend weight in `[0.0, 1.0]` for `sample_point`.
    #[must_use]
    pub fn compute_blend_weight(&self, volume_center: Vec3, sample_point: Vec3) -> f32 {
        let base_weight = if self.weight.is_finite() {
            self.weight.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if !self.enabled || base_weight <= 0.0 {
            return 0.0;
        }
        if self.is_global() {
            return base_weight;
        }

        let distance = self.signed_distance(volume_center, sample_point);
        if !distance.is_finite() {
            return 0.0;
        }
        if distance <= 0.0 {
            return base_weight;
        }

        let blend_distance = sanitize_min(self.blend_distance, 0.0, 0.0);
        if blend_distance <= f32::EPSILON || distance >= blend_distance {
            return 0.0;
        }

        let falloff = (1.0 - distance / blend_distance).clamp(0.0, 1.0);
        falloff * base_weight
    }

    /// Blends this volume's settings over `base` according to its weight at `sample_point`.
    #[must_use]
    pub fn blend_into(
        &self,
        base: PostProcessSettings,
        volume_center: Vec3,
        sample_point: Vec3,
    ) -> PostProcessSettings {
        let w = self.compute_blend_weight(volume_center, sample_point);
        if w <= 0.0 {
            base
        } else {
            base.lerp(&self.settings, w)
        }
    }
}

/// Evaluates a stack of post-process volumes at `sample_point`.
///
/// Active volumes with non-zero blend weight are sorted stably by ascending
/// `priority` so higher-priority volumes blend on top of lower-priority ones.
#[must_use]
pub fn evaluate_post_process_stack(
    base: PostProcessSettings,
    volumes: &[(Vec3, &PostProcessVolumeComponent)],
    sample_point: Vec3,
) -> PostProcessSettings {
    let mut active: Vec<(i32, f32, &PostProcessSettings)> = volumes
        .iter()
        .filter_map(|(center, volume)| {
            let weight = volume.compute_blend_weight(*center, sample_point);
            if weight > 0.0 {
                Some((volume.priority, weight, &volume.settings))
            } else {
                None
            }
        })
        .collect();

    active.sort_by_key(|(priority, _, _)| *priority);

    active.into_iter().fold(base, |acc, (_, weight, settings)| {
        acc.lerp(settings, weight)
    })
}

fn sanitize_clamped(value: f32, fallback: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn sanitize_min(value: f32, fallback: f32, min: f32) -> f32 {
    if value.is_finite() {
        value.max(min)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn defaults_are_sane_and_global() {
        let vol = PostProcessVolumeComponent::default();
        assert!(vol.enabled);
        assert!(vol.is_global());
        assert!(!vol.is_local());
        assert_eq!(vol.priority, 0);
        assert!(approx_eq(vol.blend_distance, 0.0));
        assert!(approx_eq(vol.weight, 1.0));
        assert!(approx_eq(vol.settings.exposure, 0.0));
        assert!(approx_eq(vol.settings.exposure_multiplier(), 1.0));
        assert!(approx_eq(vol.settings.saturation, 1.0));
        assert!(approx_eq(vol.settings.contrast, 1.0));
        assert!(approx_eq(vol.settings.ao_blend, 1.0));
    }

    #[test]
    fn exposure_multiplier_matches_ev_stops() {
        let mut settings = PostProcessSettings {
            exposure: 1.0,
            ..Default::default()
        };
        assert!(approx_eq(settings.exposure_multiplier(), 2.0));
        settings.exposure = -1.0;
        assert!(approx_eq(settings.exposure_multiplier(), 0.5));
        settings.exposure = f32::NAN;
        assert!(approx_eq(settings.exposure_multiplier(), 1.0));
    }

    #[test]
    fn sanitize_clamps_invalid_and_non_finite_values() {
        let mut vol = PostProcessVolumeComponent {
            enabled: true,
            shape: PostProcessVolumeShape::Box {
                half_extents: Vec3::new(-2.0, f32::NAN, 3.0),
            },
            priority: 5,
            blend_distance: -4.0,
            weight: 1.5,
            settings: PostProcessSettings {
                exposure: 99.0,
                bloom_intensity: -1.0,
                bloom_threshold: f32::INFINITY,
                vignette_intensity: 2.0,
                vignette_smoothness: -0.5,
                saturation: -2.0,
                contrast: f32::NEG_INFINITY,
                ao_blend: 3.0,
                gamma: 0.0,
                hue_shift: f32::NAN,
                color_filter: [-1.0, f32::NAN, 9.0],
                lens_distortion: -7.0,
                focus_distance: f32::INFINITY,
                ..Default::default()
            },
        };
        vol.sanitize();
        assert_eq!(vol.settings.color_filter, [0.0, 1.0, 4.0]);
        assert_eq!([vol.settings.gamma, vol.settings.hue_shift], [0.2, 0.0]);
        assert_eq!(
            [vol.settings.lens_distortion, vol.settings.focus_distance],
            [-1.0, 10.0]
        );

        assert!(approx_eq(vol.blend_distance, 0.0));
        assert!(approx_eq(vol.weight, 1.0));
        assert_eq!(
            vol.shape,
            PostProcessVolumeShape::Box {
                half_extents: Vec3::new(0.0, 0.0, 3.0)
            }
        );
        assert!(approx_eq(vol.settings.exposure, 16.0));
        assert!(approx_eq(vol.settings.bloom_intensity, 0.0));
        assert!(approx_eq(vol.settings.bloom_threshold, 1.0));
        assert!(approx_eq(vol.settings.vignette_intensity, 1.0));
        assert!(approx_eq(vol.settings.vignette_smoothness, 0.0));
        assert!(approx_eq(vol.settings.saturation, 0.0));
        assert!(approx_eq(vol.settings.contrast, 1.0));
        assert!(approx_eq(vol.settings.ao_blend, 1.0));
    }

    #[test]
    fn switches_flip_at_half_weight_and_old_files_stay_neutral() {
        let other = PostProcessSettings {
            tone_curve: ToneCurve::AgX,
            auto_exposure: true,
            motion_blur: 1.0,
            ..Default::default()
        };
        let base = PostProcessSettings::default();
        let low = base.lerp(&other, 0.25);
        assert_eq!(
            (low.tone_curve, low.auto_exposure),
            (ToneCurve::Filmic, false)
        );
        assert!(approx_eq(low.motion_blur, 0.25));
        assert_eq!(base.lerp(&other, 1.0), other);
        let old: PostProcessSettings =
            serde_json::from_str(r#"{"exposure":0.0,"bloom_intensity":0.2}"#).unwrap();
        assert_eq!(old, base);
    }

    #[test]
    fn global_volume_weight_respects_enabled_and_weight() {
        let mut vol = PostProcessVolumeComponent::new_global(1, PostProcessSettings::default());
        assert!(approx_eq(
            vol.compute_blend_weight(Vec3::ZERO, Vec3::new(1000.0, 0.0, 0.0)),
            1.0
        ));

        vol.weight = 0.35;
        assert!(approx_eq(
            vol.compute_blend_weight(Vec3::ZERO, Vec3::new(-50.0, 20.0, 10.0)),
            0.35
        ));

        vol.enabled = false;
        assert!(approx_eq(
            vol.compute_blend_weight(Vec3::ZERO, Vec3::ZERO),
            0.0
        ));
    }

    #[test]
    fn box_volume_blend_distance_falloff() {
        let vol = PostProcessVolumeComponent::new_box(
            Vec3::splat(2.0),
            4.0,
            2,
            PostProcessSettings::default(),
        );
        let center = Vec3::new(10.0, 0.0, 0.0);

        // Inside box.
        assert!(vol.signed_distance(center, center) < 0.0);
        assert!(approx_eq(vol.compute_blend_weight(center, center), 1.0));

        // On surface.
        let on_surface = center + Vec3::new(2.0, 0.0, 0.0);
        assert!(approx_eq(vol.signed_distance(center, on_surface), 0.0));
        assert!(approx_eq(vol.compute_blend_weight(center, on_surface), 1.0));

        // Halfway through blend distance.
        let mid_blend = center + Vec3::new(4.0, 0.0, 0.0);
        assert!(approx_eq(vol.compute_blend_weight(center, mid_blend), 0.5));

        // At and beyond blend distance.
        let edge = center + Vec3::new(6.0, 0.0, 0.0);
        assert!(approx_eq(vol.compute_blend_weight(center, edge), 0.0));
        let outside = center + Vec3::new(12.0, 0.0, 0.0);
        assert!(approx_eq(vol.compute_blend_weight(center, outside), 0.0));
    }

    #[test]
    fn sphere_volume_zero_blend_distance_is_hard_cutoff() {
        let vol =
            PostProcessVolumeComponent::new_sphere(5.0, 0.0, 0, PostProcessSettings::default());

        assert!(approx_eq(
            vol.compute_blend_weight(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0)),
            1.0
        ));
        assert!(approx_eq(
            vol.compute_blend_weight(Vec3::ZERO, Vec3::new(5.01, 0.0, 0.0)),
            0.0
        ));
    }

    #[test]
    fn lerp_clamps_factor() {
        let a = PostProcessSettings {
            exposure: 0.0,
            bloom_intensity: 0.0,
            saturation: 0.0,
            contrast: 1.0,
            ao_blend: 0.0,
            ..Default::default()
        };
        let b = PostProcessSettings {
            exposure: 2.0,
            bloom_intensity: 1.0,
            saturation: 2.0,
            contrast: 1.5,
            ao_blend: 1.0,
            ..Default::default()
        };

        assert_eq!(a.lerp(&b, -1.0), a);
        assert_eq!(a.lerp(&b, 2.0), b);
        assert_eq!(a.lerp(&b, f32::NAN), a);

        let mid = a.lerp(&b, 0.5);
        assert!(approx_eq(mid.exposure, 1.0));
        assert!(approx_eq(mid.bloom_intensity, 0.5));
        assert!(approx_eq(mid.saturation, 1.0));
        assert!(approx_eq(mid.contrast, 1.25));
        assert!(approx_eq(mid.ao_blend, 0.5));
    }

    #[test]
    fn stack_evaluation_respects_priority_and_partial_blend() {
        let base = PostProcessSettings::default();
        let global = PostProcessVolumeComponent::new_global(
            0,
            PostProcessSettings {
                exposure: -1.0,
                saturation: 0.8,
                contrast: 1.1,
                vignette_intensity: 0.2,
                ao_blend: 0.6,
                ..Default::default()
            },
        );
        let local_high = PostProcessVolumeComponent::new_sphere(
            2.0,
            4.0,
            10,
            PostProcessSettings {
                exposure: 1.0,
                saturation: 1.2,
                contrast: 1.3,
                vignette_intensity: 0.6,
                ao_blend: 1.0,
                ..Default::default()
            },
        );
        let disabled = PostProcessVolumeComponent {
            enabled: false,
            ..PostProcessVolumeComponent::new_global(
                100,
                PostProcessSettings {
                    exposure: 5.0,
                    ..Default::default()
                },
            )
        };

        // Pass high-priority before global to confirm sorting overrides input order.
        let volumes = vec![
            (Vec3::ZERO, &local_high),
            (Vec3::ZERO, &global),
            (Vec3::ZERO, &disabled),
        ];

        // Inside local_high: full override.
        let inside = evaluate_post_process_stack(base, &volumes, Vec3::ZERO);
        assert!(approx_eq(inside.exposure, 1.0));
        assert!(approx_eq(inside.saturation, 1.2));
        assert!(approx_eq(inside.ao_blend, 1.0));

        // Halfway in local_high's blend shell (distance 2.0 outside radius 2.0 => x = 4.0).
        let blended = evaluate_post_process_stack(base, &volumes, Vec3::new(4.0, 0.0, 0.0));
        assert!(approx_eq(blended.exposure, 0.0));
        assert!(approx_eq(blended.saturation, 1.0));
        assert!(approx_eq(blended.contrast, 1.2));
        assert!(approx_eq(blended.vignette_intensity, 0.4));
        assert!(approx_eq(blended.ao_blend, 0.8));

        // Outside local_high: global only.
        let outside = evaluate_post_process_stack(base, &volumes, Vec3::new(100.0, 0.0, 0.0));
        assert!(approx_eq(outside.exposure, -1.0));
        assert!(approx_eq(outside.saturation, 0.8));
    }

    #[test]
    fn switching_between_global_and_local_shapes() {
        let mut vol = PostProcessVolumeComponent::default();
        vol.set_local_box(Vec3::new(1.0, 2.0, 3.0), 2.5);
        assert!(vol.is_local());
        assert!(approx_eq(vol.blend_distance, 2.5));

        vol.set_local_sphere(4.0, 1.0);
        assert!(vol.is_local());
        assert_eq!(vol.shape, PostProcessVolumeShape::Sphere { radius: 4.0 });

        vol.set_global();
        assert!(vol.is_global());
        assert!(approx_eq(vol.blend_distance, 0.0));
    }

    #[test]
    fn serde_round_trip_and_partial_json_defaults() {
        let vol = PostProcessVolumeComponent::new_box(
            Vec3::new(3.0, 4.0, 5.0),
            1.5,
            7,
            PostProcessSettings {
                exposure: 0.5,
                bloom_intensity: 0.8,
                bloom_threshold: 1.2,
                vignette_intensity: 0.35,
                vignette_smoothness: 0.7,
                saturation: 1.15,
                contrast: 1.05,
                ao_blend: 0.9,
                ..Default::default()
            },
        );
        let json = serde_json::to_string(&vol).expect("serialize PostProcessVolumeComponent");
        let decoded: PostProcessVolumeComponent =
            serde_json::from_str(&json).expect("deserialize PostProcessVolumeComponent");
        assert_eq!(vol, decoded);

        let partial: PostProcessVolumeComponent =
            serde_json::from_str(r#"{"priority": 3}"#).expect("deserialize partial JSON");
        assert_eq!(partial.priority, 3);
        assert!(partial.enabled);
        assert!(partial.is_global());
        assert_eq!(partial.settings, PostProcessSettings::default());
    }
}
