//! Deterministic voxel terrain, generator revision 1. Fixed-point lattice sampling deliberately
//! avoids platform RNGs, floating-point noise and neighbour/load-order dependence.

use crate::voxel_chunk::{AIR_ID, CHUNK_SIZE, VoxelChunk, VoxelId};

/// Fixed palette of this generator; custom edits may use any other u16 ID.
pub const STONE: VoxelId = 1;
pub const SOIL: VoxelId = 2;
pub const GRASS: VoxelId = 3;
pub const GENERATOR_VERSION: u16 = 1;
const EDGE: i32 = CHUNK_SIZE as i32;
const MIN_SURFACE: i32 = -17;
const MAX_SURFACE: i32 = 47;

fn lattice(seed: u64, x: i64, z: i64) -> i64 {
    let v = seed
        ^ (x as u64).wrapping_mul(0x9e3779b97f4a7c15)
        ^ (z as u64).wrapping_mul(0x6eed0e9da4d94a4f);
    let v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    let v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
    (((v ^ (v >> 31)) >> 56) as i64) - 128
}
fn noise(seed: u64, x: i64, z: i64, period: i64) -> i64 {
    const ONE: i64 = 65536;
    let i = x.div_euclid(period);
    let j = z.div_euclid(period);
    let smooth = |t: i64| t * t * (3 * period - 2 * t) * ONE / (period * period * period);
    let tx = smooth(x.rem_euclid(period));
    let tz = smooth(z.rem_euclid(period));
    let lerp = |a: i64, b: i64, t: i64| a + (b - a) * t / ONE;
    lerp(
        lerp(lattice(seed, i, j), lattice(seed, i + 1, j), tx),
        lerp(lattice(seed, i, j + 1), lattice(seed, i + 1, j + 1), tx),
        tz,
    )
}

/// Stateless terrain surface in integer world cells; revision is part of every world save.
#[must_use]
pub fn surface_height(seed: u64, x: i32, z: i32) -> i32 {
    let x = i64::from(x);
    let z = i64::from(z);
    (16 + noise(seed, x, z, 64).div_euclid(5)
        + noise(seed ^ 0x517cc1b727220a95, x, z, 16).div_euclid(20)) as i32
}
/// Surface heights of one chunk footprint, `x + z * CHUNK_SIZE`.
fn chunk_heights(seed: u64, ox: i32, oz: i32) -> [i32; CHUNK_SIZE * CHUNK_SIZE] {
    let mut heights = [0; CHUNK_SIZE * CHUNK_SIZE];
    let done = cairn_blood::kernels()
        .is_some_and(|k| k.terrain_heights(seed, [ox, oz], CHUNK_SIZE as u32, &mut heights));
    if !done {
        for (i, height) in heights.iter_mut().enumerate() {
            let (x, z) = (i % CHUNK_SIZE, i / CHUNK_SIZE);
            *height = surface_height(seed, ox + x as i32, oz + z as i32);
        }
    }
    heights
}
#[inline]
fn column(y: i32, height: i32) -> VoxelId {
    if y > height {
        AIR_ID
    } else if y == height {
        GRASS
    } else if y >= height - 3 {
        SOIL
    } else {
        STONE
    }
}
/// Samples the unedited world, whether or not its chunk is resident.
#[must_use]
pub fn base_voxel(seed: u64, [x, y, z]: [i32; 3]) -> VoxelId {
    if y > MAX_SURFACE {
        AIR_ID
    } else if y < MIN_SURFACE - 3 {
        STONE
    } else {
        column(y, surface_height(seed, x, z))
    }
}

/// Origin supplied by the streamer is representable through origin + EDGE - 1.
pub(crate) fn generate(seed: u64, [ox, oy, oz]: [i32; 3]) -> VoxelChunk {
    if oy > MAX_SURFACE {
        return VoxelChunk::new();
    }
    if oy + (EDGE - 1) < MIN_SURFACE - 3 {
        return VoxelChunk::filled(STONE);
    }
    let mut chunk = VoxelChunk::new();
    // Compute height once per column, not once per voxel.
    let heights = chunk_heights(seed, ox, oz);
    for z in 0..CHUNK_SIZE {
        for x in 0..CHUNK_SIZE {
            let h = heights[x + z * CHUNK_SIZE];
            for y in 0..CHUNK_SIZE {
                let value = column(oy + y as i32, h);
                if value == AIR_ID {
                    break;
                }
                chunk.set(x, y, z, value).expect("bounded chunk loop");
            }
        }
    }
    chunk
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{hint::black_box, time::Instant};

    // Saves and multiplayer depend on every machine generating the same terrain.
    #[test]
    fn blood_heights_equal_rust_heights() {
        let Some(blood) = cairn_blood::kernels() else {
            return;
        };
        for seed in [0, 1, 42, u64::MAX, 0x0123_4567_89ab_cdef] {
            for [ox, oz] in [
                [0, 0],
                [-16, 32],
                [-1000, -777],
                [i32::MIN, i32::MAX - 99],
                [i32::MAX - 99, i32::MIN],
            ] {
                let mut heights = [0; 100 * 100];
                assert!(blood.terrain_heights(seed, [ox, oz], 100, &mut heights));
                for (i, &height) in heights.iter().enumerate() {
                    let (x, z) = (ox + (i % 100) as i32, oz + (i / 100) as i32);
                    assert_eq!(
                        height,
                        surface_height(seed, x, z),
                        "seed {seed} at {x}, {z}"
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "prints timings; run in release"]
    fn time_chunk_heights() {
        let blood = cairn_blood::kernels().expect("run scripts/build-blood first");
        let mut heights = [0; CHUNK_SIZE * CHUNK_SIZE];
        for _ in 0..3 {
            let start = Instant::now();
            for i in 0..20_000 {
                for (n, height) in heights.iter_mut().enumerate() {
                    let (x, z) = (n % CHUNK_SIZE, n / CHUNK_SIZE);
                    *height = surface_height(7, i * 16 + x as i32, z as i32);
                }
                black_box(&mut heights);
            }
            let rust = start.elapsed();
            let start = Instant::now();
            for i in 0..20_000 {
                assert!(blood.terrain_heights(7, [i * 16, 0], CHUNK_SIZE as u32, &mut heights));
                black_box(&mut heights);
            }
            println!(
                "20000 chunk footprints: Rust {rust:?}, Blood {:?}",
                start.elapsed()
            );
        }
    }
}
