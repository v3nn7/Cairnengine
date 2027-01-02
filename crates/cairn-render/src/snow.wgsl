// Snow on any surface: a soft layer on what faces up, frost on the windward side of posts and
// rocks, wind-packed relief and single crystals that flash. Needs no textures.
struct SnowLayer { cover:f32, n:vec3f, albedo:vec3f, roughness:f32, packed:f32, shade:f32 }

const SNOW_LYING:u32=16u;
const SNOW_FROST:u32=32u;
const SNOW_BODY:u32=64u;

fn snow_amount()->f32 {return camera.bounce_color[2].w;}
fn snow_windward()->vec3f {
    let a=camera.bounce_color[3].w;
    return vec3f(cos(a),0.,sin(a));
}
fn snow_hash(p:vec3f)->f32 {
    var q=fract(p*vec3f(0.1031,0.1030,0.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
fn snow_noise(p:vec3f)->f32 {
    let i=floor(p);
    let f=p-i;
    let w=f*f*(3.-2.*f);
    let e=vec2f(0.,1.);
    return mix(mix(mix(snow_hash(i),snow_hash(i+e.yxx),w.x),
                   mix(snow_hash(i+e.xyx),snow_hash(i+e.yyx),w.x),w.y),
               mix(mix(snow_hash(i+e.xxy),snow_hash(i+e.yxy),w.x),
                   mix(snow_hash(i+e.xyy),snow_hash(i+e.yyy),w.x),w.y),w.z);
}
// The same noise with its slope in yzw, from one visit of the eight corners.
fn snow_slope(p:vec3f)->vec4f {
    let i=floor(p);
    let f=p-i;
    let w=f*f*(3.-2.*f);
    let dw=6.*f*(1.-f);
    let e=vec2f(0.,1.);
    let a=snow_hash(i);
    let b=snow_hash(i+e.yxx);
    let c=snow_hash(i+e.xyx);
    let d=snow_hash(i+e.yyx);
    let g=snow_hash(i+e.xxy);
    let h=snow_hash(i+e.yxy);
    let j=snow_hash(i+e.xyy);
    let l=snow_hash(i+e.yyy);
    let low=mix(vec2f(a,g),vec2f(b,h),w.x);
    let high=mix(vec2f(c,j),vec2f(d,l),w.x);
    let plane=mix(low,high,w.y);
    let across=mix(mix(b-a,d-c,w.y),mix(h-g,l-j,w.y),w.z);
    return vec4f(mix(plane.x,plane.y,w.z),dw*vec3f(across,mix(high.x-low.x,high.y-low.y,w.z),plane.y-plane.x));
}
fn snow_detail(footprint:f32)->vec4f {
    return vec4f(1.)-smoothstep(vec4f(0.35,0.10,0.030,0.008),vec4f(1.1,0.34,0.11,0.030),vec4f(footprint));
}
// Height of the surface in meters with its slope. Wind draws long low ridges across its
// direction; steps and clumps sit on top. Details vanish before they get smaller than a pixel.
fn snow_surface(p:vec3f,footprint:f32,rough:f32)->vec4f {
    let w=snow_windward();
    let q=vec3f(dot(p.xz,w.xz),p.y,dot(p.xz,vec2f(-w.z,w.x)));
    let show=snow_detail(footprint);
    // Sum in the frame of the wind first, then in the frame of the world.
    var along=vec4f(0.);
    var h=vec4f(0.);
    if show.x>0. {
        let s=vec3f(0.55,0.5,0.24);
        along+=0.19*show.x*(snow_slope(q*s)-vec4f(0.5,0.,0.,0.))*vec4f(1.,s);
    }
    if show.y>0. {
        let s=vec3f(2.3,1.6,0.75);
        let m=snow_slope((q+vec3f(0.7*snow_noise(q*0.9),0.,0.))*s+7.);
        let ridge=1.-abs(2.*m.x-1.);
        let steep=2.*ridge*select(2.,-2.,m.x>0.5);
        along+=0.046*show.y*vec4f(ridge*ridge,steep*m.yzw*s);
    }
    if show.z>0. {
        let m=snow_slope(p*9.3+3.1);
        let t=clamp((m.x-0.42)/0.44,0.,1.);
        h+=(0.007+0.030*rough)*show.z*vec4f(t*t*(3.-2.*t),6.*t*(1.-t)/0.44*9.3*m.yzw);
    }
    if show.w>0. {h+=(0.0021+0.006*rough)*show.w*snow_slope(p*41.)*vec4f(1.,vec3f(41.));}
    let turned=vec3f(along.y*w.x-along.w*w.z,along.z,along.y*w.z+along.w*w.x);
    return h+vec4f(along.x,turned);
}
// Only the height, for shapes of at least the given size.
fn snow_height(p:vec3f,footprint:f32,rough:f32)->f32 {
    let w=snow_windward();
    let q=vec3f(dot(p.xz,w.xz),p.y,dot(p.xz,vec2f(-w.z,w.x)));
    let show=snow_detail(footprint);
    var h=0.19*(snow_noise(q*vec3f(0.55,0.5,0.24))-0.5)*show.x;
    if show.y>0. {
        let bent=q+vec3f(0.7*snow_noise(q*0.9),0.,0.);
        let ridge=1.-abs(2.*snow_noise(bent*vec3f(2.3,1.6,0.75)+7.)-1.);
        h+=0.046*ridge*ridge*show.y;
    }
    if show.z>0. {h+=(0.007+0.030*rough)*smoothstep(0.42,0.86,snow_noise(p*9.3+3.1))*show.z;}
    return h;
}
// Normal, and in w how much of the sun gets past the small ridges on its way.
fn snow_relief(p:vec3f,n:vec3f,footprint:f32,rough:f32)->vec4f {
    let surface=snow_surface(p,footprint,rough);
    let h=surface.x;
    let bent=normalize(n-(surface.yzw-n*dot(n,surface.yzw)));
    var lit=1.;
    let sun=normalize(-camera.sun_dir.xyz);
    let high=dot(sun,n);
    let fine=1.-smoothstep(0.02,0.07,footprint);
    if fine>0. && high>0.02 && high<0.85 {
        let along=sun-n*high;
        let flat=max(length(along),0.05);
        let climb=high/flat;
        var block=0.;
        var reach=0.06;
        for(var i=0;i<3;i++){
            // Wider steps only look for wider shapes.
            let other=snow_height(p+along/flat*reach,max(footprint,0.012+reach*0.16),rough);
            block=max(block,(other-h-climb*reach)/(reach*0.26+0.008));
            reach*=2.7;
        }
        lit=1.-0.82*fine*smoothstep(0.,1.,block);
    }
    return vec4f(bent,lit);
}
// `flags` tells what may lie here: indoors nothing does.
fn snow_layer(p:vec3f,geo:vec3f,mapped:vec3f,flags:u32,footprint:f32)->SnowLayer {
    var s=SnowLayer(0.,mapped,vec3f(0.),0.8,0.,1.);
    let amount=snow_amount();
    if amount<=0. || (flags&(SNOW_LYING|SNOW_FROST|SNOW_BODY))==0u {return s;}
    let broad=snow_noise(p*1.7);
    let mid=snow_noise(p*6.1+2.7);
    var fine=0.5;
    if footprint<0.05 {fine=mix(snow_noise(p*27.),0.5,smoothstep(0.012,0.05,footprint));}
    let patchy=0.44*broad+0.34*mid+0.22*fine-0.5;
    if (flags&SNOW_BODY)!=0u {
        s.cover=1.;
    }else{
        if (flags&SNOW_LYING)!=0u {
            // More snow also holds on steeper faces.
            let hold=mix(1.06,0.36,amount);
            s.cover=smoothstep(hold-0.07,hold+0.10,0.72*geo.y+0.28*mapped.y+0.62*patchy);
        }
        if (flags&SNOW_FROST)!=0u {
            let wind=dot(geo,normalize(snow_windward()+vec3f(0.,0.22,0.)));
            // Feathers of rime stand off as separate clumps at the margin.
            let clump=snow_noise(p*19.+5.)*0.62+snow_noise(p*47.)*0.38;
            let grown=wind*1.75-0.48+0.9*patchy+0.85*(clump-0.5)+1.35*(amount-1.);
            s.packed=smoothstep(0.74,0.86,grown);
            s.cover=max(s.cover,s.packed);
        }
    }
    if s.cover<=0.002 {return s;}
    let soft=normalize(mix(mapped,geo,0.88));
    let rough=max(s.packed,0.30*mid);
    let relief=snow_relief(p,soft,footprint,rough);
    s.n=relief.xyz;
    s.shade=relief.w;
    // Hollows hold more of the blue, and grains break up the tone close by.
    let hollow=smoothstep(0.25,0.95,soft.y-relief.y+0.5*patchy+0.35);
    var grain=0.5;
    if footprint<0.009 {grain=mix(snow_noise(p*173.),0.5,smoothstep(0.002,0.009,footprint));}
    s.albedo=mix(vec3f(0.79,0.805,0.82),vec3f(0.64,0.70,0.79),hollow)*(0.93+0.14*grain);
    s.roughness=mix(0.72,0.9,fine);
    return s;
}
// Light that enters the snow and comes out again nearby. It softens the edge of the shade and
// turns blue on the way, as ice absorbs red.
fn snow_scatter(n:vec3f,sun:vec3f,visibility:f32)->vec3f {
    let d=dot(n,sun);
    let wrap=max(0.,(d+0.5)/1.5);
    return vec3f(0.20,0.33,0.50)*max(0.,wrap*wrap-0.62*max(d,0.))*visibility;
}
// Flat crystals act as tiny mirrors. Each cell holds one with its own direction.
fn snow_glitter(p:vec3f,n:vec3f,v:vec3f,sun:vec3f,footprint:f32)->f32 {
    let near=1.-smoothstep(0.0035,0.016,footprint);
    if near<=0. || dot(n,sun)<=0. {return 0.;}
    let h=normalize(v+sun);
    var sum=0.;
    for(var i=0;i<2;i++){
        let q=p*(210.-f32(i)*95.)+f32(i)*17.;
        let cell=floor(q);
        let r=vec3f(snow_hash(cell),snow_hash(cell+19.7),snow_hash(cell+43.1));
        let facet=normalize(n*0.55+(r-0.5)*1.7);
        let away=length(fract(q)-0.5);
        sum+=smoothstep(0.9965,0.9996,dot(facet,h))*(1.-smoothstep(0.18,0.5,away));
    }
    return sum*near;
}
