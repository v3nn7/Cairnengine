// Shared by forest, mist integration and river. Each pass supplies its own bindings.
struct MistFrame {
    viewport:vec4f, // inverse target dimensions, optical density scale, near slices per doubling
    slices:vec4f,   // near offset, extent, near interval count, cloud shadows
}

// A small tent on nearby ground and bark softens leaf shadows inside each
// cascade's guard band. Foliage and distant surfaces take one filtered sample.
fn canopy_sample(clip:vec4f,box:vec4f,z:f32,solid:bool)->f32{
    let uv=clip.xy*vec2f(0.5,-0.5)+0.5;
    if any(uv<box.xy)||any(uv>box.zw)||clip.z>1.0||clip.z<0.0{return 1.0;}
    let depth=clip.z-0.00055;
    if solid && z<40.0 {
        let r=0.68*(1.0-smoothstep(24.0,40.0,z))/vec2f(textureDimensions(shadow_map));
        let s=vec2f(r.x,-r.y);
        return 0.25*(
            textureSampleCompareLevel(shadow_map,shadow_sampler,clamp(uv+r,box.xy,box.zw),depth)+
            textureSampleCompareLevel(shadow_map,shadow_sampler,clamp(uv-r,box.xy,box.zw),depth)+
            textureSampleCompareLevel(shadow_map,shadow_sampler,clamp(uv+s,box.xy,box.zw),depth)+
            textureSampleCompareLevel(shadow_map,shadow_sampler,clamp(uv-s,box.xy,box.zw),depth));
    }
    return textureSampleCompareLevel(shadow_map,shadow_sampler,uv,depth);
}

fn canopy_visibility(p:vec3f,solid:bool)->f32{
    let z=dot(p-csm.eye_count.xyz,csm.forward_near.xyz);
    let count=u32(csm.eye_count.w);
    let world=vec4f(p,1);
    let i=dot(select(vec4u(0),vec4u(1),vec4f(z)>csm.splits),vec4u(1));
    var clip=camera.light_view_proj*world;
    var box=vec4f(0,0,1,1);
    if count>0u {
        if i>=count {return 1.0;}
        clip=csm.world_to_atlas[i]*world;
        box=csm.safe_uv[i];
    }
    let first=canopy_sample(clip,box,z,solid);
    if i+1u>=count {return first;}
    let start=csm.blend_start[i];
    let end=csm.splits[i];
    // Both projections cover the overlap. Filter inside each guard band
    // independently. The final split already blends into distant crown cover.
    if z>start && start<end {
        let next=canopy_sample(csm.world_to_atlas[i+1u]*world,csm.safe_uv[i+1u],z,solid);
        return mix(first,next,smoothstep(start,end,z));
    }
    return first;
}

fn cloud_sunlight(p:vec3f,sun:vec3f)->f32{
    if mist_frame.slices.w==0.0 || sun.y<=0.05 {return 1.0;}
    let ground=p.xz-sun.xz*(p.y/sun.y);
    let uv=ground/(vec2f(textureDimensions(sunlight_map))*6.0)+0.5;
    let light=textureSampleLevel(sunlight_map,coverage_sampler,uv,0.0).r;
    let edge=max(abs(uv.x-0.5),abs(uv.y-0.5));
    return mix(light,1.0,smoothstep(0.45,0.5,edge));
}

fn canopy_transfer(pixel:vec2f,d:f32)->vec4f {
    let slices=mist_frame.slices;
    // Use the original logarithmic spacing for nearby shafts. At the
    // join both segments address exactly the same boundary texel.
    let far=d>slices.y;
    let ratio=select(1.+d/slices.x,d/slices.y,far);
    let index=log2(ratio)*select(mist_frame.viewport.w,2.,far)+select(0.,slices.z,far);
    let depth=f32(textureDimensions(air_field).z);
    let z=(min(index,depth-1.)+0.5)/depth;
    return textureSampleLevel(air_field,coverage_sampler,vec3f(pixel*mist_frame.viewport.xy,z),0.);
}
