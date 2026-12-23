//! Versioned, stateless biome overlay on the unedited voxel surface.
//! Only the CPU classifies columns. Rendering filters the already blended parameters.

use crate::{voxel_chunk::CHUNK_SIZE, voxel_terrain::surface_height};

/// Include this and voxel_terrain::GENERATOR_VERSION in derived cache keys.
pub const BIOME_VERSION: u16 = 1;
pub const BIOME_WGSL: &str = include_str!("biome.wgsl");
pub const MAP_SIDE: usize = CHUNK_SIZE + 2;
const AREA: usize = MAP_SIDE * MAP_SIDE;
const FULL: u32 = u16::MAX as u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Biome {
    Grassland,
    Forest,
    Desert,
    Wetland,
    Tundra,
    Alpine,
}

impl Biome {
    pub const ALL: [Self; 6] = [
        Self::Grassland,
        Self::Forest,
        Self::Desert,
        Self::Wetland,
        Self::Tundra,
        Self::Alpine,
    ];

    /// Linear RGB reflectance, perceptual roughness and vegetation cover (UNORM8).
    fn profile(self) -> [u8; 5] {
        match self {
            Self::Grassland => [57, 94, 24, 212, 175],
            Self::Forest => [12, 47, 17, 230, 243],
            Self::Desert => [189, 126, 52, 224, 8],
            Self::Wetland => [10, 54, 48, 106, 149],
            Self::Tundra => [88, 95, 78, 201, 49],
            Self::Alpine => [191, 211, 226, 172, 0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BiomeSample {
    /// Relative moisture, 0 (dry) to 255 (saturated).
    pub moisture: u8,
    /// Relative temperature after elevation cooling, 0 (cold) to 255 (hot).
    pub temperature: u8,
    /// Highest generated solid cell, including the original seed's exact relief.
    pub surface_y: i32,
    weights: [u16; Biome::ALL.len()],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceParameters {
    pub linear_rgb: [u8; 3],
    pub roughness: u8,
    pub vegetation: u8,
}

impl BiomeSample {
    /// Fixed-point shares sum to 65535. Floating point is only a convenience at the API boundary.
    #[must_use]
    pub fn weight(&self, biome: Biome) -> f32 {
        f32::from(self.weights[biome as usize]) / FULL as f32
    }

    /// For labels and gameplay queries. Render the blended surface instead.
    #[must_use]
    pub fn dominant(&self) -> Biome {
        let mut best = Biome::Grassland;
        for biome in Biome::ALL {
            if self.weights[biome as usize] > self.weights[best as usize] {
                best = biome;
            }
        }
        best
    }

    /// Blend before rounding so narrow transitions retain their contributions.
    #[must_use]
    pub fn parameters(&self) -> SurfaceParameters {
        let mut total = [0_u32; 5];
        for biome in Biome::ALL {
            let w = u32::from(self.weights[biome as usize]);
            for (sum, value) in total.iter_mut().zip(biome.profile()) {
                *sum += w * u32::from(value);
            }
        }
        let [r, g, b, roughness, vegetation] = total.map(|v| ((v + FULL / 2) / FULL) as u8);
        SurfaceParameters {
            linear_rgb: [r, g, b],
            roughness,
            vegetation,
        }
    }
}

// Use the existing revision-one field at two independent spatial scales. Interpolate
// the coarse cells before quantizing, including on the negative side of the origin.
// Steps are 3 and 5, leaving room for ix + 1 and iz + 1 even at i32::MAX.
fn climate(seed: u64, x: i32, z: i32, step: i32, gain: i32) -> i32 {
    let (ix, iz) = (x.div_euclid(step), z.div_euclid(step));
    let (dx, dz) = (x.rem_euclid(step), z.rem_euclid(step));
    let row = |j| (step - dx) * surface_height(seed, ix, j) + dx * surface_height(seed, ix + 1, j);
    let area = step * step;
    let value = (step - dz) * row(iz) + dz * row(iz + 1);
    128 + ((value - 15 * area) * gain + area / 2).div_euclid(area)
}

// Integer smoothstep, rounded once to UNORM16.
fn ramp(value: i32, lo: i32, hi: i32) -> u32 {
    let x = (value.clamp(lo, hi) - lo) as u64;
    let d = (hi - lo) as u64;
    let span = d * d * d;
    ((x * x * (3 * d - 2 * x) * u64::from(FULL) + span / 2) / span) as u32
}

fn portion(total: u32, share: u32) -> u32 {
    (total * share + FULL / 2) / FULL
}

fn classify(moisture: u8, temperature: u8, surface_y: i32) -> BiomeSample {
    let m = i32::from(moisture);
    let t = i32::from(temperature);
    // Each band takes a fraction of what remains. Residual mass belongs to grassland.
    let mut weights = [0; Biome::ALL.len()];
    let mut remaining = FULL;
    for (biome, share) in [
        (Biome::Alpine, ramp(surface_y, 28, 43)),
        (Biome::Tundra, FULL - ramp(t, 43, 105)),
        (
            Biome::Wetland,
            portion(ramp(m, 145, 218), FULL - ramp(surface_y, -2, 15)),
        ),
        (
            Biome::Desert,
            portion(ramp(t, 123, 194), FULL - ramp(m, 50, 111)),
        ),
        (Biome::Forest, ramp(m, 103, 179)),
    ] {
        let w = portion(remaining, share);
        weights[biome as usize] = w as u16;
        remaining -= w;
    }
    weights[Biome::Grassland as usize] = remaining as u16;
    BiomeSample {
        moisture,
        temperature,
        surface_y,
        weights,
    }
}

/// Sample a world column in signed cell coordinates, independent of residency and edits.
#[must_use]
pub fn sample(seed: u64, x: i32, z: i32) -> BiomeSample {
    let y = surface_height(seed, x, z);
    let moisture = climate(seed ^ 0xc197_5d2a_b841_3fe6, x, z, 3, 7);
    let temperature = climate(seed ^ 0x763d_94f1_2ca8_b057, x, z, 5, 6) - 3 * (y - 15);
    classify(
        moisture.clamp(0, 255) as u8,
        temperature.clamp(0, 255) as u8,
        y,
    )
}

/// Two contiguous RGBA8Unorm array layers, one texel per cell plus one halo on every side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiomeMap {
    layers: [[[u8; 4]; AREA]; 2],
}

impl BiomeMap {
    /// One map per horizontal chunk. Outside signed world space only the halo is clamped.
    #[must_use]
    pub fn for_chunk(seed: u64, [cx, cz]: [i32; 2]) -> Option<Self> {
        let edge = CHUNK_SIZE as i32;
        let ox = cx.checked_mul(edge)?;
        let oz = cz.checked_mul(edge)?;
        let mut map = Self {
            layers: [[[0; 4]; AREA]; 2],
        };
        for i in 0..AREA {
            let x = ox.saturating_add((i % MAP_SIDE) as i32 - 1);
            let z = oz.saturating_add((i / MAP_SIDE) as i32 - 1);
            let s = sample(seed, x, z);
            let p = s.parameters();
            let [r, g, b] = p.linear_rgb;
            // Revision one's inclusive height range is -17..=47.
            let elevation = (((s.surface_y + 17) * 255 + 32) / 64) as u8;
            map.layers[0][i] = [s.moisture, s.temperature, elevation, p.vegetation];
            map.layers[1][i] = [r, g, b, p.roughness];
        }
        Some(map)
    }

    /// Layer 0: moisture, temperature, elevation, vegetation. Layer 1: linear RGB, roughness.
    /// X runs fastest, rows advance along +Z. Suitable for a single queue.write_texture upload.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        self.layers.as_flattened().as_flattened()
    }
}

#[cfg(test)]
mod tests;
