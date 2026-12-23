// Test-only entry point. Unused scene bindings are omitted by auto-layout.
@group(0) @binding(1) var<uniform> cases: array<NaturalParams, 8>;
@group(0) @binding(2) var<storage, read_write> out_rows: array<vec4<f32>>;

@compute @workgroup_size(1)
fn check_natural() {
    let x = vec3f(1, 0, 0);
    let y = vec3f(0, 1, 0);
    let z = vec3f(0, 0, 1);
    let base = vec3f(0.5, 0.6, 0.4);
    let t = vec4f(x + z, 1.0); // requires Gram-Schmidt
    let g = NaturalGradients(x, y, x.xy, y.xy);
    let mirror = NaturalGradients(x, y, x.xy, -y.xy);
    let broken = NaturalGradients(x, y, x.xy, x.xy);
    let texel = vec3f(0.5, 0.8, 0.9); // tangent normal (0, 0.6, 0.8)
    let plus = cases[0].controls.w;
    let mapped = natural_normal(z, t, g, texel, 1.0, plus);

    for (var i = 0u; i < 4u; i++) {
        let rock = natural_surface(cases[i], base, 0.8, z, mapped, z);
        out_rows[i] = vec4f(rock.reflected, rock.roughness);
        out_rows[4u+i] = vec4f(rock.n, natural_direct(rock, z, -z).g);
        let leaf = natural_surface(cases[4u+i], base, 0.8, z, z, z);
        out_rows[8u+i] = vec4f(natural_direct(leaf, z, -z), natural_direct(leaf, z, z).g);
    }
    out_rows[12] = vec4f(natural_normal(z, t, g, texel, 1.0, cases[6].controls.w), 0);
    out_rows[13] = vec4f(natural_normal(z, vec4f(x, -1), g, texel, 1.0, plus), 0);
    out_rows[14] = vec4f(natural_normal(z, vec4f(0), mirror, texel, 1.0, plus), 0);
    out_rows[15] = vec4f(natural_normal(z, vec4f(z, 1), g, texel, 0.5, plus), 0);
    out_rows[16] = vec4f(natural_normal(z, vec4f(0), broken, texel, 1.0, plus), 0);
    out_rows[17] = vec4f(natural_normal(z, t, g, texel, 0.0, plus), 0);
    out_rows[18] = vec4f(natural_normal(z, t, g, vec3f(0.5), 1.0, plus), 0);
    out_rows[19] = vec4f(natural_normal(z, t, g, vec3f(0.5, 0.5, 1), 1.0, plus), 0);

    let dry = natural_surface(cases[0], base, 0.8, z, mapped, z);
    let front = natural_surface(cases[4], base, 0.8, z, mapped, z);
    let back = natural_surface(cases[4], base, 0.8, z, mapped, -z);
    let light = normalize(vec3f(0.2, -0.1, 1.0));
    out_rows[20] = vec4f(natural_direct(dry, z, light) - direct_ggx(mapped, z, light, base, 0.0, 0.8), 0);
    out_rows[21] = vec4f(natural_direct(front, z, light) - natural_direct(back, -z, -light), 0);
    out_rows[22] = vec4f(natural_direct(front, z, -light) - natural_direct(back, -z, light), 0);
    out_rows[23] = vec4f(back.n, back.geo.z);
    out_rows[24] = vec4f(natural_shadow_cos(front, -z), natural_shadow_offset(front, -z).z,
                         natural_shadow_cos(dry, -z), natural_shadow_offset(back, z).z);
    out_rows[25] = vec4f(natural_ambient(front, vec3f(0), vec3f(1)), 0);

    // Integrate f * cos(theta) over both hemispheres at normal incidence.
    // The flat, isotropic material is constant in azimuth. 128 midpoint samples.
    let sheet = natural_surface(cases[4], vec3f(1), 0.8, z, z, z);
    var energy = vec3f(0);
    var reference = 0.0;
    for (var j = 0; j < 128; j++) {
        let mu = (f32(j) + 0.5) / 128.0;
        let l = vec3f(sqrt(1.0 - mu * mu), 0, mu);
        energy += natural_direct(sheet, z, l) + natural_direct(sheet, z, -l);
        reference += direct_ggx(z, z, l, vec3f(1), 0.0, 0.8).g;
    }
    out_rows[26] = vec4f(energy, reference) * (6.28318531 / 128.0);
    let oblique = normalize(vec3f(0, -1, 0.1));
    let grazing = natural_surface(cases[4], base, 0.8, z, mapped, oblique);
    out_rows[27] = vec4f(grazing.n, 0);
    let polished = natural_surface(cases[3], base, 0.05, z, z, z);
    out_rows[28] = vec4f(polished.n, polished.roughness);
}


// Parse and validate the fragment interface against the real scene globals.
// The numerical probe above runs on a compute pipeline and does not rasterize.
@fragment
fn check_material_interface(in: VertexOutput) -> @location(0) vec4f {
    let p = cases[0];
    let g = NaturalGradients(dpdx(in.world_pos), dpdy(in.world_pos), dpdx(in.uv), dpdy(in.uv));
    let geo = normalize(in.world_normal);
    let texel = textureSample(normal_map, normal_sampler, in.uv).xyz;
    let mapped = natural_normal(geo, in.tangent, g, texel, select(0.0, maps.w, maps.z > 0.5), p.controls.w);
    let color = textureSample(color_map, color_sampler, in.uv).rgb;
    let base = in.color * select(vec3f(1), color, maps.x > 0.5);
    let mr = textureSample(mr_map, mr_sampler, in.uv).bg;
    let roughness = in.pbr.x * select(1.0, mr.y, maps.y > 0.5);
    let v = normalize(camera.camera_pos.xyz - in.world_pos);
    let s = natural_surface(p, base, roughness, geo, mapped, v);
    let l = normalize(-camera.sun_dir.xyz);
    let cosine = natural_shadow_cos(s, l);
    var shadow = sample_shadow_pcss(in.light_clip_pos, cosine);
    if (cosine > 0.001 && camera.debug_flags.z > 0.5) {
        let origin = in.world_pos + natural_shadow_offset(s, l) * 0.035;
        shadow = min(shadow, trace_box_shadow_soft(origin, l, -1, 12));
    }
    return vec4f(natural_direct(s, v, l) * camera.sun_color.rgb * shadow, 1.0);
}
