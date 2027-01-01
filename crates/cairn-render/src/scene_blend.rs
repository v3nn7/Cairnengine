//! Alpha-blended surfaces: glTF `alphaMode: BLEND` parts and entities with `opacity < 1`.
//!
//! They are drawn back to front over the finished opaque scene, tested against its depth
//! without writing it. They cast no shadows and stay out of reflections and contact shading.
use anyhow::{Result, ensure};

/// Alpha for `InstanceRaw::color`. A negative sign tells the shader to multiply by the alpha
/// of the base color map, which glTF defines only for `BLEND` materials.
pub(crate) fn instance_alpha(opacity: f32, factor: f32, material_blend: bool) -> f32 {
    if material_blend {
        -(opacity * factor)
    } else {
        opacity
    }
}

/// Forward shader that outputs coverage. Lighting stays identical to opaque surfaces.
pub(crate) fn shader(source: &str) -> Result<String> {
    let mut src = source.replace("\r\n", "\n");
    for (from, to) in [
        (
            "    @location(7) tangent: vec4<f32>,\n};",
            "    @location(7) tangent: vec4<f32>,\n    @location(8) alpha: f32,\n};",
        ),
        (
            "out.color = inst.color.rgb;",
            "out.color = inst.color.rgb;\n    out.alpha = inst.color.a;",
        ),
        (
            "@fragment\nfn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {",
            "fn opaque_surface(in: VertexOutput) -> vec4<f32> {",
        ),
    ] {
        ensure!(
            src.matches(from).count() == 1,
            "blend shader anchor: {from}"
        );
        src = src.replacen(from, to, 1);
    }
    src.push_str(
        "
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let texel = textureSample(color_map, color_sampler, in.uv).a;
    let mapped = select(1.0, texel, maps.x > 0.5 && in.alpha < 0.0);
    let alpha = clamp(abs(in.alpha) * mapped, 0.0, 1.0);
    // Clear glass: only the color of the body is thin, its surface reflects at full strength.
    let glass = in.alpha < 0.0 && maps.x < 0.5 && maps.y < 0.5 && in.pbr.x < 0.3
        && in.pbr.y < 0.1 && camera.debug_flags.x < 0.5;
    var surface = in;
    surface.color *= select(1.0, alpha, glass);
    let lit = opaque_surface(surface).rgb;
    let n = normalize(in.world_normal);
    let facing = abs(dot(n, normalize(camera.camera_pos.xyz - in.world_pos)));
    // What the surface reflects cannot pass through it as well.
    let fresnel = 0.04 + 0.96 * pow(1.0 - facing, 5.0);
    return select(vec4<f32>(lit * alpha, alpha), vec4<f32>(lit, mix(alpha, 1.0, fresnel)), glass);
}
",
    );
    Ok(src)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode, readback_texture_rgba};
    use cairn_scene::{FlyCamera, Scene};
    use glam::Vec3;

    #[test]
    fn production_shader_variants_validate() {
        for probes in [false, true] {
            let src = shader(&crate::forward_source::source(probes)).unwrap();
            let module = naga::front::wgsl::parse_str(&src).unwrap();
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
        }
    }

    /// Unlit view, so the expected mix is exact: red and green panes before a blue wall.
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn panes_mix_in_depth_order_gpu() -> Result<()> {
        const W: u32 = 64;
        const H: u32 = 64;
        let gpu = GpuContext::new_headless(W, H)?;
        let target = OffscreenTarget::new(&gpu.device, W, H, wgpu::TextureFormat::Rgba8Unorm);
        let cam = FlyCamera {
            position: Vec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            ..Default::default()
        };
        let mut r = SceneRenderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        r.set_show_grid(false);
        let mut render = |scene: &Scene, mode| {
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            r.render_to_view_with_mode(
                &gpu.device,
                &gpu.queue,
                &mut cmd,
                &target.view,
                &target.depth.view,
                W,
                H,
                &cam,
                scene,
                mode,
            );
            gpu.queue.submit([cmd.finish()]);
            let px = readback_texture_rgba(&gpu.device, &gpu.queue, &target.texture, W, H);
            let i = ((H / 2 * W + W / 2) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        // Center pixel for boxes given as (distance, color, opacity) along the view axis.
        let build = |boxes: &[(f32, [f32; 3], f32)]| {
            let mut scene = Scene::default_demo();
            scene.entities.clear();
            for &(distance, color, opacity) in boxes {
                let id = scene.add_cube("Box", cam.forward() * distance);
                let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
                (e.color, e.opacity) = (color, opacity);
                e.scale = Vec3::splat(1.5);
            }
            scene
        };
        let (red, green, blue) = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let unlit = ShadingMode::Unlit;
        let solid = render(&build(&[(9., blue, 1.)]), unlit);
        assert_eq!(solid, [0, 0, 255]);
        let half = render(&build(&[(9., blue, 1.), (4., red, 0.5)]), unlit);
        // Red is nearest whatever the scene order is.
        let panes = [(9., blue, 1.), (4., red, 0.5), (6., green, 0.5)];
        let mut reversed = panes;
        reversed.reverse();
        let ordered = render(&build(&panes), unlit);
        assert_eq!(ordered, render(&build(&reversed), unlit));
        assert!(
            ordered[0] > ordered[1] && ordered[1] >= ordered[2],
            "{ordered:?}"
        );
        assert!(half[0] > 100 && half[2] > 100 && half[1] == 0, "{half:?}");
        // Solid objects hide panes behind them; zero opacity draws nothing.
        assert_eq!(
            render(&build(&[(4., blue, 1.), (6., red, 0.5)]), unlit),
            solid
        );
        assert_eq!(
            render(&build(&[(9., blue, 1.), (4., red, 0.)]), unlit),
            solid
        );
        // The lit path, with temporal AA and screen reflections, also mixes both colors.
        let lit = render(
            &build(&[(9., blue, 1.), (4., red, 0.5)]),
            ShadingMode::Shaded,
        );
        let wall = render(&build(&[(9., blue, 1.)]), ShadingMode::Shaded);
        assert!(lit[0] > wall[0] && lit != wall, "{lit:?} {wall:?}");
        Ok(())
    }
}
