//! Block-compression metadata, BC1/BC7/ETC2 byte-size estimation, and alignment helpers.

/// Default GPU row pitch alignment required by `wgpu` buffer-to-texture copies.
pub const WGPU_COPY_BYTES_PER_ROW_ALIGNMENT: usize = 256;

/// Supported texture compression format classes for size estimation and upload planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureFormatClass {
    /// Uncompressed RGBA8 (4 bytes per pixel, 1x1 block).
    Rgba8,
    /// BC1 / DXT1 (4x4 block, 8 bytes/block, optional 1-bit punch-through alpha).
    Bc1,
    /// BC3 / DXT5 (4x4 block, 16 bytes/block, interpolated alpha).
    Bc3,
    /// BC4 / RGTC1 single-channel (4x4 block, 8 bytes/block).
    Bc4,
    /// BC5 / RGTC2 two-channel / normal maps (4x4 block, 16 bytes/block).
    Bc5,
    /// BC6H / BPTC HDR floating-point RGB (4x4 block, 16 bytes/block).
    Bc6h,
    /// BC7 / BPTC high-quality LDR RGBA (4x4 block, 16 bytes/block).
    Bc7,
    /// ETC2 RGB8 (4x4 block, 8 bytes/block).
    Etc2Rgb8,
    /// ETC2 RGBA8 (4x4 block, 16 bytes/block).
    Etc2Rgba8,
    /// EAC R11 single-channel (4x4 block, 8 bytes/block).
    EacR11,
    /// EAC RG11 two-channel (4x4 block, 16 bytes/block).
    EacRg11,
}

/// Static block layout metadata for a [`TextureFormatClass`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockFormatMetadata {
    pub format: TextureFormatClass,
    pub block_width: u32,
    pub block_height: u32,
    pub bytes_per_block: usize,
    pub is_block_compressed: bool,
    pub supports_alpha: bool,
}

impl TextureFormatClass {
    /// Returns the texel dimensions `(block_width, block_height)` of one encoded block.
    pub const fn block_dimensions(self) -> (u32, u32) {
        match self {
            Self::Rgba8 => (1, 1),
            Self::Bc1
            | Self::Bc3
            | Self::Bc4
            | Self::Bc5
            | Self::Bc6h
            | Self::Bc7
            | Self::Etc2Rgb8
            | Self::Etc2Rgba8
            | Self::EacR11
            | Self::EacRg11 => (4, 4),
        }
    }

    /// Returns the encoded byte size of a single block.
    pub const fn block_bytes(self) -> usize {
        match self {
            Self::Rgba8 => 4,
            Self::Bc1 | Self::Bc4 | Self::Etc2Rgb8 | Self::EacR11 => 8,
            Self::Bc3 | Self::Bc5 | Self::Bc6h | Self::Bc7 | Self::Etc2Rgba8 | Self::EacRg11 => 16,
        }
    }

    /// Returns `true` for block-compressed formats and `false` for uncompressed formats.
    pub const fn is_block_compressed(self) -> bool {
        !matches!(self, Self::Rgba8)
    }

    /// Returns the nominal bits per pixel for full blocks.
    pub const fn bits_per_pixel(self) -> u32 {
        let (bw, bh) = self.block_dimensions();
        let texels = bw * bh;
        (self.block_bytes() as u32 * 8) / texels
    }

    /// Returns `true` if the format can encode an alpha channel.
    pub const fn supports_alpha(self) -> bool {
        matches!(
            self,
            Self::Rgba8 | Self::Bc1 | Self::Bc3 | Self::Bc7 | Self::Etc2Rgba8
        )
    }

    /// Returns the full [`BlockFormatMetadata`] descriptor for this format.
    pub const fn metadata(self) -> BlockFormatMetadata {
        let (block_width, block_height) = self.block_dimensions();
        BlockFormatMetadata {
            format: self,
            block_width,
            block_height,
            bytes_per_block: self.block_bytes(),
            is_block_compressed: self.is_block_compressed(),
            supports_alpha: self.supports_alpha(),
        }
    }
}

/// Byte budget breakdown for a single mipmap level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MipLevelBudget {
    pub level: u32,
    pub width: u32,
    pub height: u32,
    pub blocks_x: u32,
    pub blocks_y: u32,
    pub unpadded_row_bytes: usize,
    pub padded_row_bytes: usize,
    pub tight_bytes: usize,
    pub aligned_bytes: usize,
}

/// Byte budget summary for a texture mipmap chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MipsByteBudget {
    pub format: TextureFormatClass,
    pub base_width: u32,
    pub base_height: u32,
    pub row_alignment: usize,
    pub levels: Vec<MipLevelBudget>,
    pub total_tight_bytes: usize,
    pub total_aligned_bytes: usize,
}

impl MipsByteBudget {
    /// Returns the number of mip levels included in this budget.
    pub fn mip_count(&self) -> u32 {
        self.levels.len() as u32
    }

    /// Returns the ratio of tightly packed RGBA8 bytes to this budget's tight byte size.
    ///
    /// Returns `0.0` when `total_tight_bytes` is zero.
    pub fn compression_ratio_vs_rgba8(&self) -> f32 {
        if self.total_tight_bytes == 0 {
            return 0.0;
        }
        let rgba8_bytes: usize = self
            .levels
            .iter()
            .map(|lvl| {
                (lvl.width as usize)
                    .saturating_mul(lvl.height as usize)
                    .saturating_mul(4)
            })
            .fold(0usize, usize::saturating_add);
        rgba8_bytes as f32 / self.total_tight_bytes as f32
    }
}

/// Rounds `value` up to the next multiple of `alignment`.
///
/// If `alignment <= 1`, returns `value` unchanged. Uses saturating arithmetic to avoid overflow.
pub const fn align_up(value: usize, alignment: usize) -> usize {
    if alignment <= 1 || value == 0 {
        return value;
    }
    let rem = value % alignment;
    if rem == 0 {
        value
    } else {
        value.saturating_add(alignment - rem)
    }
}

/// Rounds a `u32` `value` up to the next multiple of `alignment`.
///
/// If `alignment <= 1`, returns `value` unchanged. Uses saturating arithmetic to avoid overflow.
pub const fn align_up_u32(value: u32, alignment: u32) -> u32 {
    if alignment <= 1 || value == 0 {
        return value;
    }
    let rem = value % alignment;
    if rem == 0 {
        value
    } else {
        value.saturating_add(alignment - rem)
    }
}

/// Pads a texel `dimension` up to the next multiple of `block_size`.
///
/// Returns `0` when `dimension == 0`.
pub const fn pad_to_block_extent(dimension: u32, block_size: u32) -> u32 {
    align_up_u32(dimension, block_size)
}

/// Returns the number of encoded blocks `(blocks_x, blocks_y)` needed to cover `(width, height)`.
///
/// Returns `(0, 0)` if either dimension is zero.
pub const fn block_grid_dimensions(
    width: u32,
    height: u32,
    format: TextureFormatClass,
) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let (bw, bh) = format.block_dimensions();
    let bx = width.div_ceil(bw);
    let by = height.div_ceil(bh);
    (bx, by)
}

/// Returns the tightly packed byte width of a single row of blocks for the given `width`.
pub const fn unpadded_row_bytes(width: u32, format: TextureFormatClass) -> usize {
    if width == 0 {
        return 0;
    }
    let (bw, _) = format.block_dimensions();
    let blocks_x = width.div_ceil(bw) as usize;
    blocks_x.saturating_mul(format.block_bytes())
}

/// Returns the row pitch in bytes aligned up to `row_alignment`.
pub const fn padded_row_bytes(
    width: u32,
    format: TextureFormatClass,
    row_alignment: usize,
) -> usize {
    align_up(unpadded_row_bytes(width, format), row_alignment)
}

/// Calculates the tightly packed compressed byte size for a single 2D texture level.
///
/// Returns `0` if either dimension is zero. Uses saturating arithmetic to prevent overflow.
pub fn calculate_compressed_size(width: u32, height: u32, format: TextureFormatClass) -> usize {
    let (bx, by) = block_grid_dimensions(width, height, format);
    if bx == 0 || by == 0 {
        return 0;
    }
    (bx as usize)
        .saturating_mul(by as usize)
        .saturating_mul(format.block_bytes())
}

/// Calculates the row-aligned byte size for a single 2D texture level (e.g. for GPU staging upload).
///
/// Returns `0` if either dimension is zero. Uses saturating arithmetic to prevent overflow.
pub fn calculate_aligned_mip_size(
    width: u32,
    height: u32,
    format: TextureFormatClass,
    row_alignment: usize,
) -> usize {
    let (_, by) = block_grid_dimensions(width, height, format);
    if by == 0 {
        return 0;
    }
    padded_row_bytes(width, format, row_alignment).saturating_mul(by as usize)
}

/// Calculates the full mipmap chain length for a 2D texture, including the base level.
///
/// Returns `0` if either dimension is zero.
pub const fn calculate_mip_count(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        return 0;
    }
    let max_dim = if width >= height { width } else { height };
    u32::BITS - max_dim.leading_zeros()
}

/// Computes per-level and total tight/aligned byte budgets for a texture mipmap chain.
///
/// When `mip_count` is `None`, the full chain down to `1x1` is included.
/// When `mip_count` is `Some(n)`, `n` is clamped to the maximum chain length for `(width, height)`.
/// Passing `0` for `row_alignment` or `1` disables row padding.
pub fn mips_byte_budget(
    width: u32,
    height: u32,
    format: TextureFormatClass,
    mip_count: Option<u32>,
    row_alignment: usize,
) -> MipsByteBudget {
    let max_mips = calculate_mip_count(width, height);
    let target_mips = match mip_count {
        Some(n) => n.min(max_mips),
        None => max_mips,
    };

    let mut levels = Vec::with_capacity(target_mips as usize);
    let mut total_tight_bytes = 0usize;
    let mut total_aligned_bytes = 0usize;
    let mut w = width;
    let mut h = height;

    for level in 0..target_mips {
        let (blocks_x, blocks_y) = block_grid_dimensions(w, h, format);
        let unpadded = unpadded_row_bytes(w, format);
        let padded = align_up(unpadded, row_alignment);
        let tight = (blocks_x as usize)
            .saturating_mul(blocks_y as usize)
            .saturating_mul(format.block_bytes());
        let aligned = padded.saturating_mul(blocks_y as usize);

        total_tight_bytes = total_tight_bytes.saturating_add(tight);
        total_aligned_bytes = total_aligned_bytes.saturating_add(aligned);

        levels.push(MipLevelBudget {
            level,
            width: w,
            height: h,
            blocks_x,
            blocks_y,
            unpadded_row_bytes: unpadded,
            padded_row_bytes: padded,
            tight_bytes: tight,
            aligned_bytes: aligned,
        });

        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }

    MipsByteBudget {
        format,
        base_width: width,
        base_height: height,
        row_alignment,
        levels,
        total_tight_bytes,
        total_aligned_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_metadata_matches_bc_and_etc2_specs() {
        let bc1 = TextureFormatClass::Bc1.metadata();
        assert_eq!((bc1.block_width, bc1.block_height), (4, 4));
        assert_eq!(bc1.bytes_per_block, 8);
        assert!(bc1.is_block_compressed);
        assert!(bc1.supports_alpha);
        assert_eq!(TextureFormatClass::Bc1.bits_per_pixel(), 4);

        let bc7 = TextureFormatClass::Bc7.metadata();
        assert_eq!((bc7.block_width, bc7.block_height), (4, 4));
        assert_eq!(bc7.bytes_per_block, 16);
        assert!(bc7.is_block_compressed);
        assert!(bc7.supports_alpha);
        assert_eq!(TextureFormatClass::Bc7.bits_per_pixel(), 8);

        let etc2_rgb = TextureFormatClass::Etc2Rgb8.metadata();
        assert_eq!((etc2_rgb.block_width, etc2_rgb.block_height), (4, 4));
        assert_eq!(etc2_rgb.bytes_per_block, 8);
        assert!(!etc2_rgb.supports_alpha);
        assert_eq!(TextureFormatClass::Etc2Rgb8.bits_per_pixel(), 4);

        let etc2_rgba = TextureFormatClass::Etc2Rgba8.metadata();
        assert_eq!(etc2_rgba.bytes_per_block, 16);
        assert!(etc2_rgba.supports_alpha);
        assert_eq!(TextureFormatClass::Etc2Rgba8.bits_per_pixel(), 8);

        let rgba8 = TextureFormatClass::Rgba8.metadata();
        assert_eq!((rgba8.block_width, rgba8.block_height), (1, 1));
        assert_eq!(rgba8.bytes_per_block, 4);
        assert!(!rgba8.is_block_compressed);
        assert_eq!(TextureFormatClass::Rgba8.bits_per_pixel(), 32);
    }

    #[test]
    fn alignment_helpers_round_up_safely() {
        assert_eq!(align_up(0, 256), 0);
        assert_eq!(align_up(1, 256), 256);
        assert_eq!(align_up(256, 256), 256);
        assert_eq!(align_up(257, 256), 512);
        assert_eq!(align_up(13, 0), 13);
        assert_eq!(align_up(13, 1), 13);
        assert_eq!(align_up(usize::MAX, 256), usize::MAX);

        assert_eq!(align_up_u32(0, 4), 0);
        assert_eq!(align_up_u32(5, 4), 8);
        assert_eq!(align_up_u32(8, 4), 8);
        assert_eq!(pad_to_block_extent(1, 4), 4);
        assert_eq!(pad_to_block_extent(10, 4), 12);
        assert_eq!(pad_to_block_extent(0, 4), 0);
    }

    #[test]
    fn calculate_compressed_size_handles_zero_tiny_pot_and_npot() {
        assert_eq!(calculate_compressed_size(0, 16, TextureFormatClass::Bc1), 0);
        assert_eq!(calculate_compressed_size(16, 0, TextureFormatClass::Bc7), 0);

        // Smaller than 4x4 still requires one full block.
        assert_eq!(calculate_compressed_size(1, 1, TextureFormatClass::Bc1), 8);
        assert_eq!(calculate_compressed_size(2, 3, TextureFormatClass::Bc7), 16);
        assert_eq!(
            calculate_compressed_size(3, 3, TextureFormatClass::Etc2Rgb8),
            8
        );
        assert_eq!(
            calculate_compressed_size(3, 3, TextureFormatClass::Etc2Rgba8),
            16
        );

        // Exact 4x4 block.
        assert_eq!(calculate_compressed_size(4, 4, TextureFormatClass::Bc1), 8);
        assert_eq!(calculate_compressed_size(4, 4, TextureFormatClass::Bc7), 16);

        // NPOT: 5x9 -> 2x3 blocks.
        assert_eq!(
            calculate_compressed_size(5, 9, TextureFormatClass::Bc1),
            6 * 8
        );
        assert_eq!(
            calculate_compressed_size(5, 9, TextureFormatClass::Bc7),
            6 * 16
        );

        // 1024x1024 BC7 = 256*256*16 = 1 MiB.
        assert_eq!(
            calculate_compressed_size(1024, 1024, TextureFormatClass::Bc7),
            1024 * 1024
        );
        // 1024x1024 BC1 = 256*256*8 = 512 KiB.
        assert_eq!(
            calculate_compressed_size(1024, 1024, TextureFormatClass::Bc1),
            512 * 1024
        );
    }

    #[test]
    fn row_alignment_affects_staging_buffer_size() {
        // 16x16 BC1 -> 4x4 blocks, unpadded row = 32 bytes, padded to 256 -> 1024 bytes.
        assert_eq!(unpadded_row_bytes(16, TextureFormatClass::Bc1), 32);
        assert_eq!(
            padded_row_bytes(
                16,
                TextureFormatClass::Bc1,
                WGPU_COPY_BYTES_PER_ROW_ALIGNMENT
            ),
            256
        );
        assert_eq!(
            calculate_compressed_size(16, 16, TextureFormatClass::Bc1),
            128
        );
        assert_eq!(
            calculate_aligned_mip_size(
                16,
                16,
                TextureFormatClass::Bc1,
                WGPU_COPY_BYTES_PER_ROW_ALIGNMENT
            ),
            4 * 256
        );
    }

    #[test]
    fn mips_byte_budget_computes_full_and_capped_chains() {
        // 8x8 BC7 full chain: 8x8 (64B), 4x4 (16B), 2x2 (16B), 1x1 (16B) = 112B tight.
        let budget = mips_byte_budget(
            8,
            8,
            TextureFormatClass::Bc7,
            None,
            WGPU_COPY_BYTES_PER_ROW_ALIGNMENT,
        );
        assert_eq!(budget.mip_count(), 4);
        assert_eq!(budget.total_tight_bytes, 64 + 16 + 16 + 16);
        // Aligned rows: 2x256 + 1x256 + 1x256 + 1x256 = 1280B.
        assert_eq!(budget.total_aligned_bytes, 5 * 256);
        assert_eq!(budget.levels[0].blocks_x, 2);
        assert_eq!(budget.levels[0].blocks_y, 2);
        assert_eq!(budget.levels[3].width, 1);
        assert_eq!(budget.levels[3].height, 1);

        // Capped to 2 levels and unaligned.
        let capped = mips_byte_budget(8, 8, TextureFormatClass::Bc1, Some(2), 1);
        assert_eq!(capped.mip_count(), 2);
        assert_eq!(capped.total_tight_bytes, 32 + 8);
        assert_eq!(capped.total_aligned_bytes, capped.total_tight_bytes);

        // Clamped above max mip count.
        let clamped = mips_byte_budget(4, 4, TextureFormatClass::Etc2Rgb8, Some(99), 1);
        assert_eq!(clamped.mip_count(), 3);
        assert_eq!(clamped.total_tight_bytes, 24);
    }

    #[test]
    fn mips_byte_budget_handles_zero_and_compression_ratio() {
        let empty = mips_byte_budget(0, 8, TextureFormatClass::Bc7, None, 256);
        assert_eq!(empty.mip_count(), 0);
        assert_eq!(empty.total_tight_bytes, 0);
        assert_eq!(empty.total_aligned_bytes, 0);
        assert_eq!(empty.compression_ratio_vs_rgba8(), 0.0);

        // Single-level 64x64 BC1 is 8:1 vs RGBA8; BC7 is 4:1.
        let bc1 = mips_byte_budget(64, 64, TextureFormatClass::Bc1, Some(1), 1);
        assert!((bc1.compression_ratio_vs_rgba8() - 8.0).abs() < 1e-5);
        let bc7 = mips_byte_budget(64, 64, TextureFormatClass::Bc7, Some(1), 1);
        assert!((bc7.compression_ratio_vs_rgba8() - 4.0).abs() < 1e-5);
    }
}
