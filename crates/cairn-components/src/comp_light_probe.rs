//! Light probe group component with 3D probe grids and L2 spherical harmonics (SH9).
//!
//! Stores a regular 3D grid of irradiance probes whose directional lighting is encoded
//! as 9-band (degree $l \le 2$) real spherical harmonic RGB coefficients. Provides
//! projection, evaluation, linear/trilinear interpolation, and grid sampling helpers.

use glam::{UVec3, Vec3};
use serde::{Deserialize, Serialize};

/// $Y_{0,0} = \frac{1}{2}\sqrt{\frac{1}{\pi}}$.
const SH_C0: f32 = 0.282_094_8;
/// $Y_{1,\{-1,0,1\}} = \frac{1}{2}\sqrt{\frac{3}{\pi}}$.
const SH_C1: f32 = 0.488_602_52;
/// $Y_{2,\{-2,-1,1\}} = \frac{1}{2}\sqrt{\frac{15}{\pi}}$.
const SH_C2_XY: f32 = 1.092_548_5;
/// $Y_{2,0} = \frac{1}{4}\sqrt{\frac{5}{\pi}}$.
const SH_C2_Z: f32 = 0.315_391_57;
/// $Y_{2,2} = \frac{1}{4}\sqrt{\frac{15}{\pi}}$.
const SH_C2_XX: f32 = 0.546_274_2;

/// Ramamoorthi & Hanrahan Lambertian cosine-lobe convolution weight for band $l = 0$ ($\pi$).
const CONVOLVE_L0: f32 = std::f32::consts::PI;
/// Ramamoorthi & Hanrahan Lambertian cosine-lobe convolution weight for band $l = 1$ ($2\pi / 3$).
const CONVOLVE_L1: f32 = 2.0 * std::f32::consts::PI / 3.0;
/// Ramamoorthi & Hanrahan Lambertian cosine-lobe convolution weight for band $l = 2$ ($\pi / 4$).
const CONVOLVE_L2: f32 = std::f32::consts::PI * 0.25;

/// Evaluates the 9 real L2 spherical harmonic basis functions for `direction`.
///
/// The input vector is normalized internally. If `direction` is zero-length or
/// non-finite, only the constant $Y_{0,0}$ term is returned.
#[inline]
#[must_use]
pub fn sh9_basis(direction: Vec3) -> [f32; 9] {
    let dir = direction.normalize_or_zero();
    if dir == Vec3::ZERO || !dir.is_finite() {
        return [SH_C0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    }

    let x = dir.x;
    let y = dir.y;
    let z = dir.z;

    [
        SH_C0,
        SH_C1 * y,
        SH_C1 * z,
        SH_C1 * x,
        SH_C2_XY * x * y,
        SH_C2_XY * y * z,
        SH_C2_Z * (3.0 * z * z - 1.0),
        SH_C2_XY * x * z,
        SH_C2_XX * (x * x - y * y),
    ]
}

/// Degree-2 (9-coefficient) real spherical harmonics storing RGB diffuse irradiance.
///
/// Coefficient ordering follows standard $(l, m)$ order:
/// `[Y(0,0), Y(1,-1), Y(1,0), Y(1,1), Y(2,-2), Y(2,-1), Y(2,0), Y(2,1), Y(2,2)]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sh9 {
    /// RGB coefficients for each of the 9 SH basis functions.
    pub coeffs: [Vec3; 9],
}

impl Default for Sh9 {
    fn default() -> Self {
        Self::zero()
    }
}

impl Sh9 {
    /// Returns an `Sh9` with all coefficients set to zero.
    #[inline]
    #[must_use]
    pub const fn zero() -> Self {
        Self {
            coeffs: [Vec3::ZERO; 9],
        }
    }

    /// Creates an `Sh9` representing constant uniform irradiance in every direction.
    ///
    /// Evaluating the returned `Sh9` along any unit normal yields `irradiance`.
    #[inline]
    #[must_use]
    pub fn from_ambient(irradiance: Vec3) -> Self {
        let mut sh = Self::zero();
        sh.coeffs[0] = irradiance / SH_C0;
        sh
    }

    /// Projects a directional light into this `Sh9` using Ramamoorthi & Hanrahan
    /// Lambertian cosine-lobe convolution weights.
    ///
    /// `dir_to_light` points from the probe toward the light source and is normalized
    /// internally. A zero-length or non-finite direction is ignored.
    pub fn add_directional_light(&mut self, dir_to_light: Vec3, intensity: Vec3) {
        let dir = dir_to_light.normalize_or_zero();
        if dir == Vec3::ZERO || !dir.is_finite() || !intensity.is_finite() {
            return;
        }

        let basis = sh9_basis(dir);
        self.coeffs[0] += intensity * (basis[0] * CONVOLVE_L0);
        for i in 1..4 {
            self.coeffs[i] += intensity * (basis[i] * CONVOLVE_L1);
        }
        for i in 4..9 {
            self.coeffs[i] += intensity * (basis[i] * CONVOLVE_L2);
        }
    }

    /// Evaluates the raw (unclamped) SH9 irradiance in the given `normal` direction.
    ///
    /// Because L2 spherical harmonics can slightly undershoot on the dark side of
    /// high-contrast lighting, callers rendering diffuse surfaces usually prefer
    /// [`Self::evaluate_clamped`].
    #[inline]
    #[must_use]
    pub fn evaluate(&self, normal: Vec3) -> Vec3 {
        let basis = sh9_basis(normal);
        let mut result = Vec3::ZERO;
        for i in 0..9 {
            result += self.coeffs[i] * basis[i];
        }
        result
    }

    /// Evaluates the SH9 irradiance in the given `normal` direction, clamping each
    /// RGB channel to be non-negative to suppress L2 ringing artifacts.
    #[inline]
    #[must_use]
    pub fn evaluate_clamped(&self, normal: Vec3) -> Vec3 {
        self.evaluate(normal).max(Vec3::ZERO)
    }

    /// Returns a new `Sh9` with every coefficient multiplied by `factor`.
    #[inline]
    #[must_use]
    pub fn scale(&self, factor: f32) -> Self {
        let mut coeffs = [Vec3::ZERO; 9];
        for i in 0..9 {
            coeffs[i] = self.coeffs[i] * factor;
        }
        Self { coeffs }
    }

    /// Returns the component-wise sum of two `Sh9` values.
    #[inline]
    #[must_use]
    pub fn add(&self, other: &Self) -> Self {
        let mut coeffs = [Vec3::ZERO; 9];
        for i in 0..9 {
            coeffs[i] = self.coeffs[i] + other.coeffs[i];
        }
        Self { coeffs }
    }

    /// Linearly interpolates between `self` (`t = 0.0`) and `other` (`t = 1.0`).
    ///
    /// `t` is clamped to `[0.0, 1.0]`; non-finite `t` defaults to `0.0`.
    #[inline]
    #[must_use]
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let w = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut coeffs = [Vec3::ZERO; 9];
        for i in 0..9 {
            coeffs[i] = self.coeffs[i].lerp(other.coeffs[i], w);
        }
        Self { coeffs }
    }

    /// Trilinearly interpolates 8 corner `Sh9` probes ordered as:
    /// `(c000, c100, c010, c110, c001, c101, c011, c111)`.
    ///
    /// Blending factors `(tx, ty, tz)` are clamped to `[0.0, 1.0]`.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn trilinear_lerp(
        c000: &Self,
        c100: &Self,
        c010: &Self,
        c110: &Self,
        c001: &Self,
        c101: &Self,
        c011: &Self,
        c111: &Self,
        tx: f32,
        ty: f32,
        tz: f32,
    ) -> Self {
        let x00 = c000.lerp(c100, tx);
        let x10 = c010.lerp(c110, tx);
        let x01 = c001.lerp(c101, tx);
        let x11 = c011.lerp(c111, tx);

        let y0 = x00.lerp(&x10, ty);
        let y1 = x01.lerp(&x11, ty);

        y0.lerp(&y1, tz)
    }

    /// Extracts the approximate dominant incoming light direction from the band-1
    /// luminance weights. Returns `Vec3::ZERO` if there is no directional gradient.
    #[must_use]
    pub fn dominant_direction(&self) -> Vec3 {
        let luma = Vec3::new(0.2126, 0.7152, 0.0722);
        let dy = self.coeffs[1].dot(luma);
        let dz = self.coeffs[2].dot(luma);
        let dx = self.coeffs[3].dot(luma);
        Vec3::new(dx, dy, dz).normalize_or_zero()
    }

    /// Returns `true` if all 9 RGB coefficients contain only finite floating-point values.
    #[inline]
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.coeffs.iter().all(|c| c.is_finite())
    }
}

/// A single light probe sample inside a [`LightProbeGroupComponent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightProbe {
    /// Probe position in the group's coordinate space.
    pub position: Vec3,
    /// Encoded L2 spherical harmonic irradiance coefficients.
    pub sh: Sh9,
    /// Whether this probe has been populated with baked irradiance data.
    pub baked: bool,
}

impl Default for LightProbe {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            sh: Sh9::zero(),
            baked: false,
        }
    }
}

impl LightProbe {
    /// Creates an unbaked light probe at `position` with zeroed SH9 coefficients.
    #[inline]
    #[must_use]
    pub const fn new(position: Vec3) -> Self {
        Self {
            position,
            sh: Sh9::zero(),
            baked: false,
        }
    }
}

/// Component storing a regular 3D grid of light probes for diffuse indirect lighting.
///
/// Probes are laid out in flat row-major order: `index = x + dim.x * (y + dim.y * z)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightProbeGroupComponent {
    /// Minimum corner of the 3D probe grid.
    pub origin: Vec3,
    /// Distance between adjacent probes along the X, Y, and Z axes.
    pub spacing: Vec3,
    /// Number of probes along the X, Y, and Z axes.
    pub dimensions: UVec3,
    /// Global irradiance multiplier applied when sampling this probe group.
    pub intensity: f32,
    /// Whether this probe group is active during irradiance queries.
    pub enabled: bool,
    /// Flattened 3D array of probes in `x + dim.x * (y + dim.y * z)` order.
    pub probes: Vec<LightProbe>,
}

impl Default for LightProbeGroupComponent {
    fn default() -> Self {
        Self::new(Vec3::splat(-1.0), Vec3::splat(2.0), UVec3::splat(2))
    }
}

impl LightProbeGroupComponent {
    /// Creates a new probe group and populates all grid probe positions.
    #[must_use]
    pub fn new(origin: Vec3, spacing: Vec3, dimensions: UVec3) -> Self {
        let mut group = Self {
            origin,
            spacing,
            dimensions,
            intensity: 1.0,
            enabled: true,
            probes: Vec::new(),
        };
        group.rebuild_grid();
        group
    }

    /// Returns the total number of probes implied by `self.dimensions`.
    #[inline]
    #[must_use]
    pub fn probe_count(&self) -> usize {
        (self.dimensions.x as usize)
            .saturating_mul(self.dimensions.y as usize)
            .saturating_mul(self.dimensions.z as usize)
    }

    /// Converts 3D grid coordinates `(x, y, z)` into a flat index into `self.probes`.
    ///
    /// Returns `None` if the coordinates are out of bounds.
    #[inline]
    #[must_use]
    pub fn index_of(&self, x: u32, y: u32, z: u32) -> Option<usize> {
        if x >= self.dimensions.x || y >= self.dimensions.y || z >= self.dimensions.z {
            return None;
        }
        let idx = (x as usize)
            + (self.dimensions.x as usize)
                * ((y as usize) + (self.dimensions.y as usize) * (z as usize));
        (idx < self.probes.len()).then_some(idx)
    }

    /// Returns an immutable reference to the probe at `(x, y, z)`, if in bounds.
    #[inline]
    #[must_use]
    pub fn get_probe(&self, x: u32, y: u32, z: u32) -> Option<&LightProbe> {
        self.index_of(x, y, z).map(|idx| &self.probes[idx])
    }

    /// Returns a mutable reference to the probe at `(x, y, z)`, if in bounds.
    #[inline]
    #[must_use]
    pub fn get_probe_mut(&mut self, x: u32, y: u32, z: u32) -> Option<&mut LightProbe> {
        self.index_of(x, y, z).map(|idx| &mut self.probes[idx])
    }

    /// Recomputes probe positions from `origin`, `spacing`, and `dimensions`.
    ///
    /// If the probe count already matches `self.probe_count()`, existing baked SH9
    /// data is preserved and only probe positions are updated. Otherwise `self.probes`
    /// is rebuilt with unbaked probes.
    pub fn rebuild_grid(&mut self) {
        let count = self.probe_count();
        if count == 0 {
            self.probes.clear();
            return;
        }

        let preserve = self.probes.len() == count;
        if !preserve {
            self.probes = Vec::with_capacity(count);
        }

        let mut idx = 0usize;
        for z in 0..self.dimensions.z {
            for y in 0..self.dimensions.y {
                for x in 0..self.dimensions.x {
                    let pos = self.origin
                        + Vec3::new(
                            x as f32 * self.spacing.x,
                            y as f32 * self.spacing.y,
                            z as f32 * self.spacing.z,
                        );
                    if preserve {
                        self.probes[idx].position = pos;
                    } else {
                        self.probes.push(LightProbe::new(pos));
                    }
                    idx += 1;
                }
            }
        }
    }

    /// Returns the `(min, max)` axis-aligned bounding box spanned by the probe grid.
    #[must_use]
    pub fn world_bounds(&self) -> (Vec3, Vec3) {
        if self.dimensions.x == 0 || self.dimensions.y == 0 || self.dimensions.z == 0 {
            return (self.origin, self.origin);
        }
        let extent = Vec3::new(
            self.dimensions.x.saturating_sub(1) as f32 * self.spacing.x,
            self.dimensions.y.saturating_sub(1) as f32 * self.spacing.y,
            self.dimensions.z.saturating_sub(1) as f32 * self.spacing.z,
        );
        let far = self.origin + extent;
        (self.origin.min(far), self.origin.max(far))
    }

    /// Sets the global irradiance multiplier, clamped to be non-negative.
    #[inline]
    pub fn set_intensity(&mut self, intensity: f32) {
        self.intensity = if intensity.is_finite() {
            intensity.max(0.0)
        } else {
            0.0
        };
    }

    /// Clears all baked SH9 data and marks every probe as unbaked.
    pub fn clear_baked_data(&mut self) {
        for probe in &mut self.probes {
            probe.sh = Sh9::zero();
            probe.baked = false;
        }
    }

    /// Fills every probe with a uniform ambient irradiance and marks all probes as baked.
    pub fn fill_ambient(&mut self, irradiance: Vec3) {
        let sh = Sh9::from_ambient(irradiance);
        for probe in &mut self.probes {
            probe.sh = sh;
            probe.baked = true;
        }
    }

    /// Trilinearly interpolates the SH9 irradiance field at `position`.
    ///
    /// Positions outside the grid bounds are clamped to the nearest boundary face.
    /// Returns [`Sh9::zero`] when the group is disabled, empty, or has mismatched
    /// probe storage length.
    #[must_use]
    pub fn sample_sh(&self, position: Vec3) -> Sh9 {
        if !self.enabled || self.probes.is_empty() || self.probes.len() < self.probe_count() {
            return Sh9::zero();
        }
        if self.dimensions.x == 0 || self.dimensions.y == 0 || self.dimensions.z == 0 {
            return Sh9::zero();
        }

        let (x0, x1, tx) = axis_cell(position.x, self.origin.x, self.spacing.x, self.dimensions.x);
        let (y0, y1, ty) = axis_cell(position.y, self.origin.y, self.spacing.y, self.dimensions.y);
        let (z0, z1, tz) = axis_cell(position.z, self.origin.z, self.spacing.z, self.dimensions.z);

        let sh_at = |x: u32, y: u32, z: u32| -> &Sh9 {
            let idx = self.index_of(x, y, z).unwrap_or(0);
            &self.probes[idx].sh
        };

        let blended = Sh9::trilinear_lerp(
            sh_at(x0, y0, z0),
            sh_at(x1, y0, z0),
            sh_at(x0, y1, z0),
            sh_at(x1, y1, z0),
            sh_at(x0, y0, z1),
            sh_at(x1, y0, z1),
            sh_at(x0, y1, z1),
            sh_at(x1, y1, z1),
            tx,
            ty,
            tz,
        );

        let scale = if self.intensity.is_finite() {
            self.intensity.max(0.0)
        } else {
            0.0
        };
        if (scale - 1.0).abs() <= f32::EPSILON {
            blended
        } else {
            blended.scale(scale)
        }
    }

    /// Samples the trilinearly interpolated SH9 irradiance at `position` along `normal`,
    /// clamped to non-negative RGB values.
    #[inline]
    #[must_use]
    pub fn sample_irradiance(&self, position: Vec3, normal: Vec3) -> Vec3 {
        self.sample_sh(position).evaluate_clamped(normal)
    }
}

/// Computes the lower/upper probe indices and interpolation factor along one grid axis.
#[inline]
fn axis_cell(coord: f32, origin: f32, spacing: f32, dim: u32) -> (u32, u32, f32) {
    if dim <= 1
        || !coord.is_finite()
        || !origin.is_finite()
        || !spacing.is_finite()
        || spacing == 0.0
    {
        return (0, 0, 0.0);
    }
    let max_idx = (dim - 1) as f32;
    let f = ((coord - origin) / spacing).clamp(0.0, max_idx);
    let i0 = f.floor() as u32;
    let i1 = (i0 + 1).min(dim - 1);
    let frac = f - i0 as f32;
    (i0, i1, frac)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_vec3_approx(a: Vec3, b: Vec3, eps: f32) {
        assert!(
            (a - b).length() <= eps,
            "expected {a:?} ≈ {b:?} (diff = {}, eps = {eps})",
            (a - b).length()
        );
    }

    #[test]
    fn sh9_ambient_roundtrip() {
        let color = Vec3::new(0.25, 0.5, 0.75);
        let sh = Sh9::from_ambient(color);

        for dir in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::new(1.0, 2.0, 3.0),
        ] {
            assert_vec3_approx(sh.evaluate(dir), color, 1e-5);
            assert_vec3_approx(sh.evaluate_clamped(dir), color, 1e-5);
        }
    }

    #[test]
    fn sh9_basis_handles_zero_and_non_finite() {
        let zero_basis = sh9_basis(Vec3::ZERO);
        assert!((zero_basis[0] - SH_C0).abs() < 1e-6);
        assert!(zero_basis[1..].iter().all(|&v| v == 0.0));

        let nan_basis = sh9_basis(Vec3::new(f32::NAN, 0.0, 1.0));
        assert!((nan_basis[0] - SH_C0).abs() < 1e-6);
        assert!(nan_basis[1..].iter().all(|&v| v == 0.0));
    }

    #[test]
    fn sh9_directional_light_peaks_towards_light() {
        let mut sh = Sh9::zero();
        let light_dir = Vec3::Y;
        let intensity = Vec3::new(2.0, 1.5, 1.0);
        sh.add_directional_light(light_dir, intensity);

        // Ramamoorthi & Hanrahan L2 sum at n == L is 1.0625 * intensity.
        let lit = sh.evaluate(Vec3::Y);
        assert_vec3_approx(lit, intensity * 1.0625, 1e-4);

        // Opposite side is close to zero (small 0.0625 residual).
        let dark = sh.evaluate(Vec3::NEG_Y);
        assert_vec3_approx(dark, intensity * 0.0625, 1e-4);

        // Dominant direction matches the light direction.
        assert_vec3_approx(sh.dominant_direction(), light_dir, 1e-5);
        assert!(sh.is_finite());
    }

    #[test]
    fn sh9_lerp_and_clamp() {
        let a = Sh9::from_ambient(Vec3::ZERO);
        let b = Sh9::from_ambient(Vec3::splat(4.0));

        assert_vec3_approx(a.lerp(&b, 0.25).evaluate(Vec3::X), Vec3::splat(1.0), 1e-5);
        assert_vec3_approx(a.lerp(&b, -1.0).evaluate(Vec3::X), Vec3::ZERO, 1e-5);
        assert_vec3_approx(a.lerp(&b, 2.0).evaluate(Vec3::X), Vec3::splat(4.0), 1e-5);
        assert_vec3_approx(a.lerp(&b, f32::NAN).evaluate(Vec3::X), Vec3::ZERO, 1e-5);
    }

    #[test]
    fn grid_default_positions_and_bounds() {
        let group = LightProbeGroupComponent::default();
        assert_eq!(group.dimensions, UVec3::splat(2));
        assert_eq!(group.probe_count(), 8);
        assert_eq!(group.probes.len(), 8);

        assert_eq!(
            group.get_probe(0, 0, 0).unwrap().position,
            Vec3::new(-1.0, -1.0, -1.0)
        );
        assert_eq!(
            group.get_probe(1, 1, 1).unwrap().position,
            Vec3::new(1.0, 1.0, 1.0)
        );
        assert!(group.get_probe(2, 0, 0).is_none());

        let (min, max) = group.world_bounds();
        assert_eq!(min, Vec3::splat(-1.0));
        assert_eq!(max, Vec3::splat(1.0));
    }

    #[test]
    fn trilinear_sampling_interpolates_accurately() {
        let mut group =
            LightProbeGroupComponent::new(Vec3::ZERO, Vec3::splat(1.0), UVec3::splat(2));

        // Set corner ambient values equal to their grid coordinates.
        for z in 0..2 {
            for y in 0..2 {
                for x in 0..2 {
                    let probe = group.get_probe_mut(x, y, z).unwrap();
                    probe.sh = Sh9::from_ambient(Vec3::new(x as f32, y as f32, z as f32));
                    probe.baked = true;
                }
            }
        }

        let sample = group.sample_irradiance(Vec3::new(0.25, 0.5, 0.75), Vec3::Y);
        assert_vec3_approx(sample, Vec3::new(0.25, 0.5, 0.75), 1e-5);

        // Outside bounds clamps to the nearest corner.
        let clamped_low = group.sample_irradiance(Vec3::splat(-5.0), Vec3::X);
        assert_vec3_approx(clamped_low, Vec3::ZERO, 1e-5);

        let clamped_high = group.sample_irradiance(Vec3::splat(5.0), Vec3::X);
        assert_vec3_approx(clamped_high, Vec3::ONE, 1e-5);
    }

    #[test]
    fn single_probe_and_empty_and_disabled_groups() {
        let mut single = LightProbeGroupComponent::new(Vec3::ZERO, Vec3::ZERO, UVec3::ONE);
        single.fill_ambient(Vec3::new(0.2, 0.4, 0.6));
        assert_vec3_approx(
            single.sample_irradiance(Vec3::new(10.0, -3.0, 2.0), Vec3::Z),
            Vec3::new(0.2, 0.4, 0.6),
            1e-5,
        );

        single.set_intensity(2.0);
        assert_vec3_approx(
            single.sample_irradiance(Vec3::ZERO, Vec3::Z),
            Vec3::new(0.4, 0.8, 1.2),
            1e-5,
        );

        single.enabled = false;
        assert_eq!(single.sample_irradiance(Vec3::ZERO, Vec3::Z), Vec3::ZERO);

        let empty = LightProbeGroupComponent::new(Vec3::ZERO, Vec3::ONE, UVec3::new(0, 2, 2));
        assert_eq!(empty.probe_count(), 0);
        assert!(empty.probes.is_empty());
        assert_eq!(empty.sample_irradiance(Vec3::ZERO, Vec3::Y), Vec3::ZERO);
    }

    #[test]
    fn rebuild_preserves_baked_data_when_count_unchanged() {
        let mut group = LightProbeGroupComponent::default();
        group.fill_ambient(Vec3::splat(0.5));
        group.origin = Vec3::new(10.0, 20.0, 30.0);
        group.rebuild_grid();

        assert_eq!(
            group.get_probe(0, 0, 0).unwrap().position,
            Vec3::new(10.0, 20.0, 30.0)
        );
        assert!(group.get_probe(0, 0, 0).unwrap().baked);
        assert_vec3_approx(
            group.sample_irradiance(Vec3::new(11.0, 21.0, 31.0), Vec3::Y),
            Vec3::splat(0.5),
            1e-5,
        );

        group.clear_baked_data();
        assert!(!group.get_probe(0, 0, 0).unwrap().baked);
        assert_eq!(
            group.sample_irradiance(Vec3::new(11.0, 21.0, 31.0), Vec3::Y),
            Vec3::ZERO
        );
    }

    #[test]
    fn serde_roundtrip() {
        let mut group = LightProbeGroupComponent::new(
            Vec3::new(-2.0, 0.0, -2.0),
            Vec3::new(2.0, 1.5, 2.0),
            UVec3::new(2, 2, 1),
        );
        group.fill_ambient(Vec3::new(0.1, 0.2, 0.3));
        group.set_intensity(1.25);

        let json = serde_json::to_string(&group).expect("serialize probe group");
        let decoded: LightProbeGroupComponent =
            serde_json::from_str(&json).expect("deserialize probe group");
        assert_eq!(decoded, group);
    }
}
