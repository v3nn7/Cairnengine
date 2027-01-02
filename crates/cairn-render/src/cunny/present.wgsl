// The network works on display-encoded values. sRGB targets encode on store.
@group(0) @binding(0) var image:texture_2d<f32>;
@group(0) @binding(1) var linear_sampler:sampler;
struct Out {@builtin(position) clip:vec4f,@location(0) uv:vec2f}
@vertex fn vs(@builtin(vertex_index) i:u32)->Out {
    let p=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return Out(vec4f(p*2.-1.,0.,1.),vec2f(p.x,1.-p.y));
}
@fragment fn stored(v:Out)->@location(0) vec4f {
    return vec4f(textureSampleLevel(image,linear_sampler,v.uv,0.).rgb,1.);
}
@fragment fn decoded(v:Out)->@location(0) vec4f {
    let c=textureSampleLevel(image,linear_sampler,v.uv,0.).rgb;
    return vec4f(select(pow((c+0.055)/1.055,vec3f(2.4)),c/12.92,c<=vec3f(0.04045)),1.);
}
