use glam::Vec3;

const DISTANCE_EPSILON: f32 = 1.0e-5;
const NORMAL_EPSILON_SQ: f32 = 1.0e-12;

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn sanitize_vec3(value: Vec3) -> Vec3 {
    Vec3::new(
        if value.x.is_finite() { value.x } else { 0.0 },
        if value.y.is_finite() { value.y } else { 0.0 },
        if value.z.is_finite() { value.z } else { 0.0 },
    )
}

fn sanitize_color(value: Vec3) -> Vec3 {
    sanitize_vec3(value).max(Vec3::ZERO)
}

fn normalize_or_up(dir: Vec3) -> Vec3 {
    let len_sq = dir.length_squared();
    if len_sq > NORMAL_EPSILON_SQ && len_sq.is_finite() {
        dir / len_sq.sqrt()
    } else {
        Vec3::Y
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() <= DISTANCE_EPSILON {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Six-sided ambient irradiance cube probe (`+X, -X, +Y, -Y, +Z, -Z`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightProbe {
    pub position: Vec3,
    pub radius: f32,
    /// Directional irradiance faces ordered `[+X, -X, +Y, -Y, +Z, -Z]`.
    pub irradiance: [Vec3; 6],
    pub intensity: f32,
}

impl LightProbe {
    pub fn new(position: Vec3, radius: f32, irradiance: [Vec3; 6]) -> Self {
        Self {
            position: sanitize_vec3(position),
            radius: sanitize_non_negative(radius),
            irradiance: irradiance.map(sanitize_color),
            intensity: 1.0,
        }
    }

    pub fn uniform(position: Vec3, radius: f32, color: Vec3) -> Self {
        let c = sanitize_color(color);
        Self::new(position, radius, [c; 6])
    }

    pub fn with_intensity(mut self, intensity: f32) -> Self {
        self.intensity = sanitize_non_negative(intensity);
        self
    }

    /// Samples directional diffuse irradiance using the ambient-cube basis.
    pub fn sample_irradiance(&self, normal: Vec3) -> Vec3 {
        let n = normalize_or_up(normal);
        let n_sq = n * n;

        let x_face = if n.x >= 0.0 {
            self.irradiance[0]
        } else {
            self.irradiance[1]
        };
        let y_face = if n.y >= 0.0 {
            self.irradiance[2]
        } else {
            self.irradiance[3]
        };
        let z_face = if n.z >= 0.0 {
            self.irradiance[4]
        } else {
            self.irradiance[5]
        };

        (x_face * n_sq.x + y_face * n_sq.y + z_face * n_sq.z) * self.intensity
    }

    /// Returns the unweighted mean irradiance across all six faces.
    pub fn average_irradiance(&self) -> Vec3 {
        let sum = self
            .irradiance
            .iter()
            .copied()
            .fold(Vec3::ZERO, |acc, c| acc + c);
        (sum / 6.0) * self.intensity
    }

    pub fn distance_to(&self, point: Vec3) -> f32 {
        self.position.distance(point)
    }

    pub fn contains(&self, point: Vec3) -> bool {
        self.distance_to(point) <= self.radius
    }
}

/// Local specular reflection probe with optional box parallax correction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReflectionProbe {
    pub position: Vec3,
    pub radius: f32,
    pub box_min: Option<Vec3>,
    pub box_max: Option<Vec3>,
    pub blend_distance: f32,
    pub intensity: f32,
    pub mip_count: u32,
    pub tint: Vec3,
}

impl ReflectionProbe {
    pub fn new(position: Vec3, radius: f32) -> Self {
        Self {
            position: sanitize_vec3(position),
            radius: sanitize_non_negative(radius),
            box_min: None,
            box_max: None,
            blend_distance: 0.0,
            intensity: 1.0,
            mip_count: 1,
            tint: Vec3::ONE,
        }
    }

    pub fn with_box_bounds(mut self, min: Vec3, max: Vec3) -> Self {
        let a = sanitize_vec3(min);
        let b = sanitize_vec3(max);
        self.box_min = Some(a.min(b));
        self.box_max = Some(a.max(b));
        self
    }

    pub fn with_blend_distance(mut self, blend_distance: f32) -> Self {
        self.blend_distance = sanitize_non_negative(blend_distance);
        self
    }

    pub fn with_intensity(mut self, intensity: f32) -> Self {
        self.intensity = sanitize_non_negative(intensity);
        self
    }

    pub fn with_mip_count(mut self, mip_count: u32) -> Self {
        self.mip_count = mip_count.max(1);
        self
    }

    pub fn with_tint(mut self, tint: Vec3) -> Self {
        self.tint = sanitize_color(tint);
        self
    }

    pub fn distance_to(&self, point: Vec3) -> f32 {
        self.position.distance(point)
    }

    pub fn contains(&self, point: Vec3) -> bool {
        self.distance_to(point) <= self.radius
    }

    /// Returns smooth influence weight in `[0.0, 1.0]` at `point`.
    pub fn weight_at(&self, point: Vec3) -> f32 {
        if self.radius <= DISTANCE_EPSILON {
            return if self.distance_to(point) <= DISTANCE_EPSILON {
                1.0
            } else {
                0.0
            };
        }

        let dist = self.distance_to(point);
        if dist >= self.radius {
            return 0.0;
        }

        let inner = (self.radius - self.blend_distance).max(0.0);
        if dist <= inner || self.blend_distance <= DISTANCE_EPSILON {
            1.0
        } else {
            1.0 - smoothstep(inner, self.radius, dist)
        }
    }

    /// Applies box parallax correction to a world-space reflection direction when
    /// `box_min` and `box_max` are configured.
    pub fn parallax_correct_direction(&self, world_pos: Vec3, reflect_dir: Vec3) -> Vec3 {
        let dir = normalize_or_up(reflect_dir);
        let (Some(box_min), Some(box_max)) = (self.box_min, self.box_max) else {
            return dir;
        };

        let inv_dir = Vec3::new(
            if dir.x.abs() > DISTANCE_EPSILON {
                1.0 / dir.x
            } else {
                f32::INFINITY
            },
            if dir.y.abs() > DISTANCE_EPSILON {
                1.0 / dir.y
            } else {
                f32::INFINITY
            },
            if dir.z.abs() > DISTANCE_EPSILON {
                1.0 / dir.z
            } else {
                f32::INFINITY
            },
        );

        let first_plane = (box_max - world_pos) * inv_dir;
        let second_plane = (box_min - world_pos) * inv_dir;
        let furthest = first_plane.max(second_plane);
        let distance = furthest.x.min(furthest.y).min(furthest.z);

        if !distance.is_finite() || distance <= 0.0 {
            return dir;
        }

        let hit_pos = world_pos + dir * distance;
        normalize_or_up(hit_pos - self.position)
    }
}

/// Spatial collection of light and reflection probes supporting nearest-probe
/// queries and inverse-distance weighted irradiance blending.
#[derive(Debug, Clone, Default)]
pub struct ProbeVolume {
    light_probes: Vec<LightProbe>,
    reflection_probes: Vec<ReflectionProbe>,
}

impl ProbeVolume {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_probes(
        light_probes: Vec<LightProbe>,
        reflection_probes: Vec<ReflectionProbe>,
    ) -> Self {
        Self {
            light_probes,
            reflection_probes,
        }
    }

    pub fn add_light_probe(&mut self, probe: LightProbe) -> usize {
        let idx = self.light_probes.len();
        self.light_probes.push(probe);
        idx
    }

    pub fn add_reflection_probe(&mut self, probe: ReflectionProbe) -> usize {
        let idx = self.reflection_probes.len();
        self.reflection_probes.push(probe);
        idx
    }

    pub fn light_probes(&self) -> &[LightProbe] {
        &self.light_probes
    }

    pub fn reflection_probes(&self) -> &[ReflectionProbe] {
        &self.reflection_probes
    }

    pub fn is_empty(&self) -> bool {
        self.light_probes.is_empty() && self.reflection_probes.is_empty()
    }

    pub fn clear(&mut self) {
        self.light_probes.clear();
        self.reflection_probes.clear();
    }

    /// Finds up to `max_count` nearest light probes, returning `(index, distance)`
    /// sorted by ascending distance (tie-broken by probe index).
    pub fn find_nearest_light_probes(&self, position: Vec3, max_count: usize) -> Vec<(usize, f32)> {
        if max_count == 0 || self.light_probes.is_empty() {
            return Vec::new();
        }
        let mut results: Vec<(usize, f32)> = self
            .light_probes
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.distance_to(position)))
            .filter(|(_, d)| d.is_finite())
            .collect();
        sort_and_truncate(&mut results, max_count);
        results
    }

    /// Finds up to `max_count` nearest reflection probes, returning `(index, distance)`
    /// sorted by ascending distance (tie-broken by probe index).
    pub fn find_nearest_reflection_probes(
        &self,
        position: Vec3,
        max_count: usize,
    ) -> Vec<(usize, f32)> {
        if max_count == 0 || self.reflection_probes.is_empty() {
            return Vec::new();
        }
        let mut results: Vec<(usize, f32)> = self
            .reflection_probes
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.distance_to(position)))
            .filter(|(_, d)| d.is_finite())
            .collect();
        sort_and_truncate(&mut results, max_count);
        results
    }

    pub fn find_nearest_light_probe(&self, position: Vec3) -> Option<(usize, &LightProbe, f32)> {
        let (idx, dist) = self
            .find_nearest_light_probes(position, 1)
            .into_iter()
            .next()?;
        Some((idx, &self.light_probes[idx], dist))
    }

    pub fn find_nearest_reflection_probe(
        &self,
        position: Vec3,
    ) -> Option<(usize, &ReflectionProbe, f32)> {
        let (idx, dist) = self
            .find_nearest_reflection_probes(position, 1)
            .into_iter()
            .next()?;
        Some((idx, &self.reflection_probes[idx], dist))
    }

    /// Blends directional irradiance from up to `max_probes` nearest light probes
    /// using inverse-distance squared weighting (`1 / d^2`).
    ///
    /// If a probe coincides with `position` (distance <= epsilon), its irradiance
    /// is returned directly without blending.
    pub fn blend_irradiance(&self, position: Vec3, normal: Vec3, max_probes: usize) -> Vec3 {
        self.blend_irradiance_with_power(position, normal, max_probes, 2.0)
    }

    /// Blends directional irradiance from up to `max_probes` nearest light probes
    /// using inverse-distance weighting (`1 / d^power`).
    pub fn blend_irradiance_with_power(
        &self,
        position: Vec3,
        normal: Vec3,
        max_probes: usize,
        power: f32,
    ) -> Vec3 {
        let nearest = self.find_nearest_light_probes(position, max_probes);
        if nearest.is_empty() {
            return Vec3::ZERO;
        }

        let p = if power.is_finite() && power > 0.0 {
            power
        } else {
            2.0
        };

        let mut total_weight = 0.0f32;
        let mut blended = Vec3::ZERO;

        for (idx, dist) in nearest {
            let sample = self.light_probes[idx].sample_irradiance(normal);
            if dist <= DISTANCE_EPSILON {
                return sample;
            }
            let weight = dist.powf(-p);
            if weight.is_finite() && weight > 0.0 {
                blended += sample * weight;
                total_weight += weight;
            }
        }

        if total_weight > 0.0 {
            blended / total_weight
        } else {
            Vec3::ZERO
        }
    }

    /// Computes normalized blend weights for up to `max_probes` nearest reflection probes.
    ///
    /// Probes whose influence `weight_at(position)` is positive are used first; if none
    /// contain `position`, falls back to inverse-distance squared weighting over the
    /// nearest probes.
    pub fn blend_reflection_weights(&self, position: Vec3, max_probes: usize) -> Vec<(usize, f32)> {
        let nearest = self.find_nearest_reflection_probes(position, max_probes);
        if nearest.is_empty() {
            return Vec::new();
        }

        let mut weighted: Vec<(usize, f32)> = nearest
            .iter()
            .filter_map(|&(idx, _)| {
                let w = self.reflection_probes[idx].weight_at(position);
                (w > 0.0).then_some((idx, w))
            })
            .collect();

        if weighted.is_empty() {
            for (idx, dist) in nearest {
                if dist <= DISTANCE_EPSILON {
                    return vec![(idx, 1.0)];
                }
                let w = 1.0 / (dist * dist);
                if w.is_finite() && w > 0.0 {
                    weighted.push((idx, w));
                }
            }
        }

        let sum: f32 = weighted.iter().map(|(_, w)| *w).sum();
        if sum <= 0.0 {
            return Vec::new();
        }

        for (_, w) in &mut weighted {
            *w /= sum;
        }
        weighted
    }
}

fn sort_and_truncate(results: &mut Vec<(usize, f32)>, max_count: usize) {
    results.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    results.truncate(max_count);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: Vec3, b: Vec3, eps: f32) -> bool {
        (a - b).abs().max_element() <= eps
    }

    #[test]
    fn light_probe_samples_directional_faces() {
        let probe = LightProbe::new(
            Vec3::ZERO,
            10.0,
            [
                Vec3::new(1.0, 0.0, 0.0), // +X
                Vec3::new(0.2, 0.0, 0.0), // -X
                Vec3::new(0.0, 1.0, 0.0), // +Y
                Vec3::new(0.0, 0.3, 0.0), // -Y
                Vec3::new(0.0, 0.0, 1.0), // +Z
                Vec3::new(0.0, 0.0, 0.4), // -Z
            ],
        );

        assert!(approx_eq(
            probe.sample_irradiance(Vec3::X),
            Vec3::new(1.0, 0.0, 0.0),
            1e-5
        ));
        assert!(approx_eq(
            probe.sample_irradiance(Vec3::NEG_X),
            Vec3::new(0.2, 0.0, 0.0),
            1e-5
        ));
        assert!(approx_eq(
            probe.sample_irradiance(Vec3::Y),
            Vec3::new(0.0, 1.0, 0.0),
            1e-5
        ));
        assert!(approx_eq(
            probe.sample_irradiance(Vec3::NEG_Z),
            Vec3::new(0.0, 0.0, 0.4),
            1e-5
        ));

        let diag = probe.sample_irradiance(Vec3::new(1.0, 1.0, 0.0));
        assert!(approx_eq(diag, Vec3::new(0.5, 0.5, 0.0), 1e-5));
    }

    #[test]
    fn light_probe_respects_intensity_and_sanitization() {
        let probe = LightProbe::uniform(Vec3::ZERO, -5.0, Vec3::new(-1.0, 0.5, f32::NAN))
            .with_intensity(2.0);
        assert_eq!(probe.radius, 0.0);
        assert!(approx_eq(
            probe.sample_irradiance(Vec3::Y),
            Vec3::new(0.0, 1.0, 0.0),
            1e-5
        ));
        assert!(approx_eq(
            probe.average_irradiance(),
            Vec3::new(0.0, 1.0, 0.0),
            1e-5
        ));
    }

    #[test]
    fn reflection_probe_weight_and_parallax_correction() {
        let probe = ReflectionProbe::new(Vec3::ZERO, 10.0)
            .with_blend_distance(4.0)
            .with_box_bounds(Vec3::splat(-5.0), Vec3::splat(5.0))
            .with_mip_count(6);

        assert_eq!(probe.weight_at(Vec3::ZERO), 1.0);
        assert_eq!(probe.weight_at(Vec3::new(6.0, 0.0, 0.0)), 1.0);
        let mid = probe.weight_at(Vec3::new(8.0, 0.0, 0.0));
        assert!((mid - 0.5).abs() < 1e-5, "expected ~0.5, got {mid}");
        assert_eq!(probe.weight_at(Vec3::new(10.0, 0.0, 0.0)), 0.0);
        assert_eq!(probe.weight_at(Vec3::new(12.0, 0.0, 0.0)), 0.0);

        // From (0, -2, 0) reflecting straight up hits box ceiling (0, 5, 0),
        // which relative to probe center (0, 0, 0) is still +Y.
        let up = probe.parallax_correct_direction(Vec3::new(0.0, -2.0, 0.0), Vec3::Y);
        assert!(approx_eq(up, Vec3::Y, 1e-5));

        // Offset world position shifts corrected direction toward the box hit point.
        let offset = probe.parallax_correct_direction(Vec3::new(2.0, 0.0, 0.0), Vec3::Y);
        let expected = Vec3::new(2.0, 5.0, 0.0).normalize();
        assert!(approx_eq(offset, expected, 1e-5));
    }

    #[test]
    fn probe_volume_finds_nearest_sorted() {
        let mut volume = ProbeVolume::new();
        let a = volume.add_light_probe(LightProbe::uniform(
            Vec3::new(10.0, 0.0, 0.0),
            20.0,
            Vec3::X,
        ));
        let b =
            volume.add_light_probe(LightProbe::uniform(Vec3::new(2.0, 0.0, 0.0), 20.0, Vec3::Y));
        let c =
            volume.add_light_probe(LightProbe::uniform(Vec3::new(5.0, 0.0, 0.0), 20.0, Vec3::Z));

        let nearest = volume.find_nearest_light_probes(Vec3::ZERO, 2);
        assert_eq!(nearest.len(), 2);
        assert_eq!(nearest[0].0, b);
        assert!((nearest[0].1 - 2.0).abs() < 1e-5);
        assert_eq!(nearest[1].0, c);
        assert!((nearest[1].1 - 5.0).abs() < 1e-5);
        assert_ne!(nearest[0].0, a);

        let (closest_idx, _, closest_dist) = volume.find_nearest_light_probe(Vec3::ZERO).unwrap();
        assert_eq!(closest_idx, b);
        assert!((closest_dist - 2.0).abs() < 1e-5);
    }

    #[test]
    fn probe_volume_blends_irradiance_inverse_distance_squared() {
        let mut volume = ProbeVolume::new();
        volume.add_light_probe(LightProbe::uniform(Vec3::new(0.0, 0.0, 0.0), 10.0, Vec3::X));
        volume.add_light_probe(LightProbe::uniform(Vec3::new(3.0, 0.0, 0.0), 10.0, Vec3::Y));

        // Exact probe center returns exact irradiance.
        let at_first = volume.blend_irradiance(Vec3::ZERO, Vec3::Y, 2);
        assert!(approx_eq(at_first, Vec3::X, 1e-5));

        // At x = 1: d0 = 1 (w0 = 1.0), d1 = 2 (w1 = 0.25) -> 0.8 * red + 0.2 * green.
        let blended = volume.blend_irradiance(Vec3::new(1.0, 0.0, 0.0), Vec3::Y, 2);
        assert!(approx_eq(blended, Vec3::new(0.8, 0.2, 0.0), 1e-5));

        // Midpoint is 50/50.
        let mid = volume.blend_irradiance(Vec3::new(1.5, 0.0, 0.0), Vec3::Y, 2);
        assert!(approx_eq(mid, Vec3::new(0.5, 0.5, 0.0), 1e-5));

        // Power 1.0: d0 = 1 (w0 = 1.0), d1 = 2 (w1 = 0.5) -> 2/3 red + 1/3 green.
        let linear = volume.blend_irradiance_with_power(Vec3::new(1.0, 0.0, 0.0), Vec3::Y, 2, 1.0);
        assert!(approx_eq(
            linear,
            Vec3::new(2.0 / 3.0, 1.0 / 3.0, 0.0),
            1e-5
        ));
    }

    #[test]
    fn probe_volume_reflection_weights_normalize_and_fallback() {
        let mut volume = ProbeVolume::new();
        let p0 = volume.add_reflection_probe(ReflectionProbe::new(Vec3::ZERO, 5.0));
        let p1 = volume.add_reflection_probe(ReflectionProbe::new(Vec3::new(4.0, 0.0, 0.0), 5.0));

        // Inside both probes with zero blend distance -> equal weights.
        let inside = volume.blend_reflection_weights(Vec3::new(2.0, 0.0, 0.0), 2);
        assert_eq!(inside.len(), 2);
        let sum: f32 = inside.iter().map(|(_, w)| *w).sum();
        assert!((sum - 1.0).abs() < 1e-5);
        assert!((inside[0].1 - 0.5).abs() < 1e-5);
        assert!((inside[1].1 - 0.5).abs() < 1e-5);

        // Outside all probe radii -> fallback to inverse-distance squared.
        let outside = volume.blend_reflection_weights(Vec3::new(10.0, 0.0, 0.0), 2);
        assert_eq!(outside.len(), 2);
        assert_eq!(outside[0].0, p1);
        assert_eq!(outside[1].0, p0);
        assert!(outside[0].1 > outside[1].1);
        let outside_sum: f32 = outside.iter().map(|(_, w)| *w).sum();
        assert!((outside_sum - 1.0).abs() < 1e-5);
    }

    #[test]
    fn probe_volume_empty_returns_defaults() {
        let volume = ProbeVolume::new();
        assert!(volume.is_empty());
        assert!(volume.find_nearest_light_probe(Vec3::ZERO).is_none());
        assert!(volume.find_nearest_reflection_probe(Vec3::ZERO).is_none());
        assert_eq!(volume.blend_irradiance(Vec3::ZERO, Vec3::Y, 4), Vec3::ZERO);
        assert!(volume.blend_reflection_weights(Vec3::ZERO, 4).is_empty());
    }
}
