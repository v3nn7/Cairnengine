//! Snow that lies on everything in a scene.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Snow {
    /// Share of the surfaces that are covered, from a dusting to deep winter, in `[0, 1]`.
    pub amount: f32,
    /// Depth of lying snow in meters.
    pub depth: f32,
    /// Where the wind comes from, in degrees around the vertical axis. Zero is +X, 90 is +Z.
    /// Frost grows on that side of posts and rocks.
    pub wind: f32,
    /// Objects and the player leave tracks.
    #[serde(skip_serializing_if = "Clone::clone")]
    pub physical: bool,
}

impl Default for Snow {
    fn default() -> Self {
        Self {
            amount: 1.0,
            depth: 0.22,
            wind: 35.0,
            physical: true,
        }
    }
}

impl Snow {
    pub fn bounded(self) -> Self {
        let safe = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { lo };
        Self {
            amount: safe(self.amount, 0.0, 1.0),
            depth: safe(self.depth, 0.0, 1.5),
            wind: if self.wind.is_finite() {
                self.wind.rem_euclid(360.0)
            } else {
                0.0
            },
            physical: self.physical,
        }
    }

    /// Direction towards the wind on the X and Z axes.
    pub fn windward(self) -> [f32; 2] {
        let (sin, cos) = self.bounded().wind.to_radians().sin_cos();
        [cos, sin]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_bounded_and_missing_ones_are_filled_in() {
        let snow: Snow = serde_json::from_str(r#"{"amount": 7.0, "wind": -90.0}"#).unwrap();
        let snow = snow.bounded();
        assert_eq!((snow.amount, snow.wind, snow.depth), (1.0, 270.0, 0.22));
        let [x, z] = snow.windward();
        assert!(x.abs() < 1e-5 && (z + 1.0).abs() < 1e-5);
        let broken = Snow {
            amount: f32::NAN,
            depth: f32::INFINITY,
            wind: f32::NAN,
            physical: true,
        };
        assert_eq!(broken.bounded().amount, 0.0);
        assert!(broken.bounded().depth.is_finite());
    }
}
