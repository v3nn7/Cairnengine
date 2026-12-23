use anyhow::{Result, anyhow};
use wgpu::{Device, ErrorFilter, ShaderModule, ShaderModuleDescriptor, ShaderSource};

/// Pop in reverse order *before* suspending. No unrelated commands on this
/// thread can fall into these scopes while their futures are being polled.
async fn checked<T>(device: &Device, create: impl FnOnce() -> Result<T>) -> Result<T> {
    let memory = device.push_error_scope(ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(ErrorFilter::Internal);
    let validation = device.push_error_scope(ErrorFilter::Validation);
    let result = create();
    let validation = validation.pop();
    let internal = internal.pop();
    let memory = memory.pop();
    if let Some(error) = validation.await.or(internal.await).or(memory.await) {
        return Err(anyhow!("{error}"));
    }
    result
}

pub(super) async fn compile<P>(
    device: &Device,
    label: &str,
    source: &str,
    build: impl FnOnce(&Device, &str, &ShaderModule) -> Result<P>,
) -> Result<P> {
    // A failed module is an invalid handle. Do not hand it to the pipeline builder.
    let module = checked(device, || {
        Ok(device.create_shader_module(ShaderModuleDescriptor {
            label: Some(label),
            source: ShaderSource::Wgsl(source.into()),
        }))
    })
    .await?;
    checked(device, || build(device, label, &module)).await
}
