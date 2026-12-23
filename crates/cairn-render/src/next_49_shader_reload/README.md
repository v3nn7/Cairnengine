# WGSL reload integration

1. Declare `pub mod next_49_shader_reload;` in `cairn-render/src/lib.rs`. Keep one `ShaderReload<Program>` per device and fixed pipeline configuration in `SceneRenderer`. Construct it with `ShaderReload::new(device, 2)` for two historical programs per label. Zero disables history. Recreate the owner after device, layout, specialization constant or attachment format changes.
2. Reuse the startup pipeline builders and retain their explicit layouts. Call `register(label, final_wgsl, working_program)` once per variant with the exact source and its known-good startup handles. Use `forward_source::source(transport.is_some())` for the scene bundle containing forward, shadow and grid. Use `forward_source::sky_source()` for a separate sky label. Read the current bundle through `active(label)` when encoding draws.

| Label | Required entry points | Existing layouts and targets |
| --- | --- | --- |
| Scene | `vs_main/fs_main`, `vs_shadow`, `vs_grid/fs_grid` | Forward layout and scene format, sky layout and depth, sky layout and final format |
| Sky | `vs_sky/fs_sky` | Sky layout and scene format |

3. The host watches approved inputs and assigns increasing revisions starting at 1 **before** reading. Pass `enqueue(label, revision, snapshot)` the final `anyhow::Result<String>` after existing composition and variant preprocessing. For composed forward shaders, preserve the probe option and all extensions. Make composition accept edited text and return errors for missing anchors. The current `include_str!` and `assert_eq!` patcher is for startup. Cap reads and expanded WGSL at 1 MiB. Read errors supersede older queued edits. Stale revisions return `Ok(false)`.
4. Before encoding a frame, drive `process_next` to completion once per budgeted edit. The synchronous builder receives the device, label and checked module. Return the whole candidate without touching live handles. On native platforms the call can use `pollster`.

```rust,ignore
if let Some(report) = pollster::block_on(reload.process_next(|device, label, module| {
    layouts.build_program(device, label, module)
})) {
    if let Err(error) = report.outcome {
        log::warn!("{} revision {}: {error:#}", report.label, report.revision);
    }
}
```

`layouts.build_program` represents the extracted renderer builder. Log enqueue failures too. A miss uses `shader_check`, reflects Naga entry points and resource layouts, then checks wgpu errors for the module and pipelines separately. Bound field names and offsets must match. Only complete successful programs enter history. Cache hits require equal WGSL bytes within one label. The transaction covers one label. Device loss still requires renderer recovery.

The tests include headless wgpu cases marked ignored for machines without an adapter. Include ignored tests when checking this module on a GPU host.
