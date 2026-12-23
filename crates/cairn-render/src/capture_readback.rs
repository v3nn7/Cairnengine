//! Capture color is recycled only after the GPU finishes both drawing and copying.
//! Staging buffers are never pooled or reused while mapped.
pub(crate) struct Copy {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    pitch: u32,
}
impl Copy {
    pub fn encode(
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
    ) -> Self {
        let (width, height) = (source.width(), source.height());
        let pitch = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn capture mapped readback"),
            size: pitch as u64 * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            source.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(height),
                    offset: 0,
                },
            },
            source.size(),
        );
        Self {
            buffer,
            width,
            height,
            pitch,
        }
    }
    pub fn finish(self, device: &wgpu::Device) -> anyhow::Result<Vec<u8>> {
        let slice = self.buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let mut out = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        {
            let mapped = slice.get_mapped_range()?;
            for row in mapped.chunks_exact(self.pitch as usize) {
                out.extend_from_slice(&row[..self.width as usize * 4]);
            }
        }
        self.buffer.unmap();
        Ok(out)
    }
}
