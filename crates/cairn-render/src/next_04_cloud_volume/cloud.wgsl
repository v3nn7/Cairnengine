// CameraUniform prefix from cairn-render. World space is in metres, +Y up.
struct CloudCamera {
    view_proj: mat4x4f,
    inv_view_proj: mat4x4f,
    light_view_proj: mat4x4f,
    camera_pos: vec4f,
    sun_dir: vec4f,
    sun_color: vec4f,
    ambient_color: vec4f,
    sky_color: vec4f,
}

struct CloudFrame {
    layer: vec4f,
    shape: vec4f,
    weather: vec4f,
    march: vec4f,
    profile: array<vec4f, 26>,
    landscape: vec4f,
}

@group(0) @binding(0) var<uniform> camera: CloudCamera;
@group(0) @binding(1) var<uniform> cloud: CloudFrame;
@group(0) @binding(2) var noise: texture_3d<f32>;
@group(0) @binding(3) var filter_noise: sampler;
@group(1) @binding(0) var scene_depth: texture_depth_2d;

struct CloudVertex {
    @builtin(position) position: vec4f,
    @location(0) ndc: vec2f,
}

@vertex
fn vs_clouds(@builtin(vertex_index) id: u32) -> CloudVertex {
    let ndc = vec2f(f32((id << 1u) & 2u), f32(id & 2u)) * 2.0 - 1.0;
    return CloudVertex(vec4f(ndc, 0.0, 1.0), ndc);
}

// Rationalized height and quadratic roots avoid subtracting two Earth radii
// to find a metre-scale altitude or entry distance near the camera.
fn altitude(p: vec3f) -> f32 {
    let r = cloud.layer.z;
    if (r == 0.0) { return p.y; }
    let d = dot(p, p) + 2.0 * r * p.y;
    return d / (sqrt(max(0.0, d + r * r)) + r);
}

fn ball(origin: vec3f, ray: vec3f, height: f32) -> vec2f {
    let r = cloud.layer.z;
    let b = dot(origin, ray) + r * ray.y;
    let c = dot(origin, origin) - height * height + 2.0 * r * (origin.y - height);
    let disc = b * b - c;
    if (disc <= 0.0) { return vec2f(1.0, -1.0); }
    let q = -b - select(-sqrt(disc), sqrt(disc), b >= 0.0);
    let other = c / q;
    return vec2f(min(q, other), max(q, other));
}

// Two intervals allow a grazing ray to leave the shell through its inner
// boundary and re-enter it. Neither empty space nor solid ground is marched.
fn intervals(origin: vec3f, ray: vec3f, limit: f32) -> vec4f {
    if (cloud.layer.z == 0.0) {
        if (abs(ray.y) < 1e-6) {
            if (origin.y < cloud.march.x || origin.y > cloud.march.y) {
                return vec4f(0.0);
            }
            return vec4f(0.0, limit, limit, limit);
        }
        let t = (cloud.march.xy - origin.y) / ray.y;
        let lo = clamp(min(t.x, t.y), 0.0, limit);
        let hi = clamp(max(t.x, t.y), 0.0, limit);
        return vec4f(lo, hi, hi, hi);
    }

    let outer = ball(origin, ray, cloud.march.y);
    let lo = max(outer.x, 0.0);
    var hi = min(outer.y, limit);
    let ground = ball(origin, ray, 0.0);
    if (ground.x >= 0.0 && ground.x < ground.y) { hi = min(hi, ground.x); }
    if (lo >= hi) { return vec4f(0.0); }
    let inner = ball(origin, ray, cloud.march.x);
    if (inner.x >= inner.y) { return vec4f(lo, hi, hi, hi); }
    return vec4f(lo, clamp(inner, vec2f(lo), vec2f(hi)), hi);
}

fn vertical_profile(h: f32) -> f32 {
    let u = saturate(h) * 100.0;
    let i = u32(u);
    let j = i + 1u;
    return mix(cloud.profile[i / 4u][i % 4u], cloud.profile[j / 4u][j % 4u], fract(u));
}

// The coarser, rotated weather field breaks up repeated silhouettes.
fn density(p: vec3f, height: f32, detail: f32) -> f32 {
    let h = (height - cloud.layer.x) * cloud.layer.y;
    let profile = vertical_profile(h);
    if (profile <= 0.0 || (cloud.shape.x == 1.0 && cloud.shape.y == 0.0)) { return profile; }
    // Tilt the tops downwind along the woodland current (8, 3).
    let shear = vec2f(0.032, 0.012) * (h * h * cloud.landscape.x);
    let xz = p.xz * cloud.weather.z - cloud.weather.xy - shear;
    let region = vec3f(0.4 * xz.x + 0.3 * xz.y, 0.31, 0.4 * xz.y - 0.3 * xz.x);
    let weather = textureSampleLevel(noise, filter_noise, region, 0.0).r;
    let uvw = vec3f(xz.x, (height - cloud.layer.x) * cloud.weather.z, xz.y)
              + vec3f(0.57, 0.23, 0.69);
    let n = textureSampleLevel(noise, filter_noise, uvw, 0.0);
    var moisture = profile;
    var field = dot(n, vec4f(0.43, 0.16, 0.08, 0.03)) + 0.30 * weather;
    if cloud.landscape.x>0.0 {
        // Towers narrow above their flatter bases. Deform larger billows
        // with smaller cells, retaining the same periodic wind coordinates.
        let lobes = textureSampleLevel(noise, filter_noise, uvw.zxy*2.0+0.087*n.gba, 0.0);
        // A turbulent condensation level breaks up the grey undersides.
        // Keep the modulation inside the original shell for clipping and mirrors.
        let base = 0.075 + 0.23 * (lobes.r - 0.5) + 0.15 * (n.a - 0.44);
        moisture *= smoothstep(base - 0.11, base + 0.16, h);
        field = 0.32*n.r + 0.134*n.g + 0.055*n.b + 0.288*weather +
            0.114*lobes.g + 0.056*lobes.b + 0.033*lobes.r + 0.050 - 0.119*h*h;
    }
    let cover = cloud.shape.x;
    let edge = field - (1.0 - cover) - 0.09 * (1.0 - moisture);
    if (edge <= 0.0 && cover < 0.90) { return 0.0; }

    // Filter sub-cell turbulence when a step is longer than its wavelength.
    // Light rays use the expected erosion instead of resolving small lobes.
    var erosion = 0.13;
    if (detail > 0.0 && cloud.shape.y > 0.0) {
        let lobes = textureSampleLevel(noise, filter_noise, uvw.zxy * 5.0 + 0.12 * n.gba, 0.0);
        let medium = dot(lobes, vec4f(0.17, 0.55, 0.20, 0.08));
        var fine = 0.5;
        if (detail > 0.45) {
            let curls = textureSampleLevel(noise, filter_noise, uvw.yzx * mix(19.0, 28.0, cloud.landscape.x) + 0.16 * lobes.gba, 0.0);
            fine = mix(0.5, dot(curls, vec4f(0.36, 0.40, 0.16, 0.08)), smoothstep(0.45, 1.0, detail));
        }
        erosion = mix(erosion, max(0.0, 0.66 - 0.76 * medium - 0.36 * fine), detail);
        if cloud.landscape.x > 0.0 {
            // Reuse the small billows to roughen the rim and vary extinction
            // inside a tower without another 3D texture fetch.
            let eddy = (fine - 0.5) * detail;
            erosion = max(0.0, erosion - 0.028 * eddy);
            moisture *= clamp(0.97 + 2.3 * eddy, 0.58, 1.28);
        }
    }
    let body = smoothstep(0.0, mix(0.14,0.084,cloud.landscape.x), edge - cloud.shape.y * erosion);
    let cut = clamp(cloud.shape.y * erosion, 0.0, 0.99);
    let overcast = saturate((profile - cut) / (1.0 - cut));
    return mix(moisture * body, overcast, smoothstep(0.90, 1.0, cover));
}

// Quadratic spacing resolves nearby self-shadowing. Bound the oblique light
// path to three layer depths and stop when the direct beam is extinguished.
fn sun_depth(p: vec3f, height: f32, sun: vec3f) -> f32 {
    let cap = 3.0 * (cloud.march.y - cloud.march.x);
    var distance = min(cap, (cloud.march.y - height) / max(1e-5, sun.y));
    if (cloud.layer.z > 0.0) {
        distance = min(cap, ball(p, sun, cloud.march.y).y);
    }
    if (distance <= 0.0) { return 0.0; }
    let steps = u32(cloud.march.w);
    var prev = 0.0;
    var tau = 0.0;
    for (var j = 1u; j <= steps; j++) {
        let u = f32(j) / cloud.march.w;
        let next = distance * u * u;
        let q = p + sun * (0.5 * (prev + next));
        let detail=select(0.0,0.41,cloud.landscape.x>0.0 && j==1u);
        tau += density(q, altitude(q), detail) * cloud.layer.w * (next - prev);
        if (tau > 10.0) { break; }
        prev = next;
    }
    return tau;
}

// World-space transmission at y=0. The receivers project back along
// the same sunlight direction, including when the view is mirrored.
@group(1) @binding(1) var sunlight_map:texture_storage_2d<rgba8unorm,write>;
@compute @workgroup_size(8,8,1)
fn project_clouds(@builtin(global_invocation_id) id:vec3u) {
    let size=textureDimensions(sunlight_map);
    if any(id.xy>=size) {return;}
    let xz=(vec2f(id.xy)+0.5-vec2f(size)*0.5)*6.0;
    let origin=vec3f(xz.x,0.,xz.y);
    let l=-camera.sun_dir.xyz;
    let sun=l*inverseSqrt(max(dot(l,l),1e-10));
    var trans=1.0;
    if sun.y>0.05 {
        let segments=intervals(origin,sun,cloud.weather.w);
        let span=select(segments.zw,segments.xy,segments.y>segments.x);
        let steps=min(24.,cloud.march.z);
        let ds=(span.y-span.x)/steps;
        var tau=0.0;
        for(var i=0u;i<u32(steps);i++){
            let p=origin+sun*(span.x+(f32(i)+0.5)*ds);
            tau+=density(p,altitude(p),0.72)*ds*cloud.layer.w;
            if tau>6.0 {break;}
        }
        // Diffuse sky fill avoids black pools under optically thick banks.
        trans=mix(1.,exp(-tau*0.68),smoothstep(0.05,0.17,sun.y)*0.64);
    }
    textureStore(sunlight_map,id.xy,vec4f(trans,0.,0.,1.));
}

// Normalized Henyey-Greenstein phase function for cloud droplets.
fn hg(mu: f32, g: f32) -> f32 {
    let d = max(1.0 + g * g - 2.0 * g * mu, 1e-5);
    return (1.0 - g * g) * 0.07957747 * inverseSqrt(d) / d;
}

@fragment
fn fs_clouds(input: CloudVertex) -> @location(0) vec4f {
    let z=textureLoad(scene_depth,vec2i(input.position.xy),0);
    return integrate_clouds(input.ndc,vec2u(input.position.xy),z);
}

fn integrate_clouds(ndc:vec2f,pixel:vec2u,depth:f32)->vec4f {
    let a = camera.inv_view_proj * vec4f(ndc, 0.0, 1.0);
    let b = camera.inv_view_proj * vec4f(ndc, 1.0, 1.0);
    let origin = a.xyz / a.w;
    let ray = normalize(b.xyz * a.w - a.xyz * b.w);
    var limit = cloud.weather.w;
    // Forward Z. Clear depth is open sky, even with a short camera far plane.
    if (depth < 1.0) {
        let surface = camera.inv_view_proj * vec4f(ndc, depth, 1.0);
        limit = clamp(dot(surface.xyz / surface.w - origin, ray), 0.0, limit);
    }
    let span = intervals(origin, ray, limit);
    let first = span.y - span.x;
    let length_m = first + (span.w - span.z);
    if (length_m <= 0.0) { return vec4f(0.0); }

    let l = -camera.sun_dir.xyz;
    let sun = l * inverseSqrt(max(dot(l, l), 1e-10));
    let solar = max(camera.sun_color.rgb, vec3f(0.0)) * smoothstep(0.0, 0.08, sun.y);
    let mu = clamp(dot(ray, sun), -1.0, 1.0);
    let phase = 0.75 * hg(mu, cloud.shape.z) + 0.15 * hg(mu, -0.21) + 0.10 * hg(mu, 0.78);
    let ambient = max(camera.ambient_color.rgb, vec3f(0.0));
    let sky = max(camera.sky_color.rgb, vec3f(0.0));

    // Screen-stable jitter avoids moving grain when a replay is paused.
    var seed = pixel.x * 73856093u ^ pixel.y * 19349663u;
    seed = (seed ^ (seed >> 16u)) * 0x7feb352du;
    seed = (seed ^ (seed >> 15u)) * 0x846ca68bu;
    let ds = length_m / cloud.march.z;
    let spacing = ds * cloud.weather.z;
    let detail = 1.0 - smoothstep(0.006, mix(0.045,0.068,cloud.landscape.x), spacing);
    // Sparse grazing rays need a wider offset to hide individual sample planes.
    let amount = mix(0.28, 1.0, smoothstep(0.006, 0.026, spacing));
    let jitter = 0.5 + amount * (f32(seed >> 16u) / 65536.0 - 0.5)
        *mix(1.0,0.12,cloud.landscape.x);
    // For landscape cameras below the cloud base use concentric shells
    // centred on the camera. Adjacent rays then sample at the same distances
    // instead of cutting horizontal stripes through the billows at grazing angles.
    let shell=select(span.zw,span.xy,first>0.0);
    let radial=cloud.landscape.x>0.0 && origin.y<cloud.march.x-100.0 &&
        shell.x>0.0 && (first==0.0 || span.w==span.z);
    let base=max(cloud.march.x-origin.y,100.0);
    let stride=log(1.0+(cloud.march.y-cloud.march.x)/base)/(cloud.march.z-1.0);
    // Anchor the logarithmic sequence near the visible cloud bank.
    // A one-metre anchor slides distant samples by tens of metres per
    // metre of vertical camera movement when the stride changes.
    let anchor = 2.2 * max(cloud.march.x, 1.0);
    let first_shell = ceil(log(max(1.0, shell.x) / anchor) / stride);
    var transmittance = 1.0;
    var result = vec4f(0.0);
    for (var i = 0u; i < u32(cloud.march.z); i++) {
        let s = ds * (f32(i) + jitter);
        var t = select(span.x + s, span.z + (s - first), s >= first);
        var step_m=ds;
        if radial {
            t=anchor*exp((first_shell+f32(i))*stride);
            if t>=shell.y {break;}
            step_m=t*stride;
        }
        let p = origin + t * ray;
        let height = altitude(p);
        let d = density(p, height, detail);
        if (d <= 0.0) { continue; }

        let h = saturate((height - cloud.march.x) / (cloud.march.y - cloud.march.x));
        var light = ambient * (0.42 + 0.74 * h) + sky * (0.18 + h);
        if (any(solar > vec3f(0.0))) {
            let tau = sun_depth(p, height, sun);
            let powder = 1.0 - 0.55 * cloud.shape.w * exp(-2.0 * (tau + d));
            let beam = 7.0 * phase * exp(-tau) * powder;
            // Two broader, less attenuated orders approximate multiple scattering.
            let diffuse = 0.28 * exp(-0.35 * tau) + 0.06 * exp(-0.08 * tau);
            light += solar * (beam + diffuse);
            if cloud.landscape.x>0.0 {
                // The first half-step is unresolved by the sparse light march.
                // Estimate its extinction from the local water content, retaining
                // the silver lining where the line of sight only grazes a wisp.
                let optical = tau + 0.52 * d;
                let fill = (0.32 + 0.39*h) * (ambient + sky*(0.29 + 0.30*h));
                let direct = 4.25 * phase * exp(-1.81*optical) * powder;
                let scatter = 0.38*exp(-0.76*optical) + 0.089*exp(-0.135*optical);
                let rain = cloud.landscape.y;
                light = fill + solar*(direct + scatter)*(1.0 - 0.31*rain);
                light = mix(light, 0.71*sky + 0.081*solar, 0.64*smoothstep(3800.0,22000.0,t));
                // Fair weather: multiple scattering fills the shaded undersides.
                light = mix(light, 0.62*sky + 0.36*solar, 0.55*cloud.landscape.z);
            }
        }

        // Analytic Beer-Lambert integral over one homogeneous segment.
        let step_t = exp(-cloud.layer.w * d * step_m);
        let fade = 1.0 - smoothstep(0.060, mix(1.0,0.65,cloud.landscape.x), t / cloud.weather.w);
        let weight = transmittance * (1.0 - step_t) * fade;
        result += weight * vec4f(light, 1.0);
        transmittance *= step_t;
        if (transmittance < 0.003) { break; }
    }
    // Moist air behind the cumulus layer scatters light into the gaps.
    if cloud.landscape.x > 0.0 && depth >= 1.0 {
        let path = smoothstep(0.0, 0.13, ray.y) * smoothstep(0.0, 0.40, cloud.shape.x)
            * smoothstep(0., 800., cloud.march.x - origin.y);
        let haze = path * (1.0-result.a) * (0.16 + 0.075 * cloud.landscape.y);
        let air = sky * 0.59 + solar * (0.092 + 0.12 * saturate(mu));
        result += haze * vec4f(air, 1.);
        if ray.y > 0.14 && origin.y < cloud.march.x {
            // Thin high streaks seen through gaps. Wind moves this sheet twice
            // as fast as the lower deck. The oblique basis repeats after ten
            // periods in either direction, including across a clock wrap.
            let distance = ball(origin, ray, 7900.).y;
            let x = (origin.xz + distance * ray.xz) * cloud.weather.z - 2. * cloud.weather.xy;
            let high = vec3f(0.2*x.x + 0.1*x.y, 0.29, 0.5*x.y - 0.2*x.x);
            let band = textureSampleLevel(noise, filter_noise, high, 0.);
            let folds = textureSampleLevel(noise, filter_noise,
                high * vec3f(4., 1., 5.) + 0.90*band.rgb, 0.);
            let veil = smoothstep(0.48, 0.77, 0.56*band.r + 0.31*folds.r + 0.13*folds.a);
            let opacity = 0.14*path*veil*(1.0-result.a)*smoothstep(0.14, 0.30, ray.y);
            result += opacity * vec4f(0.67*sky + 0.32*solar, 1.);
        }
    }
    // Premultiplied RGB + opacity. The destination already contains the sky.
    return result;
}

// Distant landscape clouds can be sampled at half resolution when every
// visible surface is guaranteed to lie below the base. Mark fully covered
// footprints so the resolve never interpolates black into gaps in leaves.
@group(0) @binding(4) var full_depth:texture_depth_2d;
@group(0) @binding(5) var reduced_out:texture_storage_2d<rgba16float,write>;
@group(0) @binding(6) var reduced_clouds:texture_2d<f32>;

@compute @workgroup_size(8,8,1)
fn distant_sky(@builtin(global_invocation_id) id:vec3u){
    if any(id.xy>=textureDimensions(reduced_out)){return;}
    let extent=textureDimensions(full_depth);
    let p=id.xy*2u;
    let q=min(p+1u,extent-1u);
    let z=max(max(textureLoad(full_depth,p,0),textureLoad(full_depth,q,0)),
              max(textureLoad(full_depth,vec2u(p.x,q.y),0),textureLoad(full_depth,vec2u(q.x,p.y),0)));
    if z<1.0 {
        textureStore(reduced_out,id.xy,vec4f(0,0,0,-1));
        return;
    }
    let uv=(vec2f(p)+1.0)/vec2f(extent);
    let ndc=uv*vec2f(2,-2)+vec2f(-1,1);
    textureStore(reduced_out,id.xy,integrate_clouds(ndc,p,1.0));
}

@fragment
fn resolve_sky(input:CloudVertex)->@location(0) vec4f {
    let pixel=vec2i(input.position.xy);
    if textureLoad(full_depth,pixel,0)<1.0 {return vec4f(0);}
    let uv=input.position.xy*0.5-0.5;
    let base=vec2i(floor(uv));
    let f=fract(uv);
    let last=vec2i(textureDimensions(reduced_clouds))-1;
    var total=vec4f(0);
    var weight=0.0;
    for(var i=0;i<4;i++){
        let delta=vec2i(i&1,i>>1u);
        let col=textureLoad(reduced_clouds,clamp(base+delta,vec2i(0),last),0);
        let w=mix(1.0-f,f,vec2f(delta));
        let tap=select(w.x*w.y,0.0,col.a<0.);
        total+=col*tap;
        weight+=tap;
    }
    return total/max(0.001,weight);
}
