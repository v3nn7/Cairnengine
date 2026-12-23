//! Resource planning and settings shared by the renderer and isolated tests.

pub const MAX_LEVELS: u8 = 8;
const FP16_MAX: f32 = 65_504.0;
const BYTES_PER_PIXEL: u64 = 8; // Rgba16Float

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Scene-linear Rec.709 luminance, independent of camera EV.
    pub threshold: f32,
    /// Half-width in the same units. Zero selects a hard threshold.
    pub knee: f32,
    /// Fraction of extracted light redistributed into the halo, in [0, 1].
    pub intensity: f32,
    /// Weight of each coarser scale during reconstruction, in [0, 1].
    pub scatter: f32,
    /// Limit the largest extracted channel without clipping the source.
    pub max_signal: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            threshold: 1.0,
            knee: 0.5,
            intensity: 0.15,
            scatter: 0.7,
            max_signal: 32.0,
        }
    }
}

impl Settings {
    pub fn sanitized(self) -> Self {
        let limit = |x: f32, upper, fallback| {
            if x.is_finite() {
                x.clamp(0.0, upper)
            } else {
                fallback
            }
        };
        let threshold = limit(self.threshold, FP16_MAX, 1.0);
        Self {
            threshold,
            knee: limit(self.knee, threshold, 0.0),
            intensity: limit(self.intensity, 1.0, 0.0),
            scatter: limit(self.scatter, 1.0, 0.0),
            max_signal: limit(self.max_signal, FP16_MAX, 0.0),
        }
    }

    pub(crate) fn uniform(self) -> [[f32; 4]; 2] {
        [
            [self.threshold, self.knee, self.intensity, self.scatter],
            [self.max_signal, 0.0, 0.0, 0.0],
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Includes the half-resolution level. Zero disables all work.
    pub max_levels: u8,
    /// One extraction, N-1 reductions, N-1 reconstructions and one composite.
    pub max_passes: u8,
    /// Texture payload per view, including the full-resolution composite.
    pub max_texture_bytes: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_levels: 6,
            max_passes: 12,
            max_texture_bytes: 128 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    Disabled,
    NonHdr,
    UnsupportedTexture,
    DeviceLimits,
    EmptyOrSinglePixel,
    Budget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Plan {
    pub levels: u8,
    pub texture_bytes: u64,
}

pub(crate) fn half([w, h]: [u32; 2]) -> [u32; 2] {
    [w.div_ceil(2), h.div_ceil(2)]
}

impl Plan {
    pub fn passes(self) -> u8 {
        self.levels * 2
    }

    /// Compute the largest pyramid that fits before allocating GPU resources.
    pub fn new(
        size: [u32; 2],
        device_max_dimension: u32,
        settings: Settings,
        budget: Budget,
    ) -> Result<Self, Skip> {
        let settings = settings.sanitized();
        if settings.intensity == 0.0 || settings.max_signal == 0.0 || budget.max_levels == 0 {
            return Err(Skip::Disabled);
        }
        if size.contains(&0) || size == [1, 1] {
            return Err(Skip::EmptyOrSinglePixel);
        }
        if size.iter().any(|&v| v > device_max_dimension) {
            return Err(Skip::DeviceLimits);
        }
        let pixels = |[w, h]: [u32; 2]| u64::from(w) * u64::from(h);
        let mut total = pixels(size);
        let mut level = size;
        let cap = if settings.scatter == 0.0 {
            1
        } else {
            MAX_LEVELS
        };
        let mut levels = 0;
        for _ in 0..cap.min(budget.max_levels).min(budget.max_passes / 2) {
            level = half(level);
            let Some(next) = total.checked_add(pixels(level)) else {
                break;
            };
            if next > budget.max_texture_bytes / BYTES_PER_PIXEL {
                break;
            }
            total = next;
            levels += 1;
            if level == [1, 1] {
                break;
            }
        }
        if levels == 0 {
            return Err(Skip::Budget);
        }
        Ok(Self {
            levels,
            texture_bytes: total * BYTES_PER_PIXEL,
        })
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
