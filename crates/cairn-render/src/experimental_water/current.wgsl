// The generated channel shares its origin with the one-metre contact grid.
// Slopes are signed pairs stored in a seamless 6.4 m tile.
@group(1) @binding(9) var current_map:texture_2d<f32>;
@group(1) @binding(10) var slope_map:texture_2d<f32>;
@group(1) @binding(11) var slope_sampler:sampler;

struct Current {
    velocity:vec2f,
    depth:f32,
    shear:f32,
}
fn channel_at(p:vec2f)->Current{
    let grid=river_contacts[0];
    let data=textureSampleLevel(current_map,coverage_sampler,(p-grid.xy)/grid.zw,0.0)*255.0;
    return Current(vec2f((data.x-128.0)/126.0,data.y/170.0),data.z/127.5,data.w/255.0);
}

// Cross-fade two local advections. The old patch has zero weight when
// its displacement resets, and the sum of squared weights stays one.
// This prevents the surface from calming down twice per cycle.
fn advect(p:vec2f, travel:vec2f, cycle:f32, lod:f32)->vec4f {
    let age=vec2f(cycle,fract(cycle+0.5))-0.5;
    let w=normalize(1.0+cos(age*6.2831853));
    let a=textureSampleLevel(slope_map,slope_sampler,(p-travel*age.x)*0.15625,lod);
    let b=textureSampleLevel(slope_map,slope_sampler,(p-travel*age.y)*0.15625+vec2f(0.39,0.73),lod);
    let zero=vec4f(128.0/255.0);
    return (a-zero)*w.x+(b-zero)*w.y;
}

fn stream_slope(p:vec2f, bed:Current, footprint:f32)->vec3f {
    let weather=water.waves[0].amplitude.z;
    let flow=water.waves[6].amplitude.w;
    let short=water.waves[7].amplitude.zw;
    let wind=vec2f(0.17,0.064)*water.optics.z;
    let rot=mat2x2f(0.8,0.6,-0.6,0.8);
    let speed=length(bed.velocity);
    let depth=smoothstep(0.0,0.43,bed.depth);
    let drift=bed.velocity+wind;
    let lod=log2(max(1.0,footprint*36.0));
    // Deform the wave fronts over several metres. The two octaves
    // have different directions, speeds and reset periods.
    let warp=sin(p.yx*vec2f(1.82,1.36)+short.y)*0.083;
    let long_wave=advect(p+warp,2.8*drift,flow,lod);
    let small=advect(rot*(p-warp)*2.12,rot*(bed.velocity*0.83-wind.yx)*3.604,short.x,lod+1.08);
    let ripple=transpose(rot)*(0.81*small.xy+0.52*small.zw);
    let rough=0.52+0.46*depth+0.46*bed.shear;
    let strength=water.optics.z*rough;
    let gradient=(0.24*long_wave.xy+0.31*long_wave.zw+
        (0.25+0.08*speed+0.12*weather)*ripple)*strength;
    let unresolved=smoothstep(0.022,0.18,footprint);
    return vec3f(gradient,0.0058*strength*strength*unresolved);
}

fn current_surface(input:WaterVertex)->Surface{
    let p=input.world.xz;
    let footprint=max(length(dpdx(p)),length(dpdy(p)));
    let bed=channel_at(p);
    let slopes=stream_slope(p,bed,footprint);
    let rain=water.waves[0].amplitude.zw;
    var gradient=slopes.xy;
    if rain.x>0.0 && footprint<0.06 {
        let ring=rain_gradient(p*RAIN_SPACING.x,rain.y)+rain_gradient(p*RAIN_SPACING.y+RAIN_SHIFT,rain.y);
        gradient+=ring*0.108*rain.x*(1.0-smoothstep(0.01,0.06,footprint));
    }
    let up=vec3f(0,1,0);
    let n=unit_or(input.normal-vec3f(gradient.x,0,gradient.y),up);
    let v=unit_or(camera.camera_pos.xyz-input.world,up);
    let alpha=water.optics.y*water.optics.y;
    let tangent=normalize(bed.velocity+vec2f(0,0.01));
    return Surface(n,v,min(1.0,sqrt(alpha*alpha+slopes.z)),footprint,tangent,0.0);
}

// Estimate the Hessian of the advected surface at the refracted sun
// ray's entry point. Share local velocity across the small stencil.
fn current_curvature(p:vec2f)->vec3f {
    let bed=channel_at(p);
    let c=stream_slope(p,bed,0.024).xy;
    let dx=(stream_slope(p+vec2f(0.025,0),bed,0.024).xy-c)*40.0;
    let dz=(stream_slope(p+vec2f(0,0.025),bed,0.024).xy-c)*40.0;
    return vec3f(dx.x,0.5*(dx.y+dz.x),dz.y);
}
