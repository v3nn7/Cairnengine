@group(0) @binding(5) var air_field:texture_3d<f32>;
@group(0) @binding(6) var<uniform> mist_frame:MistFrame;
@group(0) @binding(7) var air_out:texture_storage_3d<rgba16float,write>;

@group(0) @binding(9) var sunlight_map:texture_2d<f32>;

// A rain shower adds both a thin elevated curtain and a dense low layer.
// Keep the optical depth independent of view azimuth. Only the light
// scattered back along the ray depends on the angle to the sun.
fn valley_source(air:CaAir,mu:f32,rain:f32)->vec3f {
    let phase=ca_hg(mu,0.53);
    return air.sun*(0.024+mix(0.59,0.34,rain)*phase);
}
fn valley_fill(air:CaAir,rain:f32)->vec3f {
    let clear=mix(vec3f(0.56,0.55,0.53),vec3f(0.33,0.42,0.55),weather.highland);
    return air.fill*mix(clear,vec3f(0.44,0.45,0.47),rain);
}
fn valley_extinction(height:f32,rain:f32)->f32 {
    let above=max(height+4.,0.);
    if weather.highland>0. {
        // Dry air above open slopes. A thin haze still collects in the gorge.
        return 0.00021 + 0.000095*rain + (0.00016+0.00062*rain)*exp(-max(height+70.,0.)/38.);
    }
    return 0.00027 + 0.000095*rain + (0.00035+0.00062*rain)*exp(-above/47.);
}

// Mirrors have a different ray origin from the volume. The same
// coefficients evaluated at the midpoint give a cheap single interval.
fn forest_air(pixel:vec2f,ray:vec3f,d:f32,mirror:bool)->vec4f {
    let weight=select(min(1.,mist_frame.viewport.z),0.,mirror);
    var integrated=vec4f(0.,0.,0.,1.);
    if weight>0. {
        integrated=canopy_transfer(pixel,d);
        if weight>=1. {return integrated;}
    }
    let eye=camera.camera_pos.xyz;
    let air=ca_air(eye.y,camera.sun_dir.xyz,camera.sun_color.rgb,camera.sky_color.rgb,camera.ambient_color.rgb);
    let rain=weather.w;
    let mid=eye+ray*(0.5*d);
    let source=valley_fill(air,rain)+valley_source(air,dot(ray,air.to_sun),rain);
    let transmission=exp(-d*valley_extinction(mid.y,rain));
    // Blend in radiance and transmission, not in the midpoint density.
    // The limit at zero is the exact analytic path, including steep views.
    return mix(vec4f(source*(1.-transmission),transmission),integrated,weight);
}

@compute @workgroup_size(8,8,1)
fn canopy_air(@builtin(global_invocation_id) id:vec3u) {
    let size=textureDimensions(air_out);
    if any(id.xy>=size.xy) {return;}
    let uv=(vec2f(id.xy)+0.5)/vec2f(size.xy);
    let far_h=camera.inv_view_proj*vec4f(uv*vec2f(2,-2)+vec2f(-1,1),0.5,1.0);
    let eye=camera.camera_pos.xyz;
    let ray=ca_unit(far_h.xyz-far_h.w*eye);
    let air=ca_air(eye.y,camera.sun_dir.xyz,camera.sun_color.rgb,camera.sky_color.rgb,camera.ambient_color.rgb);
    let fill=air.fill*mix(0.26,0.15,weather.w);
    // Rain increases extinction, but only a small portion of the incident
    // energy returns to the camera. Preserve contrast under near crowns.
    let phase=ca_hg(dot(ray,air.to_sun),0.62);
    let direct=air.sun*mix(0.11+1.58*phase,0.028+0.55*phase,weather.w)
        *mix(vec3f(1),vec3f(1.11,0.91,0.58),weather.w);
    // Below one the receivers crossfade from their no-volume solution.
    let strength=max(1.,mist_frame.viewport.z);
    let extinction=(0.00145+weather.w*CA_MIST_EXTINCTION*0.56)*strength;
    let far_fill=valley_fill(air,weather.w);
    let far_direct=valley_source(air,dot(ray,air.to_sun),weather.w);
    let offset=forest_hash(vec2f(id.xy));
    var sum=vec3f(0.0);
    var trans=1.0;
    var start=0.0;
    textureStore(air_out,vec3u(id.xy,0u),vec4f(sum,trans));
    let near_count=u32(mist_frame.slices.z);
    for(var i=1u;i<=near_count;i++){
        let end=mist_frame.slices.x*(exp2(f32(i)/mist_frame.viewport.w)-1.0);
        // Stratify the shadow samples in depth, keeping them stable across frames.
        let middle=eye+ray*(0.5*(start+end));
        let delta=ray*(end-start)*(0.12+0.26*fract(offset+f32(i)*0.618034));
        let visibility=0.5*(canopy_visibility(middle-delta,false)+canopy_visibility(middle+delta,false));
        let density=0.16+0.84*exp(-max(middle.y+5.0,0.0)/CA_MIST_HEIGHT_M);
        var sheet=1.0;
        if weather.w>0.0 {
            // Wind carries bands of spray through the valley in world space.
            let advected=middle.xz-weather.y*weather.x*vec2f(1.57,0.62);
            let band=forest_noise(advected*vec2f(0.086,0.038)+middle.y*vec2f(0.013,0.003));
            sheet+=weather.w*0.79*(band-0.5);
        }
        let sigma=extinction*density*sheet;
        let step_t=exp(-sigma*(end-start));
        let shaded=fill+direct*visibility*cloud_sunlight(middle,air.to_sun);
        sum+=trans*(1.0-step_t)*shaded;
        trans*=step_t;
        textureStore(air_out,vec3u(id.xy,i),vec4f(sum,trans));
        start=end;
    }
    // Long paths remain in the same integral. Cloud shadows are evaluated
    // in world space so they continue to attenuate forward scattering.
    for(var j=near_count+1u;j<size.z;j++){
        let end=mist_frame.slices.y*exp2(0.5*f32(j-near_count));
        let middle=eye+ray*(0.5*(start+end));
        var sheet=1.;
        if weather.w>0. {
            let drift=middle.xz-weather.y*weather.x*vec2f(1.57,0.62);
            let band=forest_noise(drift*vec2f(0.005,0.003)+middle.y*0.001);
            sheet+=0.7*weather.w*(band-0.5);
        }
        let gain=sheet*(1.+0.65*(strength-1.));
        let tau=valley_extinction(middle.y,weather.w)*gain*(end-start);
        let step_t=exp(-tau);
        let shadow=cloud_sunlight(middle,air.to_sun);
        sum+=trans*(1.-step_t)*(far_fill+far_direct*shadow);
        trans*=step_t;
        textureStore(air_out,vec3u(id.xy,j),vec4f(sum,trans));
        start=end;
    }
}
