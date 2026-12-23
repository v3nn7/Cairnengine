use super::{TextureId, Transfer};
use crate::texture_compress::TextureFormatClass;

/// A compact glTF RGBA8 mip tail. This is an ordinary sampled texture, so
/// existing texture_2d bindings and implicit LOD filtering still work.
pub struct GpuTail {
    id: TextureId,
    first: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl GpuTail {
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
    pub fn first_mip(&self) -> u32 {
        self.first
    }

    /// Render-thread step for a pending transfer. Queue writes are ordered
    /// before the encoder's copies on the next submit. Keep the old tail until
    /// the swap is safe. None on success means bind the existing fallback.
    ///
    /// Supply tightly packed bytes of exactly the requested mip for growth
    /// and an empty slice for eviction. Validate the ticket with is_pending
    /// before accepting asynchronous IO results. Errors leave old untouched.
    pub fn encode_rgba8(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        work: Transfer,
        old: Option<&Self>,
        srgb: bool,
        data: &[u8],
    ) -> Result<Option<Self>, &'static str> {
        let desc = work.desc();
        if desc.format != TextureFormatClass::Rgba8 {
            return Err("the glTF upload path requires RGBA8");
        }
        if work.upload_bytes() != data.len() as u64 {
            return Err("incorrect mip payload size");
        }

        let format = if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let extent = |level: u32| wgpu::Extent3d {
            width: (desc.width >> level).max(1),
            height: (desc.height >> level).max(1),
            depth_or_array_layers: 1,
        };
        if work.old_first() != old.map(|tail| tail.first)
            || old.is_some_and(|tail| {
                tail.id != work.id()
                    || tail.texture.format() != format
                    || tail.texture.size() != extent(tail.first)
                    || tail.texture.mip_level_count() != desc.levels - tail.first
            })
        {
            return Err("old GPU tail does not match this transfer");
        }
        let Some(first) = work.new_first() else {
            return Ok(None);
        };
        let size = extent(first);
        if size.width.max(size.height) > device.limits().max_texture_dimension_2d {
            return Err("new tail exceeds device dimensions");
        }
        let row = size.width.checked_mul(4).ok_or("RGBA8 row size overflow")?;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Cairn streamed glTF mip tail"),
            size,
            mip_level_count: desc.levels - first,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if work.load_mip().is_some() {
            queue.write_texture(
                texture.as_image_copy(),
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
                size,
            );
        }
        if let Some(old) = old {
            for (level, src, dst) in work.copies() {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        mip_level: src,
                        ..old.texture.as_image_copy()
                    },
                    wgpu::TexelCopyTextureInfo {
                        mip_level: dst,
                        ..texture.as_image_copy()
                    },
                    extent(level),
                );
            }
        }
        let view = texture.create_view(&Default::default());
        Ok(Some(Self {
            id: work.id(),
            first,
            texture,
            view,
        }))
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a headless wgpu adapter"]
fn compact_tail_gpu_round_trip() {
    use super::{Limits, TextureBudget, TextureDesc};
    let gpu = crate::HeadlessGpu::new().unwrap();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let limits = Limits {
        resident_bytes: 84,
        overlap_bytes: 20,
        upload_bytes_per_frame: 64,
        transfers_per_frame: 1,
        max_in_flight: 1,
    };
    let mut budget = TextureBudget::new(limits);
    let id = TextureId(7);
    budget
        .register(
            id,
            TextureDesc {
                width: 4,
                height: 4,
                levels: 3,
                format: TextureFormatClass::Rgba8,
            },
        )
        .unwrap();
    budget.request(id, 0, 1).unwrap();
    let mut old = None;
    for (resident_bytes, expected) in [
        (84, Some(2)),
        (84, Some(1)),
        (84, Some(0)),
        (20, Some(1)),
        (4, Some(2)),
        (0, None),
    ] {
        budget.begin_frame(Limits {
            resident_bytes,
            ..limits
        });
        let job = budget.next_transfer().unwrap();
        assert_eq!(job.new_first(), expected);
        let data = vec![41 + job.load_mip().unwrap_or(0) as u8; job.upload_bytes() as usize];
        let mut encoder = device.create_command_encoder(&Default::default());
        let next =
            GpuTail::encode_rgba8(device, queue, &mut encoder, job, old.as_ref(), true, &data)
                .unwrap();
        queue.submit(Some(encoder.finish()));
        if let Some(tail) = &next {
            let edge = 4u32 >> tail.first_mip();
            let result = crate::readback_texture_rgba(device, queue, &tail.texture, edge, edge);
            assert_eq!(
                result,
                vec![41 + tail.first_mip() as u8; (edge * edge * 4) as usize]
            );
        } else {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        old = next;
        budget.finish(job, true).unwrap();
    }
    assert_eq!(budget.stats().resident_bytes, 0);
}
