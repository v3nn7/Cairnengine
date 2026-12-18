//! Reservoir-based Spatiotemporal Importance Resampling (ReSTIR) helpers.

const MAX_RANDOM_EXCLUSIVE: f32 = 1.0 - f32::EPSILON;

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn sanitize_random(random: f32) -> f32 {
    if random.is_finite() {
        random.clamp(0.0, MAX_RANDOM_EXCLUSIVE)
    } else {
        0.0
    }
}

/// Weighted reservoir storing a single resampled candidate light/sample index.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Reservoir {
    /// Selected sample (for example, a light index), or `None` if no valid sample was accepted.
    pub sample: Option<u32>,
    /// Cumulative sum of resampling weights (`w_sum`).
    pub weight_sum: f32,
    /// Total number of candidate samples observed (`M`).
    pub sample_count: u32,
    /// Finalized unbiased contribution weight (`W = w_sum / (M * p_hat)`).
    pub weight: f32,
}

impl Reservoir {
    /// Creates an empty reservoir.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if the reservoir holds no selected sample or has seen zero candidates.
    pub fn is_empty(&self) -> bool {
        self.sample.is_none() || self.sample_count == 0
    }

    /// Resets the reservoir back to an empty state.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Performs a single weighted reservoir sampling (WRS) update.
    ///
    /// Negative or non-finite weights are sanitized to `0.0`. `sample_count` is always
    /// incremented to account for the observed candidate. Returns `true` if `sample`
    /// replaced the current selection.
    pub fn update(&mut self, sample: u32, weight: f32, random: f32) -> bool {
        let w = sanitize_non_negative(weight);
        self.sample_count = self.sample_count.saturating_add(1);

        if w <= 0.0 {
            return false;
        }

        self.weight_sum += w;
        let accept = self.sample.is_none() || sanitize_random(random) * self.weight_sum < w;
        if accept {
            self.sample = Some(sample);
        }
        accept
    }

    /// Merges another finalized reservoir into `self` using `target_pdf` evaluated for
    /// `other.sample` at the receiving shading point.
    ///
    /// Returns `true` if `other.sample` became the selected sample in `self`.
    pub fn merge(&mut self, other: &Reservoir, target_pdf: f32, random: f32) -> bool {
        if other.sample_count == 0 {
            return false;
        }

        let pdf = sanitize_non_negative(target_pdf);
        let other_w = sanitize_non_negative(other.weight);
        let merged_weight = if other.sample.is_some() && pdf > 0.0 && other_w > 0.0 {
            pdf * other_w * other.sample_count as f32
        } else {
            0.0
        };

        self.sample_count = self.sample_count.saturating_add(other.sample_count);
        if merged_weight <= 0.0 {
            return false;
        }

        self.weight_sum += merged_weight;
        let accept =
            self.sample.is_none() || sanitize_random(random) * self.weight_sum < merged_weight;
        if accept {
            self.sample = other.sample;
        }
        accept
    }

    /// Finalizes and returns the unbiased contribution weight
    /// `W = w_sum / (sample_count * target_pdf)`.
    ///
    /// Sets `weight` to `0.0` if the reservoir is empty or `target_pdf` is non-positive/non-finite.
    pub fn finalize(&mut self, target_pdf: f32) -> f32 {
        let pdf = sanitize_non_negative(target_pdf);
        if self.sample.is_none()
            || self.sample_count == 0
            || pdf <= 0.0
            || !self.weight_sum.is_finite()
            || self.weight_sum <= 0.0
        {
            self.weight = 0.0;
            return 0.0;
        }

        let denom = self.sample_count as f32 * pdf;
        let w = if denom.is_finite() && denom > 0.0 {
            self.weight_sum / denom
        } else {
            0.0
        };
        self.weight = sanitize_non_negative(w);
        self.weight
    }

    /// Clamps `sample_count` to `max_samples`, scaling `weight_sum` proportionally to
    /// preserve the expected contribution weight across temporal reuse.
    pub fn clamp_sample_count(&mut self, max_samples: u32) {
        if max_samples == 0 {
            self.clear();
            return;
        }
        if self.sample_count > max_samples {
            let scale = max_samples as f32 / self.sample_count as f32;
            self.weight_sum *= scale;
            self.sample_count = max_samples;
        }
    }
}

/// Screen-space grid of [`Reservoir`]s for ReSTIR direct lighting reuse.
#[derive(Debug, Clone)]
pub struct RestirLighting {
    width: u32,
    height: u32,
    max_history_samples: u32,
    reservoirs: Vec<Reservoir>,
}

impl RestirLighting {
    /// Creates an empty ReSTIR reservoir grid. Dimensions are clamped to at least `1`.
    pub fn new(width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let count = (width as usize) * (height as usize);
        Self {
            width,
            height,
            max_history_samples: 20,
            reservoirs: vec![Reservoir::new(); count],
        }
    }

    /// Sets the maximum temporal history sample count (`M` clamp).
    pub fn with_max_history_samples(mut self, max_samples: u32) -> Self {
        self.max_history_samples = max_samples;
        self
    }

    /// Returns `(width, height)`.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns the total number of pixel reservoirs in the grid.
    pub fn pixel_count(&self) -> usize {
        self.reservoirs.len()
    }

    /// Returns the configured temporal history sample cap.
    pub fn max_history_samples(&self) -> u32 {
        self.max_history_samples
    }

    /// Returns the linear index for pixel `(x, y)`, or `None` if out of bounds.
    pub fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some((y as usize) * (self.width as usize) + (x as usize))
    }

    /// Returns an immutable reference to the reservoir at `(x, y)`.
    pub fn get(&self, x: u32, y: u32) -> Option<&Reservoir> {
        self.index(x, y).map(|i| &self.reservoirs[i])
    }

    /// Returns a mutable reference to the reservoir at `(x, y)`.
    pub fn get_mut(&mut self, x: u32, y: u32) -> Option<&mut Reservoir> {
        self.index(x, y).map(|i| &mut self.reservoirs[i])
    }

    /// Clears all pixel reservoirs.
    pub fn clear(&mut self) {
        for r in &mut self.reservoirs {
            r.clear();
        }
    }

    /// Counts how many pixel reservoirs currently hold a selected sample.
    pub fn active_reservoir_count(&self) -> usize {
        self.reservoirs.iter().filter(|r| !r.is_empty()).count()
    }

    /// Updates pixel `(x, y)` with a candidate sample using weighted reservoir sampling.
    pub fn update_pixel(&mut self, x: u32, y: u32, sample: u32, weight: f32, random: f32) -> bool {
        self.get_mut(x, y)
            .is_some_and(|r| r.update(sample, weight, random))
    }

    /// Merges `other` into the reservoir at pixel `(x, y)`.
    pub fn merge_pixel(
        &mut self,
        x: u32,
        y: u32,
        other: &Reservoir,
        target_pdf: f32,
        random: f32,
    ) -> bool {
        self.get_mut(x, y)
            .is_some_and(|r| r.merge(other, target_pdf, random))
    }

    /// Merges a history reservoir into pixel `(x, y)` after clamping its sample count
    /// to `max_history_samples`.
    pub fn combine_temporal(
        &mut self,
        x: u32,
        y: u32,
        previous: &Reservoir,
        target_pdf: f32,
        random: f32,
    ) -> bool {
        let mut clamped = *previous;
        clamped.clamp_sample_count(self.max_history_samples);
        self.merge_pixel(x, y, &clamped, target_pdf, random)
    }

    /// Finalizes the contribution weight at pixel `(x, y)`.
    pub fn finalize_pixel(&mut self, x: u32, y: u32, target_pdf: f32) -> f32 {
        self.get_mut(x, y).map_or(0.0, |r| r.finalize(target_pdf))
    }

    /// Finalizes every pixel reservoir with `target_pdf(x, y, sample)`.
    pub fn finalize_all<F>(&mut self, mut target_pdf: F)
    where
        F: FnMut(u32, u32, u32) -> f32,
    {
        for y in 0..self.height {
            for x in 0..self.width {
                let idx = (y as usize) * (self.width as usize) + (x as usize);
                let r = &mut self.reservoirs[idx];
                if let Some(sample) = r.sample {
                    let pdf = target_pdf(x, y, sample);
                    r.finalize(pdf);
                } else {
                    r.weight = 0.0;
                }
            }
        }
    }

    /// Combines two finalized reservoirs into a new finalized reservoir.
    pub fn merge_reservoirs(
        a: &Reservoir,
        b: &Reservoir,
        target_pdf_a: f32,
        target_pdf_b: f32,
        random: f32,
    ) -> Reservoir {
        let mut out = Reservoir::new();
        out.merge(a, target_pdf_a, 0.0);
        let chose_b = out.merge(b, target_pdf_b, random);
        let selected_pdf = if chose_b { target_pdf_b } else { target_pdf_a };
        out.finalize(selected_pdf);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservoir_update_tracks_weights_and_selection() {
        let mut r = Reservoir::new();
        assert!(r.is_empty());

        assert!(r.update(7, 2.0, 0.5));
        assert_eq!(r.sample, Some(7));
        assert_eq!(r.sample_count, 1);
        assert!((r.weight_sum - 2.0).abs() < 1e-6);

        // random * weight_sum = 0.9 * 5.0 = 4.5 >= 3.0 -> keep sample 7
        assert!(!r.update(12, 3.0, 0.9));
        assert_eq!(r.sample, Some(7));
        assert_eq!(r.sample_count, 2);
        assert!((r.weight_sum - 5.0).abs() < 1e-6);

        // random * weight_sum = 0.1 * 10.0 = 1.0 < 5.0 -> accept sample 42
        assert!(r.update(42, 5.0, 0.1));
        assert_eq!(r.sample, Some(42));
        assert_eq!(r.sample_count, 3);
        assert!((r.weight_sum - 10.0).abs() < 1e-6);
    }

    #[test]
    fn reservoir_update_sanitizes_invalid_weights() {
        let mut r = Reservoir::new();
        assert!(!r.update(1, -4.0, 0.0));
        assert!(!r.update(2, f32::NAN, 0.0));
        assert!(!r.update(3, f32::INFINITY, 0.0));
        assert_eq!(r.sample, None);
        assert_eq!(r.sample_count, 3);
        assert_eq!(r.weight_sum, 0.0);
        assert!(r.is_empty());
    }

    #[test]
    fn reservoir_finalize_computes_unbiased_weight() {
        let mut r = Reservoir::new();
        r.update(3, 2.0, 0.0);
        r.update(5, 6.0, 0.0); // weight_sum = 8.0, sample_count = 2

        let w = r.finalize(4.0); // 8.0 / (2 * 4.0) = 1.0
        assert!((w - 1.0).abs() < 1e-6);
        assert!((r.weight - 1.0).abs() < 1e-6);

        assert_eq!(r.finalize(0.0), 0.0);
        assert_eq!(r.weight, 0.0);
        assert_eq!(r.finalize(f32::NAN), 0.0);
        assert_eq!(r.weight, 0.0);
    }

    #[test]
    fn reservoir_merge_combines_counts_and_weights() {
        let mut a = Reservoir::new();
        a.update(1, 2.0, 0.0);
        a.update(2, 2.0, 0.0);
        a.finalize(2.0); // weight = 1.0, sample_count = 2

        let mut b = Reservoir::new();
        b.update(9, 6.0, 0.0);
        b.finalize(3.0); // weight = 2.0, sample_count = 1

        // Combined: b contributes target_pdf * b.weight * b.sample_count = 3 * 2 * 1 = 6.0
        let mut merged = a;
        let chose_b = merged.merge(&b, 3.0, 0.1);
        assert!(chose_b);
        assert_eq!(merged.sample, Some(9));
        assert_eq!(merged.sample_count, 3);
        assert!((merged.weight_sum - 10.0).abs() < 1e-6);

        let final_w = merged.finalize(3.0); // 10 / (3 * 3)
        assert!((final_w - (10.0 / 9.0)).abs() < 1e-5);
    }

    #[test]
    fn reservoir_clamp_sample_count_preserves_ratio() {
        let mut r = Reservoir::new();
        for i in 0..40 {
            r.update(i, 1.0, 0.99);
        }
        r.clamp_sample_count(20);
        assert_eq!(r.sample_count, 20);
        assert!((r.weight_sum - 20.0).abs() < 1e-5);

        r.clamp_sample_count(0);
        assert!(r.is_empty());
        assert_eq!(r.sample_count, 0);
        assert_eq!(r.weight_sum, 0.0);
    }

    #[test]
    fn restir_lighting_grid_operations_and_merge() {
        let mut grid = RestirLighting::new(4, 3).with_max_history_samples(2);
        assert_eq!(grid.dimensions(), (4, 3));
        assert_eq!(grid.pixel_count(), 12);
        assert_eq!(grid.active_reservoir_count(), 0);
        assert!(grid.get(4, 0).is_none());

        assert!(grid.update_pixel(1, 2, 5, 4.0, 0.0));
        assert_eq!(grid.active_reservoir_count(), 1);
        let w = grid.finalize_pixel(1, 2, 2.0);
        assert!((w - 2.0).abs() < 1e-6);

        let mut prev = Reservoir::new();
        for _ in 0..6 {
            prev.update(8, 2.0, 0.0);
        }
        prev.finalize(2.0); // weight = 1.0, sample_count = 6 -> clamped to 2

        assert!(grid.combine_temporal(1, 2, &prev, 2.0, 0.0));
        let r = grid.get(1, 2).unwrap();
        assert_eq!(r.sample, Some(8));
        assert_eq!(r.sample_count, 3); // 1 current + 2 clamped history

        let mut a = Reservoir::new();
        a.update(1, 4.0, 0.0);
        a.finalize(2.0);

        let mut b = Reservoir::new();
        b.update(2, 4.0, 0.0);
        b.finalize(2.0);

        let combined = RestirLighting::merge_reservoirs(&a, &b, 2.0, 2.0, 0.25);
        assert_eq!(combined.sample, Some(2));
        assert_eq!(combined.sample_count, 2);
        assert!((combined.weight - 2.0).abs() < 1e-6);

        grid.finalize_all(|_x, _y, sample| if sample == 8 { 2.0 } else { 1.0 });
        assert!(grid.get(1, 2).unwrap().weight > 0.0);
        assert_eq!(grid.get(0, 0).unwrap().weight, 0.0);

        grid.clear();
        assert_eq!(grid.active_reservoir_count(), 0);
    }
}
