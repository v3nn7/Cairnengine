// Averages the 4x4 rotation pattern of nnao.wgsl on the same surface.
@group(0) @binding(0) var signal:texture_2d<f32>;
@vertex fn full_vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    return vec4f(f32((i<<1u)&2u)*2.0-1.0,f32(i&2u)*2.0-1.0,0.0,1.0);
}
@fragment fn blur_fs(@builtin(position) pixel:vec4f)->@location(0) vec4f {
    let p=vec2i(pixel.xy);
    let last=vec2i(textureDimensions(signal))-1;
    let center=textureLoad(signal,p,0);
    if center.y>=65000.0 {return center;}
    let tolerance=0.03+0.012*center.y;
    var sum=center.x*1e-3;
    var total=1e-3;
    for(var i=0;i<16;i++){
        let s=textureLoad(signal,clamp(p+vec2i(i&3,i>>2u)-vec2i(2,2),vec2i(0),last),0).xy;
        let error=(s.y-center.y)/tolerance;
        let w=exp2(-error*error);
        sum+=s.x*w;
        total+=w;
    }
    return vec4f(sum/total,center.yzw);
}
