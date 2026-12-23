// Resource-free routing, appended once with experimental_materials/natural.wgsl.
// CPU instance_flags packs two exact integer bits into the existing pbr.w.
fn route_relief_enabled(flags: f32) -> bool {
    return (u32(flags) & 1u) != 0u;
}

fn route_wet_rock(flags: f32, metallic: f32) -> bool {
    return (u32(flags) & 2u) != 0u && metallic <= 0.0001;
}

fn route_wet_surface(albedo: vec3<f32>, roughness: f32, geo: vec3<f32>,
                     mapped: vec3<f32>, v: vec3<f32>) -> NaturalSurface {
    // Same physical controls as NaturalParams::rock(0.9, 0.72, 0.12).
    let params = NaturalParams(vec4<f32>(0.0, 0.9, 0.72, 1.0),
                               vec4<f32>(0.0, 0.0, 0.0, 0.12));
    return natural_surface(params, albedo, roughness, geo, mapped, v);
}
