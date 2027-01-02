@group(0) @binding(19) var coverage_ranks: texture_2d<u32>;
@group(0) @binding(1) var cards: texture_2d_array<f32>;
@group(0) @binding(10) var surfaces: texture_2d_array<f32>;
@group(0) @binding(15) var lichen: texture_3d<f32>;
@group(0) @binding(2) var card_sampler: sampler;
@group(0) @binding(4) var coverage_sampler: sampler;
struct ForestWeather {
    // Time, wind, distance and rainfall.
    x:f32, y:f32, z:f32, w:f32,
    // Middle-to-far crossfade, end of crown relief, continuous forest flag.
    stand:vec4f,
    lamp_transmission:f32,
    meadow_end:f32,
    aux_flat:f32, // 0 for full quality, otherwise end of reflected crown relief
    highland:f32, // 1 on open highland, with clear air and lush turf
}
@group(0) @binding(3) var<uniform> weather: ForestWeather;

struct TreeInput {
    @location(0) p:vec3f,
    @location(1) normal:vec3f,
    @location(2) uv_kind:vec3f,
    @location(3) tint:vec3f,
    @location(4) root:vec4f,
    @location(5) variation:vec4f,
}
struct TreeOutput {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) n:vec3f,
    @location(2) uv:vec2f,
    @location(3) tint:vec3f,
    @location(4) @interpolate(flat) seed:f32,
    // Preserve the material ID exactly on both sides of the bark boundary.
    @location(6) @interpolate(flat) kind:f32,
    @location(5) @interpolate(flat) root_distance:f32,
    @location(7) @interpolate(flat) lod_fade:f32,
    @location(8) irradiance:vec4f,
}
// The same front moves the medium grass and the distant tip layer.
fn meadow_gust(pos:vec2f)->f32 {
    let swirl=sin(dot(pos,vec2f(-0.49,0.82))-weather.x*0.68);
    return sin(dot(pos,vec2f(0.94,0.41))-weather.x*3.1+swirl*1.35);
}
// Wind on trees, after "Vegetation Procedural Animation and Shading in
// Crysis" (GPU Gems 3, chapter 16) and the MIT-licensed trunk motion of
// github.com/tuxalin/vegetation-shader. See materials/README.md.
fn smooth_triangle(x:vec4f)->vec4f {
    let t=abs(fract(x+0.5)*2.-1.);
    return t*t*(3.-2.*t);
}
const WIND_HEADING=vec2f(0.935,0.355);
// Top displacement in metres. Heavy trees swing slowly and closer to a
// single frequency. Steady load along the wind keeps them from rocking
// symmetrically about the vertical. The length never exceeds 0.03 * size
// per unit of wind, which plant_bounds relies on.
fn tree_sway(root:vec2f,seed:f32,size:f32)->vec2f {
    let mass=clamp((size-4.)/13.,0.,1.);
    let front=dot(root,vec2f(0.047,0.018));
    let t=weather.x*mix(1.45,0.83,mass)-front*2.1+seed*1.9;
    let swing=cos(t)*cos(t*mix(2.3,1.,mass)+seed*3.);
    let gust=sin(weather.x*0.61-front*3.7)*sin(weather.x*0.23-front);
    let along=0.38+0.30*swing+0.26*gust;
    let across=0.24*sin(t*1.31+seed*9.)*(0.6+0.4*gust);
    return weather.y*0.03*size*(WIND_HEADING*along+vec2f(-WIND_HEADING.y,WIND_HEADING.x)*across);
}
// Stiff near the root, one at the top of the tree.
fn bend_profile(h:f32)->f32 {
    let a=1.+0.42*max(h,0.);
    let b=a*a;
    return (b*b-b)*0.48788;
}
// Move the tip sideways on an arc around the planted foot.
fn bend_arm(arm:vec3f,push:vec2f)->vec3f {
    let bent=arm+vec3f(push.x,0.,push.y);
    return bent*sqrt(dot(arm,arm)/max(1e-8,dot(bent,bent)));
}
// Edge flutter in X and the vertical bob of whole branches in Y.
fn leaf_waves(p:vec3f,branch:f32)->vec2f {
    let phase=vec2f(dot(p,vec3f(5.7,3.1,4.9))+branch,branch);
    let w=smooth_triangle((weather.x*0.9+phase.xxyy)*vec4f(1.975,0.793,0.375,0.193))-0.5;
    return vec2f(w.x+w.y,w.z+w.w);
}
fn is_leaflet(kind:f32)->bool {return kind==41.0 || kind==42.0;}
fn is_bramble(kind:f32)->bool {
    return kind==11.25 || is_leaflet(kind) || (kind>= -0.375 && kind<= -0.3125);
}
fn bramble_vertex(t:TreeInput,shadow:bool,compact:bool)->TreeOutput {
    let v=t.variation;
    let seed=v.z;
    let index=floor(t.uv_kind.x);
    let kind=t.uv_kind.z;
    let individual=fract((seed+0.93)*(index+3.)*17.83);
    if kind<0. && kind> -0.375 && (individual>=0.24 || v.w>=0.82) {return hidden_shoot();}
    let yaw=seed*6.2831853+(individual-0.5)*0.82;
    let c=cos(yaw);
    let s=sin(yaw);
    let rotation=mat2x2f(c,s,-s,c);
    let delta=t.root.xyz-camera.camera_pos.xyz;
    let d=length(delta);
    let outer=min(weather.z,select(THICKET_END,17.,compact));
    let growth=1.0-smoothstep(0.78*outer,outer,length(delta.xz)+2.5*seed);
    let scale=t.root.w*growth;
    let flat=smoothstep(4.5,7.96,d);
    let bloom=1.-flat;
    // Leaf blades settle onto their quads. Each flower and its stalk
    // shrink to the same point on the tip of the cane.
    let bend=select(t.tint*select(1.-bloom,flat,kind== -0.375),t.normal*t.tint.x*flat,kind==11.25);
    let along=t.uv_kind.y;
    let across=(fract(t.uv_kind.x)-0.5)/0.48;
    let wave=meadow_gust(t.root.xz);
    let gust=weather.y*(0.092*wave+0.029*sin(weather.x*3.1+individual*5.2));
    var p=t.p-bend;
    if kind==11.25 {
        // The small leaf response lags the cane. Keep displacement affine
        // along the blade at the mesh handoff, with zero at the petiole.
        let phase=t.tint.y*11.83+individual*5.23;
        let flap=sin(weather.x*(5.6+t.tint.z*2.7)+phase+wave);
        let lever=mix(along*along,along,flat);
        p+=t.normal*(weather.y*lever*(0.011+0.008*wave)*flap);
    }
    let swing=vec2f(gust,gust*0.39);
    // Older, spreading canes coexist with upright new growth. Apply
    // the same transform to all joints, leaf bases and blossom parts.
    let spread=fract(17.7*individual);
    let height=0.60+0.62*spread;
    let width=1.09-0.31*spread;
    let slope=v.xy*0.78;
    let q=rotation*p.xz*width+swing*p.y;
    let h=p.y*height+dot(q,slope);
    // Inverse transpose of the common shear and stretch.
    let axis=rotation*t.normal.xz/width;
    let ny=(t.normal.y-dot(axis,swing))/height;
    let n=axis-slope*ny;
    var out:TreeOutput;
    out.p=t.root.xyz+vec3f(q.x,h,q.y)*scale;
    out.clip=camera.view_proj*vec4f(out.p,1);
    if shadow {out.clip=camera.light_view_proj*vec4f(out.p,1);}
    if growth<=0.0 || (kind<0.0 && kind> -0.375 && bloom<=0.) {out.clip=vec4f(0,0,-1,1);}
    out.n=vec3f(n.x,ny,n.y);
    out.kind=kind;
    out.seed=seed;
    out.tint=vec3f(along,across,v.w);
    if kind==11.25 {
        // Only per-blade constants select the scan. Use the same centre
        // line and the same mask on both sides of the detail boundary.
        let pick=fract(t.tint.y*11.37+individual*7.61+seed*3.23);
        let island=floor(3.30*pick);
        out.kind=41.+floor(island*0.5);
        let x=128.+256.*(island%2.)+select(-119.5,119.5,fract(3.30*pick)>0.5)*across;
        out.uv=vec2f(x,455.5-399.*along)/512.;
        out.seed=clamp(0.18*seed+0.53*t.tint.z+0.29*(1.-spread),0.,1.);
        out.tint.z=clamp(0.64*v.w+0.36*(1.-p.y),0.,1.);
    }
    out.root_distance=d;
    return out;
}
fn fern_vertex(t:TreeInput,shadow:bool,compact:bool)->TreeOutput {
    let v=t.variation;
    let seed=v.z;
    // Integer part identifies a frond, fractional part is the exact
    // texel coordinate. Both mesh levels and shadow casters share the pose.
    let index=floor(t.uv_kind.x);
    let individual=fract((seed+0.93)*(index+3.)*17.83);
    let age=0.067*index+0.39*individual;
    let yaw=(individual-0.5)*0.46;
    let c=cos(yaw);
    let s=sin(yaw);
    let rotation=mat2x2f(v.y,v.x,-v.x,v.y)*mat2x2f(c,s,-s,c);
    let delta=t.root.xyz-camera.camera_pos.xyz;
    let d=length(delta);
    let outer=min(weather.z,select(THICKET_END,17.,compact));
    let growth=1.0-smoothstep(0.78*outer,outer,length(delta.xz)+2.5*seed);
    let scale=t.root.w*growth;
    // The local mesh stores its signed distance to the coarser triangle
    // in the tint lanes. Collapse before switching the index range.
    let p=t.p-t.tint*smoothstep(4.5,7.96,d);
    let along=t.uv_kind.y;
    let u=fract(t.uv_kind.x)*512.0;
    let short=u>340.0;
    let cy=select(select(476.0,916.0,u>168.0)-880.0*along,497.0-482.0*along,short);
    let phase=dot(t.root.xz,vec2f(0.23,0.11))+weather.x*1.6;
    let swing=weather.y*along*(0.059*meadow_gust(t.root.xz)+0.029*sin(phase*3.1+individual*5.2));
    let height=0.92+0.19*fract(17.7*individual);
    let droop=smoothstep(0.61,1.,age)*0.075;
    let offset=rotation*p.xz*v.w+vec2f(swing,swing*0.39);
    let n=rotation*t.normal.xz*height;
    var out:TreeOutput;
    out.p=t.root.xyz+vec3f(offset.x,p.y*height-abs(swing)*0.22-droop*along,offset.y)*scale;
    out.clip=camera.view_proj*vec4f(out.p,1);
    if shadow {out.clip=camera.light_view_proj*vec4f(out.p,1);}
    if growth<=0.0 {out.clip=vec4f(0,0,-1,1);}
    out.n=vec3f(n.x,t.normal.y*v.w,n.y);
    out.uv=vec2f(u,cy)/512.;
    out.kind=3.0;
    out.seed=seed;
    out.tint=vec3f(along,select(select(82.,254.,u>168.),422.,short)-u,2.0*f32(short)+age);
    out.root_distance=d;
    return out;
}
fn land_vertex(t:TreeInput,shadow:bool)->TreeOutput {
    var land:TreeOutput;
    land.p=t.p;
    land.clip=camera.view_proj*vec4f(t.p,1);
    if shadow {land.clip=camera.light_view_proj*vec4f(t.p,1);}
    land.n=t.normal;
    land.uv=t.uv_kind.xy;
    land.kind=t.uv_kind.z;
    land.tint=t.tint;
    return land;
}
@vertex fn land_vs(t:TreeInput)->TreeOutput {
    var land=land_vertex(t,false);
    land.irradiance=woodland_irradiance(land.p);
    return land;
}
fn crown_shape(seed:f32)->vec2f {
    let split=fract(seed*29.31)-0.5;
    return max(vec2f(0.),vec2f(split,-split))*0.54;
}
// Snow buries the low plants. A few dry tufts still stand out of it.
fn buried(t:TreeInput)->bool {
    let k=t.uv_kind.z;
    let low=(k<0. && k> -1.) || k==3. || k==10. || k==14. || k==17. || k==24. || k==25. || k==29. || k==30. || k==35. || is_bramble(k);
    return low && snow_hash(vec3f(t.root.xz*7.3,1.7))<snow_amount()*0.985;
}
fn forest_vertex(t:TreeInput,shadow:bool,woody:bool,herbs_only:bool,auxiliary:bool)->TreeOutput {
    let compact=auxiliary && weather.aux_flat>0.;
    if !woody && buried(t) {return hidden_shoot();}
    if !woody && !herbs_only && t.uv_kind.z==1.0 {return stand_vertex(t,shadow,auxiliary);}
    if !woody && t.uv_kind.z==3.0 {return fern_vertex(t,shadow,compact);}
    if !herbs_only && !woody && is_bramble(t.uv_kind.z) {return bramble_vertex(t,shadow,compact);}
    // Ground and river stones already use world coordinates and the
    // identity instance. Bypass all vegetation motion and LOD work.
    if !herbs_only && !woody && t.uv_kind.z< -1.5 {return land_vertex(t,shadow);}
    var v=t.variation;
    let family=select(0.0,floor(v.z),t.root.w>2.6);
    let thicket=t.root.w<=2.6 && v.z>=2.0;
    v.z-=select(family,2.0,thicket);
    let slender=family>=1.0;
    let aspen=family==2.0;
    var height=t.p.y;
    let riverside=v.z<0.0;
    let small_patch=v.z< -2.5;
    let shore_patch=v.z< -4.5;
    let patch_half=select(select(1.0,0.5,small_patch),0.125,shore_patch);
    if riverside { v.z=-v.z-select(select(1.0,3.0,small_patch),5.0,shore_patch); }
    let fallen=!woody && t.uv_kind.z==11.5;
    let tussock=!woody && (t.uv_kind.z==24.0 || t.uv_kind.z==25.0);
    let panicle=!woody && (t.uv_kind.z==29.0 || t.uv_kind.z==30.0);
    let rush=!woody && t.uv_kind.z==35.0;
    let short_grass=!woody && (t.uv_kind.z==17.0 || tussock || panicle || rush);
    let herb=herbs_only || !woody && ((t.uv_kind.z<0.0 && t.uv_kind.z> -0.5) || t.uv_kind.z==10.0 || t.uv_kind.z==14.0 || fallen || short_grass);
    let sedge=!herbs_only && !woody && t.uv_kind.z< -0.5 && t.uv_kind.z> -1.0;
    var sc=v.xy;
    if herb {
        // Quarter turns preserve coverage of the terrain square.
        sc=array<vec2f,4>(vec2f(0,1),vec2f(1,0),vec2f(0,-1),vec2f(-1,0))[min(3u,u32(v.z*4.0))];
        if tussock {
            let angle=6.2831853*fract(17.37*v.z+11.7*fract(t.tint.z));
            sc=vec2f(sin(angle),cos(angle));
        }
    }
    let tree=!herbs_only && t.root.w>2.6;
    let h=max(height,0.0);
    var lean=vec2f(0);
    var camber=0.0;
    var habit=vec2f(1.);
    if tree {
        // Whole lower scaffolds share a tag on wood, boughs and fine
        // shoots. A shaded branch can lose its leaves before it breaks off.
        // None of these decisions depend on the pass, camera or time.
        if abs(t.tint.y)>=3.0 {
            let second=abs(t.tint.y)>4.5;
            let vigour=fract(v.z*select(31.73,17.41,second)+select(0.13,0.51,second));
            let stress=0.39*v.y+select(0.063,0.012,second);
            if vigour<stress+select(0.0,0.195,t.tint.y<0.) {return hidden_shoot();}
        }else if t.tint.y<= -1.0 && (t.uv_kind.z>=0.0 || t.uv_kind.z== -1.0625) {
            // Remove whole buds rather than individual planes. Otherwise a
            // walk through the detail transition grows shoots in empty air.
            let wear=fract(v.z*13.61);
            let budget=0.042+0.16*wear*wear+0.065*v.y;
            if fract(-t.tint.y+v.z*4.77)<budget {return hidden_shoot();}
        }
        // Tree XY stores the direction of free space and canopy closure.
        // Leave the roots in place. The main leader leans gradually,
        // with more lateral growth at the ends of the side branches.
        let code=u32(v.x);
        let gap=vec2f(vec2u(code&2047u,code>>11u))/1023.0-1.0;
        let crown=smoothstep(0.13,0.56,h);
        let side=crown*min(0.07,0.27*length(t.p.xz));
        lean=t.root.w*(gap*(0.117*h*h+side)+h*0.021*vec2f(sin(h*9.0+v.z*23.0),cos(h*7.0)));
        v.w*=1.0+(0.08-0.30*v.y)*crown;
        // A single continuous warp for the stem, forks, clusters and
        // articulated shoots. Vary the long axis and rake independently.
        let bias=fract(v.z*vec2f(11.13,23.71))*2.-1.;
        let tilt=dot(bias,t.p.xz)*0.18;
        camber=clamp(tilt,-0.082,0.082)*crown;
        habit=vec2f(1.)-crown_shape(v.z)*crown;
    }
    if tree {
        // A shared smooth bend for every joint, leaf and LOD. Move the
        // main fork up or down without moving feet or the crown top.
        let arch=smoothstep(0.06,0.36,height)*(1.0-smoothstep(0.36,0.93,height));
        height+=camber+arch*((fract(v.z*7.31)-0.5)*0.096+0.124*(v.y-0.44));
        let twist=v.z*6.2831853+(v.z-0.5)*t.p.y*0.88+arch*(fract(v.z*11.41)-0.5)*0.62;
        sc=vec2f(sin(twist),cos(twist));
    }
    let r=mat2x2f(sc.y,sc.x,-sc.x,sc.y);
    if fallen {
        let half=patch_half;
        let shift=fract(t.tint.xy+vec2f(v.z,fract(v.z*19.17)))-0.5;
        // The largest folded leaf lies within 12 cm of its centre.
        let center=r*shift*(2.0*(half-0.12));
        let uv=(t.root.xz+center)/f32(textureDimensions(crown_columns).x)+0.5;
        let crown=textureSampleLevel(crown_columns,coverage_sampler,uv,0.0);
        let cover=0.59*crown.a+0.41*crown.b;
        let d=distance(t.root.xyz,camera.camera_pos.xyz);
        let size=smoothstep(0.0,0.2,cover)*smoothstep(t.tint.z-0.16,t.tint.z+0.06,cover)*
                 (1.0-smoothstep(5.2,8.0,d));
        let pos=center+r*t.p.xz*size;
        let plane=v.xy+select(vec2f(0),vec2f(v.w),pos.x+pos.y>0.0);
        let ground=t.root.y+dot(pos,plane);
        let world=vec3f(t.root.x+pos.x,ground+0.0025+t.p.y*size,t.root.z+pos.y);
        let n=r*t.normal.xz-plane*t.normal.y;
        var result:TreeOutput;
        result.clip=camera.view_proj*vec4f(world,1);
        let anchor=t.root.y+dot(center,v.xy)+max(0.0,center.x+center.y)*v.w;
        if size<0.01 || (riverside && anchor<=FOREST_RIVER_LEVEL+0.018) {
            result.clip=vec4f(0,0,-1,1);
        }
        result.p=world;
        result.n=normalize(vec3f(n.x,t.normal.y,n.y));
        result.uv=t.uv_kind.xy;
        result.kind=t.uv_kind.z;
        result.tint=vec3f(1);
        result.seed=fract(v.z+t.tint.z*7.0);
        result.root_distance=d;
        return result;
    }
    var q=r*(t.p.xz*habit)*select(t.root.w*v.w,1.0,herb);
    var foot=q;
    if short_grass {
        let half=patch_half;
        if rush {
            // Both folded fans and the near blades share a single foot.
            // Rotate around it without rotating the terrain slope planes.
            let shift=fract(t.tint.xy+vec2f(v.z,fract(v.z*19.17)))-0.5;
            foot=r*shift*(2.0*half);
            let theta=6.2831853*fract(17.37*v.z)+t.tint.z*1.63;
            sc=vec2f(sin(theta),cos(theta));
            let size=(0.91+0.29*fract(v.z*11.37))*(1.0-0.18*t.tint.z);
            let tip=1.0-t.uv_kind.y;
            let site=t.root.xz+foot;
            let flutter=sin(dot(site,vec2f(-2.2,3.8))+weather.x*5.7);
            let motion=weather.y*tip*height*(0.14+0.18*meadow_gust(site)+0.061*flutter);
            q=foot+mat2x2f(sc.y,sc.x,-sc.x,sc.y)*t.p.xz*size+motion*vec2f(1,0.37);
            height=height*size-motion*motion;
        }else if panicle {
            let shift=fract(t.tint.xy+vec2f(v.z,fract(v.z*19.17)))-0.5;
            foot=r*shift*(2.0*half);
            let t1=1.0-t.uv_kind.y;
            let site=t.root.xz+foot;
            let phase=dot(site,vec2f(-2.2,3.8))+weather.x*5.7;
            let wave=meadow_gust(site);
            let flutter=sin(phase);
            let tip=t1*max(0.0,height);
            let wind=weather.y*tip*(0.14+0.19*wave+0.061*flutter);
            let drift=fract(t.tint.z+v.z*3.1)-0.5;
            q=foot+q+tip*vec2f(drift,fract(drift*29.31)-0.5)*0.46+
                wind*vec2f(1.0,0.37+0.23*flutter);
            height=height*(0.98+drift*0.42)-wind*wind;
        }else if tussock {
            // Translate the entire fold into the patch. Clamping each
            // foot to the grid used to straighten or collapse a wing.
            let width=select(1.76,1.0,small_patch);
            let axis=r*t.tint.xy*width;
            let side=vec2f(-axis.y,axis.x)*0.58;
            let lo=min(vec2f(0),side-abs(axis));
            let hi=max(vec2f(0),side+abs(axis));
            let random=fract(t.tint.xy*vec2f(13.37,9.41)+vec2f(v.z,19.17*v.z));
            // Balance the four corners without aligning the folds themselves.
            let lane=t.uv_kind.y-select(0.5,0.,t.p.y>0.);
            let block=vec2f(t.uv_kind.z-24.,select(0.,1.,lane>0.25));
            let corner=abs(block-floor(fract(v.z*vec2f(3.21,6.73))*2.));
            let jitter=select(random,0.27*random+0.73*corner,t.tint.z>=1. && !small_patch);
            foot=q*width+mix(vec2f(-half)-lo,vec2f(half)-hi,jitter);
            height*=select(1.28,1.0,small_patch);
            // Keep each root on its original terrain plane. Vary gust
            // phase and head height across the two sides of the fold.
            q=foot;
            let pos=t.root.xz+foot;
            let flutter=sin(dot(pos,vec2f(2.31,-1.2))+weather.x*4.2);
            let gust=meadow_gust(pos);
            let tip=max(0.0,height);
            let push=weather.y*tip*(0.136+0.14*gust+0.063*flutter);
            q+=vec2f(push,0.38*push)+r*t.normal.xz*(tip*(fract(t.tint.z)-0.5)*0.87);
            height-=push*push;
            height+=tip*(0.18*flutter*weather.y+0.14*(t.uv_kind.x-0.5));
        }else{
            let shift=fract(t.tint.xy+vec2f(v.z,fract(v.z*19.17)))-0.5;
            let center=r*shift*(2.0*half);
            foot=clamp(center+q,vec2f(-half),vec2f(half));
            q+=center;
        }
    }
    if herb && t.uv_kind.z<0.0 {
        // The root rides in UV.x and tint.y. Every vertex of a blade
        // receives the same wrap offset and shoreline height.
        let root=vec2f(t.uv_kind.x,t.tint.y);
        let shifted=fract(root*0.5+vec2f(v.z,fract(v.z*19.17))+0.5)*2.0-1.0;
        foot=r*shifted*patch_half;
        q+=foot-r*root;
        if shore_patch {
            let theta=6.2831853*fract(17.37*v.z);
            sc=vec2f(sin(theta),cos(theta));
            q=foot+mat2x2f(sc.y,sc.x,-sc.x,sc.y)*(t.p.xz-root);
        }
    }
    if !woody && t.uv_kind.z==10.0 {
        // Rotate the flower grouping about a seeded offset on each patch.
        let angle=6.2831853*fract(19.31*v.z);
        sc=vec2f(sin(angle),cos(angle));
        foot=(fract(vec2f(11.13,7.76)*v.z)-0.5)*0.82;
        q=foot+mat2x2f(sc.y,sc.x,-sc.x,sc.y)*t.p.xz;
    }
    let nn=mat2x2f(sc.y,sc.x,-sc.x,sc.y)*t.normal.xz;
    let leaf=t.uv_kind.z>=0.0;
    let wind=weather.y*select(1.0,0.31,thicket)*clamp(t.p.y,0.0,1.0)*max(t.p.y,0.0)*select(0.0,1.0,t.uv_kind.z > -1.5);
    let phase=dot(t.root.xz+select(vec2f(0),foot,herb && t.uv_kind.z<0.0),vec2f(0.23,0.11))+weather.x*1.6;
    var bend=wind*(0.14*sin(phase)+0.045*sin(3.2*phase+v.z*19.0)+select(0.0,0.015*sin(t.p.x*28.0+weather.x*5.0),leaf && t.uv_kind.z<11.0));
    if herb && t.uv_kind.z<0.0 {
        // Wind travels across patch boundaries. A local gust bends the
        // flexible tips along the wind and slightly sideways. Keep the
        // root fixed and shorten the vertical projection under load.
        let pos=t.root.xz+foot;
        let wave=meadow_gust(pos);
        let flutter=sin(dot(pos,vec2f(-2.2,3.8))+weather.x*5.7);
        let tip=1.0-t.uv_kind.y;
        let push=weather.y*tip*max(height,0.0)*(0.12+0.14*wave+0.048*flutter);
        q+=push*vec2f(1.0,0.37+0.23*flutter);
        height-=push*push;
        bend=0.0;
    }
    if tussock || panicle || rush || tree {bend=0.0;}
    if sedge && t.uv_kind.z!= -0.75 {
        // Older leaves splay towards the water. Displace every vertex
        // on a cross-section together and leave the buried base fixed.
        let age=fract(t.tint.z+v.z*3.47);
        let along=1.0-t.uv_kind.y;
        let flex=along*along;
        let turn=flex*(age-0.5)*0.66;
        let swing=weather.y*flex*(0.026+age*0.048)*sin(phase*3.7+age*19.);
        q+=turn*vec2f(-q.y,q.x)+vec2f(0.35,1.0)*swing;
        height+=flex*(0.14*(age-0.5)-abs(swing)*0.37);
    }
    if !herbs_only && is_spray(t.uv_kind.z) {
        // The side stems start 37.5% up the leader. The displacement at
        // the fork is shared, with a shorter lever arm for the side tips.
        let spur=t.uv_kind.z==27.0;
        let t1=1.0-t.uv_kind.y;
        let flex=select(t1,0.375+0.52*t1,spur);
        let flutter=sin(weather.x*4.8+phase+fract(t.tint.z)*17.0);
        bend+=weather.y*0.024*flex*flutter;
    }
    var slope=select(0.0,dot(foot,v.xy)+max(0.0,foot.x+foot.y)*v.w,herb);
    if !herbs_only && t.uv_kind.z== -1.1875 {
        // The base remains planted at the exact collision height. Only
        // the exposed run follows the slope away from that anchor.
        let rise=bounce_ground(t.root.xz+q).x-bounce_ground(t.root.xz).x;
        slope=rise*smoothstep(0.0,0.032,t.tint.z);
    }
    // Fade by planted root rather than removing an entire 32 m cell.
    // Shadows retain the main camera's position and the mirror shares XZ.
    let root_delta=camera.camera_pos.xyz-t.root.xyz;
    let root_distance=length(vec3f(root_delta.x,select(0.0,root_delta.y,herb || sedge),root_delta.z));
    var growth=1.0;
    let fine_end=select(GRASS_ENDS.x,GRASS_ENDS.y,shadow || auxiliary);
    let medium_end=select(GRASS_ENDS.z,GRASS_ENDS.w,shadow || auxiliary);
    if sedge {
        let fine=t.uv_kind.z== -0.875;
        // Two potential flowering stalks per clump. Keep the same choice
        // in shadow and mirror views, independent of the leaf fade.
        let flowering=t.uv_kind.z!= -0.75 || fract(v.z+0.46*t.tint.y)>0.42;
        let outer=select(select(56.0,31.0,shadow),fine_end,fine);
        growth=select(0.0,1.0-smoothstep(0.69*outer,outer,root_distance+v.z*1.6),flowering);
    }else if !woody && t.uv_kind.z== -0.4375 {
        // Keep the folded leaves connected to their roots through the fade.
        let end=10.4+3.4*v.z;
        let size=fract(dot(vec2f(t.uv_kind.x,t.tint.y),vec2f(7.7,23.17))+v.z*4.53);
        growth=(0.44+0.56*size)*smoothstep(0.12,0.35,size)*(1.0-smoothstep(end-3.5,end,root_distance));
        q=mix(foot,q,growth);
    }else if !woody && t.uv_kind.z==-0.25 {
        let age=fract(t.tint.z);
        let end=select(11.0+3.5*age,8.0+2.5*age,t.tint.z>=1.0);
        growth=1.0-smoothstep(end-3.2,end,root_distance);
        q=mix(foot,q,growth);
    }else if rush {
        let outer=min(weather.z,select(56.0,medium_end,shadow || t.tint.z>0.5));
        growth=1.0-smoothstep(0.69*outer,outer,root_distance+v.z*2.7);
        q=mix(foot,q,growth);
    }else if panicle {
        let tall=t.tint.z>=1.0 && !shadow;
        let outer=min(weather.z,select(medium_end,56.0,tall));
        let end=outer-3.8*fract(t.tint.z+v.z);
        growth=1.0-smoothstep(0.69*end,end,root_distance);
        q=mix(foot,q,growth);
    }else if tussock {
        let start=5.0+2.7*fract(t.tint.z);
        let extended=t.tint.z>=1.0 && !small_patch && !shadow;
        let outer=min(weather.z,select(select(56.0,31.0,shadow),weather.meadow_end,extended));
        let fade_in=smoothstep(start,start+6.0,root_distance);
        let height_limit=abs(root_delta.y)*(outer/56.0);
        let reach=max(root_distance,height_limit);
        growth=fade_in*(1.0-smoothstep(outer*0.68,outer,reach+v.z*2.7));
        q=mix(foot,q,growth);
    }else if short_grass {
        let tall=t.tint.z>=1.0;
        let outer=select(fine_end,medium_end,tall);
        let fade=outer*select(0.62,0.55,tall);
        growth=1.0-smoothstep(fade,outer,root_distance+fract(t.tint.z)*2.8);
    }else if herb {
        let meadow=t.uv_kind.z== -0.125 && !shadow;
        let outer=min(weather.z,select(medium_end,56.0,meadow));
        growth=1.0-smoothstep(outer*0.68,outer,root_distance+v.z*3.0);
        if t.uv_kind.z<0.0 && !shadow {
            let scale=mix(0.53,1.05,weather.highland)+mix(0.47,-0.05,weather.highland)*smoothstep(5.5,12.0,root_distance);
            height*=scale;
            q=mix(foot,q,scale);
        }
        if t.uv_kind.z==14.0 {
            growth*=1.0-smoothstep(8.0,17.0,root_distance);
        }
        if !woody && t.uv_kind.z==10.0 {
            growth*=1.0-smoothstep(0.11,0.46,v.z);
            q=mix(foot,q,growth);
        }
    }else if !herb && t.root.w<=2.6 && t.uv_kind.z> -1.5 {
        let outer=min(weather.z,select(select(SHRUB_END,THICKET_END,thicket),32.,compact));
        growth=1.0-smoothstep(outer*0.78,outer,root_distance+v.z*4.0);
    }
    // The compact shadow and reflection views drop the inner set
    // at 12 m. Collapse only those plants, never the outer folded fans.
    if compact && herb && (t.uv_kind.z==17. || t.uv_kind.z==10. || t.uv_kind.z==14. ||
        (panicle && t.tint.z<1.) || (rush && t.tint.z>0.5)) {
        growth*=1.-smoothstep(8.5,12.,length(root_delta.xz));
    }
    if riverside && herb {
        let shore=t.root.y+select(0.0,slope,t.uv_kind.z<0.0 || short_grass)-FOREST_RIVER_LEVEL;
        let edge=select(v.z,fract(t.tint.z),t.uv_kind.z<0.0);
        let wet_foot=shore_patch && (rush || t.uv_kind.z== -0.25);
        let full=select(0.19+edge*0.34,0.085+0.22*fract(v.z*5.48),wet_foot);
        growth*=smoothstep(0.015,full,shore);
        if wet_foot {q=mix(foot,q,sqrt(growth));}
    }
    let scale=select(growth,1.0,herb);
    var p=t.root.xyz+vec3f(q.x*scale+(bend+lean.x)*growth,
        slope+height*t.root.w*growth-0.085*(1.0-growth),
        q.y*scale+(0.38*bend+lean.y)*growth);
    if tree && t.p.y>0. {
        let push=tree_sway(t.root.xz,v.z,t.root.w);
        p=t.root.xyz+bend_arm(p-t.root.xyz,push*bend_profile(t.p.y));
        if !woody && t.uv_kind.z>=0. {
            // Side branches have a longer lever than leaves at the stem.
            let reach=smoothstep(0.03,0.34,length(t.p.xz));
            let waves=leaf_waves(t.p*t.root.w,abs(t.tint.x)*23.+v.z*41.);
            let edge=min(1.,2.*abs(t.uv_kind.x-0.5))*(1.-0.6*t.uv_kind.y);
            let size=weather.y*t.root.w;
            p+=vec3f(nn.x,0.,nn.y)*(waves.x*edge*0.0042*size);
            p.y-=waves.y*reach*0.0065*size;
        }
    }
    var out:TreeOutput;
    out.clip=camera.view_proj*vec4f(p,1);
    if shadow {out.clip=camera.light_view_proj*vec4f(p,1);}
    if growth<=0.0 && (!short_grass || !riverside) {out.clip=vec4f(0,0,-1,1);}
    out.p=p;
    out.n=vec3f(nn.x,t.normal.y,nn.y);
    out.uv=t.uv_kind.xy;
    out.kind=t.uv_kind.z;
    out.tint=t.tint;
    if tree && t.tint.y>=3.0 {
        out.tint.y-=select(3.,5.,t.tint.y>4.5);
    }
    if t.tint.y<= -1.0 {
        out.tint.y=select(t.tint.x,1.0-t.uv_kind.y,is_spray(t.uv_kind.z));
    }
    if !herbs_only && is_spray(t.uv_kind.z) {
        // Per-plane constants only. The sun and view must select the same
        // physical shoot, including the reflection about its central stalk.
        // Carry the parent bough's sky access through the close-up swap.
        // Shrubs already include their own attenuation in the pigment.
        out.tint.y=select(0.56,floor(t.tint.z)/63.,tree);
        out.tint.z=fract(t.tint.z);
        let pick=fract(v.z*17.67+out.tint.z*8.355+t.tint.x*5.973+floor(t.uv_kind.z)*0.41);
        let choice=floor(3.0*pick);
        let side=select(21.0,26.0+choice,choice>0.0);
        out.kind=select(18.0+choice,side,t.uv_kind.z==27.0);
        if fract(3.0*pick)>0.5 {out.uv.x=1.0-out.uv.x;}
    }
    if !herbs_only && t.uv_kind.z==11.0 {
        // Three scanned leaves. Register each petiole at the centre of
        // the fold. Use local coordinates for its veins and light gradient.
        let pick=fract(v.z*7.63+t.tint.x*12.23);
        // Start where the stalk widens, so its root survives minification.
        var scan=vec4f(595.,579.,358.,13.);
        var width=143.;
        if pick>0.33333 {scan=vec4f(366.,345.,772.,415.);width=142.;}
        if pick>0.66667 {scan=vec4f(840.,848.,712.,400.);width=120.;}
        let along=t.uv_kind.y;
        let across=t.uv_kind.x;
        let span=width;
        out.uv=(mix(scan.xz,scan.yw,along)+vec2f(span*across,0.))/1024.;
        out.tint=vec3f(t.tint.x,across,along);
    }
    if !shadow && !herbs_only && (t.uv_kind.z==0.0 || t.uv_kind.z==7.0) {
        // Evaluate the six precomputed access lobes in the local, untwisted
        // frame. Correct for each plant's width relative to its height.
        let packed=u32(t.tint.z);
        let plus=vec3f((vec3u(packed)>>vec3u(0,4,8))&vec3u(15))/15.0;
        let minus=vec3f((vec3u(packed)>>vec3u(12,16,20))&vec3u(15))/15.0;
        let horizontal=transpose(r)*(-camera.sun_dir.xz);
        let local_ray=vec3f(horizontal.x,-camera.sun_dir.y*v.w,horizontal.y);
        let weights=local_ray*local_ray/max(dot(local_ray,local_ray),0.00001);
        out.tint.y=0.52*plus.y+0.12*(plus.x+plus.z+minus.x+minus.z);
        out.tint.z=dot(weights,select(minus,plus,local_ray>=vec3f(0)));
    }
    if short_grass {
        out.tint=vec3f(select(0.0,1.0,t.p.y>0.0),growth,fract(t.tint.z));
        if panicle {out.tint.x=1.0-t.uv_kind.y;}
        if rush {
            let tile=floor(4.0*fract(v.z*7.31+0.61*t.tint.z));
            let row=floor(tile*0.5);
            out.uv=(vec2f(tile-row*2.0,row)+mix(vec2f(0.014),vec2f(0.986),out.uv))*0.5;
            out.tint.z=fract(v.z*3.59+0.4*t.tint.z);
        }
    }
    if t.uv_kind.z== -0.25 {
        out.uv.x=select(sign(t.tint.x),0.0,t.uv_kind.y==0.0);
        out.tint.x=abs(t.tint.x);
        out.tint.z=fract(t.tint.z);
    }
    if !woody && t.uv_kind.z== -0.4375 {
        // The large serrated leaf on the shrub scan. Bend the centre
        // line with the photographed petiole, keeping the root on its stem.
        let along=1.0-t.uv_kind.y;
        let mid=610.0-31.0*smoothstep(0.0,0.42,along);
        out.uv=vec2f(mid+134.0*t.tint.x,406.0-398.0*along)/1024.0;
        out.tint.x=along;
    }
    out.lod_fade=0.0;
    if !herbs_only && t.root.w>2.6 {
        // Positive fades remove the outgoing tier, negative fades reveal
        // the incoming one. Both use the same threshold at a given pixel.
        let near_fade=smoothstep(TREE_FADE.x,TREE_FADE.y,root_distance);
        let far_fade=smoothstep(weather.stand.x,weather.stand.y,root_distance);
        if t.tint.x<0.0 {
            out.tint.x=-t.tint.x;
            // Each large bough spans several nearby shoots. Smaller blades
            // in the second pair keep leaves at a comparable world scale.
            if t.uv_kind.z==0.0 || t.uv_kind.z==7.0 {
                out.kind=select(22.0,23.0,t.uv_kind.z==7.0);
            }
            out.lod_fade=near_fade-1.0+far_fade;
        }else{
            out.lod_fade=near_fade;
        }
    }
    if t.uv_kind.z== -1.3125 || t.uv_kind.z== -1.125 {
        out.tint.x=family;
    }
    out.seed=v.z;
    out.root_distance=root_distance;
    return out;
}
fn lit_vertex(t:TreeInput,woody:bool,mirror:bool)->TreeOutput{
    var out=forest_vertex(t,false,woody,false,mirror);
    out.irradiance=woodland_irradiance(out.p);
    return out;
}
@vertex fn mirror_tree_vs(t:TreeInput)->TreeOutput{return lit_vertex(t,true,true);}
@vertex fn forest_mirror_vs(t:TreeInput)->TreeOutput{return lit_vertex(t,false,true);}
@vertex fn forest_vs(t:TreeInput)->TreeOutput{return main_vertex(t,false);}
@vertex fn near_tree_vs(t:TreeInput)->TreeOutput{return main_vertex(t,true);}
fn shoot_fade(t:TreeInput,intervals:vec4f)->f32{
    // Keep the entire fork together. The ordinary trunk also remains
    // available to the reflection and coarser shadow passes, which do
    // not submit the close mesh or run this function.
    let close_bole=t.uv_kind.z== -1.03125;
    if close_bole || t.uv_kind.z== -1.015625 {
        let d=distance(camera.camera_pos.xz,t.root.xz);
        let fade=smoothstep(intervals.x,intervals.y,d);
        if select(fade==0.,fade==1.,close_bole) {return 2.;}
        return select(fade-1.,fade,close_bole);
    }
    // Cull the losing representation before evaluating wind and branch
    // deformation. A distant cluster must keep its normal tree LOD fade.
    var overlap=0.0;
    if t.tint.y<= -1.0 {
        let interval=select(intervals.zw,intervals.xy,t.root.w>2.6);
        // Half-integer shrub leaders resolve to the same texture as their
        // close folded counterparts, but are the outgoing coarse geometry.
        let cluster=t.uv_kind.z==0.0 || t.uv_kind.z==7.0 || t.uv_kind.z==18.5 || t.uv_kind.z==19.5;
        let d=distance(camera.camera_pos.xz,t.root.xz);
        if d<interval.y || !cluster {
            let rank=fract(-1.0-t.tint.y+fract(t.variation.z));
            let start=mix(interval.x,interval.y,0.8*rank);
            let fade=smoothstep(start,start+0.2*(interval.y-interval.x),d);
            // Some tree instances have shed the limb flush. Use a
            // single decision for its entire collar and fractured end.
            let healed=t.uv_kind.z== -1.3125 && fract(rank*2.37+3.1*fract(t.variation.z))<0.37;
            if healed || (cluster && fade==0.0) || (!cluster && fade==1.0) {
                return 2.0;
            }
            overlap=select(fade,fade-1.0,cluster);
        }
    }
    return overlap;
}
fn hidden_shoot()->TreeOutput {
    var hidden:TreeOutput;
    hidden.clip=vec4f(0,0,-1,1);
    return hidden;
}
fn main_vertex(t:TreeInput,woody:bool)->TreeOutput{
    let overlap=shoot_fade(t,SHOOT_FADE);
    if overlap>1.0 {return hidden_shoot();}
    var out=lit_vertex(t,woody,false);
    if overlap!=0.0 {out.lod_fade=overlap;}
    return out;
}
// Keep only the values the shadow fragment actually consumes. Resolve the
// family-specific card index once per vertex for the flat material ID.
struct ShadowOutput {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) @interpolate(flat) material:i32,
    @location(2) @interpolate(flat) lod_fade:f32,
}
// Both sides of a transition use the same toroidal rank offset. Keep
// the offset fixed under wind, camera motion and UV changes. The rank
// centers are exactly representable and never hit zero or one.
fn plant_phase(seed:f32)->u32 {
    return u32(fract(seed)*16384.);
}
fn lod_reject(pixel:vec2f,phase:u32,fade:f32)->bool {
    let xy=(vec2u(pixel)+vec2u(phase,phase>>7u))&vec2u(127u);
    let rank=textureLoad(coverage_ranks,vec2i(xy),0).r;
    // With temporal antialiasing every frame takes other pixels, which blends the two levels.
    let threshold=fract((f32(rank)+0.5)/16384.+camera.bounce_color[1].w);
    return (fade > 0. && threshold < fade) || (fade < 0. && threshold >= 1. + fade);
}
// The low byte selects the texture, bit 8 the distant silhouette cutoff.
// Upper bits store the plant phase only for overlapping shadow casters.
const SHADOW_OPAQUE:i32=255;
const SHADOW_SILHOUETTE:i32=256;
fn shadow_vertex(t:TreeInput,fade:f32)->ShadowOutput {
    let v=forest_vertex(t,true,false,false,true);
    let flag=select(0,SHADOW_SILHOUETTE,is_stand(v.kind));
    var material=select(card_layer(v)+flag,SHADOW_OPAQUE,v.kind<0.0);
    if fade!=0.0 {material|=i32(plant_phase(v.seed)<<9u);}
    return ShadowOutput(v.clip,v.uv,material,fade);
}
@vertex fn solid_shadow_vs(@location(0) position:vec3f)->@builtin(position) vec4f{
    return camera.light_view_proj*vec4f(position,1);
}
@vertex fn forest_shadow_vs(t:TreeInput)->ShadowOutput{return shadow_vertex(t,0.0);}
@vertex fn forest_leaf_shadow_vs(t:TreeInput)->ShadowOutput{
    let overlap=shoot_fade(t,SHADE_FADE);
    if overlap>1.0 {return ShadowOutput(vec4f(0,0,-1,1),vec2f(0),SHADOW_OPAQUE,0.0);}
    return shadow_vertex(t,overlap);
}
fn is_spray(kind:f32)->bool {
    return (kind>=18.0 && kind<=21.0) || kind==27.0 || kind==28.0;
}
fn is_bough(kind:f32)->bool {
    return kind==0.0 || kind==7.0 || kind==22.0 || kind==23.0;
}
fn card_layer(t:TreeOutput)->i32 {
    if is_stand(t.kind) {return stand_layer(t.kind);}
    return i32(t.kind);
}
// Determinant / squared Frobenius norm is independent of screen roll.
// A nearly edge-on branch must thin out even along a screen diagonal.
fn leaf_aspect(dx:vec2f,dy:vec2f)->f32{
    return abs(dx.x*dy.y-dx.y*dy.x)/max(dot(dx,dx)+dot(dy,dy),1e-10);
}
// Preserve gaps in a large bough at grazing angles. The smallest
// clusters need a lower threshold to keep their coverage at a distance.
fn sample_bough(t:TreeOutput,dx:vec2f,dy:vec2f)->vec4f{
    let major=max(dot(dx,dx),dot(dy,dy));
    let aspect=leaf_aspect(dx,dy);
    let bias=clamp(sqrt(2.0*aspect),0.24,0.84)*select(0.58,0.37,t.kind>=22.0);
    let tex=textureSampleGrad(cards,card_sampler,t.uv,i32(t.kind),dx*bias,dy*bias);
    let fine=1.0-smoothstep(0.04,0.19,sqrt(major));
    if tex.a<0.39+0.15*fine+0.78*(1.0-smoothstep(0.11,0.28,aspect)) {discard;}
    return tex;
}
fn sample_bramble(t:TreeOutput,dx:vec2f,dy:vec2f)->vec4f {
    if is_leaflet(t.kind) {
        let bias=clamp(sqrt(2.*leaf_aspect(dx,dy)),0.29,0.93);
        let leaf=textureSampleGrad(cards,card_sampler,t.uv,i32(t.kind),dx*bias,dy*bias);
        if leaf.a<0.44 {discard;}
        return vec4f(leaf.rgb/leaf.a,leaf.a);
    }
    return vec4f(1);
}
fn forest_sample(t:TreeOutput,dx:vec2f,dy:vec2f,woody:bool,herbs_only:bool)->vec4f{
    if !herbs_only && !woody && is_leaflet(t.kind) {return sample_bramble(t,dx,dy);}
    if !herbs_only && is_spray(t.kind) {
        let aspect=leaf_aspect(dx,dy);
        let bias=clamp(sqrt(2.0*aspect),0.23,0.72);
        let leaf=textureSampleGrad(cards,card_sampler,t.uv,i32(t.kind),dx*bias,dy*bias);
        if leaf.a<0.33+0.75*(1.0-smoothstep(0.049,0.145,aspect)) {discard;}
        return vec4f(leaf.rgb/leaf.a,leaf.a);
    }
    if !woody && (t.kind==29.0 || t.kind==30.0 || t.kind==35.0) {
        let major=max(dot(dx,dx),dot(dy,dy));
        let aspect=abs(dx.x*dy.y-dx.y*dy.x)/max(major,1e-10);
        let bias=clamp(sqrt(aspect),0.17,0.58);
        let culm=textureSampleGrad(cards,card_sampler,t.uv,i32(t.kind),dx*bias,dy*bias);
        let threshold=0.35+0.49*(1.0-t.tint.y)+0.62*(1.0-smoothstep(0.01,0.09,aspect));
        if culm.a<threshold {discard;}
        return culm;
    }
    if !woody && (t.kind==24.0 || t.kind==25.0) {
        let major=max(dot(dx,dx),dot(dy,dy));
        let area=abs(dx.x*dy.y-dx.y*dy.x);
        let aspect=area/max(major,1e-10);
        let bias=clamp(sqrt(aspect),0.14,0.45);
        let tuft=textureSampleGrad(cards,card_sampler,t.uv,i32(t.kind),dx*bias,dy*bias);
        let edge=1.0-smoothstep(0.007,0.065,aspect);
        let margin=smoothstep(0.26,0.46,abs(t.uv.x-0.5));
        if tuft.a<0.38+0.63*(1.0-t.tint.y)+0.16*margin+0.64*edge {discard;}
        // Thin out the buried portion. A hard cut along the foot of the
        // strip makes every fold look like a vertical step in the turf.
        if t.tint.x<0.37 {
            let fade=0.76*(1.-smoothstep(0.055,0.37,t.tint.x));
            if lod_reject(t.clip.xy,plant_phase(t.seed+t.tint.z),fade) {discard;}
        }
        return vec4f(tuft.rgb/tuft.a,tuft.a);
    }
    if !woody && (t.kind==17.0) {
        let major=max(dot(dx,dx),dot(dy,dy));
        let area=abs(dx.x*dy.y-dx.y*dy.x);
        let bias=clamp(sqrt(area/max(major,1e-10)),0.22,0.68);
        let tuft=textureSampleGrad(cards,card_sampler,t.uv,17,dx*bias,dy*bias);
        if tuft.a<0.42+0.59*(1.0-t.tint.y) {discard;}
        return tuft;
    }
    if !woody && (t.kind== -0.4375 || t.kind==11.5) {
        let leaf=textureSampleGrad(cards,card_sampler,t.uv,11,dx,dy);
        if leaf.a<0.41 {discard;}
        return leaf;
    }
    if t.kind<0.0{return vec4f(1);}
    // A grazing branch projects to a narrow strip. Bound the long gradient
    // to keep gaps between leaves when viewed from the side.
    if !herbs_only && is_bough(t.kind) {return sample_bough(t,dx,dy);}
    let major=max(dot(dx,dx),dot(dy,dy));
    let minor=abs(dx.x*dy.y-dx.y*dy.x);
    let filter_scale=clamp(sqrt(2.0*minor/max(major,1e-10)),0.24,0.84);
    let layer=select(card_layer(t),i32(t.kind),herbs_only);
    let color=textureSampleGrad(cards,card_sampler,t.uv,layer,dx*filter_scale,dy*filter_scale);
    let leaf_edge=smoothstep(0.31,0.5,abs(t.uv.x-0.5));
    var threshold=0.36 + 0.20*leaf_edge + 0.2*(1.0-filter_scale);
    if !woody && layer==3 {
        threshold=0.35+0.16*(1.0-filter_scale);
    }
    if !woody && (layer==14) {
        threshold=0.32+0.31*leaf_edge+0.15*(1.0-filter_scale)+0.4*smoothstep(0.69,0.86,t.uv.y);
    }
    if color.a<threshold {discard;}
    return color;
}
// Only coverage matters in the depth atlas. Flat material IDs let the
// vertex stage eliminate all colour, lighting and distance interpolants.
@fragment fn forest_shadow(t:ShadowOutput){shadow_coverage(t,false);}
@fragment fn forest_leaf_shadow(t:ShadowOutput){shadow_coverage(t,true);}
fn shadow_coverage(t:ShadowOutput,detailed:bool){
    let dx=dpdx(t.uv);
    let dy=dpdy(t.uv);
    if detailed && t.lod_fade!=0.0 {
        // Light-space texels keep the mask independent of screen motion.
        if lod_reject(t.clip.xy,u32(t.material)>>9u,t.lod_fade) {discard;}
    }
    let layer=t.material & (SHADOW_SILHOUETTE-1);
    if layer==SHADOW_OPAQUE {return;}
    let coverage=textureSampleGrad(cards,coverage_sampler,t.uv,layer,dx*0.52,dy*0.52).a;
    let cut=select(0.47,0.36,detailed && (is_spray(f32(layer))||layer==11));
    let threshold=select(cut,0.39,(t.material & SHADOW_SILHOUETTE)!=0);
    if coverage<threshold {discard;}
}
fn forest_hash(p:vec2f)->f32{
    var a=fract(vec3f(p.xyx)*0.1031);
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
fn forest_noise(p:vec2f)->f32{
    let f=fract(p);
    let i=floor(p);
    let u=f*f*(3.0-2.0*f);
    return mix(mix(forest_hash(i),forest_hash(i+vec2f(1,0)),u.x),mix(forest_hash(i+vec2f(0,1)),forest_hash(i+1.0),u.x),u.y);
}
@group(0) @binding(8) var crown_columns:texture_2d<f32>;
@group(0) @binding(16) var root_shade:texture_2d<f32>;
@group(0) @binding(17) var bank_shade:texture_2d_array<f32>;

// Leaf pigment of one tree. Neighbours share a cooler or warmer tone, and single trees are
// lighter or darker. All detail levels use this, so the handoff keeps the color.
fn crown_tint(seed:f32,site:vec2f)->vec3f {
    let own=mix(vec3f(0.55,0.64,0.69),vec3f(1.14,0.98,0.57),seed);
    let warmth=0.58*smoothstep(0.25,0.75,forest_noise(site*0.019+31.))+0.42*fract(seed*13.7);
    return own*mix(vec3f(0.74,0.90,1.02),vec3f(1.30,1.12,0.72),warmth)*(0.80+0.40*fract(seed*29.3));
}
fn crown_depth(p:vec3f)->f32 {
    let uv=p.xz/f32(textureDimensions(crown_columns).x)+0.5;
    let col=textureSampleLevel(crown_columns,coverage_sampler,uv,0.0);
    let crown=col.rgb/max(col.a,0.001);
    let below=crown.r*320.0-96.0-p.y;
    let inside=smoothstep(-1.3,1.35,min(below,crown.g*16.0-below));
    return select(inside*(0.66*col.a+0.97*col.b),0.0,any(abs(uv-0.5)>vec2f(0.5)));
}

// Sample a short column of potential blockers toward the current sun.
// Independent taps let the GPU overlap the filtered texture reads.
fn distant_visibility(p:vec3f,sun:vec3f,vis:f32)->f32 {
    if csm.eye_count.w<1.0 {return vis;}
    let z=dot(p-csm.eye_count.xyz,csm.forward_near.xyz);
    let far=csm.splits[u32(csm.eye_count.w)-1u];
    let radius=distance(p.xz,csm.eye_count.xz);
    if z<far*0.81 {return vis;}
    var fade=smoothstep(far*0.81,far,z);
    if weather.stand.w==0. {
        if radius>=weather.z {return vis;}
        fade*=1.0-smoothstep(weather.z-16.0,weather.z,radius);
    }
    let depth=crown_depth(p+sun*2.2)+crown_depth(p+sun*5.7)+
              crown_depth(p+sun*9.5)+crown_depth(p+sun*13.8)+
              crown_depth(p+sun*18.9)+crown_depth(p+sun*25.2);
    return mix(vis,0.065+0.935*exp(-depth),fade);
}

// A tangent frame from unwrapped derivatives handles sloping terrain,
// tapered bark and the seam on a trunk. OpenGL green points toward -V.
fn surface_normal(n:vec3f, xy:vec2f, px:vec3f, py:vec3f, dx:vec2f, dy:vec2f)->vec3f {
    let det=dx.x*dy.y-dx.y*dy.x;
    let tu=px*dy.y-py*dx.y;
    let tv=px*dy.x-py*dx.x;
    if abs(det)<1e-12 || min(dot(tu,tu),dot(tv,tv))<1e-18 {return n;}
    let tilt=(normalize(tu)*xy.x+normalize(tv)*xy.y)*sign(det);
    return normalize(n+tilt-n*dot(n,tilt));
}
// Solid, seam-free grain on rounded stones. Interpolate the value and
// its analytical gradient together, including on near-vertical faces.
fn mineral(p:vec3f)->vec4f {
    let b=floor(p);
    let x=b.xy+b.z*vec2f(31,17);
    let f=fract(p);
    let d=6.0*f*(1.0-f);
    let s=f*f*(3.0-2.0*f);
    let a=vec4f(forest_hash(x),forest_hash(x+vec2f(0,1)),forest_hash(x+vec2f(31,17)),forest_hash(x+vec2f(31,18)));
    let c=vec4f(forest_hash(x+vec2f(1,0)),forest_hash(x+vec2f(1,1)),forest_hash(x+vec2f(32,17)),forest_hash(x+vec2f(32,18)));
    let row=mix(a,c,s.x);
    let layer=mix(row.xz,row.yw,s.y);
    let gx=mix((c-a).xy,(c-a).zw,s.z);
    let gy=row.yw-row.xz;
    return vec4f(d*vec3f(mix(gx.x,gx.y,s.y),mix(gy.x,gy.y,s.z),layer.y-layer.x),mix(layer.x,layer.y,s.z));
}
// Rounded and chipped gravel embedded in the river bed. Limit each radius to
// its cell neighbourhood and fade the normal before it becomes subpixel.
fn gravel(p:vec2f)->vec4f {
    let q=mat2x2f(0.8,0.6,-0.6,0.8)*p;
    let base=floor(q);
    let frac=fract(q);
    var result=vec4f(0,0,0,-0.56);
    for(var i=-1;i<=1;i++) {
        for(var j=-1;j<=1;j++) {
            let cell=vec2f(f32(i),f32(j));
            let h=forest_hash(base+cell);
            let center=cell+0.16+0.68*fract(h*vec2f(25.71,51.17));
            let axis=normalize(vec2f(0.18+fract(h*91.23),2.0*fract(h*17.42)-1.0));
            let d=frac-center;
            let radius=0.115+0.40*h;
            let side=vec2f(-axis.y,axis.x);
            let xy=vec2f(dot(d,axis),dot(d,side))/radius;
            let a=xy.x*(1.0+0.81*fract(h*52.7));
            let b=xy.y*(1.0+0.28*a);
            let shape=fract(h*263.3);
            // Fade from smooth cobbles into faceted chips with an
            // asymmetric corner, without more neighbour lookups.
            let round=a*a+b*b;
            let cut=max(max(abs(a),abs(b)),0.96*a-0.7*b);
            let height=1.0-mix(round,cut*cut,shape*0.81);
            if height>result.w {
                let top=1.0-shape*smoothstep(0.35,0.84,height);
                result=vec4f((a*axis+b*side)*top,fract(h*73.61),height);
            }
        }
    }
    return result;
}
const ALL_MATERIALS=0u;
const WOOD=1u;
const GRASS=2u;
const BOUGH=3u;
const LAND=4u;
const PLANTS=5u;
const BRAMBLE=6u;
fn forest_dither(t:TreeOutput) {
    if t.lod_fade!=0.0 {
        if lod_reject(t.clip.xy,plant_phase(t.seed),t.lod_fade) {discard;}
    }
}
// A spherical cap anchored in leaf coordinates. XY is the projected
// radial vector, Z the filtered coverage. Cull before the high-frequency
// normal and refraction calculations when droplets fall below a pixel.
fn leaf_bead(uv:vec2f,seed:f32,rain:f32,dx:vec2f,dy:vec2f)->vec3f {
    let metric=vec2f(22.,24.);
    let footprint=max(length(dx*metric),length(dy*metric));
    if footprint>=0.32 {return vec3f(0);}
    let grid=uv*metric+vec2f(3.21,6.17)*seed;
    let key=floor(grid);
    let growth=forest_hash(key+vec2f(4.29,53.35));
    let water=smoothstep(0.,0.21,rain-growth*1.35);
    let size=forest_hash(key+76.44);
    let radius=(0.047+0.15*size*size)*water;
    if radius<=0.44*footprint || radius<0.015 {return vec3f(0);}
    let offset=vec2f(forest_hash(key),forest_hash(key-12.31))-0.5;
    let delta=fract(grid)-0.5-offset*0.60;
    let distance_to_center=length(delta);
    let aa=max(footprint*0.55,0.001);
    let coverage=(1.-smoothstep(radius-aa,radius+aa,distance_to_center))*
        (1.-smoothstep(0.44,1.44,footprint/radius))*water;
    return vec3f(delta/radius,coverage);
}
// Keep the first four emitter slots and additional tiled slots on the
// same two-sided response for thin leaves. Mirrored cameras advertise
// only the first four. Their lighting still obeys the spotlight cone.
fn forest_lamps(p:vec3f,normal:vec3f,v:vec3f,albedo:vec3f,rough:f32,leaf:f32)->vec3f {
    let n=select(normal,-normal,leaf>0. && dot(normal,v)<0.);
    let sheet=leaf*weather.lamp_transmission;
    var primary=vec3f(0);
    for(var i=0u;i<min(u32(camera.debug_flags.y),4u);i++){
        let pos=camera.point_light_pos[i];
        let delta=pos.xyz-p;
        let d2=dot(delta,delta);
        if d2>=pos.w*pos.w || (sheet<=0. && dot(delta,n)<=0.) {continue;}
        let dir=delta*inverseSqrt(max(d2,1e-10));
        let power=camera.point_light_color[i];
        // Leaves receive light from both sides, so only their cone matters here.
        let cone=forest_lamp_cone(i,-delta,select(n,dir,leaf>0.));
        if cone<=0. {continue;}
        primary+=punctual_surface(n,v,dir,albedo,0.,rough,sheet)*power.rgb*
            (power.w*cone*punctual_attenuation(d2,pos.w));
    }
    return primary+tiled_surface(p,n,v,albedo,0.,rough,sheet);
}
// Intersect the eye ray with three world-aligned rows of short grass.
// Project the pixel footprint onto each vertical row. At grazing angles a
// footprint on the ground itself would smear the blades into long streaks.
fn meadow_rows(p:vec3f,v:vec3f,n:vec3f,dx:vec3f,dy:vec3f,wind:vec2f)->vec3f {
    let dir=select(-1.,1.,v.z>=0.);
    let vz=dir*max(abs(v.z),0.18);
    let rate=max(0.0,dot(n,v))/max(0.45,n.y);
    let grad=vec2f(v.x,rate)/vz;
    let du=vec2f(dx.x,0.)-grad*dx.z;
    let dv=vec2f(dy.x,0.)-grad*dy.z;
    let pitch=0.135;
    let focus=p.z+v.z*0.093/max(0.086,rate);
    let row=floor(focus/pitch);
    var result=vec3f(0);
    for(var i=0;i<3;i++){
        let cell=row+f32(i)-1.0;
        let delta=(cell+0.5)*pitch-focus;
        let t=((cell+0.5)*pitch-p.z)/vz;
        let h=t*rate;
        let fade=(1.-smoothstep(0.5,1.5,abs(delta)/pitch))*smoothstep(0.,0.042,h);
        let seed=fract(cell*0.618034);
        let uv=vec2f(fract((p.x+v.x*t-wind.x*0.33)/0.82+seed),0.5-0.5*clamp(h/0.32,0.,0.95));
        let sample=textureSampleGrad(cards,card_sampler,uv+vec2f(0.,select(0.,0.5,seed>0.5)),
            24+i32(fract(cell*0.418)>0.5),du*0.72,dv*0.72);
        result+=vec3f(sample.g,sample.r-0.5*sample.a,sample.a)*fade;
    }
    return result;
}
fn forest_color(t:TreeOutput, reflected:bool, materials:u32, local:bool)->SsrSurface {
    let herbs_only=materials==GRASS || materials==BRAMBLE;
    let brambles=materials==ALL_MATERIALS || materials==BRAMBLE;
    let bough_only=materials==BOUGH;
    let woody=materials==WOOD || bough_only;
    let branches=materials==ALL_MATERIALS || materials==WOOD || materials==PLANTS;
    let ground=materials==ALL_MATERIALS || materials==LAND;
    let uv_x=dpdx(t.uv);
    let uv_y=dpdy(t.uv);
    if materials!=LAND && !herbs_only && !reflected {forest_dither(t);}
    if materials==ALL_MATERIALS && is_stand(t.kind) {return stand_color(t,reflected,local,uv_x,uv_y);}
    var tex:vec4f;
    if materials==LAND {
        tex=vec4f(1);
    }else if materials==BRAMBLE {
        tex=sample_bramble(t,uv_x,uv_y);
    }else if bough_only {
        tex=sample_bough(t,uv_x,uv_y);
    }else{
        tex=forest_sample(t,uv_x,uv_y,woody,herbs_only);
    }
    let p=t.p;
    let v=normalize(camera.camera_pos.xyz-p);
    let d=distance(camera.camera_pos.xyz,p);
    if materials!=LAND && t.kind>=0.0 && d<0.85 && tex.a<=(1.0-smoothstep(0.33,0.85,d))*1.28 {discard;}
    let sun=normalize(-camera.sun_dir.xyz);
    let kind=t.kind;
    let base_normal=normalize(t.n+vec3f(0,0.001,0));
    var n=base_normal;
    let vis=distant_visibility(p,sun,canopy_visibility(p,(branches || ground) && kind<= -1.0))*cloud_sunlight(p,sun);
    var albedo=tex.rgb*t.tint;
    var ao=1.0;
    var light=max(0.0,dot(n,sun))*vis;
    var thin_light=0.0;
    var sheet=0.0;
    let directional=bounce_grid.eye.w>0.5;
    var roughness=0.96;
    var film=0.0;
    var sward=0.0;
    let dp_x=dpdx(p);
    let dp_y=dpdy(p);
    // UV.x follows the circumference. Let the grain turn slowly up the
    // trunk so the same scar does not line up on successive repeats.
    let lower=kind== -1.1875 || kind== -1.3125;
    let bark_v=select(-p.y*0.68,-t.tint.z*19.0,lower);
    let close_bole=kind== -1.03125;
    let wrapped=vec2f(t.uv.x,select(bark_v,-t.uv.y*27.0,kind== -1.125));
    let bark_uv=select(wrapped,vec2f(t.uv.x,t.tint.z)*vec2f(5.4,-5.4),close_bole)+t.seed;
    let db_x=dpdx(bark_uv);
    let db_y=dpdy(bark_uv);
    if ground && (kind < -2.5) {
        let footprint=max(length(dp_x),length(dp_y));
        let rock=p-vec3f(0,FOREST_RIVER_LEVEL,0);
        let coarse=mineral(rock*12.7);
        let detail=mineral(rock*65.0+0.41);
        let detail_weight=1.0-smoothstep(0.007,0.026,footprint);
        let grain=coarse.w+0.49*(detail.w-0.5)*detail_weight;
        let strata=rock.y*(31.+42.*t.tint.z)+dot(rock.xz,vec2f(7.5,-10.6))+grain*2.7;
        let vein=smoothstep(0.963,1.0,sin(strata))*smoothstep(0.38,0.82,grain)*detail_weight;
        let plane=cross(dp_x,dp_y);
        let face=plane*inverseSqrt(max(1e-24,dot(plane,plane)))*sign(dot(plane,n));
        n=normalize(n+face*(0.14+0.43*t.tint.z)*detail_weight);
        let stone=mix(vec3f(0.058,0.064,0.068),vec3f(0.155,0.11,0.077),t.tint.y);
        var tilt=coarse.xyz*0.14+detail.xyz*(0.14*detail_weight);
        var fleck=0.5;
        if footprint<0.009 {
            let grit=mineral(rock*257.0);
            let weight=1.0-smoothstep(0.002,0.009,footprint);
            fleck=mix(fleck,grit.w,weight);
            tilt+=grit.xyz*(0.13*weight);
        }
        let patina=smoothstep(0.54,0.87,grain*0.71+fleck*0.21+t.tint.z*0.24);
        let rise=p.y-FOREST_RIVER_LEVEL;
        let moss=patina*smoothstep(0.015,0.18,rise)*smoothstep(0.01,0.75,n.y);
        let band=0.89+0.11*cos(strata+2.6*fleck)*detail_weight;
        let soaked=1.0-smoothstep(0.016,0.12,rise+0.047*(grain-0.5));
        n=normalize(n-(tilt-n*dot(n,tilt))*(1.0-smoothstep(0.02,0.09,footprint)));
        albedo=mix(stone*max(0.21,0.05+0.98*grain+0.84*fleck)+vec3f(0.119,0.103,0.095)*vein,
                   vec3f(0.045,0.061,0.014)*(0.16+1.57*fleck),moss)*t.tint.x;
        albedo*=band*(1.0-0.5*soaked*(1.0-weather.w));
        ao=0.22+0.78*smoothstep(-0.15,0.68,t.uv.x);
        light=max(0.0,dot(n,sun))*vis*mix(0.36,1.0,ao);
        film=max(soaked,weather.w)*(1.0-moss*0.8);
        roughness=mix(0.85,0.32+0.12*fleck,film);
    }else if materials==LAND || (ground && kind < -1.5) {
        let m=forest_noise(p.xz*0.22)*0.54+forest_noise(p.xz*1.7)*0.27+forest_noise(p.xz*13.0)*0.19;
        let litter=textureSampleGrad(cards,card_sampler,p.xz*0.52,5,dp_x.xz*0.52,dp_y.xz*0.52).rgb;
        let green=textureSampleGrad(cards,card_sampler,p.xz*0.73,6,dp_x.xz*0.73,dp_y.xz*0.73).rgb;
        let floor_uv=p.xz*0.104;
        let turf=textureSampleGrad(cards,card_sampler,fract(floor_uv),2,dp_x.xz*0.104,dp_y.xz*0.104).rgb;
        let meadow=mix(green*vec3f(0.39,0.72,0.23),turf*vec3f(0.58,1.30,0.37),0.52)*(0.58+0.93*m);
        let soil=litter*vec3f(0.43,0.43,0.39);
        // Follow the true water line across wide shallows and steep banks.
        let rise=p.y-FOREST_RIVER_LEVEL;
        let grain=forest_noise(p.xz*26.0);
        let edge=rise+0.49*(m-0.5)+0.085*(grain-0.5);
        // The excess above the full river mask follows the same
        // shingle bars that control terrain, reeds and stone placement.
        let river=min(1.,t.tint.z);
        let bar=max(0.,t.tint.z-1.);
        let shore=river*(1.0-smoothstep(-0.076+bar*0.26,0.086+bar*0.42,edge));
        let wet_bank=river*(1.0-smoothstep(-0.043,0.115+0.08*bar,edge));
        // A sunlit forest margin stays partly green. Break up the circular
        // soil patches under isolated trees with metre-scale vegetation.
        let edge_noise=forest_noise(p.xz*0.094+vec2f(2.4,1.3));
        var roots=0.0;
        let reach=min(vec2f(SHRUB_END,THICKET_END),vec2f(weather.z));
        let ground_range=distance(camera.camera_pos.xz,p.xz);
        if ground_range<reach.x {
            let coord=p.xz/f32(textureDimensions(crown_columns).x)+0.5;
            let shade=textureSampleLevel(root_shade,coverage_sampler,coord,0.0).rg;
            let fades=1.0-smoothstep(reach*0.78,reach,vec2f(ground_range+2.0));
            let imprint=shade*fades;
            roots=max(imprint.x,imprint.y)*(0.88+0.24*grain);
        }
        let cover=smoothstep(0.19,0.86,1.0-t.tint.x+0.46*(m-0.5)+0.29*(edge_noise-0.5)+0.79*roots);
        albedo=mix(meadow,soil,cover);
        albedo*=mix(vec3f(0.71,0.70,0.78),vec3f(1.09,0.96,0.81),edge_noise);
        let sediment=mix(soil,turf*vec3f(0.64,0.54,0.46),0.37+0.34*bar)*(0.47+0.85*grain);
        albedo=mix(albedo,sediment,shore)*(1.0-0.36*wet_bank);
        albedo*=0.56+0.56*t.tint.y+0.39*forest_noise(p.xz*55.0);
        ao=0.32+0.68*t.tint.x;
        if d<33.0 {
            let a=textureSampleGrad(surfaces,card_sampler,p.xz*0.52,0,dp_x.xz*0.52,dp_y.xz*0.52);
            let b=textureSampleGrad(surfaces,card_sampler,p.xz*0.73,1,dp_x.xz*0.73,dp_y.xz*0.73);
            let detail=mix(b,a,max(cover,shore));
            let blend=1.0-smoothstep(11.0,33.0,d);
            let slope=clamp(n.y,0.0,1.0);
            film=blend*max(wet_bank,weather.w*slope*slope)*(1.0-0.51*detail.w);
            let xy=(detail.xy*2.0-1.0)*blend*(1.23-0.45*film);
            n=surface_normal(n,xy,dp_x,dp_y,dp_x.xz,dp_y.xz);
            ao*=mix(1.0,detail.z,blend);
            roughness=mix(roughness,max(0.24,detail.w*(1.0-0.73*film)),blend);
            let footprint=max(length(dp_x.xz),length(dp_y.xz));
            let resolved=(1.0-smoothstep(0.009,0.048,footprint))*shore*
                smoothstep(-1.3,-0.24,rise)*(1.0-smoothstep(12.0,24.0,d));
            if resolved>0.01 {
                let stone=gravel(p.xz*12.4+0.25*vec2f(grain,m)+vec2f(0.85,-0.57)*m);
                let gravel_cover=smoothstep(0.21,0.74,m+0.37*(grain-0.5)+0.4*(bar-0.48));
                let mask=resolved*gravel_cover*smoothstep(0.0,0.29,stone.w);
                let stone_color=mix(vec3f(0.049,0.051,0.047),vec3f(0.19,0.152,0.112),stone.z);
                let grit=forest_noise(p.xz*220.);
                let contact=resolved*gravel_cover*smoothstep(-0.55,0.15,stone.w);
                albedo=mix(albedo*(1.0-0.39*contact),stone_color*(0.51+0.25*stone.w+0.4*grain)*(1.0-0.37*wet_bank),mask);
                albedo*=1.0+resolved*(grit-0.5)*0.71;
                let tilt=mat2x2f(0.8,-0.6,0.6,0.8)*stone.xy;
                n=normalize(n+vec3f(tilt.x,0.0,tilt.y)*mask*0.68);
                ao=mix(ao,0.59+0.41*stone.w,mask);
            }
        }
        // Beyond the close tuft tier most blades have subpixel width.
        // Integrate their diffuse and transmitted light into the ground
        // instead of leaving sparse bright triangles over bare soil.
        let open=smoothstep(0.26,0.93,t.tint.x)*(1.0-cover)*(1.0-shore);
        sward=t.uv.x*open*smoothstep(4.0,16.0,d);
        let straw=smoothstep(0.57,0.79,edge_noise*0.49+m*0.51);
        let tips=mix(vec3f(0.065,0.116,0.022),vec3f(0.147,0.151,0.047),straw);
        let mottling=0.44+0.69*m+0.26*grain+0.19*t.tint.y;
        albedo=mix(albedo,tips*mottling,sward*0.53)*(1.0-0.59*t.uv.y);
        var grass_light=1.0;
        if sward>0.001 && d<156.0 {
            // Periodic overhead capture. The coarser scale represents
            // overlapping heads on slopes beyond the last visible strips.
            let weight=sward*(1.0-smoothstep(86.0,156.0,d));
            let gust=weather.y*meadow_gust(p.xz);
            let wind=vec2f(0.046,0.018)*gust;
            let uv=p.xz-wind;
            var fine=textureSampleGrad(cards,card_sampler,uv/3.2,26,
                dp_x.xz*0.17,dp_y.xz*0.17);
            let mass=textureSampleGrad(cards,card_sampler,(uv.yx+0.36*wind)/11.2,26,
                dp_x.zx*0.054,dp_y.zx*0.054);
            // Follow the eye ray up through the top of the turf. Heights
            // are vertical offsets above a sloping plane, so oblique rays
            // advance by n.y / dot(n,v) for each metre of vertical rise.
            // Use the smooth terrain normal, never the fine blade normal.
            let projected=dot(base_normal,v);
            let footprint=max(length(dp_x.xz),length(dp_y.xz));
            let relief=smoothstep(0.025,0.22,projected)*(1.0-smoothstep(46.0,88.0,d))*
                (1.0-smoothstep(0.074,0.29,footprint));
            if relief>0.001 && !reflected {
                let rise=clamp(0.39+0.65*mass.g,0.36,0.69);
                let delta=v.xz*(base_normal.y*rise/max(projected,0.21));
                let origin=p.xz/3.2;
                let dx=dp_x.xz*0.21;
                let dy=dp_y.xz*0.21;
                // Lower blades hardly move. The four cuts share a 3.2 m
                // tile, with the top layer travelling farthest in wind.
                let a=textureSampleGrad(cards,card_sampler,origin+(delta*0.077-wind*0.06)/3.2,31,dx,dy);
                let b=textureSampleGrad(cards,card_sampler,origin+(delta*0.142-wind*0.22)/3.2,32,dx,dy);
                let c=textureSampleGrad(cards,card_sampler,origin+(delta*0.208-wind*0.49)/3.2,33,dx,dy);
                let e=textureSampleGrad(cards,card_sampler,origin+(delta*0.303-wind)/3.2,34,dx,dy);
                var blades=mix(vec3f(0.5,0.035,0.5),a.rgb,a.a);
                blades=mix(blades,b.rgb,b.a);
                blades=mix(blades,c.rgb,c.a);
                blades=mix(blades,e.rgb,e.a);
                fine=vec4f(mix(fine.rgb,blades,relief),1);
                let exposed=clamp(0.64+1.9*blades.g+0.46*e.a,0.60,1.66);
                albedo*=mix(1.0,exposed,weight*relief);
            }
            let bent=(fine.rb-0.5)*0.84+(mass.br-0.5)*0.51-2.1*wind;
            let tufts=clamp(0.43+3.06*fine.g+2.67*mass.g,0.43,2.0);
            let heads=mix(vec3f(0.085,0.157,0.029),vec3f(0.211,0.182,0.044),straw)*tufts;
            albedo=mix(albedo,albedo*tufts*0.66+heads*0.34,weight);
            n=normalize(n+vec3f(bent.x,0,bent.y)*weight);
            grass_light=1.0+weight*(gust*0.125+0.12*(tufts-1.0));
            let detail=1.-smoothstep(0.018,0.053,min(length(dp_x),length(dp_y)));
            let side=weight*detail*(1.-smoothstep(0.31,0.68,projected))*(1.-smoothstep(53.,84.,d));
            if side>0.04 && !reflected {
                let x=smoothstep(-0.19,0.19,abs(v.x)-abs(v.z));
                var rows=vec3f(0.);
                if x<1. {rows+=meadow_rows(p,v,base_normal,dp_x,dp_y,wind)*(1.-x);}
                if x>0. {rows+=meadow_rows(p.zyx,v.zyx,base_normal.zyx,dp_x.zyx,dp_y.zyx,wind.yx)*x;}
                let color=mix(vec3f(0.62,1.,0.18),vec3f(0.99,0.96,0.26),straw);
                let foliage=rows.x*color/max(0.19,rows.z);
                let resolved=clamp(rows.z*0.79,0.,1.);
                albedo=mix(albedo,foliage,side*resolved);
                grass_light*=1.+side*(rows.y*0.83+0.24*(resolved-0.53));
            }
        }
        let cosine=max(0.0,dot(n,sun));
        let ground_light=cosine*mix(1.0,ao,smoothstep(70.0,135.0,d));
        light=vis*grass_light*mix(ground_light,0.49+0.22*cosine,sward*0.67);
        // Share the occlusion footprint with the real planted root,
        // keeping a metre of overlap between the two 164 m slices.
        if t.tint.z>0.0 && ground_range<43.0 && abs(p.z)<162.0 && abs(p.x-52.)<23.0 {
            let south=p.z>=0.0;
            let uv=vec2f(p.x-28.0,p.z+select(164.0,1.0,south))/vec2f(48.0,165.0);
            let weight=textureSampleLevel(bank_shade,coverage_sampler,uv,i32(south),0.0).r;
            let imprint=weight*(1.0-smoothstep(19.0,43.0,ground_range));
            ao*=1.0-0.85*imprint;
            light*=1.0-0.69*imprint;
            film*=1.0-0.71*imprint;
        }
        ao*=1.0-0.66*roots;
        light*=1.0-0.54*roots;
        film*=(1.0-0.8*sward)*(1.0-0.78*t.uv.y);
    }else if branches && kind <= -1.0 {
        let grain=textureSampleGrad(cards,card_sampler,bark_uv,4,db_x,db_y).rgb;
        albedo=grain*mix(vec3f(1.05,0.91,0.81),vec3f(2.07,2.14,2.19),t.seed);
        ao=0.82;
        if close_bole {
            // Short-range visibility of the original fork and its grooves.
            ao*=t.tint.x;
            albedo*=0.58+0.42*t.tint.x;
        }
        if kind== -1.125 {
            albedo=mix(albedo,grain*1.35+vec3f(0.18,0.18,0.16),t.tint.y);
        }
        let blend=1.0-smoothstep(8.0,24.0,d);
        let joint=kind== -1.125 || kind== -1.3125;
        let pale=kind== -1.25 || kind== -1.375 || (joint && t.tint.x>0.5);
        if pale {
            let birch=kind== -1.25 || (joint && t.tint.x<1.5);
            let wrap=select(0.94,0.81,birch);
            let drift=sin(p.y*1.42+t.seed*15.0)*0.032+0.061*bark_uv.y;
            let coord=vec2f(bark_uv.x*0.5+drift,bark_uv.y*wrap);
            let scale=vec2f(0.5,wrap);
            let scan=textureSampleGrad(surfaces,card_sampler,coord,3,db_x*scale,db_y*scale);
            let base=smoothstep(0.033,0.146,t.uv.y+0.038*(scan.b-0.52));
            let tone=scan.b*scan.b;
            let clean=mix(vec3f(0.92,0.77,0.58),vec3f(1.0,1.04,1.10),smoothstep(0.1,0.47,tone));
            let silver=clean*tone*(1.12+0.27*t.seed);
            let poplar=vec3f(0.089,0.10,0.061)+tone*vec3f(0.77,0.84,0.71);
            let weight=select(base,0.44+0.39*t.tint.y,joint);
            albedo=mix(albedo,select(poplar,silver,birch),weight);
            ao*=0.64+0.36*base;
            if d<24.0 {
                let ridges=textureSampleGrad(surfaces,card_sampler,bark_uv,2,db_x,db_y);
                let xy=mix(ridges.xy,scan.xy,base);
                n=surface_normal(n,(xy*2.0-1.0)*blend*0.79,dp_x,dp_y,db_x,db_y);
                roughness=mix(roughness,max(0.41,scan.w),blend);
                film=blend*weather.w*(0.62-0.34*scan.w);
                light=max(0.0,dot(n,sun))*vis;
            }
        }else if kind== -1.0625 {
            albedo=grain*0.52+mix(vec3f(0.066,0.045,0.021),vec3f(0.11,0.13,0.032),t.seed);
            albedo*=t.tint.z;
            light=vis*(0.21+0.79*max(0.0,dot(n,sun)));
            roughness=0.68;
        }else if d<24.0 {
            let detail=textureSampleGrad(surfaces,card_sampler,bark_uv,2,db_x,db_y);
            let ridge=textureSampleGrad(cards,card_sampler,3.0*bark_uv+0.37,4,3.0*db_x,3.0*db_y).rgb;
            albedo*=mix(vec3f(1),clamp(0.69+ridge*2.5,vec3f(0.64),vec3f(1.52)),blend);
            n=surface_normal(n,(detail.xy*2.0-1.0)*blend,dp_x,dp_y,db_x,db_y);
            film=blend*weather.w*(0.62-0.34*detail.w);
            roughness=mix(roughness,max(0.36,detail.w*(1.0-film)),blend);
            ao*=mix(1.0,detail.z,blend);
            light=max(0.0,dot(n,sun))*vis;
        }
        if blend>0.0 && kind!= -1.0625 {
            // Patchy lichens favour damp bases and sky-facing ridges.
            // A flat projection stretches into stripes on the silhouette
            // of a round trunk. Sample a volume across the whole fork.
            let voxel=1.0/f32(textureDimensions(lichen).x);
            let stain=textureSampleLevel(lichen,card_sampler,p*(3.1*voxel),0.0).w;
            let island=textureSampleLevel(lichen,card_sampler,p*(36.7*voxel)+t.seed,0.0);
            let footprint=max(length(dp_x),length(dp_y));
            let coverage=1.0-smoothstep(0.008,0.025,footprint);
            let islands=mix(0.5,island.w,coverage);
            let stain_h=1.0-smoothstep(0.018,0.21,t.uv.y);
            let flecks=clamp(dot(grain,vec3f(1.7,3.8,1.3))-0.46,-0.5,0.5);
            let patina=0.56*stain+0.34*islands+0.14*n.y+0.19*flecks;
            let moss=blend*smoothstep(0.61,0.84,patina+0.18*stain_h);
            let lace=blend*smoothstep(0.67,0.83,patina+0.11*islands)*(1.0-stain_h);
            albedo=mix(albedo,vec3f(0.075,0.094,0.031)*(0.29+1.24*islands),moss);
            albedo=mix(albedo,vec3f(0.28,0.32,0.22)*islands,lace);
            let crust=max(moss,lace)*coverage;
            albedo*=1.0+crust*flecks*0.63;
            let slope=island.xyz*2.0-1.0;
            let tangent=slope-n*dot(n,slope);
            n=normalize(n-0.18*crust*tangent);
            light=max(0.0,dot(n,sun))*vis;
            ao*=clamp(1.0+blend*(0.48*n.y+0.21*(stain-0.5)),0.53,1.32);
            film*=1.0-0.65*moss;
        }
        if lower {
            if kind== -1.1875 {
                ao*=0.35+0.65*smoothstep(-0.005,0.011,t.uv.y);
            }else if t.tint.z>=1.0 {
                let edge=t.tint.z-1.0;
                let fibres=forest_noise(vec2f(t.uv.x*33.0,edge*2.8));
                let ring=sin(edge*33.0+fibres*3.0);
                let split=smoothstep(0.47,0.98,edge+0.69*fibres);
                let core=vec3f(0.22,0.117,0.051)*(0.52+0.064*ring+0.66*fibres);
                albedo=mix(core,grain*0.52,smoothstep(0.80,1.26,edge+0.34*fibres));
                ao=(0.53+0.42*edge)*(0.48+0.52*split);
            }
        }
    }else{
        let uv=t.uv;
        let falloff=clamp(1.0-uv.y,0.0,1.0);
        let tint=crown_tint(t.seed,t.p.xz);
        albedo*=tint;

        if !woody && (kind==14.0) {
            sheet=0.52;
            n=normalize(n*0.4+vec3f(0,0.83,0));
            albedo=vec3f(0.078,0.143,0.03)*tint+albedo*vec3f(0.45,0.46,0.24);
        }
        let scatter=pow(max(0.0,dot(-v,sun)),3.0);
        let wrap=clamp(0.36+dot(n,sun)*0.66,0.06,1.0);
        light=vis*(wrap+scatter*0.38);
        ao=mix(0.47,1.0,falloff);
        if !woody && (kind==10.0) {
            // Recover pale florets from the upper, neutral part of the
            // capture. Even the unlit underside sees the open sky.
            let bloom=(1.0-smoothstep(0.42,0.59,uv.y))*
                (1.0-smoothstep(0.008,0.054,tex.g-tex.b));
            let stem=tex.rgb*vec3f(1.5,1.48,1.2)+vec3f(0.025,0.043,0.007);
            let petals=mix(vec3f(0.52,0.43,0.27),vec3f(0.85,0.82,0.7),t.seed);
            albedo=mix(stem,petals*(0.39+0.87*sqrt(tex.g)),bloom);
            ao=0.48+0.52*falloff;
            light=vis*(0.27+0.51*abs(dot(n,sun))+0.41*scatter);
        }
        if branches && kind==11.0 {
            let along=t.tint.z;
            let across=abs(t.tint.y);
            let footprint=max(length(uv_x),length(uv_y));
            let fine=1.0-smoothstep(0.003,0.017,footprint);
            let rib=1.0-smoothstep(0.0,0.047-0.032*along,across);
            let veins=abs(fract(along*8.0-across*(0.96+along*0.65)+0.5)-0.5);
            let fine_vein=(1.0-smoothstep(0.0,0.061,veins))*(1.0-across);
            if dot(n,v)<0.0 {n=-n;}
            let front=dot(n,sun);
            let back=max(-front,0.0);
            sheet=(0.80+0.12*along)*(1.-(0.69*rib+0.22*fine_vein)*fine);
            albedo=tex.rgb*tint*t.tint.x*vec3f(0.61,0.68,0.37)*(0.91+0.19*along);
            albedo+=vec3f(0.071,0.075,0.019)*(rib+0.48*fine_vein)*fine;
            if directional {
                thin_light=vis*back*(0.62+0.94*scatter)*(1.0-0.64*rib*fine);
            }else{
                albedo*=vec3f(1.0)+vec3f(0.56,0.27,0.015)*back;
            }
            light=vis*(0.18+0.84*max(front,0.0)+0.67*back+0.47*scatter);
            roughness=0.61-0.24*weather.w;
        }
        if branches && is_spray(kind) {
            n=surface_normal(n,(tex.rb-0.5)*1.95,dp_x,dp_y,uv_x,uv_y);
            if dot(n,v)<0.0 {n=-n;}
            let front=dot(n,sun);
            let through=max(-front,0.0);
            let fresh=t.tint.z;
            // Green stores unlit pigment with a reserved band for wood.
            let blade=smoothstep(0.038,0.086,tex.g);
            sheet=blade*(0.62+0.22*fresh);
            let green=max(0.049,(tex.g-0.064)/0.86);
            let pigment=mix(vec3f(0.49,0.80,0.23),vec3f(0.86,1.10,0.23),fresh);
            albedo=mix(vec3f(0.10,0.054,0.019),green*pigment,blade)*tint*t.tint.x;
            if directional {
                thin_light=vis*blade*through*(0.59+scatter)*(0.78+0.39*fresh);
            }else{
                albedo*=vec3f(1.0)+vec3f(0.62,0.21,0.005)*through*blade;
            }
            let sky_access=t.tint.y;
            let sun_leaf=sky_access-0.56;
            albedo*=vec3f(1.)+sun_leaf*blade*vec3f(0.46,0.15,-0.23);
            ao=(0.74+0.26*falloff)*(1.+0.69*sun_leaf);
            light=vis*(0.19+0.81*max(front,0.0)+blade*(0.64*through+0.49*scatter));
            roughness=0.65-0.27*weather.w;
        }
        if !woody && (kind==29.0 || kind==30.0) {
            let tip=t.tint.x;
            let dry=smoothstep(0.57,0.95,0.61*t.tint.z+0.39*t.seed);
            let head=smoothstep(0.52,0.84,tip);
            sheet=(0.34+0.31*tip)*(1.-0.5*head);
            albedo=tex.rgb*mix(vec3f(0.86,1.01,0.81),vec3f(1.28,1.04,0.86),dry);
            albedo=mix(albedo,vec3f(0.07,0.119,0.021),0.44*(1.0-tip));
            ao=0.63+0.37*tip;
            light=vis*(0.29+0.32*tip+0.27*abs(dot(n,sun))+(0.37+0.55*head)*scatter);
            roughness=0.73-0.21*weather.w;
        }
        if !woody && (kind==24.0 || kind==25.0) {
            // Recover each blade's tilt in the local frame of the fold.
            // Positive image Y points up the culm, regardless of winding.
            let tip=t.tint.x;
            let tilt=(tex.rb-0.5)*2.17;
            let across=normalize(vec3f(n.z,0.,-n.x));
            n=normalize(n+across*(tilt.x*1.16)+vec3f(0,tilt.y*0.68,0));
            let dry=smoothstep(0.46,0.94,0.41*t.tint.z+0.59*fract(t.seed+0.53*t.tint.z));
            let seed_head=smoothstep(0.61,0.87,tip)*smoothstep(0.18,0.39,tex.g);
            let pigment=mix(vec3f(0.60,1.,0.17),vec3f(0.99,0.96,0.26),dry);
            albedo=tex.g*mix(pigment,vec3f(1.33,1.,0.38),seed_head);
            albedo=mix(vec3f(0.061,0.109,0.021)*0.49+albedo*0.61,albedo,smoothstep(0.09,0.38,tip));
            ao=0.82+0.18*tip;
            light=vis*(0.26+0.29*tip+0.38*abs(dot(n,sun))+0.55*tip*scatter);
            sheet=0.35+0.28*tip;
            roughness=0.74-0.2*weather.w;
        }
        if !woody && kind==35.0 {
            let tip=t.tint.x;
            let old=smoothstep(0.4,0.91,0.47*t.tint.z+0.53*t.seed);
            sheet=0.37+0.29*tip;
            albedo=tex.rgb*mix(vec3f(0.94,1.01,0.98),vec3f(1.31,1.01,0.81),old);
            albedo=mix(albedo,vec3f(0.083,0.127,0.023),0.50*(1.0-tip));
            ao=0.68+0.32*tip;
            light=vis*(0.31+0.33*tip+0.23*abs(dot(n,sun))+0.49*tip*scatter);
        }
        if !woody && (kind==17.0) {
            let tip=t.tint.x;
            let fresh=mix(vec3f(0.043,0.081,0.019),vec3f(0.147,0.241,0.043),tip);
            let dry=smoothstep(0.61,0.96,t.tint.z*0.79+t.seed*0.21);
            sheet=0.53-0.18*dry;
            albedo=(mix(fresh,vec3f(0.23,0.17,0.049),dry)*0.63+tex.rgb*0.91)*tint;
            ao=0.36+0.64*tip;
            light=vis*(0.18+0.56*tip+0.31*tip*scatter);
        }
        if !woody && (kind==11.5) {
            let decay=mix(vec3f(0.23,0.18,0.12),vec3f(0.83,0.61,0.37),t.seed);
            albedo=tex.rgb*decay;
            ao=0.57+0.23*t.seed;
            light=vis*max(0.0,dot(n,sun));
            film=weather.w*0.54;
            roughness=0.73-0.41*weather.w;
        }
        if bough_only || (branches && is_bough(kind)) {
            // The broad normal integrates the canopy. Only resolve local
            // leaf folds while the projected blade spans several pixels.
            let span=max(length(uv_x),length(uv_y));
            let small=kind>=22.0;
            let resolved=1.0-smoothstep(0.018,0.10,span*select(1.0,1.72,small));
            let envelope=n;
            if resolved>0.0 && !reflected {
                n=surface_normal(n,(tex.rb-0.5)*2.15*resolved,dp_x,dp_y,uv_x,uv_y);
            }
            // Leaves transmit warm light through the far side of the crown.
            // Use the unperturbed envelope for the low frequency sky term.
            let back=max(-dot(n,sun),0.0);
            let edge=1.0-smoothstep(0.53,0.98,tex.a);
            sheet=(0.39+0.33*edge)*(0.64+0.36*t.tint.y);
            let through=back*(0.42+0.22*edge)+scatter*(0.49+0.43*edge);
            light=vis*(0.26+0.69*max(dot(n,sun),0.0)+through);
            let pigment=mix(vec3f(0.61,0.94,0.22),vec3f(0.97,1.21,0.29),falloff);
            let sun_leaf=t.tint.y-0.56;
            albedo=tex.g*pigment*tint*t.tint.x*(vec3f(1.)+sun_leaf*vec3f(0.46,0.15,-0.23));
            roughness=0.74-0.18*weather.w;
            ao=(0.76+0.24*falloff)*(0.88+0.12*envelope.y);
            if directional {
                // Leave the shadow test in charge of direct light. The
                // access lobes estimate how many blades that light crosses.
                let reach=t.tint.z;
                // Leaves deep in the crown see little sky, which gives the crown its volume.
                ao*=0.20+1.42*t.tint.y*(0.35+0.90*t.tint.y);
                light*=0.76+0.44*reach;
                thin_light=vis*(0.23+1.23*reach)*(0.45+0.69*edge+0.44*scatter)*through;
            }else{
                albedo*=vec3f(1)+vec3f(0.49,0.17,0.01)*through;
            }
        }
        if branches && kind==11.0 {
            // Light transmitted through young leaves warms their edges.
            let transmission=vis*scatter*(0.39+0.61*t.tint.z);
            if !directional {
                albedo*=vec3f(1.0,1.0,1.0)+vec3f(0.67,0.28,0.03)*transmission;
            }
            ao=mix(0.64,1.0,t.tint.z);
        }
        if !woody && kind==3.0 {
            let along=t.tint.x;
            let age=fract(t.tint.z);
            let young=0.57*(1.0-age)+0.43*fract(t.seed*17.82);
            let fresh=mix(vec3f(0.63,0.84,0.61),vec3f(1.26,1.55,0.65),young);
            let spine=select(11.0*sin(6.2831853*along)-8.0*along,2.1*sin(6.2831853*along),t.tint.z>1.5);
            let rib=1.0-smoothstep(0.8,3.8,abs(t.tint.y-spine));
            let detail=1.0-smoothstep(3.,10.,d);
            sheet=(0.55+0.28*young)*(1.-0.66*rib*detail);
            albedo=tex.rgb*fresh+vec3f(0.009,0.018,0.003)+vec3f(0.09,0.084,0.022)*rib*detail;
            let spent=smoothstep(0.90,1.0,0.66*age+0.34*along);
            albedo=mix(albedo,vec3f(0.28,0.15,0.044),spent);
            let face=cross(dp_x,dp_y);
            let folded=face*inverseSqrt(max(1e-23,dot(face,face)))*sign(dot(face,n));
            n=normalize(n+folded*(0.63*(1.0-smoothstep(4.5,7.96,t.root_distance))));
            if dot(n,v)<0.0 { n=-n; }
            let facing=dot(n,sun);
            let back=max(-facing,0.0);
            let sheen=pow(max(0.,dot(n,normalize(sun+v+vec3f(0,0.0001,0)))),23.);
            ao=0.29+0.69*smoothstep(0.,0.74,along);
            light=vis*(0.41+0.59*ao)*(0.16+0.78*max(facing,0.)+0.58*back+0.48*scatter+0.31*sheen);
            albedo*=vec3f(1.)+back*vec3f(0.37,0.23,0.0);
            roughness=0.69-0.31*weather.w;
        }
        if brambles && is_bramble(kind) {
            let along=t.tint.x;
            if is_leaflet(kind) {
                let shelter=t.tint.z;
                let age=t.seed;
                let fresh=mix(vec3f(1.11,1.22,0.77),vec3f(0.53,0.77,0.68),smoothstep(0.18,0.87,age));
                let face=cross(dp_x,dp_y);
                let folded=face*inverseSqrt(max(1e-23,dot(face,face)))*sign(dot(face,n));
                n=normalize(n+folded*(1.34*(1.-smoothstep(4.5,7.96,t.root_distance))));
                let detail=1.-smoothstep(0.009,0.045,max(length(uv_x),length(uv_y)));
                if detail>0. {
                    let normals=textureSampleGrad(cards,card_sampler,t.uv,43,uv_x,uv_y);
                    let tilt=select(normals.rg,normals.ba,kind==42.);
                    n=surface_normal(n,(tilt-0.5)*2.12*detail,dp_x,dp_y,uv_x,uv_y);
                }
                if dot(n,v)<0.0 { n=-n; }
                let facing=dot(n,sun);
                let back=max(-facing,0.);
                let x=abs(t.tint.y);
                let edge=smoothstep(0.52,0.92,x);
                let opening=1.-0.41*shelter;
                let rib=1.-smoothstep(0.,0.041-0.022*along,x);
                let pale=max(rib*detail,smoothstep(0.44,0.66,tex.g));
                sheet=(0.78-0.21*age+0.10*edge)*opening*(1.-0.70*pale);
                albedo=tex.rgb*fresh+vec3f(0.093,0.105,0.034)*pale;
                albedo*=0.84+0.16*along+0.11*edge;
                ao=(0.49+0.37*along+0.13*age)*opening;
                light=vis*(0.14+0.84*max(facing,0.)+0.54*back+0.25*scatter);
                if directional {
                    thin_light=vis*back*(0.28+0.53*scatter)*(1.0-0.59*pale);
                }
                roughness=0.68-0.31*weather.w-0.13*(1.-age);
                film=opening*(0.16+0.54*weather.w);
            }else if kind== -0.3125 {
                if along>1.5 {
                    albedo=mix(vec3f(0.57,0.47,0.26),vec3f(0.68,0.24,0.012),smoothstep(2.56,2.74,along));
                    ao=0.47+0.49*(along-2.);
                }else{
                    let x=t.tint.y;
                    let arc=max(0.,along-0.64)*3.29;
                    let edge=arc*arc+0.86*x*x;
                    let ridges=cos(17.3*x+2.6*along+1.6*sin(x*5.2+along*2.));
                    let grain=forest_noise(vec2f(39.*x,53.*along));
                    if edge>1.+0.036*ridges+0.065*grain {discard;}
                    let lines=0.90+0.051*ridges+0.087*grain;
                    let blush=mix(vec3f(0.61,0.33,0.29),vec3f(0.84,0.78,0.74),along)*lines;
                    albedo=mix(vec3f(0.32,0.18,0.03),blush,smoothstep(0.10,0.49,along));
                    ao=0.39+0.60*along;
                }
                light=vis*(0.29+0.71*abs(dot(n,sun)));
            }else{
                let fibre=0.83+0.32*forest_noise(p.xz*480.+p.y*165.);
                albedo=mix(vec3f(0.091,0.128,0.024),vec3f(0.22,0.061,0.019),t.seed)*fibre;
                ao=0.76;
            }
        }else if !woody && (kind<0.0 || kind==14.0) {
            let tip=select(falloff,t.tint.x,kind== -0.4375);
            ao=0.70+0.30*tip;
            albedo*=0.78+0.39*tip;
            light=mix(light,0.55*vis,0.44);
            if !herbs_only && kind< -0.5 {
                let dry=smoothstep(0.69,1.0,t.tint.z*0.68+t.seed*0.32);
                let green=mix(vec3f(0.035,0.057,0.014),vec3f(0.19,0.28,0.045),tip);
                albedo=mix(green,vec3f(0.31,0.22,0.071),dry)*t.tint.x*tint;
                ao=0.45+0.55*tip;
                light=vis*(0.47+0.34*abs(dot(n,sun))+0.25*scatter);
                if kind== -0.75 {
                    let head=smoothstep(0.78,0.804,tip);
                    let grain=vec2f(19.0,417.0);
                    let footprint=max(length(uv_x*grain),length(uv_y*grain));
                    let fuzz=forest_noise(uv*grain+t.seed*31.0);
                    let fibre=mix(fuzz,0.5,smoothstep(0.5,1.8,footprint));
                    let seed=mix(vec3f(0.051,0.019,0.006),vec3f(0.23,0.103,0.041),fibre);
                    albedo=mix(vec3f(0.14,0.16,0.035),seed,head)*t.tint.x;
                    let velvet=pow(1.0-clamp(abs(dot(n,v)),0.0,1.0),2.0);
                    light=mix(light,vis*(0.18+0.82*max(0.0,dot(n,sun))+0.27*velvet*scatter),head);
                }else {
                    let age=fract(t.tint.z+t.seed*3.47);
                    let side=2.0*uv.x-1.0;
                    let width=abs(side);
                    let core=1.0-smoothstep(0.02,0.17,width);
                    let rim=smoothstep(0.82,1.0,width);
                    let close=1.0-smoothstep(1.0,6.0,d);
                    var pigment=0.5;
                    if close>0.0 {
                        let spot=forest_noise(uv*vec2f(3.2,28.)+age*27.);
                        let strand=forest_noise(uv*vec2f(21.,6.)+spot*0.42+age*87.);
                        let span=max(abs(uv_x.x),abs(uv_y.x))*21.;
                        pigment=mix(spot,strand,0.73*(1.0-smoothstep(0.35,1.5,span)));
                        let spent=smoothstep(0.93,1.12,0.62*age+0.36*tip+0.29*spot);
                        albedo=mix(albedo,vec3f(0.236,0.144,0.046),spent*close);
                    }
                    albedo*=0.81+(0.29*core+0.19*rim+0.56*(pigment-0.5))*close;
                    albedo*=1.0-0.45*(1.0-smoothstep(0.0,0.15,p.y-FOREST_RIVER_LEVEL));
                    if dot(n,v)<0.0 {n=-n;}
                    let direct=dot(n,sun);
                    let back=max(-direct,0.0);
                    sheet=(0.39+0.34*tip)*(1.-0.46*core*close);
                    let transmission=0.49*back+0.46*scatter;
                    let gloss=pow(max(0.0,dot(n,normalize(sun+v+vec3f(0,0.0001,0)))),23.);
                    light=vis*(0.40+0.60*tip)*(0.16+0.68*max(direct,0.0)+transmission+0.55*gloss);
                    albedo*=vec3f(1.0)+back*vec3f(0.16,0.067,0.0);
                    ao=0.21+0.79*tip;
                }
            }else if kind== -0.4375 {
                let age=mix(vec3f(0.41,0.53,0.33),vec3f(0.83,0.81,0.47),t.tint.z);
                sheet=0.54+0.21*tip;
                albedo=tex.rgb*age*tint;
                if dot(n,v)<0.0 { n=-n; }
                ao=0.32+0.68*tip;
                let back=max(-dot(n,sun),0.0);
                light=vis*(0.16+0.77*max(dot(n,sun),0.0)+0.43*back+0.39*scatter);
                albedo*=vec3f(1.0)+back*vec3f(0.42,0.22,0.04);
            }else if kind<0.0 {
                let far=smoothstep(5.0,22.0,d);
                let straw=smoothstep(0.64,1.0,t.tint.z*0.68+t.seed*0.32+tip*0.09);
                let green=mix(vec3f(0.036,0.074,0.013),vec3f(0.173,0.272,0.036),tip);
                let dried=mix(vec3f(0.102,0.070,0.021),vec3f(0.37,0.28,0.094),tip);
                sheet=(0.31+0.37*tip)*(1.-0.54*straw);
                albedo=mix(green,dried,straw)*t.tint.x*tint;
                if kind== -0.25 {
                    // Longitudinal fibres, central ridge and pale margins.
                    let u=abs(uv.x);
                    let rib=1.0-smoothstep(0.035,0.23,u);
                    let grain=sin(uv.x*18.0+tip*2.7+t.tint.z*6.28);
                    let margin=smoothstep(0.71,1.0,u);
                    albedo*=1.0+(0.32*rib+0.13*margin+0.073*grain-0.08)*(1.0-smoothstep(1.3,4.7,d));
                }
                albedo=mix(albedo,vec3f(0.076,0.125,0.024),far*0.76);
                ao=0.48+0.52*tip;
                let through=0.34+0.47*abs(dot(n,sun))+0.49*tip*scatter;
                light=vis*mix(through*(0.44+0.66*tip),0.55,far*0.82);
            }
        }
    }
    if weather.highland>0. && kind> -2.5 && (materials==LAND || (kind<0. && kind> -0.5) ||
        kind==14. || kind==17. || kind==24. || kind==25. || kind==29. || kind==30.) {
        // Alpine turf instead of the mossy floor below the canopy. Broad
        // patches differ in moisture, and the lower leaves lose the light.
        let moisture=forest_noise(p.xz*0.031)*0.6+forest_noise(p.xz*0.14+7.)*0.4;
        albedo*=mix(vec3f(0.56,0.68,0.37),vec3f(0.76,0.82,0.45),moisture);
        if materials==LAND {
            // Moss and ivy cover the soil below the trees.
            let floor_tone=vec3f(0.62,0.80,0.46)*dot(albedo,vec3f(0.4,0.5,0.1));
            albedo=mix(floor_tone,albedo,smoothstep(0.25,0.95,t.tint.x));
            albedo*=mix(vec3f(0.52,0.60,0.44),vec3f(0.94),smoothstep(3.,26.,d));
        }
    }else if weather.highland>0. && kind>=0. {
        // Mixed beech and oak, cooler than the riverside birches.
        albedo*=vec3f(0.60,0.74,0.64);
    }
    var snow=0.0;
    let snow_footprint=max(length(dp_x),length(dp_y));
    if snow_amount()>0. {
        let rock=ground && kind< -2.5;
        let land=!rock && (materials==LAND || (ground && kind< -1.5));
        if land || rock || kind<= -1.0 {
            // Trunks only carry frost; the ground is buried.
            let bark=!land && !rock;
            let flags=select(select(SNOW_LYING|SNOW_FROST,SNOW_LYING,land),SNOW_FROST,bark);
            let layer=snow_layer(p,base_normal,n,flags,snow_footprint);
            snow=layer.cover;
            if snow>0. {
                n=normalize(mix(n,layer.n,snow));
                albedo=mix(albedo,layer.albedo,snow);
                roughness=mix(roughness,layer.roughness,snow);
                let open=mix(0.72,1.,smoothstep(-0.2,0.9,layer.n.y));
                ao=mix(ao,select(open,max(ao,0.6),bark),snow);
                let packed=max(0.,dot(n,sun))*vis*layer.shade+snow_scatter(n,sun,vis).b*0.5;
                light=mix(light,packed,snow);
                film*=1.-snow;
                sward*=1.-snow;
            }
        }else{
            // Leaves and twigs hold lumps where they face the sky.
            let lump=snow_noise(p*3.7)*0.6+snow_noise(p*13.)*0.4;
            snow=snow_amount()*smoothstep(0.22,0.62,0.5*base_normal.y+0.28*n.y+0.62*lump-0.12);
            albedo=mix(albedo,vec3f(0.74,0.79,0.85)*(0.72+0.42*lump),snow);
            sheet*=1.-0.8*snow;
            thin_light*=1.-0.8*snow;
            light=mix(light,vis*(0.22+0.78*max(0.,dot(n,sun))),snow);
            ao=mix(ao,max(ao,0.55),snow);
        }
    }
    let rain=weather.w;
    let wet=select(0.10,0.38-0.28*sward,kind<= -1.0 || kind==11.5)*rain;
    let covered=t.irradiance.w;
    // Up-facing opaque surfaces receive less ground return than thin
    // leaves. Deep shade exchanges part of the blue sky for canopy light.
    let coupling=select(0.48-0.25*n.y,0.84-0.16*n.y,kind> -1.0);
    let diffuse_return=t.irradiance.rgb*coupling*(0.33+0.67*ao);
    let ambient=(camera.ambient_color.rgb+vec3f(0.032,0.049,0.052)*camera.weather.w)*ao*
        (vec3f(1)-covered*vec3f(0.21,0.25,0.44))+diffuse_return;
    let direct=vec3f(light*0.74)+vec3f(1.23,0.68,0.095)*thin_light;
    var lit=albedo*(1.0-wet)*(ambient+camera.sun_color.rgb*direct);
    let spec=pow(max(0.0,dot(n,normalize(sun+v))),mix(132.0,30.0,roughness));
    lit+=camera.sun_color.rgb*(spec*(wet*0.25+film*0.18)*vis);
    let sky=camera.sky_color.rgb*(0.21+0.29*max(0.0,n.y));
    if ground && kind< -2.5 {
        // Wet rock retains the reflected sky even on the shaded bank.
        let grazing=1.0-clamp(dot(n,v),0.0,1.0);
        let fresnel=0.026+0.29*pow(grazing,5.);
        let window=smoothstep(-0.15,0.56,reflect(-v,n).y);
        lit+=sky*film*ao*window*fresnel*(1.0-covered*0.68);
    }
    if !bough_only && (kind<0.0 || kind==3.0 || is_leaflet(kind) || kind==10.0 || kind==14.0 || kind==17.0 || kind==24.0 || kind==25.0 || kind==29.0 || kind==30.0 || kind==35.0) {
        // Upward surfaces see more sky. On thin grass, the translucent
        // tips still receive light even with the sun behind a crown.
        let up=0.5+0.5*n.y;
        let thin=kind> -1.0;
        let fill=select(0.053+0.14*up,0.22+0.17*up,thin);
        var exposed=select(ao,0.29+0.71*ao,thin);
        if brambles && is_bramble(kind) {
            exposed*=1.-0.45*t.tint.z-0.24*covered;
        }
        lit+=albedo*camera.sky_color.rgb*vec3f(1.0,1.0,0.78)*exposed*fill*(1.0-wet);
    }
    if branches && (is_spray(kind) || kind==11.0) {
        // Sky irradiance reaches the underside through the leaf. The
        // wax layer reflects some of the sky at grazing view angles.
        let hemi=0.5+0.5*n.y;
        let grazing=1.0-clamp(dot(n,v),0.0,1.0);
        let sheen=(0.012+0.074*grazing*grazing*grazing)*(0.42+0.58*hemi);
        let blade=select(smoothstep(0.0,0.037,tex.g-0.8*tex.r),smoothstep(0.038,0.086,tex.g),is_spray(kind));
        let transmitted=vec3f(0.27,0.29,0.064)*(1.0-hemi)*blade;
        let diffuse=albedo*(vec3f(0.27,0.27,0.11)+vec3f(0.22,0.19,0.32)*hemi+transmitted);
        lit+=(diffuse+sheen)*camera.sky_color.rgb*ao*ao;
        lit+=camera.sun_color.rgb*(spec*0.062*vis);
    }
    if bough_only || (branches && is_bough(kind)) {
        let hemi=0.5+0.5*base_normal.y;
        let sky_fill=vec3f(0.35,0.35,0.19)+vec3f(0.29,0.26,0.28)*hemi;
        let weight=1.0-0.77*smoothstep(21.0,98.0,t.root_distance);
        let rim=1.0-clamp(abs(dot(n,v)),0.0,1.0);
        lit+=(albedo*sky_fill+0.004+0.009*rim*rim)*camera.sky_color.rgb*ao*weight;
    }
    if snow>0.3 && materials==LAND {
        let glint=snow_glitter(p,n,v,sun,snow_footprint);
        lit+=camera.sun_color.rgb*(2.2*glint*vis*snow);
    }
    let gain=film*ao*(0.043+0.41*pow(1.0-clamp(dot(n,v),0.0,1.0),5.0));
    lit+=sky*gain;
    if local && camera.debug_flags.y>0.0{
        lit+=forest_lamps(p,n,v,albedo,roughness,sheet);
        lit+=albedo*lamp_bounce(p,n)*ao;
    }
    if brambles && !reflected && rain>0.0 && is_leaflet(kind) && d<4.0 {
        var bead=leaf_bead(t.uv,t.seed,rain,uv_x,uv_y);
        if bead.z<=0. && d<2.1 {
            let fine=mat2x2f(1.84,1.27,-1.27,1.84);
            let mist=leaf_bead(fine*t.uv,t.seed+1.93,rain,fine*uv_x,fine*uv_y);
            bead=vec3f(transpose(fine)*mist.xy/2.236,mist.z*(1.-smoothstep(1.4,2.1,d)));
        }
        let weight=bead.z*(1.-smoothstep(2.4,4.,d))*smoothstep(-0.2,0.48,n.y);
        if weight>0.0 {
            let r2=min(dot(bead.xy,bead.xy),1.);
            let slope=bead.xy*vec2f(1.,-1.)*inverseSqrt(max(0.14,1.-0.87*r2));
            let cap=surface_normal(n,slope,dp_x,dp_y,uv_x,uv_y);
            let reflection=reflect(-v,cap);
            let fresnel=0.037+0.61*pow(1.-clamp(dot(v,cap),0.,1.),4.);
            let window=smoothstep(0.0,0.84,reflection.y);
            let glint=pow(max(0.,dot(reflection,sun)),164.)*vis;
            let refracted=textureSampleGrad(cards,card_sampler,t.uv-0.004*bead.xy,i32(kind),uv_x,uv_y);
            let pigment=clamp(refracted.g/max(0.01,refracted.a*tex.g),0.66,1.42);
            let focused=lit*pigment*(1.13-0.41*r2);
            let reflected_sky=camera.sky_color.rgb*ao*(0.16+1.29*window);
            // A broad glint from the overhead sky remains even between
            // direct sun patches. Filter it before the cap is subpixel.
            let overhead=pow(max(0.,reflection.y),11.);
            let wet_leaf=mix(focused,reflected_sky,fresnel)+camera.sun_color.rgb*glint*0.73+
                camera.sky_color.rgb*(0.24*overhead*ao);
            lit=mix(lit,wet_leaf,weight);
            n=normalize(mix(n,cap,weight));
            roughness=mix(roughness,0.11,weight);
        }
    }
    return forest_finish(t,reflected,lit,albedo,n,ambient,vis,roughness,sky,gain,v,d);
}
fn forest_finish(t:TreeOutput, reflected:bool, lit:vec3f, albedo:vec3f, n:vec3f,
        ambient:vec3f, vis:f32, roughness:f32, sky:vec3f, gain:f32,
        v:vec3f, d:f32)->SsrSurface {
    let mode=camera.debug_flags.x;
    var debug=ssr_surface(vec4f(0,0,0,1),n,roughness,vec3f(0),vec3f(0));
    if mode==3.0{debug.opaque=vec4f(albedo,1);return debug;}
    if mode==4.0{debug.opaque=vec4f(n*0.5+0.5,1);return debug;}
    if mode==5.0{debug.opaque=vec4f(vec3f(d/(d+12.0)),1);return debug;}
    if mode==6.0{debug.opaque=vec4f(ambient,1);return debug;}
    if mode==7.0{debug.opaque=vec4f(vec3f(vis),1);return debug;}
    let air=forest_air(t.clip.xy,-v,d,reflected);
    return ssr_surface(vec4f(lit*air.a+air.rgb,1),n,roughness,sky,vec3f(gain*air.a));
}
@fragment fn forest_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,PLANTS,true).opaque;}
@fragment fn grass_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,GRASS,true).opaque;}
@fragment fn land_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,LAND,true).opaque;}
@fragment fn sun_forest_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,PLANTS,false).opaque;}
@fragment fn sun_land_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,LAND,false).opaque;}
@vertex fn bramble_vs(t:TreeInput)->TreeOutput {
    var out=bramble_vertex(t,false,false);
    out.irradiance=woodland_irradiance(out.p);
    return out;
}
@fragment fn bramble_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,BRAMBLE,true).opaque;}
@vertex fn grass_vs(t:TreeInput)->TreeOutput{
    var out=forest_vertex(t,false,false,true,false);
    out.irradiance=woodland_irradiance(out.p);
    return out;
}
@fragment fn sun_grass_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,GRASS,false).opaque;}
@fragment fn sun_tree_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,WOOD,false).opaque;}
@fragment fn mirror_tree_fs(t:TreeOutput)->@location(0) vec4f{
    if t.p.y < camera.camera_pos.w {discard;}
    return forest_color(t,true,WOOD,true).opaque;
}
@fragment fn mirror_land_fs(t:TreeOutput)->@location(0) vec4f{
    if t.p.y < camera.camera_pos.w {discard;}
    return forest_color(t,true,LAND,true).opaque;
}
@fragment fn mirror_stand_fs(t:TreeOutput)->@location(0) vec4f{
    if t.p.y < camera.camera_pos.w {discard;}
    return stand_color(t,true,true,dpdx(t.uv),dpdy(t.uv)).opaque;
}
@fragment fn forest_reflected(t:TreeOutput)->@location(0) vec4f{
    if t.p.y < camera.camera_pos.w {discard;}
    return forest_color(t,true,ALL_MATERIALS,true).opaque;
}
@fragment fn forest_mrt(t:TreeOutput)->SsrSurface{
    return forest_color(t,false,ALL_MATERIALS,true);
}
// The first front-to-back group contains only bark, twigs and leaves.
// Specialize the same lighting code without the ground and grass paths.
@fragment fn near_tree_fs(t:TreeOutput)->@location(0) vec4f{
    return forest_color(t,false,WOOD,true).opaque;
}
@fragment fn local_bough_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,BOUGH,true).opaque;}
@fragment fn sun_bough_fs(t:TreeOutput)->@location(0) vec4f{return forest_color(t,false,BOUGH,false).opaque;}
