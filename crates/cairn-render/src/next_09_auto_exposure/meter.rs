//! CPU metering reference and the settings shared with the compute pass.
//! This file also runs standalone with `rustc --edition=2024 --test meter.rs`.

/// Centers are spaced 1/8 stop apart, from -16 through +15.875 log2(Y).
pub const BIN_COUNT: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Fractional ranks of the retained interval among positive luminances.
    pub low_percentile: f32,
    pub high_percentile: f32,
    /// Target scene-linear luminance after applying automatic exposure.
    pub middle_gray: f32,
    /// Bounds on the automatic component, before manual EV compensation.
    pub min_ev: f32,
    pub max_ev: f32,
    /// Time in seconds to close half the EV gap on entering a darker scene.
    pub brighten_half_life: f32,
    /// Time in seconds to close half the EV gap on entering a brighter scene.
    pub darken_half_life: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            low_percentile: 0.02,
            high_percentile: 0.98,
            middle_gray: 0.18,
            min_ev: -6.0,
            max_ev: 6.0,
            brighten_half_life: 0.6,
            darken_half_life: 0.2,
        }
    }
}

impl Settings {
    pub fn sanitized(mut self) -> Self {
        let defaults = Self::default();
        if !(self.low_percentile >= 0.0
            && self.high_percentile <= 1.0
            && self.high_percentile - self.low_percentile >= 0.001)
        {
            self.low_percentile = defaults.low_percentile;
            self.high_percentile = defaults.high_percentile;
        }
        if !(self.middle_gray > 0.0 && self.middle_gray <= 1.0) {
            self.middle_gray = defaults.middle_gray;
        }
        if !(self.min_ev.is_finite() && self.max_ev.is_finite() && self.min_ev <= self.max_ev) {
            self.min_ev = defaults.min_ev;
            self.max_ev = defaults.max_ev;
        }
        self.min_ev = self.min_ev.clamp(-16.0, 16.0);
        self.max_ev = self.max_ev.clamp(-16.0, 16.0);
        if !self.brighten_half_life.is_finite() || self.brighten_half_life < 0.0 {
            self.brighten_half_life = defaults.brighten_half_life;
        }
        if !self.darken_half_life.is_finite() || self.darken_half_life < 0.0 {
            self.darken_half_life = defaults.darken_half_life;
        }
        self
    }

    // Evaluate once on the host, including for GPU metering. exp_m1 avoids
    // subtracting nearly equal numbers when dt is small relative to half-life.
    pub(crate) fn weights(self, dt_seconds: f32) -> [f32; 2] {
        let step = |half_life: f32| {
            if !dt_seconds.is_finite() || dt_seconds <= 0.0 {
                0.0
            } else if half_life == 0.0 {
                1.0
            } else {
                -(-std::f32::consts::LN_2 * dt_seconds / half_life).exp_m1()
            }
        };
        [step(self.brighten_half_life), step(self.darken_half_life)]
    }
}

/// One histogram per frame. RGB is scene-linear Rec.709. Alpha is ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    pub bins: [u32; BIN_COUNT],
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            bins: [0; BIN_COUNT],
        }
    }
}

impl Histogram {
    pub fn from_rgba(pixels: &[[f32; 4]]) -> Self {
        let mut histogram = Self::default();
        for &[r, g, b, _] in pixels {
            if !(r.is_finite() && g.is_finite() && b.is_finite()) {
                continue;
            }
            let y = 0.2126 * r.max(0.0) + 0.7152 * g.max(0.0) + 0.0722 * b.max(0.0);
            if y > 0.0 {
                // Rust's float-to-usize cast saturates below zero.
                let index = ((y.log2() * 8.0 + 128.5) as usize).min(BIN_COUNT - 1);
                histogram.bins[index] = histogram.bins[index].saturating_add(1);
            }
        }
        histogram
    }

    /// Weighted mean of bin centers in log2 space, with partial edge bins.
    fn mean_log2(&self, settings: Settings) -> Option<f32> {
        let total: f64 = self.bins.iter().copied().map(f64::from).sum();
        if total == 0.0 {
            return None;
        }
        let low = total * f64::from(settings.low_percentile);
        let high = total * f64::from(settings.high_percentile);
        let mut begin: f64 = 0.0;
        let mut sum = 0.0;
        for (i, &count) in self.bins.iter().enumerate() {
            let end = begin + f64::from(count);
            let weight = (end.min(high) - begin.max(low)).max(0.0);
            sum += weight * (i as f64 - 128.0) / 8.0;
            begin = end;
        }
        Some((sum / (high - low)) as f32)
    }
}

/// Persistent CPU history for one camera. Use a fresh default after a cut.
/// Returned EV is additive to the existing manual EV, once per frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExposureHistory {
    ev: Option<f32>,
}

impl ExposureHistory {
    /// Acquire immediately on the first valid frame. Empty frames hold the
    /// previous EV (zero before acquisition). Bounds take effect immediately.
    pub fn update(&mut self, histogram: &Histogram, settings: Settings, dt_seconds: f32) -> f32 {
        let s = settings.sanitized();
        let limit = |ev: f32| ev.clamp(s.min_ev, s.max_ev);
        self.ev = self.ev.map(limit);
        if let Some(mean) = histogram.mean_log2(s) {
            let target = limit(s.middle_gray.log2() - mean);
            let previous = self.ev.unwrap_or(target);
            let [brighten, darken] = s.weights(dt_seconds);
            let weight = if target > previous { brighten } else { darken };
            self.ev = Some(limit(previous + (target - previous) * weight));
        }
        self.ev.unwrap_or(0.0)
    }
}

#[cfg(test)]
#[path = "meter_tests.rs"]
mod tests;
