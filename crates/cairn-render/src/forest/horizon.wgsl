@group(0) @binding(20) var hillside_cover:texture_2d<f32>;
// The search texture holds absolute XZ modulo 32 m, the top of
// the capture above the soil, and its half width. Nearest sampling
// keeps separate stems from sliding into one another on a hillside.
fn hill_tree(id:vec2f,side:vec2f,receiver:vec2f)->vec4f {
    let site=textureLoad(hillside_cover,vec2i(id),0)*255.;
    let wrap=site.xy*0.125;
    // Decode relative to the texel centre. Its nearest root is
    // always within 12 m even on the coarsest outer contour.
    let t=((id+0.5)/side-0.5)/0.69;
    let center=t*1000./(1.-abs(t));
    let root=wrap-32.*round((wrap-center)/32.)-receiver;
    return vec4f(root,round(site.zw));
}
// Intersect the light ray with the projected volume of an upright
// ellipsoid. Its long axis follows the sun across the local slope.
fn hill_shadow(site:vec4f,axis:vec2f,reach:f32,soft:f32,noise:f32)->f32{
    if site.z<1. {return 0.;}
    let code=vec2u(site.zw);
    let variant=(code.x>>6u)+4u*(code.y>>6u);
    let along=dot(site.xy,axis);
    let across=dot(site.xy,vec2f(-axis.y,axis.x));
    let crosswise=abs(across);
    let height=f32(code.x&63u)/3.5*reach;
    let half_width=f32(code.y&63u)*0.2;
    let radius=half_width*0.76;
    let center=along-height*0.63;
    let span=height*0.31;
    let d2=crosswise*crosswise/(radius*radius)+center*center/(radius*radius+span*span);
    let edge=clamp(0.23+soft/radius,0.23,0.97);
    var mass=1.-smoothstep(1.-edge,1.+edge,d2+noise*0.56);
    // Project the same captured tree through the oblique sun. Round
    // the projection at high noon, where a side view loses its width.
    let detail=smoothstep(0.28,1.10,reach)*(1.-smoothstep(0.65,2.4,soft));
    if detail>0. && d2<2.1 {
        let frame=STAND_FRAME[variant];
        let u=-frame.x/frame.z+across/(2.*half_width);
        let y=0.63+0.31*center*inverseSqrt(radius*radius+span*span);
        let v=0.934*(1.-y);
        let uv=clamp(vec2f(u,v),vec2f(0.012),vec2f(0.988));
        let level=clamp(log2(512.*(0.11+0.74*soft)/max(1.,2.*half_width)),1.6,5.4);
        let opacity=textureSampleLevel(cards,card_sampler,uv,STAND_LAYER[variant],level).a;
        let leaves=smoothstep(0.09,0.64,opacity)*(1.-smoothstep(1.35,2.1,d2));
        mass=mix(mass,leaves,0.78*detail);
    }
    // The trunk links the ground contact and the lifted canopy.
    let stem=vec2f(crosswise,along-clamp(along,0.,height*0.51));
    let penumbra=0.18+0.32*soft+0.024*max(0.,along);
    let core=0.12+0.016*radius;
    let trunk=(1.-smoothstep(core*0.4,core+penumbra,length(stem)))*min(1.,0.43/penumbra);
    return max(trunk,mass*(0.84+0.22*noise));
}
// Smooth the lighting result across boundaries, never the positions
// or layer numbers. Same-site neighbours share their shadow evaluation.
fn hill_light(q:vec2f,p:vec2f,axis:vec2f,reach:f32,soft:f32,noise:f32)->vec3f {
    let side=vec2f(textureDimensions(hillside_cover));
    let uv=0.5+0.69*q/(1000.+abs(q));
    let coord=clamp(uv*side-0.5,vec2f(0.),side-1.001);
    let id=floor(coord);
    let f=fract(coord);
    let upper=f.x+f.y>1.;
    let w=select(f,1.-f,upper);
    let a=hill_tree(select(id,id+1.,upper),side,p);
    let b=hill_tree(id+select(vec2f(1,0),vec2f(0,1),upper),side,p);
    let c=hill_tree(id+select(vec2f(0,1),vec2f(1,0),upper),side,p);
    let sa=hill_light_at(a,axis,reach,soft,noise);
    var sb=sa;
    if any(b!=a) {sb=hill_light_at(b,axis,reach,soft,noise);}
    var sc=sa;
    if all(c==b) {sc=sb;}
    else if any(c!=a) {sc=hill_light_at(c,axis,reach,soft,noise);}
    return sa+(sb-sa)*w.x+(sc-sa)*w.y;
}
fn hill_light_at(root:vec4f,axis:vec2f,reach:f32,soft:f32,noise:f32)->vec3f {
    if root.z<1. {return vec3f(0.);}
    let radius=f32(u32(root.w)&63u)*0.2;
    let distance=length(root.xy);
    let contact=1.-smoothstep(0.08*radius,0.98*radius,distance);
    let collar=contact*(1.-smoothstep(0.,0.32*radius,distance));
    return vec3f(hill_shadow(root,axis,reach,soft,noise),contact,collar);
}
struct Ridge {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) n:vec3f,
    @location(2) cover:vec2f,
    @location(3) uv:vec2f,
    @location(4) @interpolate(flat) trees:u32,
    @location(5) relief:vec3f,
}
@vertex fn ridge_vs(@location(0) xz:vec2i, @location(1) packed:vec2i, @location(2) data:vec4f)->Ridge {
    let input=vec2f(packed)/vec2f(56.,2048.);
    let ground=vec4f(f32(xz.x)/12.,input.x,f32(xz.y)/12.,5.*data.w);
    let slope=vec4f(data.x*2.-1.,data.y,data.z*2.-1.,input.y);
    var p=ground.xyz;
    // Keep actual perspective and parallax. Depth bias reserves the
    // last sample before clear sky without moving the scene's far plane.
    let trees=ground.w>1.5;
    let upper=ground.w>3.5;
    let cover=ground.w-select(0.0,select(2.0,4.0,upper),trees);
    let ny=sqrt(max(0.,1.-dot(slope.xz,slope.xz)));
    let n=vec3f(slope.x,select(slope.y,ny,trees),slope.z);
    let warp=vec2f(forest_noise(ground.xz/93.),forest_noise(ground.zx/81.))*28.;
    let uv=(ground.xz+warp)/147.;
    var shelter=1.;
    if trees {
        // A whole tree pivots about one planted foot. Keep it upright
        // even at a clearing or viewed along a steep contour.
        let look=camera.camera_pos.xz-ground.xz;
        let side=vec2f(look.y,-look.x)*inverseSqrt(max(1e-10,dot(look,look)));
        // The orthographic framing is asymmetric. Rotate around the foot
        // of the trunk, preserving alignment with the ground footprint.
        let frame=STAND_FRAME[min(8u,u32(9.*slope.y))];
        let flip=select(1.,-1.,fract(slope.y*7.31)<0.5);
        let foot=(-2.*frame.x/frame.z-1.)*flip;
        p+=vec3f(side.x,0.,side.y)*(slope.w-abs(slope.w)*foot);
        let axis=textureSampleLevel(cards,card_sampler,uv,8,2.);
        let diagonal=textureSampleLevel(cards,card_sampler,uv,9,2.);
        shelter=ridge_shelter(axis,diagonal,normalize(-camera.sun_dir.xyz),n);
    }
    let clip=camera.view_proj*vec4f(p,1);
    let st=vec2f(select(0.,1.,slope.w>0.),select(1.,0.,upper));
    return Ridge(clip.xyww,p,n,vec2f(cover,slope.w),st,
        select(0u,1u+u32(round(slope.y*255.)),trees),vec3f(uv,shelter));
}
// The same orthographic crown captures supply the planted trees.
fn ridge_leaves(uv:vec2f,dx:vec2f,dy:vec2f,seed:f32)->vec4f {
    let layer=STAND_LAYER[min(8u,u32(9.*seed))];
    let flip=select(1.,-1.,fract(seed*7.31)<0.5);
    // Change the crown envelope around each planted trunk. The two
    // flanks have different spread and height. Pin the bottom of the
    // capture and damp deformation at the outer edges to avoid wrapping.
    let x=0.5+flip*(uv.x-0.5);
    let variation=fract(seed*vec3f(13.71,31.29,53.79))*2.-1.;
    let rim=4.*x*(1.-x)*(1.-smoothstep(0.38,0.83,uv.y));
    let bend=variation.x*(0.5-uv.y)+variation.y*(x-0.5);
    let coord=vec2f(x+0.12*rim*bend,uv.y+0.24*rim*variation.z*(x-0.5)*smoothstep(0.,0.11,uv.y));
    let leaf=textureSampleGrad(cards,card_sampler,coord,layer,dx*0.52,dy*0.52);
    return vec4f((leaf.r-0.5)*flip,leaf.g,leaf.b-0.5,leaf.a);
}
// Interpolate the angular horizon in the sun's octant, expressed as
// sine of solar elevation. At noon all octants see the same overhead sun.
fn ridge_shelter(axis:vec4f,diagonal:vec4f,sun:vec3f,slope:vec3f)->f32 {
    let u=abs(sun.xz);
    let east=sun.x>=0.;
    let north=sun.z>=0.;
    let h=select(select(axis.w,axis.y,north),select(axis.z,axis.x,east),u.x>=u.y);
    let corner=select(select(diagonal.z,diagonal.w,east),select(diagonal.y,diagonal.x,east),north);
    let phase=min(u.x,u.y)/max(0.0001,max(u.x,u.y));
    let limit=mix(h,corner,phase);
    let elevation=dot(slope,sun);
    return smoothstep(limit-0.18,limit+0.18,elevation);
}
// Exposed rock of a cliff. Joints run down the face and bedding planes cross it.
// XYZ perturbs the normal, W is the albedo scale before weathering.
struct Cliff { tilt:vec3f, shade:f32, pale:f32, lichen:f32 }
fn cliff_rock(p:vec3f,n:vec3f,footprint:f32)->Cliff {
    // Stretch the coordinates vertically along the face, whichever way it turns.
    let side=normalize(vec2f(-n.z,n.x)+vec2f(1e-5,0.));
    let u=dot(p.xz,side);
    let q=vec2f(u,p.y);
    let warp=forest_noise(q*vec2f(0.035,0.021)+4.7)-0.5;
    let broad=forest_noise(q*vec2f(0.052,0.011)+warp*1.3);
    let joint=forest_noise(q*vec2f(0.21,0.027)+vec2f(warp*3.,17.));
    let fine_weight=1.-smoothstep(0.5,2.6,footprint);
    let fine=mix(0.5,forest_noise(q*vec2f(0.93,0.16)+31.),fine_weight);
    let grit=mix(0.5,forest_noise(q*vec2f(3.1,1.4)+53.),1.-smoothstep(0.12,0.7,footprint));
    let bedding=sin(p.y*0.43+warp*9.+1.7*broad);
    let crack=(1.-smoothstep(0.04,0.24,abs(joint-0.5)*2.))*0.6+(1.-smoothstep(0.,0.20,abs(fine-0.5)*2.))*0.28*fine_weight;
    let relief=(joint-0.5)*1.15+(fine-0.5)*0.75*fine_weight;
    var c:Cliff;
    c.tilt=vec3f(side.x*relief,0.16*bedding,side.y*relief);
    c.shade=(0.30+0.92*broad+0.44*(fine-0.5)+0.42*(grit-0.5)+0.09*bedding)*(1.-0.62*crack);
    c.pale=smoothstep(0.63,0.83,broad*0.55+joint*0.33+0.24*forest_noise(q*vec2f(0.013,0.017)+9.));
    c.lichen=smoothstep(0.50,0.80,fine*0.42+(1.-joint)*0.37+0.24*grit);
    return c;
}
fn ridge_color(t:Ridge, mirror:bool)->vec4f {
    let delta=t.p-camera.camera_pos.xyz;
    let d=max(length(delta),1.);
    let ray=delta/d;
    let sun=normalize(-camera.sun_dir.xyz);
    let warm=pow(max(0.0,dot(ray,sun)),4.0);
    let slope=normalize(t.n);
    var n=slope;
    let cloud=cloud_sunlight(t.p,sun);
    var vis=cloud;
    var albedo:vec3f;
    var exposure:f32;
    var sky=0.61+0.32*slope.y;
    let dx=dpdx(t.uv);
    let dy=dpdy(t.uv);
    // Warp the patch in world space. Filtering is bounded along the
    // receding axis so a grazing slope retains individual tree colours.
    let coord=t.relief.xy;
    let du=dpdx(coord);
    let dv=dpdy(coord);
    let ground_dx=dpdx(t.p.xz);
    let ground_dy=dpdy(t.p.xz);
    if t.trees!=0u {
        // One flat seed for the entire crown, independent of observer.
        let seed=f32(t.trees-1u)/255.;
        let tree=fract(seed*27.17);
        let crown=ridge_leaves(t.uv,dx,dy,seed);
        // Match ROOT_UV in horizon.rs. The horizon shares one depth
        // value, so the ground cannot clip the buried end by itself.
        if crown.a<0.395 || t.uv.y>1.-0.066 {discard;}
        let side=normalize(vec3f(-ray.z,0.,ray.x)+vec3f(0.00001,0.,0.));
        let facing=cross(side,vec3f(0.,1.,0.));
        let tilt=crown.rb/0.48;
        n=normalize(side*tilt.x+vec3f(0.,tilt.y,0.)+facing*sqrt(max(0.06,1.-dot(tilt,tilt))));
        let tint=crown_tint(tree,t.p.xz);
        let leaf=mix(vec3f(0.61,0.94,0.22),vec3f(0.97,1.21,0.29),1.-t.uv.y);
        albedo=tint*leaf*(max(0.032,crown.g-0.065)*0.76)*mix(vec3f(1.),vec3f(0.56,0.70,0.62),weather.highland);
        let frosted=snow_amount()*smoothstep(0.16,0.58,0.42*n.y+0.5*crown.g+0.30*tree);
        albedo=mix(albedo,vec3f(0.60,0.66,0.74)*(0.45+0.95*crown.g),frosted);
        let rim=1.-smoothstep(0.10,0.78,t.uv.y);
        sky=0.36+0.64*rim;
        let access=mix(t.relief.z,1.,0.17+0.65*rim);
        vis*=access*smoothstep(-0.24,0.52,dot(slope,sun)+0.18*rim);
        exposure=vis*(0.21+0.58*max(0.,dot(n,sun))+0.55*warm)*(0.72+0.35*rim);
    }else{
        let broad=forest_noise(t.p.xz*0.042);
        let tips=forest_noise(t.p.xz*0.42+t.p.y*vec2f(0.17,-0.07));
        let stand=smoothstep(0.08,0.82,t.cover.x*(0.66+broad*0.68)+(tips-0.5)*0.14);
        let meadow=vec3f(0.093,0.124,0.038)*(0.61+0.42*broad+0.32*tips)*(1.-0.45*smoothstep(0.03,0.36,t.cover.x));
        albedo=meadow*mix(vec3f(1.),vec3f(1.05,1.20,0.74),weather.highland);
        // The large contour triangles cover many metres at a grazing
        // angle. Keep some directional detail across a narrow footprint,
        // and fade it when both axes approach a whole tuft group.
        let minor=min(length(ground_dx),length(ground_dy));
        let openness=(1.-stand)*(1.-smoothstep(0.63,2.4,minor));
        if openness>0.01 {
            let footprint=max(0.34,minor);
            let x=ground_dx*min(1.,footprint/max(0.001,length(ground_dx)));
            let y=ground_dy*min(1.,footprint/max(0.001,length(ground_dy)));
            let turf_uv=t.p.xz+vec2f(0.36,-0.27)*t.p.y;
            let turn=mat2x2f(vec2f(0.8,0.6),vec2f(-0.6,0.8));
            let small=textureSampleGrad(cards,card_sampler,turf_uv/8.,26,x/17.,y/17.);
            let large=textureSampleGrad(cards,card_sampler,(turn*turf_uv)/27.,26,turn*x/45.,turn*y/45.);
            let heads=clamp(1.+5.5*(small.g-0.11)+3.6*(large.g-0.11),0.52,1.59);
            let tilt=(small.rb-0.5)*0.82+transpose(turn)*(large.rb-0.5)*0.52;
            n=normalize(slope+vec3f(tilt.x,0.,tilt.y)*openness);
            albedo*=mix(vec3f(1.),vec3f(1.09,1.07,0.87)*heads,openness);
        }
        exposure=clamp(dot(n,sun)+0.26*(tips-0.5),0.0,1.0)*cloud;
        if stand>0. {
            let x=du*min(0.57,0.028/max(length(du),0.00001));
            let y=dv*min(0.57,0.028/max(length(dv),0.00001));
            let top=textureSampleGrad(cards,card_sampler,coord,1,x,y);
            let axis=textureSampleGrad(cards,card_sampler,coord,8,x,y);
            let diagonal=textureSampleGrad(cards,card_sampler,coord,9,x,y);
            let sunlight=ridge_shelter(axis,diagonal,sun,slope);
            let tilt=top.rb*2.-1.;
            let normal=normalize(slope*sqrt(max(0.06,1.-dot(tilt,tilt)))+vec3f(tilt.x,0.,tilt.y));
            let tint=mix(vec3f(0.047,0.081,0.024),vec3f(0.093,0.112,0.028),t.cover.y);
            let leaf=tint*(0.21+0.97*top.g)*(0.51+0.27*top.a+0.57*tips);
            albedo=mix(albedo,leaf,stand);
            n=normalize(mix(n,normal,stand));
            vis*=mix(1.,sunlight,stand);
            let sky_access=0.34+0.52*top.g+0.25*top.a;
            sky=mix(sky,sky_access,stand);
            let response=0.19+0.41*max(0.,dot(n,sun))+0.37*warm;
            exposure=mix(exposure,cloud*(0.23+0.77*sunlight)*response,stand);
        }
        let rock=(1.-smoothstep(0.58,0.86,slope.y+0.22*(tips-0.5)))*(1.-stand);
        if rock>0.002 {
            let footprint=max(length(dpdx(t.p)),length(dpdy(t.p)));
            let c=cliff_rock(t.p,slope,footprint);
            let face=normalize(slope+c.tilt);
            let stone=mix(vec3f(0.105,0.112,0.122),vec3f(0.50,0.47,0.425),c.pale);
            let weathered=mix(stone,vec3f(0.061,0.076,0.044),0.55*c.lichen*smoothstep(0.1,0.6,face.y+0.25));
            albedo=mix(albedo,weathered*c.shade,rock);
            n=normalize(mix(n,face,rock));
            sky=mix(sky,(0.44+0.34*face.y)*(0.66+0.46*c.shade),rock);
            exposure=mix(exposure,max(0.,dot(face,sun))*cloud,rock);
        }
        if snow_amount()>0. {
            // Open slopes are white, and woods only dusted.
            let level=snow_amount()*smoothstep(0.42,0.70,slope.y+0.24*(tips-0.5));
            let lying=level*mix(1.,0.42*smoothstep(0.35,0.75,tips+0.2*broad),stand);
            albedo=mix(albedo,vec3f(0.80,0.845,0.90)*(0.90+0.14*broad),lying);
            n=normalize(mix(n,slope,lying*0.6));
            exposure=mix(exposure,max(0.,dot(n,sun))*cloud,lying*(1.-stand));
        }
        // Estimate the crown footprint above the receiver and along the
        // current sunlight direction. On rising ground the ray takes
        // longer to reach the lower branches. Limit grazing projections.
        let reach=sun.xz*clamp(slope.y/max(0.12,dot(slope,sun)),0.,3.2);
        let length_reach=length(reach);
        let axis=select(vec2f(1.,0.),reach/max(0.0001,length_reach),length_reach>0.0001);
        let softness=min(3.,minor);
        let flecks=tips-0.5;
        let root=hill_light(t.p.xz,t.p.xz,axis,length_reach,softness,flecks);
        let contact=root.y;
        let collar=root.z;
        var shade=root.x;
        for(var i=0;i<2;i++){
            let probe=t.p.xz+reach*(4.5+f32(i)*4.);
            shade=max(shade,hill_light(probe,t.p.xz,axis,length_reach,softness,flecks).x);
        }
        sky*=1.-0.49*contact-0.24*collar;
        exposure*=1.-0.94*shade;
        vis*=1.-0.94*shade;
        albedo*=1.-0.27*contact-0.28*collar;
    }
    // The hills share the same inspection modes as the playable terrain.
    // In particular, keep direct sun and aerial haze out of IndirectDiffuse.
    let ambient=camera.ambient_color.rgb*sky;
    let mode=camera.debug_flags.x;
    if mode==3.0{return vec4f(albedo,1);}
    if mode==4.0{return vec4f(n*0.5+0.5,1);}
    if mode==5.0{return vec4f(vec3f(d/(d+12.0)),1);}
    if mode==6.0{return vec4f(ambient,1);}
    if mode==7.0{return vec4f(vec3f(vis),1);}
    let light=ambient+camera.sun_color.rgb*exposure*0.87;
    let lit=albedo*light;
    let air=forest_air(t.clip.xy,ray,d,mirror);
    return vec4f(lit*air.a+air.rgb,1.);
}
@fragment fn ridge_fs(t:Ridge)->@location(0) vec4f{return ridge_color(t,false);}
@fragment fn ridge_mirror(t:Ridge)->@location(0) vec4f {
    if t.p.y < camera.camera_pos.w {discard;}
    return ridge_color(t,true);
}
@fragment fn ridge_mrt(t:Ridge)->SsrSurface{
    return ssr_surface(ridge_color(t,false),normalize(t.n),1.,vec3f(0),vec3f(0));
}
