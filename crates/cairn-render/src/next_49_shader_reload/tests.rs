use super::*;
use anyhow::{anyhow, bail};
use pollster::block_on;

const PROBE: &str = include_str!("probe.wgsl");
const LABEL: &str = "probe.wgsl";

fn seeded(history: usize) -> State<u32> {
    let mut state = State::new(history);
    state.register(LABEL, PROBE, 1).unwrap();
    state
}

fn edited(n: u8) -> String {
    PROBE.replace(
        "return params.tint;",
        &format!("return params.tint * {n}.0;"),
    )
}

fn without_build(state: &mut State<u32>) -> ReloadReport {
    block_on(state.process_next(async |_, _| panic!("unexpected pipeline build"))).unwrap()
}

#[test]
fn accepts_the_existing_scene_and_sky_abis() {
    for (label, source) in [
        ("shader.wgsl", include_str!("../shader.wgsl")),
        ("sky.wgsl", include_str!("../sky.wgsl")),
    ] {
        let interface = Interface::read(label, source).unwrap();
        interface
            .check(label, &format!("// edit\n{source}"))
            .unwrap();
    }
}

#[test]
fn invalid_seeds_and_unregistered_labels_never_create_work() {
    let mut state = seeded(1);
    assert!(state.register(LABEL, PROBE, 7).is_err());
    assert!(state.register(" ", PROBE, 7).is_err());
    assert!(state.register("empty", "// no entry points", 7).is_err());
    assert!(state.enqueue("unknown", 1, Ok(edited(2))).is_err());
    assert_eq!(state.slots[LABEL].active.program, 1);
    assert!(block_on(state.process_next(async |_, _| Ok(0))).is_none());
}

#[test]
fn latest_snapshot_wins_without_starving_other_programs() {
    let mut state = seeded(1);
    state.register("second", PROBE, 10).unwrap();
    state.enqueue(LABEL, 1, Ok(edited(2))).unwrap();
    state.enqueue("second", 1, Ok(edited(3))).unwrap();
    assert!(state.enqueue(LABEL, 3, Ok(edited(3))).unwrap());
    assert!(!state.enqueue(LABEL, 2, Ok(edited(4))).unwrap());
    assert!(
        !state
            .enqueue(LABEL, 3, Err(anyhow!("late result")))
            .unwrap()
    );
    assert_eq!(state.pending.len(), 2);

    let first = block_on(state.process_next(async |label, text| {
        assert_eq!(label, LABEL);
        assert_eq!(text, edited(3));
        Ok(3)
    }))
    .unwrap();
    assert_eq!(first.revision, 3);
    assert_eq!(first.outcome.unwrap(), Change::Rebuilt);
    assert_eq!(state.pending.len(), 1);
    assert_eq!(state.slots["second"].active.program, 10);
    let next = block_on(state.process_next(async |_, _| Ok(11))).unwrap();
    assert_eq!(next.label, "second");
    assert_eq!(next.outcome.unwrap(), Change::Rebuilt);
    assert_eq!(state.slots["second"].active.program, 11);
}

#[test]
fn newest_unreadable_or_oversize_edit_cancels_older_pending_work() {
    let mut state = seeded(0);
    state.enqueue(LABEL, 1, Ok(edited(2))).unwrap();
    let err = state
        .enqueue(LABEL, 2, Err(anyhow!("read failed")))
        .unwrap_err();
    assert!(format!("{err:#}").contains("read failed"));
    assert!(!state.enqueue(LABEL, 1, Ok(edited(2))).unwrap());
    assert!(state.pending.is_empty());
    state.enqueue(LABEL, 3, Ok(edited(3))).unwrap();
    assert!(
        state
            .enqueue(LABEL, 4, Ok(" ".repeat(MAX_SOURCE_BYTES + 1)))
            .is_err()
    );
    assert!(state.pending.is_empty());
    assert_eq!(state.slots[LABEL].active.program, 1);
}

#[test]
fn rejects_bad_wgsl_missing_stages_and_late_buffer_mismatches_before_build() {
    let mut state = seeded(2);
    for (revision, (text, diagnostic)) in [
        (PROBE.replace("params.tint", "missing_name"), "missing_name"),
        (PROBE.replace("vs_probe", "renamed"), "entry points"),
        (PROBE.replace("@binding(0)", "@binding(1)"), "@binding(0)"),
        (
            PROBE.replace("tint: vec4<f32>,", "tint: vec4<f32>, extra: vec4<f32>,"),
            "@binding(0)",
        ),
        ("".to_owned(), "no entry points"),
    ]
    .into_iter()
    .enumerate()
    {
        state.enqueue(LABEL, revision as u64 + 1, Ok(text)).unwrap();
        let error = without_build(&mut state).outcome.unwrap_err().to_string();
        assert!(
            error.contains(diagnostic) && error.contains(LABEL),
            "{error}"
        );
        assert_eq!(state.slots[LABEL].active.program, 1);
        assert!(state.slots[LABEL].history.is_empty());
    }
}

#[test]
fn nested_uniform_layout_is_checked_even_when_total_byte_size_is_unchanged() {
    let wgsl = "
        struct Pair { left: vec4f, right: vec4f }
        @group(0) @binding(0) var<uniform> values: array<Pair, 2>;
        @fragment fn read_pair() -> @location(0) vec4f { return values[0].left; }
    ";
    let interface = Interface::read(LABEL, wgsl).unwrap();
    let shifted = format!("struct Other {{ v: vec2u }}\n{wgsl}");
    interface.check(LABEL, &shifted).unwrap();
    for changed in [
        wgsl.replace("left: vec4f, right: vec4f", "right: vec4f, left: vec4f"),
        wgsl.replace("right: vec4f", "right: vec4u"),
        wgsl.replace("array<Pair, 2>", "array<Pair, 3>"),
    ] {
        let err = interface.check(LABEL, &changed).unwrap_err();
        assert!(err.to_string().contains("@binding(0)"), "{err:#}");
    }
}

#[test]
fn a_failed_bundle_is_never_published_or_cached_and_can_be_retried() {
    let mut state = State::new(1);
    state.register(LABEL, PROBE, [1, 2, 3]).unwrap();
    state.enqueue(LABEL, 1, Ok(edited(2))).unwrap();
    let failed = block_on(state.process_next(async |_, _| bail!("grid rejected"))).unwrap();
    assert!(format!("{:#}", failed.outcome.unwrap_err()).contains("grid rejected"));
    assert_eq!(state.slots[LABEL].active.program, [1, 2, 3]);
    assert!(state.slots[LABEL].history.is_empty());

    state.enqueue(LABEL, 2, Ok(edited(2))).unwrap();
    let retry = block_on(state.process_next(async |_, _| Ok([4, 5, 6]))).unwrap();
    assert_eq!(retry.outcome.unwrap(), Change::Rebuilt);
    assert_eq!(state.slots[LABEL].active.program, [4, 5, 6]);
    assert_eq!(state.slots[LABEL].history[0].program, [1, 2, 3]);
}

#[test]
fn bounded_history_restores_exact_program_and_evicts_least_recently_used() {
    let mut state = seeded(1);
    state.enqueue(LABEL, 1, Ok(PROBE.to_owned())).unwrap();
    assert_eq!(
        without_build(&mut state).outcome.unwrap(),
        Change::Unchanged
    );
    state.enqueue(LABEL, 2, Ok(edited(2))).unwrap();
    block_on(state.process_next(async |_, _| Ok(2)))
        .unwrap()
        .outcome
        .unwrap();
    state.enqueue(LABEL, 3, Ok(PROBE.to_owned())).unwrap();
    assert_eq!(without_build(&mut state).outcome.unwrap(), Change::Restored);
    assert_eq!(state.slots[LABEL].active.program, 1);
    state.enqueue(LABEL, 4, Ok(edited(3))).unwrap();
    block_on(state.process_next(async |_, _| Ok(3)))
        .unwrap()
        .outcome
        .unwrap();
    assert_eq!(state.slots[LABEL].history.len(), 1);
    assert_eq!(state.slots[LABEL].history[0].program, 1);
    state.enqueue(LABEL, 5, Ok(edited(2))).unwrap();
    let report = block_on(state.process_next(async |_, _| Ok(22))).unwrap();
    assert_eq!(report.outcome.unwrap(), Change::Rebuilt);
    assert_eq!(state.slots[LABEL].active.program, 22);
}

#[test]
fn zero_capacity_retains_only_active_and_hash_equality_is_insufficient() {
    let mut state = seeded(0);
    state.slots.get_mut(LABEL).unwrap().active.source.hash = hash_bytes_fnv1a(edited(2).as_bytes());
    state.enqueue(LABEL, 1, Ok(edited(2))).unwrap();
    let report = block_on(state.process_next(async |_, _| Ok(2))).unwrap();
    assert_eq!(report.outcome.unwrap(), Change::Rebuilt);
    assert!(state.slots[LABEL].history.is_empty());
    assert_eq!(state.slots[LABEL].active.program, 2);
}

#[test]
#[ignore = "needs a headless wgpu adapter"]
fn device_rejects_bad_modules_and_pipelines_and_keeps_live_program() -> Result<()> {
    let gpu = crate::HeadlessGpu::new()?;
    let device = &gpu.device;
    let build = |device: &wgpu::Device, _: &str, module: &wgpu::ShaderModule| {
        Ok(
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(LABEL),
                layout: None,
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_probe"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_probe"),
                    targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            }),
        )
    };
    let initial = block_on(gpu::compile(device, LABEL, PROBE, build))?;
    let mut reload = ShaderReload::new(device, 1);
    reload.register(LABEL, PROBE, initial.clone())?;
    // shader_check allows every Naga capability. HeadlessGpu requests no
    // optional features, so wgpu must reject f16 before calling the builder.
    let half = format!(
        "enable f16;\n{}",
        PROBE.replace(
            "return params.tint;",
            "return vec4<f32>(vec4<f16>(params.tint));"
        )
    );
    Interface::read(LABEL, PROBE)?.check(LABEL, &half)?;
    reload.enqueue(LABEL, 1, Ok(half))?;
    let module_failure =
        block_on(reload.process_next(|_, _, _| panic!("builder received an invalid module")))
            .unwrap();
    assert!(module_failure.outcome.is_err());
    assert_eq!(reload.active(LABEL), Some(&initial));

    let wrong = PROBE
        .replace("@location(0) vec4<f32>", "@location(0) vec4<u32>")
        .replace("return params.tint;", "return vec4<u32>(params.tint);");
    Interface::read(LABEL, PROBE)?.check(LABEL, &wrong)?;
    reload.enqueue(LABEL, 2, Ok(wrong))?;
    assert_eq!(reload.pending_len(), 1);
    let report = block_on(reload.process_next(build)).unwrap();
    assert!(report.outcome.is_err());
    assert_eq!(reload.active(LABEL), Some(&initial));
    reload.enqueue(LABEL, 3, Ok(edited(2)))?;
    assert_eq!(
        block_on(reload.process_next(build)).unwrap().outcome?,
        Change::Rebuilt
    );
    assert_ne!(reload.active(LABEL), Some(&initial));
    reload.enqueue(LABEL, 4, Ok(PROBE.to_owned()))?;
    assert_eq!(
        block_on(reload.process_next(build)).unwrap().outcome?,
        Change::Restored
    );
    assert_eq!(reload.active(LABEL), Some(&initial));
    Ok(())
}

#[test]
#[ignore = "needs a headless wgpu adapter"]
fn composed_modules_reload_without_crossing_the_probe_layout() -> Result<()> {
    use crate::forward_source::{sky_source, source};

    let gpu = crate::HeadlessGpu::new()?;
    let mut reload = ShaderReload::new(&gpu.device, 1);
    let keep_module = |_: &wgpu::Device, _: &str, m: &wgpu::ShaderModule| Ok(m.clone());
    for (label, wgsl) in [
        ("scene", source(false)),
        ("scene-probes", source(true)),
        ("sky", sky_source()),
    ] {
        let initial = block_on(gpu::compile(&gpu.device, label, &wgsl, keep_module))?;
        reload.register(label, &wgsl, initial)?;
        reload.enqueue(label, 1, Ok(format!("// edit\n{wgsl}")))?;
        let report = block_on(reload.process_next(keep_module)).unwrap();
        assert_eq!(report.outcome?, Change::Rebuilt);
    }
    // The optional probes require another binding in the shadow group.
    reload.enqueue("scene", 2, Ok(source(true)))?;
    let report = block_on(reload.process_next(|_, _, _| panic!("incompatible layout"))).unwrap();
    let err = report.outcome.unwrap_err();
    assert!(err.to_string().contains("@binding(2)"), "{err:#}");
    Ok(())
}
