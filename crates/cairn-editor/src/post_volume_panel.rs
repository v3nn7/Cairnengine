//! Author a real scene post-process volume from the selected entity inspector.
use cairn_components::comp_post_process::{PostProcessVolumeComponent, PostProcessVolumeShape};
use glam::Vec3;
use rimgui::{
    Context, button, checkbox, drag_float, drag_float3, separator, slider_float, small_button,
    text_disabled,
};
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
    slider_float(
        ctx,
        "Exposure (EV)##post_volume",
        &mut v.settings.exposure,
        -8.,
        8.,
    );
    slider_float(
        ctx,
        "HDR bloom##post_volume",
        &mut v.settings.bloom_intensity,
        0.,
        1.,
    );
    drag_float(
        ctx,
        "Bloom threshold##post_volume",
        &mut v.settings.bloom_threshold,
        0.05,
        0.,
        64.,
    );
    slider_float(
        ctx,
        "Vignette##post_volume",
        &mut v.settings.vignette_intensity,
        0.,
        1.,
    );
    slider_float(
        ctx,
        "Vignette softness##post_volume",
        &mut v.settings.vignette_smoothness,
        0.01,
        1.,
    );
    rimgui::text_wrapped(
        ctx,
        "Exposure, HDR bloom and vignette are live in Shaded mode. Saturation, contrast and AO fields remain reserved.",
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
