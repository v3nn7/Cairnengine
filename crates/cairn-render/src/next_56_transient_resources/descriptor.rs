use wgpu::{BufferUsages, Features, Limits, TextureFormat, TextureUsages};

/// A viewport-sized resource is retired on *any* viewport size change.
/// Use Fixed for shadow maps or scratch data independent of the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Fixed,
    Viewport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

impl Viewport {
    pub(super) fn check(self, limits: &Limits) -> Result<(), Error> {
        if self.width == 0
            || self.height == 0
            || self.width.max(self.height) > limits.max_texture_dimension_2d
        {
            return Err(Error::InvalidExtent(self));
        }
        Ok(())
    }
}

/// The pool owns 2D textures, their default views and no alternate view formats.
/// Labels are diagnostic only and are intentionally absent from the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureDesc {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub mip_levels: u32,
    pub samples: u32,
    pub format: TextureFormat,
    pub usage: TextureUsages,
}

impl From<crate::transient_pool::TransientImageDesc> for TextureDesc {
    fn from(desc: crate::transient_pool::TransientImageDesc) -> Self {
        Self {
            width: desc.width,
            height: desc.height,
            layers: 1,
            mip_levels: 1,
            samples: 1,
            format: desc.format,
            usage: desc.usage,
        }
    }
}

impl TextureDesc {
    pub(super) fn extent(self) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: self.width,
            height: self.height,
            depth_or_array_layers: self.layers,
        }
    }

    /// Logical memory estimate. Each mip occupies an integral number of blocks.
    /// The byte count includes every array layer and sample but no driver padding.
    pub fn estimated_bytes(self, limits: &Limits, features: Features) -> Result<u64, Error> {
        use TextureUsages as U;
        Viewport {
            width: self.width,
            height: self.height,
        }
        .check(limits)?;
        if self.layers == 0 || self.layers > limits.max_texture_array_layers {
            return Err(Error::InvalidLayers);
        }
        if self.mip_levels == 0
            || self.mip_levels > self.extent().max_mips(wgpu::TextureDimension::D2)
        {
            return Err(Error::InvalidMipCount);
        }
        if self.format.is_multi_planar_format()
            || !features.contains(self.format.required_features())
        {
            return Err(Error::UnsupportedFormat(self.format));
        }
        let (bw, bh) = self.format.block_dimensions();
        if !self.width.is_multiple_of(bw) || !self.height.is_multiple_of(bh) {
            return Err(Error::UnalignedBlocks);
        }
        let allowed = self.format.guaranteed_format_features(features);
        if self.usage.is_empty()
            || !allowed.allowed_usages.contains(self.usage)
            || (self.usage.contains(U::TRANSIENT_ATTACHMENT)
                && (self.usage != U::RENDER_ATTACHMENT | U::TRANSIENT_ATTACHMENT
                    || self.layers != 1
                    || self.mip_levels != 1))
        {
            return Err(Error::InvalidTextureUsage);
        }
        if !allowed.flags.sample_count_supported(self.samples)
            || (self.samples > 1
                && (self.mip_levels != 1
                    || (self.layers > 1 && !features.contains(Features::MULTISAMPLE_ARRAY))
                    || !self.usage.contains(U::RENDER_ATTACHMENT)
                    || self
                        .usage
                        .intersects(U::STORAGE_BINDING | U::STORAGE_ATOMIC)))
        {
            return Err(Error::InvalidSamples);
        }

        let block_bytes = match self.format {
            TextureFormat::Depth24Plus => 4,
            // Allow a 32-bit depth plane and a padded stencil plane.
            TextureFormat::Depth24PlusStencil8 | TextureFormat::Depth32FloatStencil8 => 8,
            _ => self
                .format
                .block_copy_size(None)
                .ok_or(Error::UnsupportedFormat(self.format))?,
        };
        let mut blocks = 0u64;
        for mip in 0..self.mip_levels {
            let x = (self.width >> mip).max(1).div_ceil(bw);
            let y = (self.height >> mip).max(1).div_ceil(bh);
            blocks = blocks
                .checked_add(u64::from(x) * u64::from(y))
                .ok_or(Error::SizeOverflow)?;
        }
        blocks
            .checked_mul(u64::from(block_bytes))
            .and_then(|bytes| bytes.checked_mul(u64::from(self.layers)))
            .and_then(|bytes| bytes.checked_mul(u64::from(self.samples)))
            .ok_or(Error::SizeOverflow)
    }
}

/// Exact logical size and usage. CPU-mapped resources require a separate CPU
/// ownership protocol and must stay outside this GPU-completion-only pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BufferDesc {
    pub size: u64,
    pub usage: BufferUsages,
}

impl BufferDesc {
    pub fn estimated_bytes(self, limits: &Limits) -> Result<u64, Error> {
        use BufferUsages as U;
        if self.size == 0 || self.size > limits.max_buffer_size {
            return Err(Error::InvalidBufferSize);
        }
        let allowed = U::COPY_SRC
            | U::COPY_DST
            | U::VERTEX
            | U::INDEX
            | U::UNIFORM
            | U::STORAGE
            | U::INDIRECT
            | U::QUERY_RESOLVE;
        if self.usage.is_empty() || !allowed.contains(self.usage) {
            return Err(Error::InvalidBufferUsage);
        }
        // wgpu-core 30 reserves one extra byte at the end of a vertex
        // buffer and rounds the backing allocation for clear_buffer.
        self.size
            .checked_add(u64::from(self.usage.contains(U::VERTEX)))
            .and_then(|n| n.checked_next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT))
            .ok_or(Error::SizeOverflow)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidExtent(Viewport),
    ViewportMismatch {
        expected: Viewport,
        requested: Viewport,
    },
    InvalidLayers,
    InvalidMipCount,
    InvalidSamples,
    InvalidTextureUsage,
    UnalignedBlocks,
    UnsupportedFormat(TextureFormat),
    InvalidBufferSize,
    InvalidBufferUsage,
    SizeOverflow,
    BudgetExceeded {
        requested_bytes: u64,
    },
    BudgetInUse,
    StaleHandle,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "transient resource error {self:?}")
    }
}

impl std::error::Error for Error {}
