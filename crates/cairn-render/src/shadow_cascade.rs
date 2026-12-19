//! Cascaded Shadow Maps (CSM) using Parallel-Split Shadow Maps (PSSM) frustum partitioning.

use glam::{Mat4, Vec3, Vec4};

/// A single directional shadow cascade slice and its fitted orthographic projection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowCascade {
    /// Zero-based cascade index (0 is closest to the camera).
    pub index: usize,
    /// Near plane distance of this cascade slice in view space.
    pub near_plane: f32,
    /// Far plane distance of this cascade slice in view space.
    pub far_plane: f32,
    /// Light-space view-projection matrix covering this cascade slice.
    pub light_view_proj: Mat4,
    /// World-space width/height covered by a single shadow map texel.
    pub texel_size_world: f32,
}

impl ShadowCascade {
    /// Creates a cascade descriptor from explicit bounds and projection matrix.
    pub fn new(
        index: usize,
        near_plane: f32,
        far_plane: f32,
        light_view_proj: Mat4,
        texel_size_world: f32,
    ) -> Self {
        Self {
            index,
            near_plane,
            far_plane,
            light_view_proj,
            texel_size_world,
        }
    }

    /// Returns the depth span (`far_plane - near_plane`) covered by this cascade.
    pub fn depth_span(&self) -> f32 {
        (self.far_plane - self.near_plane).max(0.0)
    }

    /// Returns `true` if `view_depth` falls within `[near_plane, far_plane]`.
    pub fn contains_depth(&self, view_depth: f32) -> bool {
        view_depth >= self.near_plane && view_depth <= self.far_plane
    }
}

/// Computes monotonically increasing CSM far split distances using the PSSM blend formula.
///
/// For each split index `i` in `1..=cascade_count`, with `p = i / cascade_count`:
/// - `uniform = near + (far - near) * p`
/// - `logarithmic = near * (far / near).powf(p)`
/// - `split = lambda * logarithmic + (1.0 - lambda) * uniform`
///
/// `lambda` is clamped to `[0.0, 1.0]` (`0.0` = pure uniform, `1.0` = pure logarithmic).
/// The returned vector has length `cascade_count`, where each element is the far distance
/// of that cascade, with the last element equal to `far`.
///
/// Returns an empty vector if `cascade_count == 0`, either plane is non-finite, `near <= 0.0`,
/// or `far <= near`.
pub fn compute_csm_splits(cascade_count: usize, near: f32, far: f32, lambda: f32) -> Vec<f32> {
    if cascade_count == 0 || !near.is_finite() || !far.is_finite() || near <= 0.0 || far <= near {
        return Vec::new();
    }

    let lambda = lambda.clamp(0.0, 1.0);
    let ratio = far / near;
    let range = far - near;
    let count = cascade_count as f32;

    let mut splits = Vec::with_capacity(cascade_count);
    let mut prev = near;

    for i in 1..=cascade_count {
        let p = i as f32 / count;
        let uniform = near + range * p;
        let logarithmic = near * ratio.powf(p);
        let mut split = lambda * logarithmic + (1.0 - lambda) * uniform;

        if i == cascade_count {
            split = far;
        } else if split <= prev {
            // Preserve strict monotonicity under extreme near/far ratios or f32 rounding.
            let remaining = (cascade_count - i + 1) as f32;
            split = prev + (far - prev) / remaining;
        }

        splits.push(split);
        prev = split;
    }

    splits
}

/// Computes the 8 world-space frustum corners for a view-projection matrix.
pub fn frustum_corners_world(inv_view_proj: Mat4) -> [Vec3; 8] {
    let ndc_corners = [
        // Near plane (z = 0 in wgpu/D3D clip space)
        Vec3::new(-1.0, -1.0, 0.0),
        Vec3::new(1.0, -1.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(-1.0, 1.0, 0.0),
        // Far plane (z = 1)
        Vec3::new(-1.0, -1.0, 1.0),
        Vec3::new(1.0, -1.0, 1.0),
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(-1.0, 1.0, 1.0),
    ];

    let mut world = [Vec3::ZERO; 8];
    for (i, ndc) in ndc_corners.iter().enumerate() {
        let pt: Vec4 = inv_view_proj * Vec4::new(ndc.x, ndc.y, ndc.z, 1.0);
        world[i] = pt.truncate() / pt.w;
    }
    world
}

/// Builds a texel-snapped orthographic light view-projection matrix enclosing `corners`.
pub fn fit_light_view_proj(
    corners: &[Vec3; 8],
    light_dir: Vec3,
    shadow_map_resolution: u32,
    depth_padding: f32,
) -> (Mat4, f32) {
    let dir = light_dir.normalize_or_zero();
    let dir = if dir.length_squared() > 0.0 {
        dir
    } else {
        Vec3::NEG_Y
    };

    let mut center = Vec3::ZERO;
    for corner in corners {
        center += *corner;
    }
    center /= 8.0;

    // Bounding sphere radius keeps the projection extents stable across camera rotation.
    let mut radius = 0.0_f32;
    for corner in corners {
        radius = radius.max((*corner - center).length());
    }
    radius = (radius * 16.0).ceil() / 16.0;

    let resolution = shadow_map_resolution.max(1) as f32;
    let texel_size_world = (radius * 2.0) / resolution;

    let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };

    let light_view = Mat4::look_to_rh(center - dir * (radius + depth_padding), dir, up);

    // Snap the world center to texel increments in light space to reduce shadow swimming.
    let mut center_ls = (light_view * center.extend(1.0)).truncate();
    center_ls.x = (center_ls.x / texel_size_world).round() * texel_size_world;
    center_ls.y = (center_ls.y / texel_size_world).round() * texel_size_world;
    let snapped_center = (light_view.inverse() * center_ls.extend(1.0)).truncate();

    let snapped_view = Mat4::look_to_rh(snapped_center - dir * (radius + depth_padding), dir, up);

    let light_proj = Mat4::orthographic_rh(
        -radius,
        radius,
        -radius,
        radius,
        0.0,
        radius * 2.0 + depth_padding * 2.0,
    );

    (light_proj * snapped_view, texel_size_world)
}

/// Builds all [`ShadowCascade`] slices from a camera frustum and directional light.
#[allow(clippy::too_many_arguments)]
pub fn build_shadow_cascades(
    inv_camera_view_proj: Mat4,
    light_dir: Vec3,
    near: f32,
    far: f32,
    cascade_count: usize,
    lambda: f32,
    shadow_map_resolution: u32,
    depth_padding: f32,
) -> Vec<ShadowCascade> {
    let splits = compute_csm_splits(cascade_count, near, far, lambda);
    if splits.is_empty() {
        return Vec::new();
    }

    let full_corners = frustum_corners_world(inv_camera_view_proj);
    let total_depth = far - near;
    let mut cascades = Vec::with_capacity(splits.len());
    let mut slice_near = near;

    for (index, &slice_far) in splits.iter().enumerate() {
        let t_near = (slice_near - near) / total_depth;
        let t_far = (slice_far - near) / total_depth;

        let mut slice_corners = [Vec3::ZERO; 8];
        for i in 0..4 {
            let ray = full_corners[i + 4] - full_corners[i];
            slice_corners[i] = full_corners[i] + ray * t_near;
            slice_corners[i + 4] = full_corners[i] + ray * t_far;
        }

        let (light_view_proj, texel_size_world) = fit_light_view_proj(
            &slice_corners,
            light_dir,
            shadow_map_resolution,
            depth_padding,
        );

        cascades.push(ShadowCascade::new(
            index,
            slice_near,
            slice_far,
            light_view_proj,
            texel_size_world,
        ));
        slice_near = slice_far;
    }

    cascades
}

/// Selects the cascade index containing `view_depth`, returning `None` if outside all cascades.
pub fn select_cascade(cascades: &[ShadowCascade], view_depth: f32) -> Option<usize> {
    cascades
        .iter()
        .position(|cascade| cascade.contains_depth(view_depth))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    #[test]
    fn uniform_splits_when_lambda_is_zero() {
        let splits = compute_csm_splits(4, 1.0, 101.0, 0.0);
        assert_eq!(splits.len(), 4);
        assert!((splits[0] - 26.0).abs() < EPS);
        assert!((splits[1] - 51.0).abs() < EPS);
        assert!((splits[2] - 76.0).abs() < EPS);
        assert!((splits[3] - 101.0).abs() < EPS);
    }

    #[test]
    fn logarithmic_splits_when_lambda_is_one() {
        let splits = compute_csm_splits(4, 1.0, 16.0, 1.0);
        assert_eq!(splits.len(), 4);
        assert!((splits[0] - 2.0).abs() < EPS);
        assert!((splits[1] - 4.0).abs() < EPS);
        assert!((splits[2] - 8.0).abs() < EPS);
        assert!((splits[3] - 16.0).abs() < EPS);
    }

    #[test]
    fn blended_splits_lie_between_uniform_and_log_and_increase_monotonically() {
        let near = 0.5;
        let far = 500.0;
        let count = 4;

        let uniform = compute_csm_splits(count, near, far, 0.0);
        let log = compute_csm_splits(count, near, far, 1.0);
        let blended = compute_csm_splits(count, near, far, 0.75);

        assert_eq!(blended.len(), count);
        let mut prev = near;
        for i in 0..count {
            assert!(blended[i] > prev, "split {i} must exceed previous split");
            let expected = 0.75 * log[i] + 0.25 * uniform[i];
            assert!((blended[i] - expected).abs() < 1e-3);
            if i < count - 1 {
                assert!(blended[i] > log[i]);
                assert!(blended[i] < uniform[i]);
            }
            prev = blended[i];
        }
        assert_eq!(blended[count - 1], far);
    }

    #[test]
    fn clamps_lambda_to_unit_interval() {
        let low = compute_csm_splits(4, 0.1, 200.0, -2.0);
        let zero = compute_csm_splits(4, 0.1, 200.0, 0.0);
        let high = compute_csm_splits(4, 0.1, 200.0, 3.0);
        let one = compute_csm_splits(4, 0.1, 200.0, 1.0);

        assert_eq!(low, zero);
        assert_eq!(high, one);
    }

    #[test]
    fn single_and_invalid_split_inputs() {
        assert_eq!(compute_csm_splits(1, 0.1, 100.0, 0.5), vec![100.0]);
        assert!(compute_csm_splits(0, 0.1, 100.0, 0.5).is_empty());
        assert!(compute_csm_splits(4, 0.0, 100.0, 0.5).is_empty());
        assert!(compute_csm_splits(4, -1.0, 100.0, 0.5).is_empty());
        assert!(compute_csm_splits(4, 100.0, 100.0, 0.5).is_empty());
        assert!(compute_csm_splits(4, 120.0, 100.0, 0.5).is_empty());
        assert!(compute_csm_splits(4, f32::NAN, 100.0, 0.5).is_empty());
        assert!(compute_csm_splits(4, 0.1, f32::INFINITY, 0.5).is_empty());
    }

    #[test]
    fn build_cascades_and_select_depth() {
        let near = 0.5;
        let far = 200.0;
        let view = Mat4::look_to_rh(Vec3::new(0.0, 2.0, 10.0), Vec3::NEG_Z, Vec3::Y);
        let proj = Mat4::perspective_rh(std::f32::consts::FRAC_PI_3, 16.0 / 9.0, near, far);
        let inv_vp = (proj * view).inverse();

        let cascades = build_shadow_cascades(
            inv_vp,
            Vec3::new(-0.4, -1.0, -0.3),
            near,
            far,
            4,
            0.7,
            2048,
            20.0,
        );

        assert_eq!(cascades.len(), 4);
        let mut prev_far = near;
        for (idx, cascade) in cascades.iter().enumerate() {
            assert_eq!(cascade.index, idx);
            assert!((cascade.near_plane - prev_far).abs() < EPS);
            assert!(cascade.far_plane > cascade.near_plane);
            assert!(cascade.depth_span() > 0.0);
            assert!(cascade.texel_size_world > 0.0);
            assert!(cascade.light_view_proj.is_finite());
            prev_far = cascade.far_plane;
        }
        assert_eq!(cascades[3].far_plane, far);

        assert_eq!(select_cascade(&cascades, 0.1), None);
        assert_eq!(select_cascade(&cascades, near), Some(0));
        assert_eq!(select_cascade(&cascades, far), Some(3));
        assert_eq!(select_cascade(&cascades, far + 1.0), None);
    }
}
