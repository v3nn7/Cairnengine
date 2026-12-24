// Camera prefix is byte-compatible with the shared camera uniform.
struct Camera { vp:mat4x4<f32>, inv_vp:mat4x4<f32>, light_vp:mat4x4<f32>, eye:vec4<f32>, sun_dir:vec4<f32>, sun_color:vec4<f32>, ambient_color:vec4<f32> };
@group(0) @binding(0) var<uniform> cam:Camera;
@group(1) @binding(0) var depths:texture_depth_2d;
@group(1) @binding(1) var normals:texture_2d<f32>;

struct Geo { @builtin(position) pos:vec4<f32>, @location(0) n:vec3<f32> };
@vertex fn geom_vs(@location(0) p:vec3<f32>, @location(1) n:vec3<f32>,
                   @location(2) x:vec4<f32>, @location(3) y:vec4<f32>,
                   @location(4) z:vec4<f32>, @location(5) t:vec4<f32>) -> Geo {
    let m=mat4x4<f32>(x,y,z,t);
    let cof=mat3x3<f32>(cross(y.xyz,z.xyz),cross(z.xyz,x.xyz),cross(x.xyz,y.xyz));
    var o:Geo; o.pos=cam.vp*(m*vec4<f32>(p,1.0));
    o.n=(cof*n)*sign(dot(x.xyz,cof[0])); return o;
}
@fragment fn geom_fs(i:Geo)->@location(0) vec4<f32> {
    let n=i.n*inverseSqrt(max(1e-20,dot(i.n,i.n)));
    return vec4<f32>(n*0.5+0.5,1.0);
}
@vertex fn full_vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32> {
    return vec4<f32>(f32((i<<1u)&2u)*2.0-1.0,f32(i&2u)*2.0-1.0,0.0,1.0);
}
fn reconstruct(ij:vec2<i32>, dims:vec2<f32>, d:f32)->vec3<f32> {
    let uv=(vec2<f32>(ij)+0.5)/dims;
    let h=cam.inv_vp*vec4<f32>(uv*vec2<f32>(2.0,-2.0)+vec2<f32>(-1.0,1.0),d,1.0);
    return h.xyz/h.w;
}
fn horizon_visibility(ij:vec2i)->vec2f {
    let extent_i=vec2<i32>(textureDimensions(depths)); let dims=vec2<f32>(extent_i);
    let d=textureLoad(depths,ij,0);
    if(d>=1.0){return vec2<f32>(1.0,65504.0);}
    let p=reconstruct(ij,dims,d);
    let nr=textureLoad(normals,ij,0).xyz*2.0-1.0;
    let n=nr*inverseSqrt(max(dot(nr,nr),1e-7));
    let eye_dist=min(distance(p,cam.eye.xyz),65000.0);
    let clip_w=abs((cam.vp*vec4<f32>(p,1.0)).w);
    let y_proj=length(vec3<f32>(cam.vp[0].y,cam.vp[1].y,cam.vp[2].y));
    // Radius is in world units. The screen-space cap limits undersampling in close-ups.
    let radius=0.85;
    let radius_px=min(45.0,radius*0.5*dims.y*y_proj/max(clip_w,0.001));
    if(radius_px<1.0){return vec2<f32>(1.0,eye_dist);}
    let directions=array<vec2<f32>,8>(
        vec2<f32>(1,0),vec2<f32>(0.707107,0.707107),vec2<f32>(0,1),vec2<f32>(-0.707107,0.707107),
        vec2<f32>(-1,0),vec2<f32>(-0.707107,-0.707107),vec2<f32>(0,-1),vec2<f32>(0.707107,-0.707107));
    let rings=array<f32,3>(0.16,0.44,0.87);
    var total=0.0;
    for(var i=0u;i<8u;i++){
        var horizon=0.0;
        for(var j=0u;j<3u;j++){
            let q=ij+vec2<i32>(round(directions[i]*max(radius_px*rings[j],1.0)));
            if(any(q<vec2<i32>(0))||any(q>=extent_i)){continue;}
            let qd=textureLoad(depths,q,0); if(qd>=1.0){continue;}
            let delta=reconstruct(q,dims,qd)-p; let ds=dot(delta,delta);
            if(ds<1e-6||ds>=radius*radius){continue;}
            let dist=sqrt(ds);
            // A small positive height bias rejects the flat receiver itself. Remote or
            // unrelated foreground silhouettes fade out in true three-dimensional distance.
            let sine=max((dot(delta,n)-0.011)/dist-0.045,0.0);
            let weight=1.0-smoothstep(radius*0.33,radius,dist);
            horizon=max(horizon,sine*weight);
        }
        total+=horizon;
    }
    let visibility=1.0-min(0.78,total*(1.55/8.0));
    return vec2<f32>(visibility,eye_dist);
}

@fragment fn visibility_fs(@builtin(position) pixel:vec4f)->@location(0) vec2f {return horizon_visibility(vec2i(pixel.xy));}
