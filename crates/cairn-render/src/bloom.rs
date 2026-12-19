//! Bloom mip pyramid descriptor calculator and soft-knee threshold filter.

/// Descriptor for a single mip level in a [`BloomPyramid`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BloomMip {
    /// Zero-based index within the bloom pyramid (0 is the largest bloom mip).
    pub level: u32,
    /// Mip width in texels.
    pub width: u32,
    /// Mip height in texels.
    pub height: u32,
    /// Reciprocal dimensions `[1.0 / width, 1.0 / height]` for shader taps.
    pub texel_size: [f32; 2],
}

impl BloomMip {
    /// Total number of texels in this mip level.
    pub const fn pixel_count(&self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

/// Configuration for bloom thresholding and mip pyramid generation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BloomParams {
    /// Luminance value at which bloom extraction begins.
    pub threshold: f32,
    /// Half-width of the smooth quadratic knee transition around `threshold`.
    pub knee: f32,
    /// Final composite blend strength for the upsampled bloom texture.
    pub intensity: f32,
    /// Maximum number of mip levels in the downsample/upsample chain.
    pub max_mips: u32,
}

impl Default for BloomParams {
    fn default() -> Self {
        Self {
            threshold: 1.0,
            knee: 0.5,
            intensity: 0.04,
            max_mips: 6,
        }
    }
}

impl BloomParams {
    /// Evaluates the soft-knee threshold curve for a given HDR luminance.
    pub fn soft_threshold(&self, luminance: f32) -> f32 {
        soft_threshold(luminance, self.threshold, self.knee)
    }

    /// Packs the prefilter curve constants `[threshold, threshold - knee, 2 * knee, 0.25 / (knee + eps)]`
    /// for upload to a GPU uniform buffer.
    pub fn filter_curve(&self) -> [f32; 4] {
        let threshold = self.threshold.max(0.0);
        let knee = self.knee.max(0.0);
        let inv = if knee > 0.0 {
            0.25 / (knee + 1e-5)
        } else {
            0.0
        };
        [threshold, threshold - knee, 2.0 * knee, inv]
    }
}

/// Computes the soft-knee bloom excess luminance for an input HDR `luminance`.
///
/// Uses the standard quadratic knee curve:
/// - For `luminance <= threshold - knee`, returns `0.0`.
/// - For `threshold - knee < luminance < threshold + knee`, smoothly ramps up via a quadratic.
/// - For `luminance >= threshold + knee`, returns `luminance - threshold`.
/// - When `knee <= 0.0`, degenerates to a hard threshold `(luminance - threshold).max(0.0)`.
pub fn soft_threshold(luminance: f32, threshold: f32, knee: f32) -> f32 {
    if !luminance.is_finite() || luminance <= 0.0 {
        return 0.0;
    }
    let threshold = if threshold.is_finite() {
        threshold.max(0.0)
    } else {
        0.0
    };
    let knee = if knee.is_finite() { knee.max(0.0) } else { 0.0 };

    if knee == 0.0 {
        return (luminance - threshold).max(0.0);
    }

    let soft = (luminance - threshold + knee).clamp(0.0, 2.0 * knee);
    let soft_term = (soft * soft) / (4.0 * knee + 1e-5);
    soft_term.max(luminance - threshold).max(0.0)
}

/// Half-resolution mip chain descriptor for progressive downsample/upsample bloom.
#[derive(Debug, Clone, PartialEq)]
pub struct BloomPyramid {
    base_width: u32,
    base_height: u32,
    mips: Vec<BloomMip>,
}

impl BloomPyramid {
    /// Builds a half-resolution bloom mip chain from a source target of size `(width, height)`.
    ///
    /// Mip 0 has dimensions `((width / 2).max(1), (height / 2).max(1))`, and each subsequent
    /// level halves both axes until either `max_mips` levels are generated or both axes reach `1`.
    /// Returns an empty pyramid if `width == 0`, `height == 0`, or `max_mips == 0`.
    pub fn new(width: u32, height: u32, max_mips: u32) -> Self {
        Self::with_min_extent(width, height, max_mips, 1)
    }

    /// Builds a bloom mip chain stopping once the next mip would fall below `min_extent`
    /// on both axes (or after reaching `max_mips`).
    pub fn with_min_extent(width: u32, height: u32, max_mips: u32, min_extent: u32) -> Self {
        let mut mips = Vec::new();
        if width == 0 || height == 0 || max_mips == 0 {
            return Self {
                base_width: width,
                base_height: height,
                mips,
            };
        }

        let min_extent = min_extent.max(1);
        let mut w = (width / 2).max(1);
        let mut h = (height / 2).max(1);

        for level in 0..max_mips {
            mips.push(BloomMip {
                level,
                width: w,
                height: h,
                texel_size: [1.0 / w as f32, 1.0 / h as f32],
            });

            if w <= min_extent && h <= min_extent {
                break;
            }

            let next_w = (w / 2).max(1);
            let next_h = (h / 2).max(1);
            if next_w == w && next_h == h {
                break;
            }
            if next_w < min_extent && next_h < min_extent {
                break;
            }
            w = next_w;
            h = next_h;
        }

        Self {
            base_width: width,
            base_height: height,
            mips,
        }
    }

    /// Source framebuffer width used to build this pyramid.
    pub const fn base_width(&self) -> u32 {
        self.base_width
    }

    /// Source framebuffer height used to build this pyramid.
    pub const fn base_height(&self) -> u32 {
        self.base_height
    }

    /// Number of mip levels in the pyramid.
    pub fn mip_count(&self) -> u32 {
        self.mips.len() as u32
    }

    /// Returns `true` if no mip levels were generated.
    pub fn is_empty(&self) -> bool {
        self.mips.is_empty()
    }

    /// All mip level descriptors ordered from largest (level 0) to smallest.
    pub fn mips(&self) -> &[BloomMip] {
        &self.mips
    }

    /// Returns the descriptor for `level`, if it exists.
    pub fn mip(&self, level: u32) -> Option<&BloomMip> {
        self.mips.get(level as usize)
    }

    /// Total number of texels summed across every mip level in the pyramid.
    pub fn total_pixels(&self) -> u64 {
        self.mips.iter().map(BloomMip::pixel_count).sum()
    }

    /// Returns the maximum number of half-res mip levels needed to reach 1x1 from `(width, height)`.
    pub fn max_possible_mips(width: u32, height: u32) -> u32 {
        if width == 0 || height == 0 {
            return 0;
        }
        let max_dim = (width / 2).max(height / 2).max(1);
        u32::BITS - max_dim.leading_zeros()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pyramid_1080p_six_mips() {
        let p = BloomPyramid::new(1920, 1080, 6);
        assert_eq!(p.base_width(), 1920);
        assert_eq!(p.base_height(), 1080);
        assert_eq!(p.mip_count(), 6);
        assert!(!p.is_empty());

        let expected = [
            (960, 540),
            (480, 270),
            (240, 135),
            (120, 67),
            (60, 33),
            (30, 16),
        ];
        for (i, (w, h)) in expected.into_iter().enumerate() {
            let mip = p.mip(i as u32).unwrap();
            assert_eq!(mip.level, i as u32);
            assert_eq!(mip.width, w);
            assert_eq!(mip.height, h);
            assert!((mip.texel_size[0] - 1.0 / w as f32).abs() < 1e-7);
            assert!((mip.texel_size[1] - 1.0 / h as f32).abs() < 1e-7);
        }
        assert!(p.mip(6).is_none());
    }

    #[test]
    fn pyramid_zero_dimensions_or_mips_is_empty() {
        assert!(BloomPyramid::new(0, 1080, 6).is_empty());
        assert!(BloomPyramid::new(1920, 0, 6).is_empty());
        assert!(BloomPyramid::new(1920, 1080, 0).is_empty());
        assert_eq!(BloomPyramid::max_possible_mips(0, 100), 0);
    }

    #[test]
    fn pyramid_stops_at_one_by_one() {
        let p = BloomPyramid::new(16, 8, 20);
        assert_eq!(p.mip_count(), 4);
        assert_eq!((p.mip(0).unwrap().width, p.mip(0).unwrap().height), (8, 4));
        assert_eq!((p.mip(1).unwrap().width, p.mip(1).unwrap().height), (4, 2));
        assert_eq!((p.mip(2).unwrap().width, p.mip(2).unwrap().height), (2, 1));
        assert_eq!((p.mip(3).unwrap().width, p.mip(3).unwrap().height), (1, 1));
        assert_eq!(BloomPyramid::max_possible_mips(16, 8), 4);
    }

    #[test]
    fn pyramid_respects_min_extent() {
        let p = BloomPyramid::with_min_extent(1024, 1024, 10, 64);
        let dims: Vec<(u32, u32)> = p.mips().iter().map(|m| (m.width, m.height)).collect();
        assert_eq!(dims, vec![(512, 512), (256, 256), (128, 128), (64, 64)]);
    }

    #[test]
    fn pyramid_total_pixels_matches_sum() {
        let p = BloomPyramid::new(64, 64, 3);
        // 32*32 + 16*16 + 8*8 = 1024 + 256 + 64 = 1344
        assert_eq!(p.total_pixels(), 1344);
    }

    #[test]
    fn soft_threshold_below_knee_is_zero() {
        assert_eq!(soft_threshold(0.0, 1.0, 0.5), 0.0);
        assert_eq!(soft_threshold(0.5, 1.0, 0.5), 0.0);
        assert_eq!(soft_threshold(-1.0, 1.0, 0.5), 0.0);
        assert_eq!(soft_threshold(f32::NAN, 1.0, 0.5), 0.0);
    }

    #[test]
    fn soft_threshold_above_knee_is_linear() {
        let threshold = 1.0;
        let knee = 0.5;
        assert!((soft_threshold(1.5, threshold, knee) - 0.5).abs() < 1e-4);
        assert!((soft_threshold(2.5, threshold, knee) - 1.5).abs() < 1e-6);
        assert!((soft_threshold(10.0, threshold, knee) - 9.0).abs() < 1e-6);
    }

    #[test]
    fn soft_threshold_hard_when_knee_zero() {
        assert_eq!(soft_threshold(0.99, 1.0, 0.0), 0.0);
        assert_eq!(soft_threshold(1.0, 1.0, 0.0), 0.0);
        assert!((soft_threshold(1.75, 1.0, 0.0) - 0.75).abs() < 1e-6);
    }

    #[test]
    fn soft_threshold_is_monotonic_and_smooth_in_knee() {
        let threshold = 1.0;
        let knee = 0.5;
        let mut prev = 0.0;
        for i in 0..=400 {
            let lum = i as f32 * 0.01;
            let val = soft_threshold(lum, threshold, knee);
            assert!(
                val >= prev - 1e-6,
                "non-monotonic at lum={lum}: {val} < {prev}"
            );
            prev = val;
        }
        // At exactly threshold, quadratic knee yields ~knee / 4.
        let at_thresh = soft_threshold(threshold, threshold, knee);
        assert!((at_thresh - knee * 0.25).abs() < 1e-4);
    }

    #[test]
    fn bloom_params_helpers() {
        let params = BloomParams::default();
        assert_eq!(
            params.soft_threshold(2.0),
            soft_threshold(2.0, params.threshold, params.knee)
        );
        let curve = params.filter_curve();
        assert_eq!(curve[0], 1.0);
        assert_eq!(curve[1], 0.5);
        assert_eq!(curve[2], 1.0);
        assert!((curve[3] - 0.5).abs() < 1e-4);
    }
}
