//! Offline/runtime texture cooking utilities for RGBA8 mipmap generation and sizing.

/// A single tightly packed RGBA8 mipmap level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MipLevel {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl MipLevel {
    /// Returns the size of this mip level in bytes.
    pub fn byte_size(&self) -> usize {
        self.data.len()
    }
}

/// Result of cooking a base RGBA8 image into a mipmap chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookedTexture {
    pub base_width: u32,
    pub base_height: u32,
    pub levels: Vec<MipLevel>,
}

impl CookedTexture {
    /// Number of mip levels present in this chain.
    pub fn mip_count(&self) -> u32 {
        self.levels.len() as u32
    }

    /// Total memory footprint of all mip levels in bytes.
    pub fn total_bytes(&self) -> usize {
        self.levels.iter().map(MipLevel::byte_size).sum()
    }
}

/// Texture cooking helper for RGBA8 mipmap chain generation and memory estimation.
#[derive(Debug, Default, Clone, Copy)]
pub struct TextureCooker;

impl TextureCooker {
    /// Calculates the full mipmap chain length for a 2D texture, including the base level.
    ///
    /// Returns `0` if either dimension is zero.
    pub fn calculate_mip_count(width: u32, height: u32) -> u32 {
        if width == 0 || height == 0 {
            return 0;
        }
        let max_dim = width.max(height);
        u32::BITS - max_dim.leading_zeros()
    }

    /// Estimates the total byte size of an RGBA8 texture with up to `mip_count` levels.
    ///
    /// `mip_count` is clamped to the maximum possible chain length for `(width, height)`.
    /// Returns `0` if any argument is zero. Uses saturating arithmetic to prevent overflow.
    pub fn estimate_rgba8_memory_bytes(width: u32, height: u32, mip_count: u32) -> usize {
        let max_mips = Self::calculate_mip_count(width, height);
        if max_mips == 0 || mip_count == 0 {
            return 0;
        }

        let count = mip_count.min(max_mips);
        let mut w = width;
        let mut h = height;
        let mut total = 0usize;

        for _ in 0..count {
            let level_bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
            total = total.saturating_add(level_bytes);
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }

        total
    }

    /// Estimates the total byte size of a full RGBA8 mipmap chain down to `1x1`.
    pub fn estimate_full_chain_bytes(width: u32, height: u32) -> usize {
        let mips = Self::calculate_mip_count(width, height);
        Self::estimate_rgba8_memory_bytes(width, height, mips)
    }

    /// Downsamples a tightly packed RGBA8 image by a factor of 2 using a box filter.
    ///
    /// For odd dimensions, boundary samples only average pixels that lie within the source image.
    pub fn downsample_rgba8_box(width: u32, height: u32, src: &[u8]) -> Result<MipLevel, String> {
        validate_rgba8_buffer(width, height, src)?;

        let dst_w = (width / 2).max(1);
        let dst_h = (height / 2).max(1);
        let mut dst = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];

        for dy in 0..dst_h {
            let sy0 = dy * 2;
            let sy1 = (sy0 + 1).min(height - 1);
            let y_count = if sy1 > sy0 { 2 } else { 1 };

            for dx in 0..dst_w {
                let sx0 = dx * 2;
                let sx1 = (sx0 + 1).min(width - 1);
                let x_count = if sx1 > sx0 { 2 } else { 1 };

                let mut accum = [0u32; 4];
                let mut sample_count = 0u32;

                for oy in 0..y_count {
                    let sy = sy0 + oy;
                    for ox in 0..x_count {
                        let sx = sx0 + ox;
                        let src_idx = ((sy as usize) * (width as usize) + (sx as usize)) * 4;
                        for c in 0..4 {
                            accum[c] += src[src_idx + c] as u32;
                        }
                        sample_count += 1;
                    }
                }

                let dst_idx = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
                for c in 0..4 {
                    dst[dst_idx + c] = ((accum[c] + sample_count / 2) / sample_count) as u8;
                }
            }
        }

        Ok(MipLevel {
            width: dst_w,
            height: dst_h,
            data: dst,
        })
    }

    /// Generates a box-filtered RGBA8 mipmap chain starting from `base_rgba8`.
    ///
    /// When `max_levels` is `None`, the full chain down to `1x1` is generated.
    /// When `max_levels` is `Some(n)`, `n` must be at least `1` and is clamped to the full chain length.
    pub fn generate_mipmaps(
        width: u32,
        height: u32,
        base_rgba8: &[u8],
        max_levels: Option<u32>,
    ) -> Result<CookedTexture, String> {
        validate_rgba8_buffer(width, height, base_rgba8)?;

        let full_count = Self::calculate_mip_count(width, height);
        let target_count = match max_levels {
            Some(0) => return Err("max_levels must be at least 1".to_string()),
            Some(n) => n.min(full_count),
            None => full_count,
        };

        let mut levels = Vec::with_capacity(target_count as usize);
        levels.push(MipLevel {
            width,
            height,
            data: base_rgba8.to_vec(),
        });

        while levels.len() < target_count as usize {
            let prev = levels.last().expect("at least base mip exists");
            let next = Self::downsample_rgba8_box(prev.width, prev.height, &prev.data)?;
            levels.push(next);
        }

        Ok(CookedTexture {
            base_width: width,
            base_height: height,
            levels,
        })
    }
}

fn validate_rgba8_buffer(width: u32, height: u32, data: &[u8]) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err(format!(
            "Texture dimensions must be non-zero, got {width}x{height}"
        ));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| format!("Texture dimensions overflow buffer size: {width}x{height}"))?;
    if data.len() != expected {
        return Err(format!(
            "RGBA8 buffer size mismatch for {width}x{height}: expected {expected} bytes, got {}",
            data.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculate_mip_count_handles_zero_pot_and_npot() {
        assert_eq!(TextureCooker::calculate_mip_count(0, 16), 0);
        assert_eq!(TextureCooker::calculate_mip_count(16, 0), 0);
        assert_eq!(TextureCooker::calculate_mip_count(1, 1), 1);
        assert_eq!(TextureCooker::calculate_mip_count(2, 2), 2);
        assert_eq!(TextureCooker::calculate_mip_count(4, 4), 3);
        assert_eq!(TextureCooker::calculate_mip_count(1024, 1024), 11);
        assert_eq!(TextureCooker::calculate_mip_count(300, 100), 9);
        assert_eq!(TextureCooker::calculate_mip_count(1, 8), 4);
    }

    #[test]
    fn estimate_rgba8_memory_bytes_matches_chain() {
        assert_eq!(TextureCooker::estimate_rgba8_memory_bytes(0, 4, 3), 0);
        assert_eq!(TextureCooker::estimate_rgba8_memory_bytes(4, 4, 0), 0);
        // 4x4 (64) + 2x2 (16) + 1x1 (4) = 84 bytes
        assert_eq!(TextureCooker::estimate_full_chain_bytes(4, 4), 84);
        assert_eq!(TextureCooker::estimate_rgba8_memory_bytes(4, 4, 1), 64);
        assert_eq!(TextureCooker::estimate_rgba8_memory_bytes(4, 4, 2), 80);
        // Clamped beyond full chain length.
        assert_eq!(TextureCooker::estimate_rgba8_memory_bytes(4, 4, 99), 84);
        // Rectangular NPOT: 5x3 (60) + 2x1 (8) + 1x1 (4) = 72 bytes
        assert_eq!(TextureCooker::estimate_full_chain_bytes(5, 3), 72);
    }

    #[test]
    fn downsample_rgba8_box_averages_2x2_block() {
        let src = vec![
            0, 100, 200, 255, // (0,0)
            100, 100, 200, 255, // (1,0)
            100, 200, 0, 255, // (0,1)
            200, 200, 0, 255, // (1,1)
        ];
        let mip = TextureCooker::downsample_rgba8_box(2, 2, &src).unwrap();
        assert_eq!(mip.width, 1);
        assert_eq!(mip.height, 1);
        assert_eq!(mip.data, vec![100, 150, 100, 255]);
    }

    #[test]
    fn generate_mipmaps_builds_full_chain_to_1x1() {
        // 4x4 checkerboard of black (0,0,0,255) and white (255,255,255,255)
        let mut base = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4 {
            for x in 0..4 {
                let v = if (x + y) % 2 == 0 { 0u8 } else { 255u8 };
                base.extend_from_slice(&[v, v, v, 255]);
            }
        }

        let cooked = TextureCooker::generate_mipmaps(4, 4, &base, None).unwrap();
        assert_eq!(cooked.base_width, 4);
        assert_eq!(cooked.base_height, 4);
        assert_eq!(cooked.mip_count(), 3);
        assert_eq!(
            cooked.total_bytes(),
            TextureCooker::estimate_full_chain_bytes(4, 4)
        );
        assert_eq!(cooked.levels[0].width, 4);
        assert_eq!(cooked.levels[1].width, 2);
        assert_eq!(cooked.levels[2].width, 1);
        // (0 + 255 + 255 + 0 + 2) / 4 = 128
        assert_eq!(cooked.levels[1].data[0..4], [128, 128, 128, 255]);
        assert_eq!(cooked.levels[2].data, vec![128, 128, 128, 255]);
    }

    #[test]
    fn generate_mipmaps_respects_max_levels_and_odd_dimensions() {
        // 3x1 image: (0,0,0,255), (100,100,100,255), (200,200,200,255)
        let base = vec![0, 0, 0, 255, 100, 100, 100, 255, 200, 200, 200, 255];
        let full = TextureCooker::generate_mipmaps(3, 1, &base, None).unwrap();
        assert_eq!(full.mip_count(), 2);
        assert_eq!(full.levels[1].width, 1);
        assert_eq!(full.levels[1].height, 1);
        // Standard 2x1 box filter on 3x1 averages the first two pixels: (0 + 100) / 2 = 50.
        assert_eq!(full.levels[1].data, vec![50, 50, 50, 255]);

        let capped = TextureCooker::generate_mipmaps(3, 1, &base, Some(1)).unwrap();
        assert_eq!(capped.mip_count(), 1);
        assert_eq!(capped.total_bytes(), 12);
    }

    #[test]
    fn generate_mipmaps_validates_inputs() {
        assert!(TextureCooker::generate_mipmaps(0, 4, &[], None).is_err());
        assert!(TextureCooker::generate_mipmaps(2, 2, &[0u8; 4], None).is_err());
        assert!(TextureCooker::generate_mipmaps(1, 1, &[0, 0, 0, 255], Some(0)).is_err());
        assert!(TextureCooker::downsample_rgba8_box(2, 2, &[0u8; 12]).is_err());
    }
}
