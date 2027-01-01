struct DropVertex {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) tint:vec4f,
}
// Independent integer seeds keep adjacent streaks from aligning as the
// number of drops increases. Camera translation only wraps the simulation.
fn rain_seed(i:u32)->vec3f {
    var s=vec3u(i*3u)+vec3u(0,1,2);
    s=(s^(s>>vec3u(16)))*0x7feb352du;
    s=(s^(s>>vec3u(15)))*0x846ca68bu;
    return vec3f(s^(s>>vec3u(16)))*(1.0/4294967296.0);
}

@group(1) @binding(17) var<uniform> rain_water: Water;

fn rain_hidden()->DropVertex {
    return DropVertex(vec4f(0,0,-1,1),vec2f(0),vec4f(0));
}

// Evaluate only the nearby ocean-grid vertices needed by one impact.
fn rain_grid_vertex(grid:vec2f)->vec3f {
    let bounds=rain_water.patch_xz;
    let rest=bounds.xy+(grid/rain_water.geometry.z-0.5)*bounds.zw;
    var p=vec3f(rest.x,rain_water.geometry.x,rest.y);
    for(var i=0u;i<u32(rain_water.geometry.y);i++){
        let w=rain_water.waves[i];
        let angle=w.phase.z*dot(w.phase.xy,rest)+w.phase.w;
        let offset=w.phase.xy*(w.amplitude.y*cos(angle));
        p+=vec3f(offset.x,w.amplitude.x*sin(angle),offset.y);
    }
    return p;
}

fn rain_surface_y(xz:vec2f)->f32 {
    // Match the diagonal and piecewise planar interpolation in grid_indices.
    // The undisturbed coordinates select the cell. Resolve horizontal
    // Gerstner displacement on that triangle before interpolating height.
    let bounds=rain_water.patch_xz;
    let grid=((xz-bounds.xy)/bounds.zw+0.5)*rain_water.geometry.z;
    let upper=dot(fract(grid),vec2f(1))>1.0;
    let origin=floor(grid)+select(vec2f(0),vec2f(1),upper);
    let step=select(1.0,-1.0,upper);
    let a=rain_grid_vertex(origin);
    let b=rain_grid_vertex(origin+vec2f(step,0))-a;
    let c=rain_grid_vertex(origin+vec2f(0,step))-a;
    let q=xz-a.xz;
    let det=b.x*c.z-b.z*c.x;
    let u=(q.x*c.z-q.y*c.x)/max(det,1e-8);
    let v=(b.x*q.y-b.z*q.x)/max(det,1e-8);
    return a.y+b.y*u+c.y*v;
}

// A finite shutter projected into pixel space. Side and tangent are
// orthogonal in pixels even for tall targets and rolled cameras.
fn rain_quad(vertex:u32,center:vec4f,motion:vec3f,radius:f32,tint:vec4f)->DropVertex {
    let uv=vec2f(f32(vertex&1u)*2.0-1.0,f32(vertex>>1u));
    let streak=camera.view_proj*vec4f(motion,0);
    let pixel=2.0*mist_frame.viewport.xy;
    let projected=(streak.xy*center.w-center.xy*streak.w)/(pixel*center.w*center.w);
    let tangent=normalize(projected+vec2f(0,1e-5));
    let side=vec2f(-tangent.y,tangent.x);
    var clip=center+streak*(uv.y-0.5);
    let cap=max(0.0,1.9*radius-length(projected));
    clip=vec4f(clip.xy+(side*uv.x*radius+tangent*(uv.y-0.5)*cap)*pixel*clip.w,clip.zw);
    return DropVertex(clip,uv,tint);
}

fn rain_spray(vertex:u32,index:u32)->DropVertex {
    let site=index/4u;
    let bead=index%4u;
    let second=site>=1600u;
    let ordinal=select(site,site-1600u,second);
    let side=select(40u,60u,second);
    let scale=select(RAIN_SPACING.x,RAIN_SPACING.y,second);
    let shift=select(0.0,RAIN_SHIFT,second);
    let eye=camera.camera_pos.xyz;
    let tile=floor(eye.xz*scale+shift)+vec2f(f32(ordinal%side),f32(ordinal/side))-0.5*f32(side);
    let phase=rain_water.waves[0].amplitude.w;
    let event=rain_event(tile,phase,rain_water.waves[5].amplitude.z);
    // Reuse the dormant central bead for the next incident drop.
    let incoming=bead==0u && event.x>0.82;
    let age=(event.x-select(0.0,1.0,incoming))/1.6;
    if age>0.22 {return rain_hidden();}
    let hit=rain_center(tile,event.y+select(0.0,1.0,incoming));
    let xz=(tile+hit-shift)/scale;
    let center=vec3f(xz.x,rain_water.geometry.x,xz.y);
    let d=distance(center,eye);
    if d>10.0 || abs(xz.y)>145.0 {return rain_hidden();}
    let a=rain_water.waves[2].amplitude.zw;
    let b=rain_water.waves[3].amplitude.zw;
    let channel=rain_water.patch_xz.x+a.x*sin(a.y*xz.y)+b.x*cos(b.y*xz.y);
    let edge=(1.0-smoothstep(3.55,4.4,abs(xz.x-channel)))*(1.0-smoothstep(139.0,145.0,abs(xz.y)));
    if edge==0.0 {return rain_hidden();}
    // Site and velocity are stable when the moving grid changes origin.
    let key=tile+hit*16.0+vec2f(f32(bead)*3.1,shift*13.0);
    let lift=select(0.41+0.44*rain_hash(key+9.7),0.84+0.2*rain_hash(key+6.9),bead==0u);
    let incident=vec3f(weather.y*1.57,-6.0-2.7*hit.x,weather.y*0.62);
    let rise=select(age*(lift-4.905*age),age*incident.y,incoming);
    if rise<=0.0 {return rain_hidden();}
    let angle=6.2831853*rain_hash(key+7.13);
    let lateral=select(vec2f(cos(angle),sin(angle))*select(0.24+0.24*rain_hash(key),0.04,bead==0u),incident.xz,incoming);
    let p=vec3f(xz.x,rain_surface_y(xz),xz.y)+vec3f(lateral.x*age,rise,lateral.y*age);
    let clip=camera.view_proj*vec4f(p,1);
    if clip.w<0.15 || any(abs(clip.xy)>vec2f(1.04*clip.w)) {return rain_hidden();}
    let sun=normalize(-camera.sun_dir.xyz);
    let direct=canopy_visibility(p,false)*cloud_sunlight(p,sun);
    let light=camera.sky_color.rgb*0.73+camera.sun_color.rgb*0.51*direct;
    let opacity=weather.w*edge*(1.0-smoothstep(4.0,10.0,d))*smoothstep(0.0,0.009,rise);
    let radius=0.68+min(3.0,0.00165/(max(d,0.1)*mist_frame.viewport.y));
    let motion=vec3f(lateral.x,lift-9.81*age,lateral.y)*0.008;
    if incoming {
        let shutter=min(0.014,-2.0*age);
        let fade=smoothstep(-0.1125,-0.064,age)*smoothstep(0.25,1.4,d);
        return rain_quad(vertex,clip,incident*shutter,radius*0.79,vec4f(light,opacity*fade*0.126));
    }
    return rain_quad(vertex,clip,motion,radius,vec4f(light,opacity*0.47));
}

@vertex fn rain_vs(@builtin(vertex_index) vertex:u32,@builtin(instance_index) index:u32)->DropVertex {
    if index>=100000u {return rain_spray(vertex,index-100000u);}
    let seed=rain_seed(index);
    let params=rain_seed(index+100000u);
    let eye=camera.camera_pos.xyz;
    // Interleave both volumes so a drizzle retains the same depth profile.
    let far=index%5u>=2u;
    let span=select(vec3f(26,18,26),vec3f(68,44,68),far);
    let speed=4.5+4.9*params.x;
    let velocity=vec3f(weather.y*(1.22+params.y*0.71),-speed,weather.y*0.62);
    let delta=(fract(seed+(velocity*weather.x-eye)/span)-0.5)*span;
    let d=length(delta);
    let world=eye+delta;
    let center=camera.view_proj*vec4f(world,1);
    if center.w<0.36 || any(abs(center.xy)>vec2f(center.w+0.24)) {return rain_hidden();}
    let fade=select(smoothstep(0.55,1.6,d)*(1.0-smoothstep(8.5,12.9,d)),
                    smoothstep(5.5,10.5,d)*(1.0-smoothstep(21.0,33.9,d)),far)*
        (1.0-smoothstep(0.37,0.495,abs(delta.y)/span.y));
    if fade<=0.0 {return rain_hidden();}
    let bounds=rain_water.patch_xz;
    let shutter=0.012+params.z*0.009;
    var wet=1.0;
    if all(abs(world.xz-bounds.xy)<bounds.zw*0.5) && world.y<rain_water.geometry.x+0.85 {
        if world.y<rain_water.geometry.x-0.8 {return rain_hidden();}
        let above=world.y-rain_surface_y(world.xz);
        wet=smoothstep(0.0,speed*shutter,above);
        if wet<=0.0 {return rain_hidden();}
    }
    let intercept=world.xz-velocity.xz*(8.0/speed);
    let column_uv=intercept/f32(textureDimensions(crown_columns).x)+0.5;
    let col=textureSampleLevel(crown_columns,coverage_sampler,column_uv,0.0);
    let top=col.r*320.0/max(col.a,0.001)-96.0;
    let canopy=select(col.a*0.29+0.71*col.b,0.0,any(abs(column_uv-0.5)>vec2f(0.5)));
    let shelter=canopy*smoothstep(0.0,2.4,top-world.y);
    let sun=normalize(-camera.sun_dir.xyz);
    let glint=pow(max(0.0,dot(sun,delta/max(d,0.001))),5.0);
    let direct=cloud_sunlight(world,sun)*canopy_visibility(world,false);
    var radiance=camera.sky_color.rgb*0.42+camera.sun_color.rgb*(0.092+glint*0.44)*direct;
    for(var i=0;i<min(i32(camera.debug_flags.y+0.5),4);i++){
        // Drops between the viewer and a lamp refract most of its light forward.
        let forward=pow(max(0.,dot(power_dir(i,world),delta/max(d,0.001))),6.);
        radiance+=lamp_power(i,world)*(0.16+1.5*forward);
    }
    let radius=0.78+min(1.94,(0.00055+params.x*0.0012)/(center.w*mist_frame.viewport.y));
    let alpha=fade*wet*(0.064+0.127*params.x*params.x)*(1.0-0.89*shelter);
    return rain_quad(vertex,center,velocity*shutter*wet,radius,vec4f(radiance,alpha));
}

@fragment fn rain_fs(drop:DropVertex)->@location(0) vec4f {
    let tail=smoothstep(0.0,0.27,drop.uv.y)*(1.0-smoothstep(0.78,1.0,drop.uv.y));
    let core=1.0-smoothstep(0.0,1.0,abs(drop.uv.x));
    return vec4f(drop.tint.rgb,drop.tint.a*tail*core);
}
