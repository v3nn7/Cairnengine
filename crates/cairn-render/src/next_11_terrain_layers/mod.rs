//! Four-layer terrain material for the opaque forward pass. See README.md.
//! Slot order follows LandscapeSculptorModel: grass, rock, sand, snow.

mod gpu;
pub use gpu::{bind, layout};

/// Append once to the scene shader. Uses bindings 7..=10 of material group 2.
pub const WGSL: &str = include_str!("terrain.wgsl");

/// Five vec4 rows matching TerrainParams in WGSL, suitable for uniform upload.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainParams([[f32; 4]; 5]);

impl Default for TerrainParams {
    fn default() -> Self {
        Self::new(
            [-3.0, 0.0, 28.0, 36.0],
            [30.0, 55.0],
            [0.5, 0.25, 0.75, 0.5],
            [0.86, 0.72, 0.91, 0.78],
            2.0,
        )
        .expect("valid terrain defaults")
    }
}

impl TerrainParams {
    /// Elevation is [sand end of full coverage, grass start, snow start, full snow].
    /// Rock fades in from the first to the second slope angle measured from flat.
    /// One stop doubles the relative weight of a high texel versus a low one.
    pub fn new(
        elevation: [f32; 4],
        rock_degrees: [f32; 2],
        repeats_per_unit: [f32; 4],
        roughness: [f32; 4],
        height_stops: f32,
    ) -> Result<Self, &'static str> {
        let ramp = |a: f32, b: f32| a < b && (b - a).is_normal();
        let [a, b, c, d] = elevation;
        if !ramp(a, b) || b > c || !ramp(c, d) {
            return Err("terrain elevations must form two ordered, finite ramps");
        }
        let [begin, end] = rock_degrees;
        // The cosine decreases with slope. Avoid per-fragment acos and reject
        // angles that round to the same cosine before they reach smoothstep.
        let flat = begin.to_radians().cos();
        let steep = end.to_radians().cos().max(0.0);
        if !(0.0 <= begin && begin < end && end <= 90.0 && ramp(steep, flat)) {
            return Err("rock needs a resolvable slope interval in 0..=90 degrees");
        }
        if !repeats_per_unit.iter().all(|&x| x > 0.0 && x.is_normal()) {
            return Err("texture frequencies must be positive and finite");
        }
        if !roughness.iter().all(|x| (0.04..=1.0).contains(x)) {
            return Err("perceptual roughness must be in [0.04, 1]");
        }
        if !(0.0..=8.0).contains(&height_stops) {
            return Err("texture height contrast must be in [0, 8] stops");
        }
        Ok(Self([
            elevation,
            [steep, flat, height_stops, 0.0],
            repeats_per_unit,
            roughness,
            [0.0, 0.0, 1.0, 0.0],
        ]))
    }

    /// Grid vertex (0, 0) is centered at origin_xz. Both axes use the same spacing.
    pub fn with_paint(
        mut self,
        origin_xz: [f32; 2],
        cell_size: f32,
        opacity: f32,
    ) -> Result<Self, &'static str> {
        if !origin_xz.iter().all(|x| x.is_finite())
            || !(cell_size > 0.0 && cell_size.recip().is_normal())
            || !(0.0..=1.0).contains(&opacity)
        {
            return Err("invalid paint origin, cell size or opacity");
        }
        self.0[4] = [origin_xz[0], origin_xz[1], cell_size.recip(), opacity];
        Ok(self)
    }

    pub fn uniform(&self) -> &[[f32; 4]; 5] {
        &self.0
    }

    /// CPU reference for tooling, given a unit geometric normal's Y component,
    /// sampled paint RGBA and the four projected texture alpha values.
    pub fn weights(
        &self,
        world_y: f32,
        normal_y: f32,
        paint: [f32; 4],
        heights: [f32; 4],
    ) -> Result<[f32; 4], &'static str> {
        if !world_y.is_finite()
            || !normal_y.is_finite()
            || !paint
                .iter()
                .chain(&heights)
                .all(|v| (0.0..=1.0).contains(v))
        {
            return Err("non-finite terrain sample or channel outside [0, 1]");
        }
        let smooth = |a: f32, b: f32, x: f32| {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let [a, b, c, d] = self.0[0];
        let [steep, flat, stops, _] = self.0[1];
        let soil = smooth(steep, flat, normal_y);
        let grass = smooth(a, b, world_y);
        let snow = smooth(c, d, world_y);
        let automatic = [
            soil * (grass - snow),
            1.0 - soil,
            soil * (1.0 - grass),
            soil * snow,
        ];
        let sum = paint.iter().sum::<f32>();
        let opacity = self.0[4][3];
        let mut weights = [0.0; 4];
        for i in 0..4 {
            let coverage =
                automatic[i] * (1.0 - opacity * sum.min(1.0)) + paint[i] * (opacity / sum.max(1.0));
            weights[i] = coverage * ((heights[i] - 1.0) * stops).exp2();
        }
        let total = weights.iter().sum::<f32>();
        Ok(weights.map(|w| w / total))
    }
}

/// Interleave four row-major editor channels into linear RGBA8 texels.
/// Cumulative rounding keeps normalized cells at exactly 255 across channels.
pub fn pack_splat(
    width: u32,
    depth: u32,
    layers: [&[f32]; 4],
) -> Result<Vec<[u8; 4]>, &'static str> {
    let count = (width as usize)
        .checked_mul(depth as usize)
        .ok_or("paint grid overflows usize")?;
    if count == 0 || layers.iter().any(|values| values.len() != count) {
        return Err("paint channels must match the nonempty grid");
    }
    let mut result = Vec::with_capacity(count);
    for i in 0..count {
        let cell = layers.map(|v| v[i]);
        if !cell.iter().all(|v| (0.0..=1.0).contains(v)) {
            return Err("paint channels must be in [0, 1]");
        }
        let scale = 255.0 / cell.iter().sum::<f32>().max(1.0);
        let mut cumulative = 0.0;
        let mut previous = 0;
        result.push(cell.map(|value| {
            cumulative += value;
            let next = (cumulative * scale).round() as u8;
            let channel = next - previous;
            previous = next;
            channel
        }));
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
