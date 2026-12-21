use std::collections::HashMap;

use cairn_scene::Scene;
use glam::Vec3;

const QUANT_SCALE: f32 = 1024.0;

fn quantize_f32(v: f32) -> i32 {
    if !v.is_finite() {
        return 0;
    }
    (v.clamp(-1024.0, 1024.0) * QUANT_SCALE).round() as i32
}

fn quantize_vec3(v: Vec3) -> [i32; 3] {
    [quantize_f32(v.x), quantize_f32(v.y), quantize_f32(v.z)]
}

fn quantize_rgb(rgb: [f32; 3]) -> [i32; 3] {
    [
        quantize_f32(rgb[0]),
        quantize_f32(rgb[1]),
        quantize_f32(rgb[2]),
    ]
}

fn normalize_sun_direction(dir: Vec3) -> Vec3 {
    if dir.length_squared() > 1.0e-12 && dir.is_finite() {
        dir.normalize()
    } else {
        Vec3::new(0.0, -1.0, 0.0)
    }
}

/// Quantized cache key for [`EnvironmentMap`] derived from scene lighting parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EnvironmentKey {
    pub sky_color: [i32; 3],
    pub sun_color: [i32; 3],
    pub sun_direction: [i32; 3],
    pub ambient_color: [i32; 3],
}

impl EnvironmentKey {
    pub fn from_scene(scene: &Scene) -> Self {
        Self::from_params(
            scene.sky_color,
            scene.sun_color,
            scene.sun_direction,
            scene.ambient_color,
        )
    }

    pub fn from_params(
        sky_color: [f32; 3],
        sun_color: [f32; 3],
        sun_direction: Vec3,
        ambient_color: [f32; 3],
    ) -> Self {
        let dir = normalize_sun_direction(sun_direction);
        Self {
            sky_color: quantize_rgb(sky_color),
            sun_color: quantize_rgb(sun_color),
            sun_direction: quantize_vec3(dir),
            ambient_color: quantize_rgb(ambient_color),
        }
    }
}

/// Precomputed hemisphere ambient irradiance and directional sun-bounce approximation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvironmentMap {
    pub sky_color: Vec3,
    pub ground_color: Vec3,
    pub sun_color: Vec3,
    /// Normalized direction the sun rays travel (matches `Scene::sun_direction`).
    pub sun_direction: Vec3,
    pub ambient_color: Vec3,
    pub sun_bounce_color: Vec3,
}

impl EnvironmentMap {
    pub fn from_scene(scene: &Scene) -> Self {
        Self::from_params(
            scene.sky_color,
            scene.sun_color,
            scene.sun_direction,
            scene.ambient_color,
        )
    }

    pub fn from_params(
        sky_color: [f32; 3],
        sun_color: [f32; 3],
        sun_direction: Vec3,
        ambient_color: [f32; 3],
    ) -> Self {
        let sky = Vec3::from_array(sky_color).max(Vec3::ZERO);
        let sun = Vec3::from_array(sun_color).max(Vec3::ZERO);
        let ambient = Vec3::from_array(ambient_color).max(Vec3::ZERO);
        let sun_dir = normalize_sun_direction(sun_direction);

        // Elevation is 1.0 when sun is directly overhead (ray travels straight down -Y).
        let sun_elevation = (-sun_dir.y).clamp(0.0, 1.0);
        let ground_tint = Vec3::new(0.45, 0.40, 0.36);
        let ground_color = (sky * 0.35 + ambient * 0.65) * ground_tint
            + sun * (0.04 * sun_elevation) * Vec3::new(0.95, 0.88, 0.78);
        let sun_bounce_color = sun * (0.25 * sun_elevation);

        Self {
            sky_color: sky,
            ground_color: ground_color.max(Vec3::ZERO),
            sun_color: sun,
            sun_direction: sun_dir,
            ambient_color: ambient,
            sun_bounce_color: sun_bounce_color.max(Vec3::ZERO),
        }
    }

    /// Samples directional diffuse ambient irradiance for a surface normal.
    pub fn sample_irradiance(&self, normal: Vec3) -> [f32; 3] {
        let n = if normal.length_squared() > 1.0e-12 && normal.is_finite() {
            normal.normalize()
        } else {
            Vec3::Y
        };

        let up_factor = (n.y * 0.5 + 0.5).clamp(0.0, 1.0);
        let hemisphere = self.ground_color.lerp(self.sky_color, up_factor);

        let to_sun = -self.sun_direction;
        let sun_wrap = (n.dot(to_sun) * 0.5 + 0.5).clamp(0.0, 1.0);
        let sun_bounce = self.sun_bounce_color * (sun_wrap * sun_wrap * 0.5);

        let total = (hemisphere + self.ambient_color * 0.25 + sun_bounce).max(Vec3::ZERO);
        total.to_array()
    }

    pub fn sky_zenith_color(&self) -> [f32; 3] {
        self.sky_color.to_array()
    }

    pub fn ground_nadir_color(&self) -> [f32; 3] {
        self.ground_color.to_array()
    }
}

/// Caches [`EnvironmentMap`] instances keyed by quantized lighting parameters.
#[derive(Debug, Default)]
pub struct EnvironmentCache {
    entries: HashMap<EnvironmentKey, EnvironmentMap>,
    hits: u64,
    misses: u64,
}

impl EnvironmentCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_or_build(&mut self, scene: &Scene) -> &EnvironmentMap {
        let key = EnvironmentKey::from_scene(scene);
        if self.entries.contains_key(&key) {
            self.hits += 1;
            return self.entries.get(&key).expect("key verified present");
        }
        self.misses += 1;
        let map = EnvironmentMap::from_scene(scene);
        self.entries.entry(key).or_insert(map)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn hits(&self) -> u64 {
        self.hits
    }

    pub fn misses(&self) -> u64 {
        self.misses
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.hits = 0;
        self.misses = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luma(rgb: [f32; 3]) -> f32 {
        0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
    }

    #[test]
    fn hemisphere_irradiance_is_brighter_upward_and_toward_sun() {
        let mut scene = Scene::default_demo();
        scene.sky_color = [0.25, 0.40, 0.70];
        scene.sun_color = [1.0, 0.90, 0.75];
        scene.sun_direction = Vec3::new(-1.0, -1.0, 0.0).normalize();

        let env = EnvironmentMap::from_scene(&scene);
        let up = env.sample_irradiance(Vec3::Y);
        let down = env.sample_irradiance(Vec3::NEG_Y);
        let toward_sun = env.sample_irradiance(Vec3::new(1.0, 0.0, 0.0));
        let away_from_sun = env.sample_irradiance(Vec3::new(-1.0, 0.0, 0.0));

        assert!(luma(up) > luma(down));
        assert!(luma(toward_sun) > luma(away_from_sun));
        assert!(up[2] > down[2], "sky zenith should carry stronger blue");
    }

    #[test]
    fn cache_reuses_quantized_keys_and_rebuilds_on_change() {
        let mut cache = EnvironmentCache::new();
        assert!(cache.is_empty());

        let scene = Scene::default_demo();
        let first = *cache.get_or_build(&scene);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.misses(), 1);
        assert_eq!(cache.hits(), 0);

        // Sub-quantization tweak hits the existing entry.
        let mut tiny_delta = scene.clone();
        tiny_delta.sky_color[0] += 1.0e-5;
        let second = *cache.get_or_build(&tiny_delta);
        assert_eq!(first, second);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.misses(), 1);

        // Meaningful lighting change creates a new entry.
        let mut different = scene;
        different.sky_color = [0.8, 0.4, 0.2];
        let third = *cache.get_or_build(&different);
        assert_ne!(first, third);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.misses(), 2);

        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.hits(), 0);
        assert_eq!(cache.misses(), 0);
    }

    #[test]
    fn zero_sun_direction_and_normal_fall_back_safely() {
        let env =
            EnvironmentMap::from_params([0.2, 0.3, 0.4], [1.0, 1.0, 1.0], Vec3::ZERO, [0.1; 3]);
        assert!(env.sun_direction.is_normalized());
        let sample = env.sample_irradiance(Vec3::ZERO);
        for c in sample {
            assert!(c.is_finite() && c >= 0.0);
        }
    }
}
