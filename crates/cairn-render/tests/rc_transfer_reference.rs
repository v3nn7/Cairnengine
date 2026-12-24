//! CPU correctness prototype for composing sampled radiance intervals.
//! This is NOT a Radiance Cascades renderer, ray tracer, or extra GI system.
//! Radiance points toward the receiver; near ∘ far means traversal away from it.
//! T is RGB attenuation of farther radiance; L is already integrated emission /
//! in-scattering toward the receiver, not an unweighted surface color.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Error {
    InvalidRadiance,
    InvalidTransmittance,
    InvalidMedium,
    InvalidBounds,
    DifferentRay,
    NonAdjacent,
    Overflow,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Transfer {
    radiance: [f64; 3],
    transmittance: [f64; 3],
}
impl Transfer {
    const IDENTITY: Self = Self {
        radiance: [0.; 3],
        transmittance: [1.; 3],
    };

    fn new(radiance: [f64; 3], transmittance: [f64; 3]) -> Result<Self, Error> {
        if radiance.iter().any(|x| !x.is_finite() || *x < 0.) {
            return Err(Error::InvalidRadiance);
        }
        if transmittance.iter().any(|x| !(0. ..=1.).contains(x)) {
            return Err(Error::InvalidTransmittance);
        }
        Ok(Self {
            radiance,
            transmittance,
        })
    }

    /// A discrete opaque hit: outgoing radiance toward the ray origin and
    /// no transmission of farther incident radiance. Black hit blocks sky.
    fn opaque(outgoing: [f64; 3]) -> Result<Self, Error> {
        Self::new(outgoing, [0.; 3])
    }

    /// Integrate a homogeneous interval along a ray. sigma_t [1/length]
    /// attenuates the farther solution. j is the emission/in-scattering
    /// source toward this ray per unit length. Neither is a display color.
    fn homogeneous(length: f64, sigma_t: [f64; 3], j: [f64; 3]) -> Result<Self, Error> {
        if !length.is_finite()
            || length < 0.
            || sigma_t.iter().chain(&j).any(|x| !x.is_finite() || *x < 0.)
        {
            return Err(Error::InvalidMedium);
        }
        let mut l = [0.; 3];
        let mut t = [1.; 3];
        for i in 0..3 {
            let optical_depth = sigma_t[i] * length;
            // Integral from 0 to d of exp(-sigma_t*x) dx. The dimensionless
            // expm1 formulation avoids dividing tiny extinction coefficients
            // and catastrophic cancellation. Handle both under- and overflow.
            let weight = if optical_depth == 0. {
                length
            } else if optical_depth.is_infinite() {
                t[i] = 0.;
                1. / sigma_t[i]
            } else {
                t[i] = (-optical_depth).exp();
                length * (-(-optical_depth).exp_m1() / optical_depth)
            };
            l[i] = j[i] * weight;
        }
        if l.iter().any(|x| !x.is_finite()) {
            return Err(Error::Overflow);
        }
        Self::new(l, t)
    }

    /// Physically front-to-back composition, with premultiplied interval L.
    /// No averaging, and the far contribution is attenuated exactly once.
    fn then(self, far: Self) -> Result<Self, Error> {
        let l = std::array::from_fn(|i| {
            self.transmittance[i].mul_add(far.radiance[i], self.radiance[i])
        });
        let t = std::array::from_fn(|i| self.transmittance[i] * far.transmittance[i]);
        if l.iter().any(|x| !x.is_finite()) {
            return Err(Error::Overflow);
        }
        Self::new(l, t)
    }

    /// Sky is a boundary condition only at a known terminal ray. It must not
    /// be injected independently into each intermediate cascade/interval.
    fn with_terminal_sky(self, sky: [f64; 3]) -> Result<[f64; 3], Error> {
        Ok(self.then(Self::opaque(sky)?)?.radiance)
    }
}

/// Deliberately exact same-ray intervals. No angular interpolation or spatial
/// reprojection is implemented by this prototype. The caller must establish
/// an actual common ray identity and contiguous half-open interval endpoints.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Interval {
    ray: u64,
    near: f64,
    far: f64,
    transfer: Transfer,
}
impl Interval {
    fn new(ray: u64, near: f64, far: f64, transfer: Transfer) -> Result<Self, Error> {
        if !near.is_finite()
            || !far.is_finite()
            || near < 0.
            || far < near
            || (near == far && transfer != Transfer::IDENTITY)
        {
            return Err(Error::InvalidBounds);
        }
        Ok(Self {
            ray,
            near,
            far,
            transfer,
        })
    }

    fn then(self, farther: Self) -> Result<Self, Error> {
        if self.ray != farther.ray {
            return Err(Error::DifferentRay);
        }
        if self.far != farther.near {
            // Reject gaps and overlaps (including accidental reversed joins).
            return Err(Error::NonAdjacent);
        }
        Self::new(
            self.ray,
            self.near,
            farther.far,
            self.transfer.then(farther.transfer)?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn close(a: f64, b: f64) {
        let eps = 1e-12 * a.abs().max(b.abs()).max(1e-300);
        assert!(
            (a - b).abs() <= eps,
            "{a:e} differs from {b:e} by {:.3e}",
            (a - b).abs()
        );
    }
    fn close_rgb(a: [f64; 3], b: [f64; 3]) {
        for i in 0..3 {
            close(a[i], b[i]);
        }
    }
    fn close_transfer(a: Transfer, b: Transfer) {
        close_rgb(a.radiance, b.radiance);
        close_rgb(a.transmittance, b.transmittance);
    }

    #[test]
    fn exact_front_to_back_rgb_and_directional_order() {
        let a = Transfer::new([1., 2., 3.], [0.5, 0.25, 1.]).unwrap();
        let b = Transfer::new([4., 8., 2.], [0.2, 0.5, 0.]).unwrap();
        let merged = a.then(b).unwrap();
        close_rgb(merged.radiance, [3., 4., 5.]);
        close_rgb(merged.transmittance, [0.1, 0.125, 0.]);
        assert_ne!(a.then(b).unwrap(), b.then(a).unwrap());
        assert_eq!(a.then(Transfer::IDENTITY).unwrap(), a);
        assert_eq!(Transfer::IDENTITY.then(a).unwrap(), a);
    }

    #[test]
    fn opaque_and_colored_occlusion_and_terminal_sky() {
        let sky = [14., 7., 3.];
        assert_eq!(Transfer::IDENTITY.with_terminal_sky(sky).unwrap(), sky);
        let black = Transfer::opaque([0.; 3]).unwrap();
        let lit = Transfer::opaque([9., 2., 1.]).unwrap();
        assert_eq!(
            black.then(lit).unwrap().with_terminal_sky(sky).unwrap(),
            [0.; 3]
        );
        assert_eq!(
            lit.then(black).unwrap().with_terminal_sky(sky).unwrap(),
            lit.radiance
        );
        let colored = Transfer::homogeneous(1., [0., 2f64.ln(), 4f64.ln()], [0.; 3]).unwrap();
        close_rgb(colored.with_terminal_sky([2.; 3]).unwrap(), [2., 1., 0.5]);
        let near = Transfer::homogeneous(2., [0.; 3], [0.5; 3]).unwrap();
        close_rgb(
            near.then(black).unwrap().with_terminal_sky(sky).unwrap(),
            [1.; 3],
        );
    }

    #[test]
    fn analytic_emitting_vacuum_homogeneous_medium_and_equilibrium() {
        let vacuum = Transfer::homogeneous(3., [0.; 3], [2.; 3]).unwrap();
        close_rgb(vacuum.radiance, [6.; 3]);
        close_rgb(vacuum.transmittance, [1.; 3]);
        close_rgb(vacuum.with_terminal_sky([3.; 3]).unwrap(), [9.; 3]);
        let sigma = 2f64.ln();
        let glow = Transfer::homogeneous(1., [sigma; 3], [4. * sigma; 3]).unwrap();
        close_rgb(glow.radiance, [2.; 3]);
        close_rgb(glow.transmittance, [0.5; 3]);
        let extinction = [0., 0.15, 30.];
        let eq = Transfer::homogeneous(2., extinction, extinction.map(|x| 3. * x)).unwrap();
        close_rgb(eq.with_terminal_sky([3.; 3]).unwrap(), [3.; 3]);
    }

    #[test]
    fn split_invariance_and_associative_composition() {
        let sigma = [0., 0.7, 2.1];
        let emission = [0.1, 0.4, 1.5];
        let a = Transfer::homogeneous(0.35, sigma, emission).unwrap();
        let b = Transfer::homogeneous(1.25, sigma, emission).unwrap();
        let c = Transfer::homogeneous(2.40, sigma, emission).unwrap();
        let split = a.then(b).unwrap().then(c).unwrap();
        close_transfer(split, a.then(b.then(c).unwrap()).unwrap());
        close_transfer(split, Transfer::homogeneous(4., sigma, emission).unwrap());
        close_rgb(
            split.with_terminal_sky([0.3, 1.2, 2.]).unwrap(),
            Transfer::homogeneous(4., sigma, emission)
                .unwrap()
                .with_terminal_sky([0.3, 1.2, 2.])
                .unwrap(),
        );
    }

    #[test]
    fn only_same_ray_contiguous_ranges_join_without_double_counting() {
        let identity = Transfer::IDENTITY;
        let a = Interval::new(1, 0., 1., identity).unwrap();
        let b = Interval::new(1, 1., 2., identity).unwrap();
        let joined = a.then(b).unwrap();
        assert_eq!((joined.near, joined.far), (0., 2.));
        assert_eq!(
            a.then(Interval::new(2, 1., 2., identity).unwrap()),
            Err(Error::DifferentRay)
        );
        assert_eq!(
            a.then(Interval::new(1, 0.9, 2., identity).unwrap()),
            Err(Error::NonAdjacent)
        );
        assert_eq!(
            a.then(Interval::new(1, 1.1, 2., identity).unwrap()),
            Err(Error::NonAdjacent)
        );
        assert_eq!(b.then(a), Err(Error::NonAdjacent));
        assert_eq!(
            Interval::new(1, 2., 1., identity),
            Err(Error::InvalidBounds)
        );
        assert_eq!(
            Interval::new(1, f64::NAN, 1., identity),
            Err(Error::InvalidBounds)
        );
        assert_eq!(
            Interval::new(1, 1., 1., Transfer::opaque([0.; 3]).unwrap()),
            Err(Error::InvalidBounds)
        );
        assert_eq!(
            a.then(Interval::new(1, 1., 1., identity).unwrap()).unwrap(),
            a
        );
    }

    #[test]
    fn numeric_extremes_invalid_inputs_and_hdr_overflow_fail_explicitly() {
        let small = Transfer::homogeneous(1e-20, [1e-320; 3], [1.; 3]).unwrap();
        close_rgb(small.radiance, [1e-20; 3]);
        assert_eq!(small.transmittance, [1.; 3]);
        let large = Transfer::homogeneous(1e100, [1e300; 3], [1.; 3]).unwrap();
        close_rgb(large.radiance, [1e-300; 3]);
        assert_eq!(large.transmittance, [0.; 3]);
        assert_eq!(
            Transfer::homogeneous(0., [f64::MAX; 3], [f64::MAX; 3]).unwrap(),
            Transfer::IDENTITY
        );
        assert_eq!(
            Transfer::new([-0.1; 3], [1.; 3]),
            Err(Error::InvalidRadiance)
        );
        assert_eq!(
            Transfer::new([f64::NAN; 3], [1.; 3]),
            Err(Error::InvalidRadiance)
        );
        assert_eq!(
            Transfer::new([0.; 3], [1.01; 3]),
            Err(Error::InvalidTransmittance)
        );
        assert_eq!(
            Transfer::new([0.; 3], [f64::NAN; 3]),
            Err(Error::InvalidTransmittance)
        );
        assert_eq!(
            Transfer::homogeneous(-1., [0.; 3], [0.; 3]),
            Err(Error::InvalidMedium)
        );
        assert_eq!(
            Transfer::homogeneous(1., [-1.; 3], [0.; 3]),
            Err(Error::InvalidMedium)
        );
        assert_eq!(
            Transfer::homogeneous(1., [f64::INFINITY; 3], [1.; 3]),
            Err(Error::InvalidMedium)
        );
        assert_eq!(
            Transfer::homogeneous(2., [0.; 3], [f64::MAX; 3]),
            Err(Error::Overflow)
        );
        let huge = Transfer::new([f64::MAX; 3], [1.; 3]).unwrap();
        assert_eq!(huge.then(huge), Err(Error::Overflow));
        assert_eq!(
            Transfer::opaque([0.; 3])
                .unwrap()
                .then(huge)
                .unwrap()
                .radiance,
            [0.; 3]
        );
        assert_eq!(
            Transfer::IDENTITY.with_terminal_sky([-1.; 3]),
            Err(Error::InvalidRadiance)
        );
    }
}
