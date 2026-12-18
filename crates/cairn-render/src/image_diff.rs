//! Pixel-level RGBA image diff utility for headless visual regression testing.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageDiffReport {
    pub total_pixels: usize,
    pub mismatched_pixels: usize,
    pub max_channel_delta: u8,
    pub mean_abs_error: f32,
}

impl ImageDiffReport {
    pub fn is_within_tolerance(&self, max_delta: u8, max_mismatched_ratio: f32) -> bool {
        if self.total_pixels == 0 {
            return true;
        }
        let ratio = self.mismatched_pixels as f32 / self.total_pixels as f32;
        self.max_channel_delta <= max_delta || ratio <= max_mismatched_ratio
    }
}

/// Compares two tightly packed RGBA8 buffers of identical length.
pub fn diff_rgba(a: &[u8], b: &[u8], channel_threshold: u8) -> Result<ImageDiffReport, String> {
    if a.len() != b.len() {
        return Err(format!(
            "Buffer size mismatch: {} bytes vs {} bytes",
            a.len(),
            b.len()
        ));
    }
    if !a.len().is_multiple_of(4) {
        return Err(format!(
            "Expected RGBA8 length multiple of 4, got {}",
            a.len()
        ));
    }
    let total_pixels = a.len() / 4;
    let mut mismatched = 0usize;
    let mut max_delta = 0u8;
    let mut sum_err = 0u64;

    for i in 0..total_pixels {
        let base = i * 4;
        let mut pixel_diff = false;
        for c in 0..4 {
            let d = a[base + c].abs_diff(b[base + c]);
            max_delta = max_delta.max(d);
            sum_err += d as u64;
            if d > channel_threshold {
                pixel_diff = true;
            }
        }
        if pixel_diff {
            mismatched += 1;
        }
    }

    let mean_abs_error = if total_pixels == 0 {
        0.0
    } else {
        sum_err as f32 / (total_pixels * 4) as f32
    };

    Ok(ImageDiffReport {
        total_pixels,
        mismatched_pixels: mismatched,
        max_channel_delta: max_delta,
        mean_abs_error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_rgba_detects_identical_and_changed_pixels() {
        let img_a = vec![10, 20, 30, 255, 100, 100, 100, 255];
        let same = diff_rgba(&img_a, &img_a, 0).unwrap();
        assert_eq!(same.mismatched_pixels, 0);
        assert_eq!(same.max_channel_delta, 0);

        let img_b = vec![10, 20, 30, 255, 110, 100, 100, 255];
        let report = diff_rgba(&img_a, &img_b, 2).unwrap();
        assert_eq!(report.total_pixels, 2);
        assert_eq!(report.mismatched_pixels, 1);
        assert_eq!(report.max_channel_delta, 10);
        assert!(!report.is_within_tolerance(5, 0.1));
        assert!(report.is_within_tolerance(10, 0.0));
    }
}
