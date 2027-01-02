//! Team-shared settings. Saving the sidecar does not write a scene, manifest or personal preferences.
use super::{EditorState, LogLevel};
use cairn_rimgui::drag3 as drag_float3;
use cairn_rimgui::{slider as slider_float, toggle as checkbox};
use cairn_tools::project_settings::{FILENAME, ProjectSettings, Quality, Snapshot};
use rimgui::{
    Cond, Vec2, WindowFlags, button, input_text_hint, separator, small_button, text, text_disabled,
    text_wrapped,
};
use std::path::Path;

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    pub current: ProjectSettings,
    draft: ProjectSettings,
    snapshot: Option<Snapshot>,
    status: String,
    new_layer: String,
}
impl Panel {
    pub fn load(root: Option<&Path>) -> Self {
        let Some(root) = root else {
            return Self {
                status: "Open a project to edit shared settings.".into(),
                ..Self::default()
            };
        };
        match Snapshot::load(root) {
            Ok(snapshot) => Self {
                current: snapshot.value.clone(),
                draft: snapshot.value.clone(),
                snapshot: Some(snapshot),
                ..Self::default()
            },
            Err(e) => Self {
                status: format!(
                    "Settings not applied: {e:#}. Original file is protected. Fix it and reload."
                ),
                ..Self::default()
            },
        }
    }
}

pub(super) fn apply(state: &mut EditorState) {
    let v = &state.project_settings.current;
    let [taa, shadows, probes] = v.quality.features();
    state.scene_renderer.set_temporal_aa(taa);
    state.scene_renderer.set_local_light_shadows(shadows);
    state.scene_renderer.set_reflection_probes(probes);
    let diffuse = v.local_diffuse;
    let spacing_supported = state
        .scene_renderer
        .set_local_diffuse_spacing(f32::from(diffuse.spacing_m));
    let sky_supported = state
        .scene_renderer
        .set_local_diffuse_sky_bounce(diffuse.sky_bounce);
    if let Ok(mut mix) = state.audio.mixer.lock() {
        use cairn_sound::audio_mixer::AudioBus::*;
        for (bus, gain) in [
            (Master, v.audio.master),
            (Music, v.audio.music),
            (Sfx, v.audio.sfx),
            (Ui, v.audio.ui),
        ] {
            mix.set_bus_gain(bus, gain);
        }
    }
    if (!spacing_supported && diffuse.spacing_m != 2) || (!sky_supported && diffuse.sky_bounce) {
        state.log(
            LogLevel::Warn,
            "Saved local diffuse GI options; this renderer cannot apply the requested feature.",
        );
    }
}

pub(super) fn show(state: &mut EditorState) {
    if !state.project_settings.open {
        return;
    }
    let ctx = &mut state.im_ctx;
    let panel = &mut state.project_settings;
    let mut open = panel.open;
    let mut apply_changes = false;
    let mut assign = None;
    let root = state.project.as_ref().map(|p| p.root_dir.as_path());
    ctx.set_next_window_size(Vec2::new(610., 535.), Cond::APPEARING);
    if ctx.begin_ex(
        "Project Settings",
        Some(&mut open),
        WindowFlags::NO_COLLAPSE,
    ) {
        text(ctx, "Shared project settings");
        text_disabled(ctx, FILENAME);
        if root.is_some() && button(ctx, "Reload saved settings") {
            let mut loaded = Panel::load(root);
            apply_changes = loaded.snapshot.is_some();
            if !apply_changes {
                // Invalid externally edited data must not silently change the live simulation.
                loaded.current = panel.current.clone();
                loaded.draft = panel.draft.clone();
            }
            *panel = loaded;
        }
        if let (Some(root), Some(snapshot)) = (root, panel.snapshot.as_mut()) {
            ctx.same_line();
            if button(ctx, "Save and apply") {
                match snapshot.save(root, &panel.draft) {
                    Ok(()) => {
                        panel.current = snapshot.value.clone();
                        panel.draft = panel.current.clone();
                        panel.status = "Applied and saved to this project.".into();
                        apply_changes = true;
                    }
                    Err(e) => panel.status = format!("Not saved: {e:#}"),
                }
            }
            ctx.same_line();
            if button(ctx, "Discard edits") {
                panel.draft = panel.current.clone();
                panel.status.clear();
            }
            if panel.current != panel.draft {
                text_disabled(ctx, "Unsaved changes");
            }
            separator(ctx);
            text(ctx, "Rendering / runtime quality");
            for (i, (q, label)) in [
                (Quality::Performance, "Performance"),
                (Quality::Balanced, "Balanced"),
                (Quality::Quality, "Quality"),
            ]
            .into_iter()
            .enumerate()
            {
                if i != 0 {
                    ctx.same_line();
                }
                let name = if q == panel.draft.quality {
                    format!("[{label}]")
                } else {
                    label.to_owned()
                };
                if small_button(ctx, &name) {
                    panel.draft.quality = q;
                }
            }
            let [taa, s, p] = panel.draft.quality.features();
            text_disabled(
                ctx,
                &format!("Temporal AA: {taa}   Local shadows: {s}   Probe reflections: {p}"),
            );
            separator(ctx);
            text(ctx, "Local irradiance-volume GI");
            let mut fine = panel.draft.local_diffuse.spacing_m == 1;
            if checkbox(ctx, "Fine local probes (1 m)", &mut fine) {
                panel.draft.local_diffuse.spacing_m = if fine { 1 } else { 2 };
            }
            checkbox(
                ctx,
                "Experimental diffuse sky bounce",
                &mut panel.draft.local_diffuse.sky_bounce,
            );
            text_disabled(
                ctx,
                "Applies to supported authored local volumes; no effect without a volume.",
            );
            separator(ctx);
            text(ctx, "Desktop Player / Dynamic Resolution (spatial)");
            let drs = &mut panel.draft.desktop_drs;
            checkbox(ctx, "Enable desktop DRS", &mut drs.enabled);
            let mut fps = f32::from(drs.target_fps);
            if slider_float(ctx, "Target GPU FPS budget", &mut fps, 30., 120.) {
                drs.target_fps = fps.round() as u16;
            }
            let mut min = f32::from(drs.min_percent);
            if slider_float(ctx, "Minimum render scale (%)", &mut min, 50., 100.) {
                drs.min_percent = (min / 5.).round() as u8 * 5;
            }
            text_disabled(
                ctx,
                &format!(
                    "GPU target: {:.2} ms   Render scale: {}â€“100%",
                    1000.0 / f32::from(drs.target_fps),
                    drs.min_percent
                ),
            );
            rimgui::text_wrapped(
                ctx,
                "Next desktop launch only. Editor view and captures stay native. Unsupported GPU timing falls back to native; this is spatial upscaling, not FSR.",
            );
            separator(ctx);
            text(ctx, "Desktop Player / Neural upscaling (CuNNy)");
            let neural = &mut panel.draft.neural_upscaling;
            checkbox(
                ctx,
                "Render at half resolution and upscale",
                &mut neural.enabled,
            );
            for (label, model) in [
                ("Fastest", "CuNNy-veryfast-SOFT.glsl"),
                ("Fast (default)", ""),
                ("Quality", "CuNNy-3x12-SOFT.glsl"),
            ] {
                let mut chosen = neural.model == model;
                if checkbox(ctx, label, &mut chosen) && chosen {
                    neural.model = model.to_owned();
                }
                ctx.same_line();
            }
            ctx.new_line();
            rimgui::text_wrapped(
                ctx,
                "Next desktop launch only, replaces dynamic resolution. Needs the model files from third_party/cunny (LGPL v3) next to the player.",
            );
            panel.draft.prepare_schema();
            separator(ctx);
            text(ctx, "Rigid-body physics");
            drag_float3(
                ctx,
                "Gravity (m/s²)",
                &mut panel.draft.physics.gravity,
                0.1,
                -1000.,
                1000.,
            );
            let mut hz = panel.draft.physics.tick_hz as f32;
            if slider_float(ctx, "Fixed tick (Hz)", &mut hz, 10., 240.) {
                panel.draft.physics.tick_hz = hz.round() as u16;
            }
            let mut steps = panel.draft.physics.max_steps as f32;
            if slider_float(ctx, "Catch-up step limit", &mut steps, 1., 16.) {
                panel.draft.physics.max_steps = steps.round() as u8;
            }
            separator(ctx);
            text(ctx, "Audio / mix gains");
            let a = &mut panel.draft.audio;
            for (name, gain) in [
                ("Master", &mut a.master),
                ("Music", &mut a.music),
                ("SFX", &mut a.sfx),
                ("UI", &mut a.ui),
            ] {
                slider_float(ctx, name, gain, 0., 1.);
            }
            separator(ctx);
            text(ctx, "Input / gameplay (not editor navigation)");
            slider_float(
                ctx,
                "Look scale",
                &mut panel.draft.input.look_scale,
                0.05,
                10.,
            );
            checkbox(ctx, "Invert vertical look", &mut panel.draft.input.invert_y);
            separator(ctx);
            text(ctx, "Scene layer names");
            let current_layer = state
                .selected_entity_id
                .and_then(|id| state.scene.entities.iter().find(|e| e.id == id))
                .map(|e| e.layer.as_str());
            text_disabled(
                ctx,
                &format!(
                    "Selected object's layer: {}",
                    current_layer.unwrap_or("(none)")
                ),
            );
            for layer in &panel.draft.layers {
                text(ctx, layer);
                if panel.current.layers.contains(layer)
                    && current_layer.is_some_and(|s| s != layer)
                    && !state.is_playing
                {
                    ctx.same_line();
                    if small_button(ctx, &format!("Assign to selection##layer-{layer}")) {
                        assign = Some(layer.clone());
                    }
                }
            }
            input_text_hint(
                ctx,
                "##new_project_layer",
                "New layer name",
                &mut panel.new_layer,
                48,
            );
            ctx.same_line();
            if small_button(ctx, "Add layer") {
                let mut next = panel.draft.clone();
                next.layers.push(panel.new_layer.trim().to_owned());
                match next.validate() {
                    Ok(()) => {
                        panel.draft = next;
                        panel.new_layer.clear();
                        panel.status.clear();
                    }
                    Err(e) => panel.status = e.to_string(),
                }
            }
            text_disabled(
                ctx,
                "Build targets are stored separately in build-profiles.json.",
            );
        }
        if !panel.status.is_empty() {
            text_wrapped(ctx, &panel.status);
        }
    }
    ctx.end();
    panel.open = open;
    if apply_changes {
        apply(state);
    }
    if let (Some(layer), Some(id)) = (assign, state.selected_entity_id) {
        state.push_undo();
        if let Some(e) = state.scene.entities.iter_mut().find(|e| e.id == id) {
            e.layer = layer;
        }
        state.log(LogLevel::Info, "Changed scene layer on selected object.");
    }
}
