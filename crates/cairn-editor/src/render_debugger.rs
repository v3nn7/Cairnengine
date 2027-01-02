//! Live editor inspection of the forward-facing surfaces and real pass samples.
use cairn_render::{
    SceneRenderer, ShadingMode,
    experimental_postfx::SpatialAaMode,
    next_47_gpu_timestamps::{ProfileSnapshot, TimingSource},
};
use cairn_rimgui::slider as slider_float;
use rimgui::{Cond, Context, Vec2, WindowFlags, button, separator, text, text_disabled};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct RenderDebugger {
    pub open: bool,
    updated: Option<Instant>,
    snapshot: Option<ProfileSnapshot>,
}

impl RenderDebugger {
    pub fn new(open: bool) -> Self {
        Self {
            open,
            ..Self::default()
        }
    }

    pub fn show(
        &mut self,
        ctx: &mut Context,
        mode: &mut ShadingMode,
        renderer: &mut SceneRenderer,
    ) {
        if !self.open {
            return;
        }
        ctx.set_next_window_size(Vec2::new(470.0, 470.0), Cond::APPEARING);
        let mut open = true;
        if ctx.begin_ex("Render Debugger", Some(&mut open), WindowFlags::NONE) {
            for (i, view) in ShadingMode::ALL.into_iter().enumerate() {
                if i % 4 != 0 {
                    ctx.same_line_ex(0.0, 6.0);
                }
                if button(ctx, view.label()) {
                    *mode = view;
                }
            }
            separator(ctx);
            text(ctx, &format!("Current view: {}", mode.label()));
            match *mode {
                ShadingMode::ViewDepth => text_disabled(
                    ctx,
                    "Eye-space Z: near is black; 10 units = half intensity.",
                ),
                ShadingMode::Normals => {
                    text_disabled(ctx, "World-space shading normals. XYZ mapped to RGB.")
                }
                ShadingMode::IndirectDiffuse => {
                    text_disabled(
                        ctx,
                        "Diffuse indirect only: albedo and AO included; no specular.",
                    );
                    text_disabled(ctx, "Positive HDR mapped as L/(1+L) for display.");
                    text(ctx, renderer.last_irradiance_source());
                }
                ShadingMode::SunVisibility => text_disabled(
                    ctx,
                    "Directional shadow visibility: 0 = occluded, 1 = visible.",
                ),
                ShadingMode::PathTraced => {
                    use cairn_render::path_tracer::PathStatus;
                    let status = match renderer.path_status() {
                        PathStatus::Idle => {
                            "Path tracing does not support forests or this GPU yet.".into()
                        }
                        PathStatus::Building => "Preparing the scene...".into(),
                        PathStatus::Tracing { samples, triangles } => {
                            format!("{samples} samples per pixel, {triangles} triangles")
                        }
                        PathStatus::Unavailable(why) => format!("Not available: {why}."),
                    };
                    text(ctx, &status);
                    let mut bounces = renderer.path_bounces() as f32;
                    if slider_float(ctx, "Bounces", &mut bounces, 1.0, 16.0) {
                        renderer.set_path_bounces(bounces.round() as u32);
                    }
                    text_disabled(ctx, "The picture refines while the view stands still.");
                }
                _ => text_disabled(ctx, "Choose a surface view to isolate an output."),
            }
            separator(ctx);
            let aa = renderer.spatial_aa_mode_override();
            text(ctx, "Spatial fallback (only when TAA is inactive):");
            for (i, (label, mode)) in [
                ("Scene", None),
                ("Tangent", Some(SpatialAaMode::Tangent)),
                ("Fast Approx AA", Some(SpatialAaMode::FastApproximate)),
                ("Off", Some(SpatialAaMode::Off)),
            ]
            .into_iter()
            .enumerate()
            {
                if i > 0 {
                    ctx.same_line_ex(0.0, 6.0);
                }
                if button(ctx, label) {
                    renderer.set_spatial_aa_mode(mode);
                }
            }
            text_disabled(
                ctx,
                &format!(
                    "Override: {}",
                    match aa {
                        None => "Scene",
                        Some(SpatialAaMode::Off) => "Off",
                        Some(SpatialAaMode::Tangent) => "Tangent",
                        Some(SpatialAaMode::FastApproximate) => "Fast approximate (FXAA-inspired)",
                    }
                ),
            );
            text(ctx, "Direct sun contact shadows (SSCS):");
            let direct = renderer.direct_contact_shadows_override();
            for (i, (label, value)) in [
                ("Scene##sscs", None),
                ("On##sscs", Some(true)),
                ("Off##sscs", Some(false)),
            ]
            .into_iter()
            .enumerate()
            {
                if i > 0 {
                    ctx.same_line_ex(0.0, 6.0);
                }
                if button(ctx, label) {
                    renderer.set_direct_contact_shadows(value);
                }
            }
            text_disabled(
                ctx,
                &format!(
                    "SSCS override: {} (separate from AO)",
                    match direct {
                        None => "Scene (off without marker)",
                        Some(true) => "On",
                        Some(false) => "Off",
                    }
                ),
            );
            let current = renderer.contrast_sharpen_override();
            let mut strength = current.unwrap_or(0.0);
            if slider_float(ctx, "Contrast sharpen (CAS-like)", &mut strength, 0.0, 1.0) {
                renderer.set_contrast_sharpen(Some(strength));
            }
            if current.is_some() {
                if button(ctx, "Use scene sharpen") {
                    renderer.set_contrast_sharpen(None);
                }
            } else {
                text_disabled(ctx, "Scene controlled; Contrast Sharpen component = 0.35.");
            }
            separator(ctx);
            if self
                .updated
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(250))
            {
                self.snapshot = renderer.render_pass_timing();
                self.updated = Some(Instant::now());
            }
            if let Some(s) = &self.snapshot {
                text(
                    ctx,
                    match s.source {
                        TimingSource::GpuTimestamp => "GPU timestamp queries (ms)",
                        TimingSource::CpuEncoding => "CPU encode time (GPU timestamps unavailable)",
                    },
                );
                if let Some(frame) = s.timings.last_frame_index {
                    text_disabled(
                        ctx,
                        &format!(
                            "Sample #{frame} | pending {} | dropped {}",
                            s.pending_frames, s.timings.dropped_frames
                        ),
                    );
                    for pass in &s.timings.passes {
                        text(
                            ctx,
                            &format!(
                                "{}: {:.3} ms  (EMA {:.3})",
                                pass.name, pass.last_ms, pass.ema_ms
                            ),
                        );
                    }
                } else {
                    text_disabled(ctx, "Waiting for a completed sample.");
                }
            } else {
                text_disabled(ctx, "No rendered view sampled yet.");
            }
            text_disabled(
                ctx,
                "Sun shadow and opaque passes only; not total frame time.",
            );
        }
        ctx.end();
        self.open = open;
    }
}
