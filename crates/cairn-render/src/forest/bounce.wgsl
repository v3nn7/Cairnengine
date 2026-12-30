// A world-aligned diffuse field. XY in texture space is XZ in the scene.
// The surface gather is shared between the sixteen heights of each column.
struct BounceGrid {
    center:vec4f, // XYZ world snapped, W enabled
    eye:vec4f,    // XYZ unsnapped main camera shared with mirror, W leaf transmission
}
@group(0) @binding(11) var<uniform> bounce_grid:BounceGrid;
@group(0) @binding(12) var bounce_floor:texture_2d<f32>;
@group(0) @binding(13) var bounce_out:texture_storage_3d<rgba16float,write>;
@group(0) @binding(14) var bounce_field:texture_3d<f32>;

fn bounce_ground(xz:vec2f)->vec3f {
    let size=f32(textureDimensions(bounce_floor).x);
    let g=textureSampleLevel(bounce_floor,coverage_sampler,0.5+xz/(2.0*size),0.);
    let height=dot(g.xy,vec2f(256.0,1.0))*(320.0/257.0)-96.0;
    return vec3f(height,g.zw);
}

@compute @workgroup_size(8,8,1)
fn forest_bounce(@builtin(global_invocation_id) id:vec3u) {
    let size=textureDimensions(bounce_out);
    if any(id.xy>=size.xy) {return;}
    let xz=bounce_grid.center.xz+vec2f(id.xy)+0.5-vec2f(size.xy)*0.5;
    let extent=f32(textureDimensions(crown_columns).x);
    let ground=bounce_ground(xz);
    let sun=normalize(-camera.sun_dir.xyz);
    let daylight=camera.sun_color.rgb*smoothstep(0.0,0.15,sun.y);
    // Inclination of the local receiver, using the same two-metre lattice
    // as the terrain. High-frequency normals do not belong in the gather.
    let slope=vec2f(bounce_ground(xz-vec2f(1,0)).x-bounce_ground(xz+vec2f(1,0)).x,
                    bounce_ground(xz-vec2f(0,1)).x-bounce_ground(xz+vec2f(0,1)).x);
    let cosine=max(0.0,dot(normalize(vec3f(slope.x,2.,slope.y)),sun));
    var soil=vec3f(0);
    var canopy=vec3f(0);
    var cover=0.0;
    var top=0.0;
    var underside=0.0;
    // Deterministic near and far rings. The kernel stays still across
    // camera motion, unlike a screen-space filter or per-frame jitter.
    let offsets=array<vec2f,9>(
        vec2f(0),vec2f(1.7,0.46),vec2f(-1.7,-0.46),vec2f(0.46,-1.7),vec2f(-0.46,1.7),
        vec2f(3.21,2.77),vec2f(-3.21,-2.77),vec2f(2.77,-3.21),vec2f(-2.77,3.21));
    for(var i=0u;i<9u;i++) {
        let q=xz+offsets[i];
        if any(abs(q)>=vec2f(0.5*extent)) {continue;}
        let weight=select(0.0875,0.13,i<5u);
        let g=bounce_ground(q);
        let p=vec3f(q.x,g.x+0.16,q.y);
        let visibility=canopy_visibility(p,false)*cloud_sunlight(p,sun);
        // Approximate diffuse reflectance of foliage, litter and wet bank.
        // Exclude the channel under the water, also on a sloping bank.
        let growth=smoothstep(0.23,0.95,g.y);
        let wet=g.z*(1.0-smoothstep(-0.08,0.55,g.x-FOREST_RIVER_LEVEL));
        // Match ground UVs. Sample the footprint of a metre of forest
        // floor, with coarser levels for the smaller repeating textures.
        let litter=textureSampleLevel(cards,coverage_sampler,fract(q*0.52),5,8.).rgb;
        let meadow=textureSampleLevel(cards,coverage_sampler,fract(q*0.104),2,6.).rgb;
        let reflectance=mix(litter*vec3f(0.43,0.43,0.39),meadow*vec3f(0.58,1.30,0.37),growth);
        let herbs=mix(vec3f(0.15,0.115,0.066),vec3f(0.17,0.23,0.059),growth);
        let albedo=mix(herbs,reflectance,0.45)*(1.0-0.97*wet);
        soil+=weight*albedo*(daylight*(visibility*cosine)+camera.sky_color.rgb*(0.14+0.23*g.y));

        let col=textureSampleLevel(crown_columns,coverage_sampler,q/extent+0.5,0.);
        if col.a>0.015 {
            let crown=col.rgb/col.a;
            let peak=crown.r*320.0-96.0;
            let thickness=crown.g*16.0;
            let occupied=weight*col.a*(0.46+0.54*crown.b)*smoothstep(0.0,2.0,thickness);
            let surface=vec3f(q.x,peak+0.30,q.y);
            let lit=canopy_visibility(surface,false)*cloud_sunlight(surface,sun);
            // Sunlight scattered down through the leaf mass is yellow-green.
            // Retain diffuse skylight when another tree blocks the sun.
            let trans=1.0/(1.0+0.082*thickness);
            canopy+=occupied*trans*(daylight*(lit*(0.43+0.57*max(sun.y,0.0)))+
                0.39*camera.sky_color.rgb)*vec3f(0.205,0.219,0.063);
            cover+=occupied;
            top+=occupied*peak;
            underside+=occupied*(peak-thickness);
        }
    }
    let mean_top=top/max(cover,0.0001);
    let base=underside/max(cover,0.0001);
    for(var layer=0u;layer<size.z;layer++) {
        let h=bounce_grid.center.y+1.5*(f32(layer)+0.5-f32(size.z)*0.5);
        let rise=max(h-ground.x,0.0);
        let floor_weight=1.0/(1.0+rise*rise*0.038);
        let below=1.0-smoothstep(base-0.5,mean_top+1.5,h);
        let incoming=soil*floor_weight+canopy*below;
        textureStore(bounce_out,vec3u(id.xy,layer),vec4f(incoming,cover*below));
    }
}

// One trilinear fetch per nearby vertex, shared by every pixel on a leaf.
// Fade at the world boundary and before the last probe in the volume.
fn woodland_irradiance(p:vec3f)->vec4f {
    if bounce_grid.center.w<0.5 {return vec4f(0);}
    // Sampling is snapped to the world. The fade must move continuously
    // with the eye, even on a half-metre boundary between two probe grids.
    let scale=vec3f(1.,1.,1./1.5)/vec3f(textureDimensions(bounce_field));
    let uvw=(p.xzy-bounce_grid.center.xzy)*scale+0.5;
    let edge=abs((p.xzy-bounce_grid.eye.xzy)*scale);
    let fade=max(edge.x,max(edge.y,edge.z));
    if fade>=0.4375 {return vec4f(0);}
    let bounds=0.5*f32(textureDimensions(crown_columns).x)-max(abs(p.x),abs(p.z));
    let weight=(1.0-smoothstep(0.30,0.4375,fade))*smoothstep(0.0,6.0,bounds);
    return weight*textureSampleLevel(bounce_field,coverage_sampler,uvw,0.);
}
