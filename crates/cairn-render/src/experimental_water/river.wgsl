// Header, one [start,end) range per metre, then local waterline contacts.
// A cell boundary only changes the candidate list. Each disturbance fades
// to zero within the disc used to build that list.
@group(1) @binding(8) var<storage, read> river_contacts: array<vec4f>;

fn river_surface(input: WaterVertex) -> Surface {
    var s:Surface;
    if water.waves[6].amplitude.z>0.0 {s=current_surface(input);}
    else {s=surface_at(input);}
    let wake=water.waves[4].amplitude.zw;
    if wake.x==0.0 || s.footprint>=0.094 {return s;}
    let p=input.world.xz;
    let grid=river_contacts[0];
    let cell=floor(p-grid.xy);
    if any(cell<vec2f(0)) || any(cell>=grid.zw) {return s;}
    let range=vec2u(river_contacts[1u+u32(cell.x+cell.y*grid.z)].xy);
    if range.x==range.y {return s;}
    let tangent=s.current;
    let lateral=vec2f(tangent.y,-tangent.x);
    let phase=water.waves[1].amplitude.w;
    let resolved=1.0-smoothstep(0.018,0.094,s.footprint);
    var slope=vec2f(0);
    var foam=0.0;
    var turbulence=0.0;
    for (var i=range.x;i<range.y;i++) {
        let rock=river_contacts[i];
        let delta=p-rock.xy;
        let r=rock.z;
        let distance_to_center=length(delta);
        if distance_to_center>=rock.w {continue;}
        let x=dot(delta,lateral);
        let z=dot(delta,tangent);
        let crest=distance_to_center-r;
        let width=0.04+0.29*r;
        let strength=smoothstep(0.032,0.21,r)*resolved*
            (1.0-smoothstep(0.52,1.0,distance_to_center/rock.w));
        let radial=delta/max(0.01,distance_to_center);
        // The standing bow faces upstream. Two turning shear layers
        // detach at the shoulders and carry small crests downstream.
        let bow=(1.0-smoothstep(0.0,width*1.65,abs(crest-0.037)))*
            (1.0-smoothstep(0.0,r,z));
        let travel=z*18.0+2.0*phase+rock.x;
        let side=clamp(x/(0.49*r),-1.0,1.0);
        let sway=sin(wake.y+z*6.2+rock.y)*width*0.49;
        let track=abs(x+sway)-r*0.92-max(0.0,z)*0.245;
        let flank=(1.0-smoothstep(0.0,width*2.35,abs(track)))*smoothstep(-r*0.5,r*0.48,z);
        let tail=smoothstep(r*0.53,r*1.49,z)*(1.0-smoothstep(0.0,r+0.17*max(0.0,z),abs(x-sway)));
        let edge=sin(track*42.0+0.64*sin(travel));
        let curl=sin(travel+side*1.62+2.4*sin(11.0*x+wake.y));
        slope+=strength*(radial*bow*(0.14*sin(crest*41.0)+0.029*sin(travel))+
            flank*((side*lateral-0.245*tangent)*edge*0.104+tangent*curl*0.055)+
            tail*(tangent*curl+lateral*sin(travel*2.0+14.0*x))*0.048);
        turbulence+=strength*(bow+flank+tail*0.68);
        foam+=strength*(0.22*bow*bow+flank*flank*(0.15+0.13*curl)+0.036*tail);
    }
    if turbulence>0.0 {
        s.n=unit_or(s.n-vec3f(slope.x,0,slope.y),s.n);
        s.alpha=min(1.0,s.alpha+0.043*min(turbulence,1.0));
        // The two downstream samples reset half a cycle apart. Each
        // disappears at its wrap, avoiding a repeating jump in the foam.
        let cycle=fract(-phase*0.15915494);
        let rot=mat2x2f(0.8,0.6,-0.6,0.8);
        let q=rot*(p+slope*0.18);
        let advance=rot*tangent*0.53;
        let a=value_noise((q-advance*cycle)*79.0);
        let b=value_noise((q-advance*fract(cycle+0.5))*79.0+13.2);
        let bubbles=mix(a,b,0.5+0.5*cos(phase));
        let fleck=value_noise((p+slope*0.036)*206.0);
        let fine=mix(fleck,0.5,smoothstep(0.002,0.006,s.footprint));
        let flecks=smoothstep(0.595,0.80,bubbles*0.62+fine*0.38);
        let breakup=mix(flecks,0.085,smoothstep(0.004,0.017,s.footprint));
        s.froth=min(foam*breakup,0.32);
    }
    return s;
}

// The bright solar reflection magnifies the shadow texel grid at low
// eye heights. In the first cascade near the glint, use the same finite
// sun disk and blocker search as the opaque scene. Keep all taps inside
// the first atlas tile, and fade to the regular receiver before its seam.
fn river_sun(p:vec3f,sun:vec3f)->f32 {
    let base=canopy_visibility(p,true);
    let z=dot(p-csm.eye_count.xyz,csm.forward_near.xyz);
    if csm.eye_count.w<1. || z<=0. || z>=min(csm.blend_start.x,12.) {return base;}
    let v=unit_or(camera.camera_pos.xyz-p,vec3f(0,1,0));
    let alignment=dot(sun,vec3f(-v.x,v.y,-v.z));
    let weight=smoothstep(0.82,0.96,alignment)*(1.-smoothstep(0.6,1.,z/min(csm.blend_start.x,12.)));
    if weight<=0. {return base;}
    let matrix=csm.world_to_atlas[0];
    let clip=matrix*vec4f(p,1.);
    let uv=clip.xy*vec2f(0.5,-0.5)+0.5;
    let bounds=csm.safe_uv[0];
    let margin=min(uv-bounds.xy,bounds.zw-uv)*vec2f(textureDimensions(shadow_map));
    let edge=smoothstep(13.,16.,min(margin.x,margin.y));
    if edge==0. {return base;}
    let pc=transport_sun_shadow(clip,matrix,vec3f(0,1,0),0.00465);
    return mix(base,pc,weight*edge);
}

// The generated channel receives light at the displaced water position.
// The mirrored scene is already shaded at its own hit points.
fn river_light(input: WaterVertex) -> WaterLight {
    let p = input.world;
    let sun = unit_or(-camera.sun_dir.xyz, vec3f(0,1,0));
    let visibility = river_sun(p,sun) * cloud_sunlight(p, sun);
    var transfer = CLEAR_AIR.air;
    if mist_frame.viewport.z > 0.0 {
        let path = canopy_transfer(input.position.xy, distance(camera.camera_pos.xyz,p));
        transfer = mix(CLEAR_AIR.air, path, min(1.0, mist_frame.viewport.z));
    }
    return WaterLight(visibility, transfer);
}

// Approximate the area of a bundle of refracted rays. Each short slope
// wave contributes one rank-one curvature matrix (xx, xz, zz).
fn curvature(p:vec2f, k:vec2f, phase:f32, amplitude:f32)->vec3f {
    let slope=-amplitude*inverseSqrt(dot(k,k))*sin(dot(p,k)+phase);
    return vec3f(k.x*k.x,k.x*k.y,k.y*k.y)*slope;
}

fn river_body(input: WaterVertex, s:Surface, light:WaterLight)->Body {
    var body=scene_water(input,s);
    let depth=-body.floor_delta.y;
    let visibility=light.sunlight*light.air.a;
    if visibility<=0.01 || depth<=0.015 || depth>=1.55 || s.footprint>=0.036 ||
       water.waves[1].amplitude.z==0.0 || water.optics.z==0.0 {return body;}
    let sun=unit_or(-camera.sun_dir.xyz,vec3f(0,1,0));
    let eta=water.geometry.w;
    let ray=refract(-sun,vec3f(0,1,0),eta);
    // Trace back from the reconstructed bottom to a mean flat interface.
    // Approximate sun visibility there with the already sampled receiver.
    let reach=depth/max(0.1,-ray.y);
    let p=input.world.xz+body.floor_delta.xz-ray.xz*reach;
    var h:vec3f;
    if water.waves[6].amplitude.z>0.0 {
        h=current_curvature(p);
    }else{
        let wander=2.3*(value_noise(p*3.1+0.12*vec2f(cos(water.ripple_b.z),sin(water.ripple_b.z)))-0.5);
        h=curvature(p,vec2f(-4.8,19.1),water.ripple_a.z+wander,0.038)
            +curvature(p,vec2f(27.2,6.7),water.ripple_a.w-1.8*wander,0.031)
            +curvature(p,vec2f(29.3,-38.0),water.ripple_b.x+wander,0.026)
            +curvature(p,vec2f(-48.7,-67.5),water.ripple_b.y-1.3*wander,0.018);
        h*=water.optics.z;
    }
    let projected=h*(reach*max(0.0,-ray.y-eta*sun.y));
    let area=(1.0+projected.x)*(1.0+projected.z)-projected.y*projected.y;
    let concentration=clamp(1.0/max(abs(area),0.32)-1.0,-0.6,1.9);
    let clear=(1.0-smoothstep(0.65,1.55,depth))*(1.0-smoothstep(0.008,0.036,s.footprint));
    let gain=visibility*clear*smoothstep(0.015,0.11,depth)*(1.0-0.69*water.waves[0].amplitude.z);
    let sunlit=clamp(camera.sun_color.rgb*sun.y*0.52,vec3f(0),vec3f(0.65));
    body.bottom*=1.0+sunlit*gain*concentration;
    return body;
}

@fragment
fn fs_river(input: WaterVertex) -> @location(0) vec4f {
    let s = river_surface(input);
    let light = river_light(input);
    return shade(input, s, river_body(input, s, light), sky_reflection(s), light);
}

// The generated channel can sample the depth attachment already stored
// for clouds. The main and reflected projections have the same Z/W law.
// Filter reciprocal W so the shift is continuous at the texel boundary.
@group(0) @binding(6) var mirror_depth: texture_depth_2d;

fn mirror_fraction(uv:vec2f, size:vec2f, surface_w:f32)->f32 {
    let z=textureGather(mirror_depth,mirror_sampler,uv);
    let f=fract(uv*size-0.5);
    let depth=mix(mix(z.w,z.z,f.x),mix(z.x,z.y,f.x),f.y);
    let inv_w=camera.inv_view_proj[2].w*depth+camera.inv_view_proj[3].w;
    return clamp(1.0-surface_w*max(0.0,inv_w),0.0,1.0);
}

// Small-angle displacement on the mirror sensor including perspective
// division. Bound extreme grazing rays within the projection guard band.
fn mirror_shift(ray:vec3f, scale:f32, ndc:vec2f)->vec2f {
    let d=water.reflection_view_proj*vec4f(ray,0.);
    return (d.xy-ndc*d.w)*vec2f(0.5,-0.5)*scale;
}

fn river_reflection(p:vec3f,s:Surface,veil:f32)->vec3f {
    let rows=u32(water.waves[5].amplitude.w);
    if rows==0u || abs(camera.inv_view_proj[2].w)<1e-6 {
        return planar_reflection(p,s,veil);
    }
    let base=water.reflection_view_proj*vec4f(p,1.);
    if base.w<=1e-5 || base.z<0. || base.z>base.w {return sky_reflection(s);}
    let size=vec2f(textureDimensions(mirror_depth));
    // Keep all depth and colour footprints inside the rendered scissor.
    let lo=vec2f(0.5,f32(rows&4095u)+0.5)/size;
    let hi=vec2f(size.x-0.5,f32(rows>>12u)-0.5)/size;
    let uv=clip_uv(base);
    let origin=clamp(uv,lo,hi);
    let initial=mirror_fraction(origin,size,base.w);
    let ndc=base.xy/base.w;
    let sensor=distance(p,camera.camera_pos.xyz)/base.w;
    // A flat mirror returns the unperturbed ray. A tilted surface
    // displaces the reflected point in proportion to the portion of the
    // light path beyond this pixel, pinning the reflection at a contact.
    let up=vec3f(0,1,0);
    var delta=reflect(-s.v,s.n)-reflect(-s.v,up);
    // Downward rays would see another wave, not the clear colour below
    // the clipped terrain. Reserve room above that horizon for the lobe.
    let elevation=max(s.v.y,0.);
    let guard=min(0.06,0.015+5.0/size.y);
    let headroom=max(0.,elevation-guard);
    delta.y=max(delta.y,-0.64*headroom);
    let raw=mirror_shift(delta,sensor,ndc);
    let shift=raw*inverseSqrt(1.0+dot(raw,raw)*494.0);
    // A second depth estimate carries the reflected sky across a canopy
    // edge while limiting displacement in front of nearby objects.
    let trial=clamp(origin+initial*shift,lo,hi);
    let corrected=mirror_fraction(trial,size,base.w);
    let fraction=mix(initial,corrected,0.66);
    // At grazing incidence the clipped bank can be thinner than
    // a mirror texel, exposing clear sky under its silhouette. Probe
    // two texels above the waterline and prefer the closer bank only.
    var center=origin+shift*fraction;
    let grazing=1.0-smoothstep(guard,guard*2.,elevation);
    if grazing>0. && fraction>0.05 {
        let vertical=mirror_shift(up,sensor,ndc)*size;
        let probe=clamp(center+vertical*(2.25/max(length(vertical),1e-4))/size,lo,hi);
        let near=mirror_fraction(probe,size,base.w);
        center=mix(center,probe,grazing*smoothstep(0.05,0.28,fraction-near));
    }
    // Differentiate the reflection vector with respect to the two
    // horizontal slopes. The lobe flattens naturally at grazing angles.
    let slope=min(s.alpha*0.46,0.25*headroom);
    let rough=sensor*fraction*slope;
    let dx=mirror_shift(vec3f(s.v.y,s.v.x,0.),rough,ndc);
    let dz=mirror_shift(vec3f(0.,s.v.z,s.v.y),rough,ndc);
    let u=dx*0.924+dz*0.383;
    let v=dz*0.924-dx*0.383;
    var rgb=textureSampleLevel(mirror_color,mirror_sampler,clamp(center,lo,hi),0.).rgb*0.36;
    rgb+=0.16*(textureSampleLevel(mirror_color,mirror_sampler,clamp(center+u,lo,hi),0.).rgb+
              textureSampleLevel(mirror_color,mirror_sampler,clamp(center-u,lo,hi),0.).rgb+
              textureSampleLevel(mirror_color,mirror_sampler,clamp(center+v,lo,hi),0.).rgb+
              textureSampleLevel(mirror_color,mirror_sampler,clamp(center-v,lo,hi),0.).rgb);
    // The clipped camera already contains the actual sky where visible.
    // Avoid adding an unoccluded sky term to nearby trunks and riverbanks.
    return linear_color(rgb);
}

@fragment
fn fs_river_planar(input: WaterVertex) -> @location(0) vec4f {
    let s = river_surface(input);
    // Retain the analytical rainy veil only where the volume is absent.
    let veil = 1.0 - clamp(mist_frame.viewport.z, 0.0, 1.0);
    let light = river_light(input);
    return shade(input, s, river_body(input, s, light), river_reflection(input.world, s, veil), light);
}
