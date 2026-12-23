# Automatic exposure for Cairn PostFx

## Runtime integration

1. Declare `pub mod next_09_auto_exposure;` in `cairn-render/src/lib.rs`. Use the existing wgpu 30 and bytemuck dependencies. In `experimental_postfx`, import `crate::next_09_auto_exposure::AutoExposure`. Expose a PostFx factory returning `AutoExposure::new(device, &self.pipeline)`. The inferred group layout belongs to this exact resolve pipeline.
2. Keep an optional meter per camera and viewport. Default to manual to preserve existing scenes. Recreate the meter with its pipeline or device. Call `meter.reset(encoder)` before a camera cut or scene switch. Resizing preserves history.
3. Keep `PostFx::encode` for current callers. Move its body to `encode_inner` with an additional `binding: Option<&wgpu::BindGroup>` argument. Pass `None` from `encode`. In that body use `pass.set_bind_group(0, binding.unwrap_or(&input.binding), &[]);`. Add this entry point inside `impl PostFx`.

```rust,ignore
pub fn encode_metered(
    &self,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::TextureView,
    meter: &mut AutoExposure,
    dt_seconds: f32,
) {
    let input = self.input.as_ref().expect("call PostFx::prepare first");
    let binding = meter.record(device, queue, encoder, &input.view, input.uniform, dt_seconds);
    self.encode_inner(encoder, destination, binding);
}
```

4. In `SceneRenderer::render_to_view_with_mode`, call `encode_metered` for enabled `ShadingMode::Shaded` views after water and before the grid/UI. Use the existing single-sampled, unexposed `Rgba16Float` scene and `Settings::filmic(self.exposure_ev)`. Supply elapsed seconds for this view, zero when paused. Call once per meter per queue submission because frame parameters use `queue.write_buffer`. Keep `encode` for manual and debug views. A zero input gain also bypasses metering.

## Behavior and verification

The two compute dispatches count positive Rec.709 luminances in 256 log bins and average log luminance over fractional percentile ranks (default 2–98%). The first valid frame acquires immediately. Black or invalid frames hold history. The automatic correction targets 0.18 gray, ranges from −6 to +6 EV, and closes half the EV gap in 0.6 s when brightening or 0.2 s when darkening. Zero half-life selects an immediate change on the next positive time step.

The history buffer supplies the original 16-byte resolve uniform with gain adjusted once, including manual compensation and the existing ±16 EV final limit. AA and output transfer pass through. No readback, extra submit or resolve shader change is needed.

`meter.rs` supports standalone `rustc --edition=2024 --test meter.rs`. After module registration the focused test filter is `next_09_auto_exposure`. Include ignored tests on a headless wgpu adapter to compare the GPU histogram, history and actual PostFx draw against CPU expectations.
