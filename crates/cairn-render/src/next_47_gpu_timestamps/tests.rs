use super::*;
use std::time::Duration;

#[test]
fn optional_feature_and_effective_source() {
    use wgpu::Features as F;
    assert!(optional_features(F::empty()).is_empty());
    assert_eq!(optional_features(F::all()), F::TIMESTAMP_QUERY);
    assert_eq!(source(F::empty(), 1.0), TimingSource::CpuEncoding);
    for period in [0.0, -1.0, f32::INFINITY, f32::NAN] {
        assert_eq!(
            source(F::TIMESTAMP_QUERY, period),
            TimingSource::CpuEncoding
        );
    }
    assert_eq!(source(F::TIMESTAMP_QUERY, 0.5), TimingSource::GpuTimestamp);
}

#[test]
fn cpu_overflow_aborts_the_whole_sample_and_allows_reuse() {
    let mut profiler = GpuPassProfiler {
        timer: GpuTimer::new(GpuTimerConfig {
            ring_depth: 1,
            max_passes_per_frame: 1,
            ..Default::default()
        })
        .unwrap(),
        gpu: None,
        ticks: vec![0; 2],
        last_passes: Vec::new(),
        busy_frames: 0,
        overflow_frames: 0,
        failed_readbacks: 0,
    };
    let mut slot = Some(profiler.timer.begin_frame(1).unwrap());
    let origin = Some(Instant::now());
    drop(profiler.stamp(&mut slot, origin, "shadow"));
    assert!(profiler.ticks[1] >= profiler.ticks[0]);
    drop(profiler.stamp(&mut slot, origin, "scene"));
    drop(profiler.stamp(&mut slot, origin, "post"));
    assert_eq!(slot, None);
    let snapshot = profiler.snapshot();
    assert_eq!(snapshot.source, TimingSource::CpuEncoding);
    assert_eq!(snapshot.overflow_frames, 1);
    assert_eq!(snapshot.timings.dropped_frames, 1);
    assert_eq!(snapshot.timings.last_frame_index, None);
    assert_eq!(profiler.timer.begin_frame(2), Ok(0));
}

fn device(timestamps: bool) -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let required_features = if timestamps {
        let features = optional_features(adapter.features());
        assert!(!features.is_empty(), "adapter lacks TIMESTAMP_QUERY");
        features
    } else {
        wgpu::Features::empty()
    };
    eprintln!(
        "Adapter {:?}, features {required_features:?}",
        adapter.get_info().name
    );
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features,
        ..Default::default()
    }))
    .unwrap()
}

fn compute(frame: &mut ProfiledFrame<'_>) {
    let mut pass = frame.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("compute"),
        ..Default::default()
    });
    pass.insert_debug_marker("recorded");
}

#[test]
#[ignore = "Requires a headless wgpu adapter"]
fn headless_cpu_fallback_empty_aborted_and_overflow() {
    let (device, queue) = device(false);
    let config = GpuTimerConfig {
        ring_depth: 1,
        max_passes_per_frame: 1,
        ..Default::default()
    };
    let mut profiler = GpuPassProfiler::with_config(&device, &queue, config).unwrap();
    assert_eq!(profiler.source(), TimingSource::CpuEncoding);
    let mut encoder = device.create_command_encoder(&Default::default());
    profiler.begin_frame(0, &mut encoder).finish();
    {
        let mut abandoned = profiler.begin_frame(1, &mut encoder);
        compute(&mut abandoned);
    }
    let mut overflow = profiler.begin_frame(2, &mut encoder);
    compute(&mut overflow);
    compute(&mut overflow);
    overflow.finish();
    assert_eq!(profiler.snapshot().timings.last_frame_index, None);
    let mut good = profiler.begin_frame(3, &mut encoder);
    compute(&mut good);
    good.finish();
    queue.submit([encoder.finish()]);
    let snapshot = profiler.snapshot();
    assert_eq!(snapshot.pending_frames, 0);
    assert_eq!(snapshot.overflow_frames, 1);
    assert_eq!(snapshot.timings.last_frame_index, Some(3));
    assert_eq!(snapshot.timings.passes[0].sample_count, 1);
    assert!(snapshot.timings.total_last_ms.is_finite());
    assert_eq!(profiler.last_passes().len(), 1);
    assert_eq!(
        serde_json::to_value(&snapshot).unwrap()["source"],
        "CpuEncoding"
    );
    assert!(
        GpuPassProfiler::with_config(
            &device,
            &queue,
            GpuTimerConfig {
                max_passes_per_frame: wgpu::QUERY_SET_MAX_QUERIES / 2 + 1,
                ..Default::default()
            }
        )
        .is_err()
    );
}

fn drain(profiler: &mut GpuPassProfiler) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while profiler.snapshot().pending_frames > 0 {
        assert!(Instant::now() < deadline, "timestamp map timed out");
        profiler.poll();
        std::thread::yield_now();
    }
}

#[test]
#[ignore = "Requires a headless wgpu adapter with TIMESTAMP_QUERY"]
fn headless_gpu_timestamps_and_ring_recovery() {
    let (device, queue) = device(true);
    let mut profiler = GpuPassProfiler::with_config(
        &device,
        &queue,
        GpuTimerConfig {
            ring_depth: 2,
            max_passes_per_frame: 3,
            timestamp_period_ns: 99.0,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(profiler.source(), TimingSource::GpuTimestamp);
    assert_eq!(
        profiler.timer.config().timestamp_period_ns,
        f64::from(queue.get_timestamp_period())
    );

    // Do not submit this command buffer. Its callback stays alive until drop.
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut first = profiler.begin_frame(0, &mut encoder);
    compute(&mut first);
    first.finish();
    let held = encoder.finish();

    let mut encoder = device.create_command_encoder(&Default::default());
    let mut second = profiler.begin_frame(1, &mut encoder);
    compute(&mut second);
    second.finish();
    queue.submit([encoder.finish()]);
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut busy = profiler.begin_frame(2, &mut encoder);
    compute(&mut busy);
    busy.finish();
    queue.submit([encoder.finish()]);
    let snapshot = profiler.snapshot();
    assert_eq!(snapshot.busy_frames, 1);
    assert_eq!(snapshot.pending_frames, 2);
    assert_eq!(snapshot.timings.last_frame_index, None);
    drop(held);
    drain(&mut profiler);
    assert_eq!(profiler.snapshot().failed_readbacks, 1);
    assert_eq!(profiler.snapshot().timings.last_frame_index, Some(1));

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Timestamp probe"),
        source: wgpu::ShaderSource::Wgsl(include_str!("probe.wgsl").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("probe"),
        compilation_options: Default::default(),
        cache: None,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256 * 64 * 4,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: output.as_entire_binding(),
        }],
    });
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    for index in [3, 4, 5, 6] {
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut frame = profiler.begin_frame(index, &mut encoder);
        {
            let _pass = frame.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::GREEN),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        for _ in 0..2 {
            let mut pass = frame.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("probe"),
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(256, 1, 1);
        }
        frame.finish();
        queue.submit([encoder.finish()]);
        drain(&mut profiler);
    }
    let result = profiler.snapshot();
    eprintln!("{result:?}");
    assert_eq!(result.timings.last_frame_index, Some(6));
    assert_eq!(result.timings.dropped_frames, 2);
    let names: Vec<_> = profiler
        .last_passes()
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["clear", "probe", "probe"]);
    assert!(profiler.ticks.iter().any(|&tick| tick != 0));
    let find = |name: &str| {
        result
            .timings
            .passes
            .iter()
            .find(|s| s.name == name)
            .unwrap()
    };
    let clear = find("clear");
    let probe = find("probe");
    assert_eq!(clear.sample_count, 4);
    assert_eq!(probe.sample_count, 4);
    let scale = f64::from(queue.get_timestamp_period()) * 1e-6;
    let ticks = &profiler.ticks;
    let compute_ticks = (ticks[3] - ticks[2]) + (ticks[5] - ticks[4]);
    assert!((probe.last_ms - compute_ticks as f64 * scale).abs() < 1e-8);
    assert!((result.timings.total_last_ms - clear.last_ms - probe.last_ms).abs() < 1e-8);
}
