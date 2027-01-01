struct Params { inv_vp:mat4x4f, mirrored_vp:mat4x4f, rect:vec4f, eye_y:vec4f, tint_rough:vec4f, wet:vec4f };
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
    let w=h.xyz/h.w;
    if p.wet.x>0.5 {return wet_ground(w,sz);}
    let within=p.rect.zw-abs(w.xz-p.rect.xy);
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
fn hash3(q:vec2f)->vec3f {
    var v=fract(vec3f(q.xyx)*vec3f(0.1031,0.1030,0.0973));
    v+=dot(v,v.yzx+33.33);
    return fract((v.xxy+v.yzz)*v.zyx);
}
fn value_noise(q:vec2f)->f32 {
    let i=floor(q);let f=q-i;let u=f*f*(3.0-2.0*f);
    return mix(mix(hash3(i).x,hash3(i+vec2f(1,0)).x,u.x),mix(hash3(i+vec2f(0,1)).x,hash3(i+vec2f(1,1)).x,u.x),u.y);
}
// Rings of falling drops as a surface slope.
fn drop_rings(xz:vec2f,time:f32,amount:f32)->vec2f {
    var sum=vec2f(0);
    for(var i=0;i<3;i++){
        let grid=xz*(2.6+1.3*f32(i))+7.3*f32(i);
        let c=floor(grid);
        for(var k=0;k<4;k++){
            let cell=c+vec2f(f32(k&1),f32(k>>1))-select(vec2f(0),vec2f(1),fract(grid)<vec2f(0.5));
            let seed=hash3(cell+0.37);
            let clock=time*(0.7+0.5*seed.y)+seed.x*9.0;
            let hit=hash3(cell+floor(clock)*3.1);
            if hit.z>amount {continue;}
            let d=grid-cell-0.2-0.6*hit.xy;
            let r=length(d);let age=fract(clock);
            let front=r-age*0.55;
            sum+=d/max(r,0.02)*sin(front*46.0)*exp(-abs(front)*17.0)*(1.0-age)*(1.0-age);
        }
    }
    return sum;
}
fn mirrored_at(w:vec3f,offset:vec2f)->vec4f {
    let clip=p.mirrored_vp*vec4f(w.x+offset.x,p.eye_y.w,w.z+offset.y,1.0);
    if clip.w<=1e-5 {return vec4f(0.0);}
    return vec4f(clip.xy/clip.w*vec2f(0.5,-0.5)+0.5,clip.w,1.0);
}
// Same puddle field as route_rain_film in natural_route.wgsl. Standing water
// shows a sharp image broken by drop rings. The film between puddles spreads
// it into long vertical streaks, as rough wet asphalt does.
fn wet_ground(w:vec3f,size:vec2f)->vec4f {
    let within=p.rect.zw-abs(w.xz-p.rect.xy);
    let normal=normalize(cross(dpdx(w),dpdy(w)));
    let footprint=max(length(dpdx(w)),length(dpdy(w)));
    if min(within.x,within.y)<0.0 || abs(w.y-p.eye_y.w)>0.125 || abs(normal.y)<0.93 {return vec4f(0.0);}
    let wetness=clamp(0.45+0.7*p.wet.z,0.0,1.0);
    let pool=smoothstep(0.45,0.68,0.62*value_noise(w.xz*0.55+11.0)+0.38*value_noise(w.xz*2.1)+0.16*(wetness-0.6));
    let calm=1.0-smoothstep(0.012,0.06,footprint);
    let rings=drop_rings(w.xz,p.wet.y,0.25+0.7*p.wet.z)*calm;
    let to_eye=p.eye_y.xyz-w;
    let distance_m=length(to_eye);
    // A tilted facet moves the reflected image by twice its slope.
    let base=mirrored_at(w,rings*0.055*min(distance_m*0.25,1.5)*pool);
    if base.w==0.0 {return vec4f(0.0);}
    let texel=1.0/vec2f(textureDimensions(reflected));
    let rough=(1.0-pool)*(0.55+0.45*value_noise(w.xz*5.0));
    let reach=vec2f(0.0035,0.05)*rough+texel*vec2f(0.6,0.9);
    let turn=hash3(floor(w.xz*180.0)).x-0.5;
    var sum=vec3f(0.0);var total=0.0;
    for(var i=-5;i<=5;i++){
        for(var j=-1;j<=1;j++){
            let o=vec2f(f32(j)+0.35*turn,(f32(i)+0.5*turn)/2.5)*reach;
            let g=exp(-0.13*f32(i*i)-0.5*f32(j*j));
            let uv=clamp(base.xy+o,texel,1.0-texel);
            // Keep one bright lamp from leaving separate copies.
            let c=textureSampleLevel(reflected,lin,uv,0.0).rgb;
            let k=g/(1.0+0.25*max(c.r,max(c.g,c.b)));
            sum+=c*k;total+=k;
        }
    }
    let image=sum/max(total,1e-4);
    let inside=min(base.xy,1.0-base.xy);
    let edge=smoothstep(0.0,0.03,min(inside.x,inside.y))*smoothstep(0.0,0.25,min(within.x,within.y));
    let cos_v=clamp(to_eye.y/distance_m,0.0,1.0);
    let fresnel=0.03+0.97*pow(1.0-cos_v,5.0);
    let strength=mix(0.62*wetness,1.0,pool)*min(1.0,fresnel*1.35);
    // Water hides most of the ground's own shine. The film keeps it.
    let cover=edge*mix(0.30,0.88,pool)*wetness;
    return vec4f(image*strength/max(cover,0.01)*edge,cover);
}
