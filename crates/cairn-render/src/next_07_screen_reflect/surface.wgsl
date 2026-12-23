// Append only to the MRT forward variant. Values are scene-linear before post-FX.
struct SsrSurface {
    @location(0) opaque: vec4<f32>,
    @location(1) normal_roughness: vec4<f32>,
    @location(2) fallback: vec4<f32>,
    @location(3) response: vec4<f32>,
}

fn ssr_surface(opaque: vec4<f32>, normal: vec3<f32>, roughness: f32,
               fallback: vec3<f32>, response: vec3<f32>) -> SsrSurface {
    return SsrSurface(opaque, vec4<f32>(normal, roughness),
                      vec4<f32>(fallback, 0.0), vec4<f32>(response, 0.0));
}
