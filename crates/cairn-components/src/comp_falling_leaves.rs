use serde::{Deserialize, Serialize};

/// Outline of one piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LeafShape {
    #[default]
    Leaf,
    Petal,
}

/// Leaves or petals drifting down inside a box and settling on the ground.
///
/// The entity position is the center of the box floor and its scale gives width, fall height and
/// depth in meters. The renderer moves the pieces on the GPU from time alone, so nothing has to be
/// simulated or saved.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FallingLeavesComponent {
    pub enabled: bool,
    pub shape: LeafShape,
    /// Number of pieces in the box, including those on the ground.
    pub count: u32,
    /// Length of one piece in meters.
    pub size: f32,
    /// Two colors that individual pieces are mixed from.
    pub colors: [[f32; 3]; 2],
    /// Meters per second.
    pub fall_speed: f32,
    /// Share of pieces lying on the ground in `[0, 0.98]`.
    pub litter: f32,
    /// Strength of the wind. The forest's own wind is added to it.
    pub wind: f32,
}

impl Default for FallingLeavesComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            shape: LeafShape::Leaf,
            count: 1500,
            size: 0.075,
            colors: [[0.55, 0.20, 0.035], [0.62, 0.42, 0.07]],
            fall_speed: 1.0,
            litter: 0.75,
            wind: 0.3,
        }
    }
}

impl FallingLeavesComponent {
    pub const MAX_COUNT: u32 = 20_000;

    /// Copy with every value in its valid range.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let d = Self::default();
        let keep = |v: f32, fallback: f32, min: f32, max: f32| {
            if v.is_finite() {
                v.clamp(min, max)
            } else {
                fallback
            }
        };
        Self {
            count: self.count.min(Self::MAX_COUNT),
            size: keep(self.size, d.size, 0.005, 1.0),
            colors: std::array::from_fn(|i| {
                std::array::from_fn(|c| keep(self.colors[i][c], d.colors[i][c], 0.0, 4.0))
            }),
            fall_speed: keep(self.fall_speed, d.fall_speed, 0.05, 10.0),
            litter: keep(self.litter, d.litter, 0.0, 0.98),
            wind: keep(self.wind, d.wind, 0.0, 3.0),
            ..*self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_values_fall_back_and_missing_fields_use_defaults() {
        let parsed: FallingLeavesComponent = serde_json::from_str(r#"{"count":7}"#).unwrap();
        assert_eq!(parsed.count, 7);
        assert_eq!(parsed.size, FallingLeavesComponent::default().size);
        let fixed = FallingLeavesComponent {
            count: u32::MAX,
            size: f32::NAN,
            litter: 5.0,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(fixed.count, FallingLeavesComponent::MAX_COUNT);
        assert_eq!(fixed.size, FallingLeavesComponent::default().size);
        assert_eq!(fixed.litter, 0.98);
    }
}
