// Orthographic framing of the live near templates in tree-height
// units. Origin is the projected foot. See geometry/impostor.rs.
const STAND_FRAME=array<vec4f,9>(
    vec4f(-0.392,-0.082,0.824,1.184),
    vec4f(-0.462,-0.082,1.154,1.184),
    vec4f(-0.642,-0.082,0.954,1.184),
    vec4f(-0.432,-0.072,0.944,1.154),
    vec4f(-0.452,-0.072,0.844,1.154),
    vec4f(-0.452,-0.072,0.884,1.154),
    vec4f(-0.322,-0.072,0.614,1.134),
    vec4f(-0.272,-0.072,0.594,1.134),
    vec4f(-0.282,-0.072,0.584,1.134),
);
const STAND_LAYER=array<i32,9>(12,13,15,16,36,37,38,39,40);
// The layer needs flat interpolation. A smooth integer converted back
// to i32 can truncate to the previous atlas entry on moving triangles.
fn is_stand(kind:f32)->bool {return kind>=1.0 && kind<1.5;}
fn stand_layer(kind:f32)->i32 {return i32((kind-1.)*128.);}
fn stand_vertex(t:TreeInput,shadow:bool,auxiliary:bool)->TreeOutput {
    let v=t.variation;
    let seed=fract(v.z);
    // Use stable planted variants. Turning the camera never swaps a
    // texture, and light and mirror views retain the same tree identity.
    let index=3*u32(v.z)+min(2u,u32(fract(seed*13.97)*3.));
    let frame=STAND_FRAME[index];
    let mirrored=fract(seed*7.71)<0.5;
    let look=select(camera.camera_pos.xz-t.root.xz,-camera.sun_dir.xz,shadow);
    let front=select(vec2f(0,1),look*inverseSqrt(max(1e-10,dot(look,look))),dot(look,look)>1e-10);
    let right=vec2f(front.y,-front.x)*select(1.,-1.,mirrored);
    let uv=t.uv_kind.xy;
    let local=frame.xy+frame.zw*vec2f(uv.x,1.-uv.y);
    let h=max(0.,local.y);
    let code=u32(v.x);
    let gap=vec2f(vec2u(code&2047u,code>>11u))/1023.0-1.0;
    let radius=length(look);
    let habit=crown_shape(seed);
    // Project the same elliptical habit and raised side as the live
    // branches. The axes are planted, so a walk around a stand changes
    // the visible span smoothly without swapping the captured view.
    let twist=seed*6.2831853+(seed-0.5)*0.66;
    let axis=vec2f(cos(twist),sin(twist));
    let across=vec2f(dot(right,axis),dot(right,vec2f(-axis.y,axis.x)));
    let breadth=1.-dot(across*across,habit);
    let bias=fract(seed*vec2f(11.13,23.71))*2.-1.;
    let rake=clamp(dot(bias,across)*0.18,-0.15,0.15)*local.x;
    let compact=auxiliary && weather.aux_flat>0.;
    let limit=select(weather.stand.z,weather.aux_flat,compact);
    var amount=select(0.,smoothstep(limit*0.72,limit,radius),
        !shadow && (weather.stand.w>0. || compact));
    if compact && shadow {amount=1.;}
    // The limit is affine. All twelve triangles and the two corner
    // triangles then project the same texture coordinates. Skip wind,
    // crown relief and fork deformation entirely on the final sheet.
    var position=vec3f(0.);
    if amount<1. {
        let arch=smoothstep(0.06,0.36,h)*(1.0-smoothstep(0.36,0.93,h));
        let crown=smoothstep(0.14,0.62,h);
        let height=local.y+crown*rake+arch*((fract(seed*7.31)-0.5)*0.096+0.124*(v.y-0.44));
        let width=v.w*(1.0+(0.08-0.30*v.y)*crown)*mix(1.,breadth,crown);
        let lean=gap*(0.117*h*h+0.04*crown)+h*0.021*vec2f(sin(h*9.0+seed*23.0),cos(h*7.0));
        let relief=frame.z*crown*(1.-2.*abs(uv.x-0.5))*(0.19-0.15*smoothstep(0.70,1.1,h));
        let offset=(lean+width*(right*local.x+front*relief))*t.root.w;
        position=vec3f(offset.x,height*t.root.w,offset.y);
        position=bend_arm(position,tree_sway(t.root.xz,seed,t.root.w)*bend_profile(h));
    }
    if amount>0. {
        let tip=gap*0.157+0.021*vec2f(sin(9.+seed*23.),cos(7.));
        let span=v.w*(1.08-0.30*v.y)*breadth;
        let lateral=(right*local.x*span+tip*local.y)*t.root.w;
        position=mix(position,vec3f(lateral.x,(local.y+rake)*t.root.w,lateral.y),amount);
    }
    var out:TreeOutput;
    out.p=t.root.xyz+position;
    out.clip=camera.view_proj*vec4f(out.p,1.);
    if shadow {out.clip=camera.light_view_proj*vec4f(out.p,1.);}
    out.kind=1.+f32(STAND_LAYER[index])/128.;
    out.n=vec3f(front.x,0.,front.y);
    out.tint=vec3f(right,floor(v.z));
    out.seed=seed;
    out.uv=uv;
    out.root_distance=radius;
    out.lod_fade=smoothstep(weather.stand.x,weather.stand.y,radius)-1.;
    return out;
}

fn stand_color(t:TreeOutput,reflected:bool,local:bool,dx:vec2f,dy:vec2f)->SsrSurface {
    let tex=textureSampleGrad(cards,card_sampler,t.uv,stand_layer(t.kind),dx*0.41,dy*0.41);
    if tex.a<0.44 {discard;}
    let p=t.p;
    let v=normalize(camera.camera_pos.xyz-p);
    let d=distance(camera.camera_pos.xyz,p);
    let sun=normalize(-camera.sun_dir.xyz);
    let vis=distant_visibility(p,sun,canopy_visibility(p,false))*cloud_sunlight(p,sun);
    // Recover the branch envelope in the plane of this observation.
    // Red and blue follow the local horizontal and vertical axes.
    let slope=(tex.rb-0.5)/0.48;
    let side=vec3f(t.tint.x,0.,t.tint.y);
    let n=normalize(side*slope.x+vec3f(0.,slope.y,0.)+t.n*sqrt(max(0.045,1.-dot(slope,slope))));
    let leaf=smoothstep(0.017,0.078,tex.g);
    let h=1.-t.uv.y;
    let tint=crown_tint(t.seed,t.p.xz);
    let pigment=mix(vec3f(0.61,0.94,0.22),vec3f(0.97,1.21,0.29),h);
    let leaves=pigment*tint*max(0.027,(tex.g-0.07)*0.76);
    let bark=vec3f(0.075,0.055,0.034)+vec3f(0.09,0.085,0.079)*step(0.5,t.tint.z);
    let bare=mix(bark,leaves,leaf)*mix(vec3f(1.),vec3f(0.60,0.74,0.64),weather.highland);
    let lump=snow_noise(p*1.9)*0.6+tex.g*1.1;
    let snow=snow_amount()*smoothstep(0.30,0.74,0.55*n.y+0.75*lump);
    let albedo=mix(bare,vec3f(0.70,0.76,0.84)*(0.66+0.9*tex.g),snow);
    let facing=dot(n,sun);
    let scatter=pow(max(0.,dot(-v,sun)),3.);
    let edge=1.-smoothstep(0.48,1.,tex.a);
    let through=leaf*(max(0.,-facing)*(0.29+0.17*edge)+scatter*(0.38+0.48*edge));
    let direct=0.74*vis*(0.16*leaf+0.76*max(facing,0.)+through);
    let thin=select(0.,through*vis*(0.28+0.59*edge),bounce_grid.eye.w>0.5);
    // Gaps between the boughs are dark in the capture and see little sky.
    let hollow=smoothstep(0.035,0.19,tex.g);
    let ao=(0.37+0.62*h)*mix(1.,0.50+0.72*hollow,leaf);
    let ambient=(camera.ambient_color.rgb+vec3f(0.032,0.049,0.052)*camera.weather.w)*ao;
    let sky=camera.sky_color.rgb*(0.15+0.12*n.y)*leaf*ao;
    var lit=albedo*(1.-0.10*weather.w)*(ambient+sky+camera.sun_color.rgb*(direct+thin*vec3f(1.23,0.68,0.095)));
    if local && camera.debug_flags.y>0.0 {
        lit+=forest_lamps(p,n,v,albedo,0.76,leaf*(0.29+0.29*edge));
        lit+=albedo*lamp_bounce(p,n)*ao;
    }
    return forest_finish(t,reflected,lit,albedo,n,ambient,vis,0.76,vec3f(0),0.,v,d);
}
@vertex fn sun_stand_vs(t:TreeInput)->TreeOutput {return stand_vertex(t,false,false);}
@vertex fn mirror_stand_vs(t:TreeInput)->TreeOutput {return stand_vertex(t,false,true);}
@fragment fn local_stand_fs(t:TreeOutput)->@location(0) vec4f {
    let dx=dpdx(t.uv);
    let dy=dpdy(t.uv);
    forest_dither(t);
    return stand_color(t,false,true,dx,dy).opaque;
}
@fragment fn sun_stand_fs(t:TreeOutput)->@location(0) vec4f {
    let dx=dpdx(t.uv);
    let dy=dpdy(t.uv);
    forest_dither(t);
    return stand_color(t,false,false,dx,dy).opaque;
}
