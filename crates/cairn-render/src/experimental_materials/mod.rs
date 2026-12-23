//! Opt-in natural dielectrics for Cairn's forward pass.
//! Append WGSL to the scene shader once. See README.md for the draw contract.

/// No global bindings or entry points. Depends on the scene's direct_ggx.
pub const WGSL: &str = include_str!("natural.wgsl");

/// Two vec4<f32> rows matching NaturalParams in WGSL. Construct through the
/// checked factories so non-finite scene input never reaches the GPU.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NaturalParams([[f32; 4]; 2]);

impl NaturalParams {
    /// Unit wetness and pore fraction. Film roughness is perceptual, like glTF.
    pub fn rock(wetness: f32, porosity: f32, film_roughness: f32) -> Result<Self, &'static str> {
        if !unit(wetness) || !unit(porosity) {
            return Err("wetness and porosity must be in [0, 1]");
        }
        if !(0.04..=1.0).contains(&film_roughness) {
            return Err("film roughness must be in [0.04, 1]");
        }
        Ok(Self([
            [0.0, wetness, porosity, 1.0],
            [0.0, 0.0, 0.0, film_roughness],
        ]))
    }

    /// Fraction diverted from diffuse reflection, optical depth in half-value
    /// layers, and linear RGB filter applied to transmitted light.
    pub fn leaf(
        transmission: f32,
        optical_depth: f32,
        tint: [f32; 3],
    ) -> Result<Self, &'static str> {
        if !unit(transmission) || !tint.into_iter().all(unit) {
            return Err("transmission and tint must be in [0, 1]");
        }
        if !optical_depth.is_finite() || optical_depth < 0.0 {
            return Err("optical depth must be finite and non-negative");
        }
        Ok(Self([
            [1.0, transmission, optical_depth, 1.0],
            [tint[0], tint[1], tint[2], 0.0],
        ]))
    }

    /// The default is glTF (+Y). Set this only for an unconverted -Y map.
    #[must_use]
    pub fn with_inverted_green(mut self, invert: bool) -> Self {
        self.0[0][3] = if invert { -1.0 } else { 1.0 };
        self
    }

    pub fn two_sided(&self) -> bool {
        self.0[0][0] == 1.0
    }

    /// Use bytemuck::bytes_of(params.uniform()) when creating the uniform buffer.
    pub fn uniform(&self) -> &[[f32; 4]; 2] {
        &self.0
    }
}

fn unit(x: f32) -> bool {
    (0.0..=1.0).contains(&x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_matches_shader() {
        assert_eq!(size_of::<NaturalParams>(), 32);
        assert_eq!(align_of::<NaturalParams>(), 16);
        let rock = NaturalParams::rock(0.6, 0.9, 0.15).unwrap();
        assert!(!rock.two_sided());
        assert_eq!(
            *rock.uniform(),
            [[0.0, 0.6, 0.9, 1.0], [0.0, 0.0, 0.0, 0.15]]
        );
        let leaf = NaturalParams::leaf(0.4, 2.0, [0.3, 1.0, 0.5])
            .unwrap()
            .with_inverted_green(true);
        assert!(leaf.two_sided());
        assert_eq!(
            *leaf.uniform(),
            [[1.0, 0.4, 2.0, -1.0], [0.3, 1.0, 0.5, 0.0]]
        );
        assert_eq!(leaf.with_inverted_green(false).uniform()[0][3], 1.0);
    }

    #[test]
    fn rejects_invalid_inputs_before_upload() {
        for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.01, 1.01] {
            assert!(NaturalParams::rock(x, 0.0, 0.1).is_err());
            assert!(NaturalParams::rock(0.0, x, 0.1).is_err());
            assert!(NaturalParams::rock(0.0, 1.0, x).is_err());
            assert!(NaturalParams::leaf(x, 0.0, [1.0; 3]).is_err());
            assert!(NaturalParams::leaf(1.0, 0.0, [0.0, x, 1.0]).is_err());
            if !x.is_finite() || x < 0.0 {
                assert!(NaturalParams::leaf(1.0, x, [1.0; 3]).is_err());
            }
        }
        assert!(NaturalParams::rock(1.0, 0.0, 0.039).is_err());
        assert!(NaturalParams::rock(0.0, 1.0, 0.04).is_ok());
        assert!(NaturalParams::leaf(0.0, 0.0, [1.0; 3]).is_ok());
    }
}
