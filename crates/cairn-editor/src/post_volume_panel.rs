//! Author a real scene post-process volume from the selected entity inspector.
use cairn_components::comp_post_process::{
    PostProcessSettings, PostProcessVolumeComponent, PostProcessVolumeShape, ToneCurve,
};
use cairn_rimgui::{begin_combo, color as color_edit3, drag as drag_float, drag3 as drag_float3};
use cairn_rimgui::{selectable, slider as slider_float, toggle as checkbox};
use glam::Vec3;
use rimgui::{
    Context, HoveredFlags, MouseButton, button, collapsing_header_ex, end_combo, separator,
    small_button, text_disabled,
};
/// One slider. A right click sets it back to neutral.
fn row(ctx: &mut Context, label: &str, value: &mut f32, neutral: f32, min: f32, max: f32) {
    slider_float(ctx, &format!("{label}##post_volume"), value, min, max);
    if ctx.is_item_hovered(HoveredFlags::NONE) && ctx.io.mouse_clicked[MouseButton::Right as usize]
    {
        *value = neutral;
    }
}

/// Starting looks. Focus distance and range stay as authored: they depend on the scene.
fn presets() -> [(&'static str, PostProcessSettings); 8] {
    let base = PostProcessSettings {
        bloom_intensity: 0.,
        ..Default::default()
    };
    [
        ("Neutral", base),
        (
            "Cinematic",
            PostProcessSettings {
                tone_curve: ToneCurve::Aces,
                contrast: 1.12,
                saturation: 0.92,
                temperature: 0.12,
                bloom_intensity: 0.2,
                vignette_intensity: 0.3,
                film_grain: 0.15,
                chromatic_aberration: 0.15,
                motion_blur: 0.4,
                ..base
            },
        ),
        (
            "Vivid",
            PostProcessSettings {
                saturation: 1.35,
                contrast: 1.1,
                bloom_intensity: 0.15,
                sharpen: 0.3,
                ..base
            },
        ),
        (
            "Sunset",
            PostProcessSettings {
                temperature: 0.55,
                tint: 0.12,
                saturation: 1.15,
                bloom_intensity: 0.35,
                bloom_threshold: 0.8,
                lens_flare: 0.6,
                vignette_intensity: 0.2,
                ..base
            },
        ),
        (
            "Night",
            PostProcessSettings {
                exposure: -0.6,
                temperature: -0.5,
                saturation: 0.75,
                contrast: 1.15,
                bloom_intensity: 0.3,
                vignette_intensity: 0.4,
                film_grain: 0.2,
                ..base
            },
        ),
        (
            "Dream",
            PostProcessSettings {
                exposure: 0.3,
                contrast: 0.88,
                lift: 0.06,
                bloom_intensity: 0.6,
                bloom_threshold: 0.6,
                bloom_scatter: 0.9,
                dof_strength: 0.35,
                ..base
            },
        ),
        (
            "Old film",
            PostProcessSettings {
                saturation: 0.35,
                temperature: 0.4,
                contrast: 1.2,
                lift: 0.05,
                film_grain: 0.7,
                vignette_intensity: 0.55,
                chromatic_aberration: 0.35,
                lens_distortion: 0.15,
                ..base
            },
        ),
        (
            "Noir",
            PostProcessSettings {
                tone_curve: ToneCurve::Aces,
                saturation: 0.,
                contrast: 1.45,
                vignette_intensity: 0.5,
                film_grain: 0.35,
                ..base
            },
        ),
    ]
}

fn effects(ctx: &mut Context, s: &mut PostProcessSettings) {
    text_disabled(ctx, "PRESETS");
    for (i, (name, look)) in presets().into_iter().enumerate() {
        if i % 4 != 0 {
            ctx.same_line();
        }
        if small_button(ctx, &format!("{name}##post_preset")) {
            *s = PostProcessSettings {
                focus_distance: s.focus_distance,
                focus_range: s.focus_range,
                ..look
            };
        }
    }
    text_disabled(ctx, "Right-click a slider to reset it.");
    let d = PostProcessSettings::default();
    if collapsing_header_ex(ctx, "Exposure and tone##post_volume", true) {
        row(ctx, "Exposure (EV)", &mut s.exposure, d.exposure, -8., 8.);
        checkbox(ctx, "Auto exposure##post_volume", &mut s.auto_exposure);
        if begin_combo(ctx, "Tone curve##post_volume", s.tone_curve.label()) {
            for curve in ToneCurve::ALL {
                if selectable(ctx, curve.label(), s.tone_curve == curve) {
                    s.tone_curve = curve;
                }
            }
            end_combo(ctx);
        }
    }
    if collapsing_header_ex(ctx, "Color grading##post_volume", true) {
        row(
            ctx,
            "Temperature",
            &mut s.temperature,
            d.temperature,
            -1.,
            1.,
        );
        row(ctx, "Tint", &mut s.tint, d.tint, -1., 1.);
        row(ctx, "Saturation", &mut s.saturation, d.saturation, 0., 2.);
        row(ctx, "Contrast", &mut s.contrast, d.contrast, 0.5, 2.);
        row(ctx, "Hue shift", &mut s.hue_shift, d.hue_shift, -180., 180.);
        row(ctx, "Lift (shadows)", &mut s.lift, d.lift, -0.5, 0.5);
        row(ctx, "Gamma (midtones)", &mut s.gamma, d.gamma, 0.2, 3.);
        row(ctx, "Gain (highlights)", &mut s.gain, d.gain, 0., 2.);
        color_edit3(ctx, "Color filter##post_volume", &mut s.color_filter);
    }
    if collapsing_header_ex(ctx, "Bloom and flare##post_volume", true) {
        row(ctx, "Bloom", &mut s.bloom_intensity, 0., 0., 1.);
        drag_float(
            ctx,
            "Bloom threshold##post_volume",
            &mut s.bloom_threshold,
            0.05,
            0.,
            64.,
        );
        row(
            ctx,
            "Bloom spread",
            &mut s.bloom_scatter,
            d.bloom_scatter,
            0.,
            1.,
        );
        row(
            ctx,
            "Sun lens flare",
            &mut s.lens_flare,
            d.lens_flare,
            0.,
            2.,
        );
    }
    if collapsing_header_ex(ctx, "Depth of field##post_volume", true) {
        row(
            ctx,
            "Blur strength",
            &mut s.dof_strength,
            d.dof_strength,
            0.,
            1.,
        );
        ctx.begin_disabled(s.dof_strength <= 0.);
        drag_float(
            ctx,
            "Focus distance (m)##post_volume",
            &mut s.focus_distance,
            0.1,
            0.05,
            10000.,
        );
        drag_float(
            ctx,
            "Sharp range (m)##post_volume",
            &mut s.focus_range,
            0.1,
            0.,
            10000.,
        );
        ctx.end_disabled();
    }
    if collapsing_header_ex(ctx, "Lens and film##post_volume", true) {
        row(
            ctx,
            "Motion blur",
            &mut s.motion_blur,
            d.motion_blur,
            0.,
            1.,
        );
        row(
            ctx,
            "Vignette",
            &mut s.vignette_intensity,
            d.vignette_intensity,
            0.,
            1.,
        );
        slider_float(
            ctx,
            "Vignette softness##post_volume",
            &mut s.vignette_smoothness,
            0.01,
            1.,
        );
        let fringe = &mut s.chromatic_aberration;
        row(
            ctx,
            "Chromatic aberration",
            fringe,
            d.chromatic_aberration,
            0.,
            1.,
        );
        row(
            ctx,
            "Lens distortion",
            &mut s.lens_distortion,
            d.lens_distortion,
            -1.,
            1.,
        );
        row(ctx, "Film grain", &mut s.film_grain, d.film_grain, 0., 1.);
        row(ctx, "Sharpen", &mut s.sharpen, d.sharpen, 0., 1.);
        row(
            ctx,
            "Ambient occlusion",
            &mut s.ao_blend,
            d.ao_blend,
            0.,
            1.,
        );
        checkbox(
            ctx,
            "Neural ambient occlusion##post_volume",
            &mut s.neural_ao,
        );
    }
}

/// None = unchanged; Some(None) = remove; Some(Some(volume)) = replace after saving undo.
pub(super) fn inspect(
    ctx: &mut Context,
    original: &PostProcessVolumeComponent,
    camera: Vec3,
    center: Vec3,
    visible: bool,
    playing: bool,
) -> Option<Option<PostProcessVolumeComponent>> {
    separator(ctx);
    text_disabled(ctx, "POST PROCESS VOLUME");
    let mut preview = original.clone();
    preview.sanitize();
    let weight = if visible && camera.is_finite() && original.weight.is_finite() {
        preview.compute_blend_weight(center, camera)
    } else {
        0.0
    };
    text_disabled(ctx, &format!("Camera contribution: {:.0}%", weight * 100.));
    if playing {
        text_disabled(ctx, "Stop Play to edit this volume.");
        return None;
    }
    let mut v = original.clone();
    if small_button(ctx, "Remove##post_volume") {
        return Some(None);
    }
    checkbox(ctx, "Enabled##post_volume", &mut v.enabled);
    for (i, (label, kind)) in [
        ("Global", PostProcessVolumeShape::Global),
        (
            "Box",
            PostProcessVolumeShape::Box {
                half_extents: Vec3::splat(5.),
            },
        ),
        ("Sphere", PostProcessVolumeShape::Sphere { radius: 5. }),
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            ctx.same_line();
        }
        let active = std::mem::discriminant(&v.shape) == std::mem::discriminant(&kind);
        if small_button(
            ctx,
            &format!(
                "{}{label}##post_volume_shape_{i}",
                if active { "* " } else { "" }
            ),
        ) && !active
        {
            v.shape = kind;
        }
    }
    let mut priority = v.priority as f32;
    if drag_float(
        ctx,
        "Priority##post_volume",
        &mut priority,
        1.,
        -10000.,
        10000.,
    ) {
        v.priority = priority.round() as i32;
    }
    slider_float(ctx, "Weight##post_volume", &mut v.weight, 0., 1.);
    match &mut v.shape {
        PostProcessVolumeShape::Global => {}
        PostProcessVolumeShape::Box { half_extents } => {
            let mut size = half_extents.to_array();
            if drag_float3(
                ctx,
                "Half-size (m)##post_volume",
                &mut size,
                0.1,
                0.,
                10000.,
            ) {
                *half_extents = Vec3::from_array(size);
            }
        }
        PostProcessVolumeShape::Sphere { radius } => {
            drag_float(ctx, "Radius (m)##post_volume", radius, 0.1, 0., 10000.);
        }
    }
    if v.is_local() {
        drag_float(
            ctx,
            "Blend distance (m)##post_volume",
            &mut v.blend_distance,
            0.1,
            0.,
            10000.,
        );
        rimgui::text_wrapped(
            ctx,
            "Local dimensions use world axes/meters; transform moves the center.",
        );
    }
    effects(ctx, &mut v.settings);
    rimgui::text_wrapped(
        ctx,
        "Effects show in Shaded mode, in Play and in the Player. The Post FX box in the toolbar turns them off in the Scene view.",
    );
    if button(ctx, "Reset volume##post_volume") {
        v = Default::default();
    }
    if original != &v {
        v.sanitize();
        Some(Some(v))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_valid_and_distinct() {
        let all = presets();
        for (i, (name, look)) in all.iter().enumerate() {
            let mut clean = *look;
            clean.sanitize();
            assert_eq!(clean, *look, "{name} is out of range");
            assert!(all[..i].iter().all(|(_, other)| other != look), "{name}");
        }
    }
}
