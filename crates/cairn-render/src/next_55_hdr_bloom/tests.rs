use super::*;

#[test]
fn shader_is_valid_without_optional_features() {
    let module = naga::front::wgsl::parse_str(SHADER)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    assert_eq!(module.entry_points.len(), 5);
}

#[test]
fn device_limits_checked_before_pipeline_creation() {
    let limits = wgpu::Limits::default();
    assert!(supported(&limits));
    assert!(!supported(&wgpu::Limits {
        max_sampled_textures_per_shader_stage: 1,
        ..limits.clone()
    }));
    assert!(!supported(&wgpu::Limits {
        max_uniform_buffer_binding_size: 16,
        ..limits.clone()
    }));
    assert!(!supported(&wgpu::Limits {
        max_color_attachment_bytes_per_sample: 4,
        ..limits
    }));
}

#[path = "gpu_tests.rs"]
mod gpu;
