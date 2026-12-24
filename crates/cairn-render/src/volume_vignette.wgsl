// Screen-space radial multiply using the existing tonemap CPU falloff convention.
struct Params {
    intensity: f32,
    smoothness: f32,
    aspect: f32,
    manual_srgb: f32,
}
@group(0) @binding(0) var<uniform> params: Params;
struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}
@vertex
fn vs(@builtin(vertex_index) index:u32)->VsOut {
    let xy=vec2f(f32((index<<1u)&2u),f32(index&2u));
    return VsOut(vec4f(xy*2.0-1.0,0.0,1.0),xy);
}
@fragment
fn fs(input:VsOut)->@location(0) vec4f {
    let p=(input.uv-0.5)*2.0;
    let d=length(vec2f(p.x*params.aspect,p.y));
    let inner=1.0-params.intensity;
    var gain=1.0-params.intensity*smoothstep(inner,inner+params.smoothness,d);
    // Plain UNORM already receives display-encoded RGB in the resolve;
    // approximate its power-law transfer. sRGB attachments blend linearly.
    if params.manual_srgb>0.0 {gain=pow(gain,1.0/2.2);}
    return vec4f(vec3f(gain),1.0);
}
