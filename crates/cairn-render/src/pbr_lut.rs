//! Split-sum BRDF integration LUT generation for image-based lighting (IBL).
//!
//! Implements the Karis (2013) GGX split-sum approximation, producing `[scale, bias]`
//! pairs such that the prefiltered specular contribution is evaluated as:
//! `prefiltered_color * (f0 * scale + bias)`.

use std::f32::consts::TAU;

/// Default sample count used by [`generate_brdf_lut_rg32f`].
pub const DEFAULT_BRDF_LUT_SAMPLES: u32 = 256;

const MIN_NDOTV: f32 = 1.0e-4;

fn sanitize_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Computes the base-2 Van der Corput radical inverse of `bits`.
fn radical_inverse_vdc(mut bits: u32) -> f32 {
    bits = bits.rotate_right(16);
    bits = ((bits & 0x5555_5555) << 1) | ((bits & 0xAAAA_AAAA) >> 1);
    bits = ((bits & 0x3333_3333) << 2) | ((bits & 0xCCCC_CCCC) >> 2);
    bits = ((bits & 0x0F0F_0F0F) << 4) | ((bits & 0xF0F0_F0F0) >> 4);
    bits = ((bits & 0x00FF_00FF) << 8) | ((bits & 0xFF00_FF00) >> 8);
    (bits as f32) * 2.328_306_4e-10 // / 2^32
}

/// Returns the `i`-th point of an `n`-point 2D Hammersley sequence in `[0, 1)^2`.
fn hammersley(i: u32, n: u32) -> [f32; 2] {
    [i as f32 / n as f32, radical_inverse_vdc(i)]
}

/// Importance-samples a GGX microfacet half-vector around the canonical normal `(0, 0, 1)`.
fn importance_sample_ggx(xi: [f32; 2], roughness: f32) -> [f32; 3] {
    let a = roughness * roughness;
    let phi = TAU * xi[0];
    let denom = 1.0 + (a * a - 1.0) * xi[1];
    let cos_theta = if denom > 0.0 {
        ((1.0 - xi[1]) / denom).clamp(0.0, 1.0).sqrt()
    } else {
        1.0
    };
    let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();

    [phi.cos() * sin_theta, phi.sin() * sin_theta, cos_theta]
}

/// Schlick-GGX geometry term for IBL (`k = roughness^2 / 2`).
fn geometry_schlick_ggx_ibl(n_dot_v: f32, roughness: f32) -> f32 {
    let k = (roughness * roughness) * 0.5;
    let denom = n_dot_v * (1.0 - k) + k;
    if denom > 0.0 { n_dot_v / denom } else { 0.0 }
}

/// Smith GGX geometry shadowing/masking term for IBL.
fn geometry_smith_ibl(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    geometry_schlick_ggx_ibl(n_dot_v.max(0.0), roughness)
        * geometry_schlick_ggx_ibl(n_dot_l.max(0.0), roughness)
}

/// Integrates the split-sum GGX BRDF for a given `ndotv` and `roughness`.
///
/// Both `ndotv` and `roughness` are clamped to `[0, 1]` (non-finite inputs become `0.0`).
/// Returns `[scale, bias]` clamped to `[0, 1]`. Returns `[0.0, 0.0]` when `samples == 0`.
pub fn integrate_brdf(ndotv: f32, roughness: f32, samples: u32) -> [f32; 2] {
    if samples == 0 {
        return [0.0, 0.0];
    }

    let n_dot_v = sanitize_unit(ndotv).max(MIN_NDOTV);
    let r = sanitize_unit(roughness);

    let vx = (1.0 - n_dot_v * n_dot_v).max(0.0).sqrt();
    let vz = n_dot_v;

    let mut scale = 0.0f32;
    let mut bias = 0.0f32;

    for i in 0..samples {
        let xi = hammersley(i, samples);
        let h = importance_sample_ggx(xi, r);
        let v_dot_h = vx * h[0] + vz * h[2];
        let l_z = 2.0 * v_dot_h * h[2] - vz;

        let n_dot_l = l_z.max(0.0);
        let n_dot_h = h[2].max(0.0);
        let v_dot_h = v_dot_h.max(0.0);

        if n_dot_l > 0.0 && n_dot_h > 0.0 {
            let g = geometry_smith_ibl(n_dot_v, n_dot_l, r);
            let g_vis = (g * v_dot_h) / (n_dot_h * n_dot_v);
            let fc = (1.0 - v_dot_h).powi(5);

            scale += (1.0 - fc) * g_vis;
            bias += fc * g_vis;
        }
    }

    let inv_samples = 1.0 / samples as f32;
    [
        sanitize_unit(scale * inv_samples),
        sanitize_unit(bias * inv_samples),
    ]
}

/// Generates a square `size x size` row-major RG32F BRDF integration LUT.
///
/// The X axis maps `ndotv` across `(x + 0.5) / size` and the Y axis maps `roughness`
/// across `(y + 0.5) / size`. Each entry is a `[scale, bias]` pair in `[0, 1]`.
pub fn generate_brdf_lut_rg32f(size: u32) -> Vec<[f32; 2]> {
    generate_brdf_lut_rg32f_with_samples(size, DEFAULT_BRDF_LUT_SAMPLES)
}

/// Generates a square `size x size` row-major RG32F BRDF integration LUT using an
/// explicit sample count per texel.
pub fn generate_brdf_lut_rg32f_with_samples(size: u32, samples: u32) -> Vec<[f32; 2]> {
    if size == 0 {
        return Vec::new();
    }

    let dim = size as usize;
    let mut lut = Vec::with_capacity(dim * dim);
    let inv_size = 1.0 / size as f32;

    for y in 0..size {
        let roughness = (y as f32 + 0.5) * inv_size;
        for x in 0..size {
            let ndotv = (x as f32 + 0.5) * inv_size;
            lut.push(integrate_brdf(ndotv, roughness, samples));
        }
    }

    lut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_samples_returns_zero_pair() {
        assert_eq!(integrate_brdf(0.5, 0.5, 0), [0.0, 0.0]);
    }

    #[test]
    fn mirror_matches_analytic_schlick_fresnel() {
        for &ndotv in &[0.1_f32, 0.25, 0.5, 0.8, 1.0] {
            let [scale, bias] = integrate_brdf(ndotv, 0.0, 64);
            let expected_bias = (1.0 - ndotv).powi(5);
            let expected_scale = 1.0 - expected_bias;

            assert!(
                (scale - expected_scale).abs() < 1.0e-3,
                "ndotv={ndotv}: scale={scale}, expected={expected_scale}"
            );
            assert!(
                (bias - expected_bias).abs() < 1.0e-3,
                "ndotv={ndotv}: bias={bias}, expected={expected_bias}"
            );
        }
    }

    #[test]
    fn grazing_angle_has_higher_fresnel_bias_than_normal_incidence() {
        let [_scale_normal, bias_normal] = integrate_brdf(1.0, 0.3, 256);
        let [_scale_grazing, bias_grazing] = integrate_brdf(0.1, 0.3, 256);

        assert!(
            bias_grazing > bias_normal,
            "expected grazing bias ({bias_grazing}) > normal bias ({bias_normal})"
        );
    }

    #[test]
    fn outputs_are_finite_and_in_unit_range() {
        let lut = generate_brdf_lut_rg32f(16);
        assert_eq!(lut.len(), 16 * 16);

        for (idx, &[scale, bias]) in lut.iter().enumerate() {
            assert!(scale.is_finite(), "non-finite scale at index {idx}");
            assert!(bias.is_finite(), "non-finite bias at index {idx}");
            assert!(
                (0.0..=1.0).contains(&scale),
                "scale out of range at index {idx}: {scale}"
            );
            assert!(
                (0.0..=1.0).contains(&bias),
                "bias out of range at index {idx}: {bias}"
            );
        }
    }

    #[test]
    fn zero_size_lut_is_empty() {
        assert!(generate_brdf_lut_rg32f(0).is_empty());
        assert!(generate_brdf_lut_rg32f_with_samples(0, 64).is_empty());
    }

    #[test]
    fn non_finite_inputs_are_sanitized() {
        let result = integrate_brdf(f32::NAN, f32::INFINITY, 32);
        assert!(result[0].is_finite() && result[1].is_finite());
        assert!((0.0..=1.0).contains(&result[0]));
        assert!((0.0..=1.0).contains(&result[1]));
    }
}
