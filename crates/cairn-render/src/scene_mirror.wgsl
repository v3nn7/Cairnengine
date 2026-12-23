struct Params { inv_vp:mat4x4f, mirrored_vp:mat4x4f, rect:vec4f, eye_y:vec4f, tint_rough:vec4f };
@group(0) @binding(0) var<uniform> p:Params;
@group(0) @binding(1) var zbuf:texture_depth_2d;
@group(0) @binding(2) var reflected:texture_2d<f32>;
@group(0) @binding(3) var lin:sampler;
@vertex fn vs(@builtin(vertex_index)i:u32)->@builtin(position)vec4f {
    let uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return vec4f(uv*2.0-1.0,0.0,1.0);
}
@fragment fn fs(@builtin(position)pixel:vec4f)->@location(0)vec4f {
    let sz=vec2f(textureDimensions(zbuf));
    let depth=textureLoad(zbuf,vec2i(pixel.xy),0);
    if depth>=0.999999{return vec4f(0.0);}
    let uv=pixel.xy/sz;
    let h=p.inv_vp*vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),depth,1.);
    if abs(h.w)<1e-6{return vec4f(0.0);}
    let w=h.xyz/h.w;let within=p.rect.zw-abs(w.xz-p.rect.xy);
    // Depth, not the screen rectangle, determines the receiving surface. Do not paint foreground objects.
    if min(within.x,within.y)<0.0 || abs(w.y-p.eye_y.w)>0.009{return vec4f(0.0);}
    let clip=p.mirrored_vp*vec4f(w,1.0);
    if clip.w<=1e-5{return vec4f(0.0);}
    let coord=clip.xy/clip.w*vec2f(0.5,-0.5)+vec2f(0.5);
    let inside=min(coord,1.0-coord);let border=smoothstep(0.0,0.016,min(inside.x,inside.y));
    var c=textureSampleLevel(reflected,lin,coord,0.0).rgb;
    let rough=p.tint_rough.w;
    if rough>0.11{
       let blur=min(8.0,(rough-0.10)*(rough-0.10)*max(2.,distance(p.eye_y.xyz,w))*10.0)/vec2f(textureDimensions(reflected));
       c=(2.0*c+textureSampleLevel(reflected,lin,coord+vec2f(blur.x,0.),0.).rgb+textureSampleLevel(reflected,lin,coord-vec2f(blur.x,0.),0.).rgb+
         textureSampleLevel(reflected,lin,coord+vec2f(0.,blur.y),0.).rgb+textureSampleLevel(reflected,lin,coord-vec2f(0.,blur.y),0.).rgb)/6.0;
    }
    let cos_v=clamp(abs(normalize(p.eye_y.xyz-w).y),0.,1.);
    let f=p.tint_rough.rgb+(1.0-p.tint_rough.rgb)*pow(1.0-cos_v,5.0);
    return vec4f(c*f,border*0.94);
}