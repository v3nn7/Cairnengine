// Above-water, Y-up, meters. The CameraUniform prefix stops at sky_color.
struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    ambient_color: vec4<f32>,
    sky_color: vec4<f32>,
}

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<uniform> water: Water;
@group(0) @binding(2) var opaque_depth: texture_depth_2d;
@group(0) @binding(3) var opaque_color: texture_2d<f32>;
@group(0) @binding(4) var mirror_color: texture_2d<f32>;
@group(0) @binding(5) var mirror_sampler: sampler;

struct WaterVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) jacobian: f32,
}

fn unit_or(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let d = dot(v, v);
    return select(fallback, v * inverseSqrt(max(d, 1e-12)), d > 1e-12);
}

@vertex
fn vs_water(@builtin(vertex_index) id: u32) -> WaterVertex {
    let columns = u32(water.geometry.z) + 1u;
    let grid = vec2<f32>(f32(id % columns), f32(id / columns)) / water.geometry.z;
    let rest = water.patch_xz.xy + (grid - 0.5) * water.patch_xz.zw;
    var p = vec3<f32>(rest.x, water.geometry.x, rest.y);
    var dx = vec3<f32>(1.0, 0.0, 0.0);
    var dz = vec3<f32>(0.0, 0.0, 1.0);
    // Same displacement, tangents and horizontal compression as WaterSurface::sample.
    for (var i = 0u; i < u32(water.geometry.y); i++) {
        let w = water.waves[i];
        let d = w.phase.xy;
        let k = w.phase.z;
        let theta = k * dot(d, rest) + w.phase.w;
        let s = sin(theta);
        let c = cos(theta);
        let h = w.amplitude.y;
        let a = w.amplitude.x;
        p += vec3<f32>(d.x * h * c, a * s, d.y * h * c);
        let dp = k * vec3<f32>(-d.x * h * s, a * c, -d.y * h * s);
        dx += d.x * dp;
        dz += d.y * dp;
    }
    let n = unit_or(cross(dz, dx), vec3<f32>(0.0, 1.0, 0.0));
    return WaterVertex(camera.view_proj * vec4<f32>(p, 1.0), p, n, dx.x * dz.z - dz.x * dx.z);
}

// Resolve only the part of each slope that fits within a pixel. Transfer
// unresolved variance into the GGX lobe instead of shimmering in the distance.
fn ripple(p: vec2<f32>, k: vec2<f32>, phase: f32, strength: f32) -> vec3<f32> {
    let angle = dot(p, k) + phase;
    // Phase noise is already footprint-filtered. Differentiate only the
    // carrier here so no second-order derivatives enter the shader.
    let bandwidth = fwidth(dot(p, k));
    let keep = 1.0 - smoothstep(1.0, 3.14, bandwidth);
    let slope = strength * water.optics.z;
    let gradient = normalize(k) * (cos(angle) * slope * keep);
    return vec3<f32>(gradient, 0.5 * slope * slope * (1.0 - keep * keep));
}

struct Surface {
    n: vec3<f32>,
    v: vec3<f32>,
    alpha: f32,
    footprint: f32,
    current: vec2f,
    froth: f32,
}

// A pair of staggered fields of short-lived capillary wavefronts.
fn rain_gradient(p: vec2f, phase: f32) -> vec2f {
    let tile = floor(p);
    let event = rain_event(tile,phase,water.waves[5].amplitude.z);
    let q = fract(p) - rain_center(tile,event.y);
    let age = event.x;
    let radius = length(q);
    let gap = radius - age * 0.32;
    let envelope = (1.0-smoothstep(0.0,0.065,abs(gap))) * (1.0-age);
    return q/max(radius,0.001)*sin(gap*115.0)*envelope;
}

fn surface_at(input: WaterVertex) -> Surface {
    let p = input.world.xz;
    let footprint = max(length(dpdx(p)), length(dpdy(p)));
    let a = water.ripple_a;
    let b = water.ripple_b;
    // Break up long, regular interference bands. Filter each noise band
    // by its own world-space scale before modulating the carrier waves.
    let drift = 0.11 * vec2<f32>(sin(b.z), cos(b.z));
    let q = p + drift;
    let r = vec2<f32>(0.8 * p.x + 0.6 * p.y, -0.6 * p.x + 0.8 * p.y) - drift.yx;
    let wind = (value_noise(0.95 * q) - 0.5) * (1.0 - smoothstep(0.2, 0.55, footprint));
    let swell = (value_noise(1.87 * r) - 0.5) * (1.0 - smoothstep(0.1, 0.3, footprint));
    let chop = (value_noise(4.5 * q) - 0.5) * (1.0 - smoothstep(0.04, 0.12, footprint));
    let detail = (value_noise(9.1 * r) - 0.5) * (1.0 - smoothstep(0.02, 0.06, footprint));
    let phase_x = 6.4 * wind + 3.7 * swell + 1.8 * chop + 0.6 * detail;
    let phase_z = 5.2 * swell - 4.1 * wind - 2.5 * chop + 1.5 * detail;
    let slopes =
          ripple(p, vec2<f32>(6.2, 2.8), a.x + phase_x, 0.054)
        + ripple(p, vec2<f32>(8.1, -8.3), a.y - phase_z, 0.042)
        + ripple(p, vec2<f32>(-4.8, 19.1), a.z + phase_z + phase_x, 0.038)
        + ripple(p, vec2<f32>(27.2, 6.7), a.w + phase_x - 1.8 * phase_z, 0.031)
        + ripple(p, vec2<f32>(29.3, -38.0), b.x - 1.7 * phase_x + 3.0 * detail, 0.026)
        + ripple(p, vec2<f32>(-48.7, -67.5), b.y + 2.3 * phase_z - 4.7 * chop, 0.018);
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let macro_n = unit_or(input.normal, up);
    let rain=water.waves[0].amplitude.zw;
    var gradient=slopes.xy;
    if rain.x>0.0 && footprint<0.06 {
        let ring=rain_gradient(p*RAIN_SPACING.x,rain.y)+rain_gradient(p*RAIN_SPACING.y+RAIN_SHIFT,rain.y);
        gradient+=ring*0.115*rain.x*(1.0-smoothstep(0.01,0.06,footprint));
    }
    // The automatic river carries fine ripples downstream in channel
    // coordinates. Its tangent follows the same bends as the terrain.
    let flow=water.waves[1].amplitude.zw;
    var downstream=vec2f(0,1);
    if flow.x>0.0 {
        let bend=water.waves[2].amplitude.zw;
        let bend2=water.waves[3].amplitude.zw;
        let waves=p.y*vec2f(bend.y,bend2.y);
        let x=p.x-water.patch_xz.x-bend.x*sin(waves.x)-bend2.x*cos(waves.y);
        let tangent=normalize(vec2f(bend.x*bend.y*cos(waves.x)-bend2.x*bend2.y*sin(waves.y),1));
        downstream=tangent;
        let lateral=vec2f(tangent.y,-tangent.x);
        let current=(1.0-smoothstep(2.0,5.6,abs(x)))*(1.0-smoothstep(0.06,0.28,footprint));
        let carrier=p.y*8.6+flow.y+wind*3.1+swell*1.6;
        let wavelet=sin(carrier+x*2.7)+0.57*sin(2.0*carrier-3.1*x+chop*2.2);
        // Vary the length and direction of ripple trains. Long, parallel
        // waves remain too regular on the narrow, sheltered channel.
        let broad=value_noise(p*0.37+drift)-0.5;
        let eddy=vec2f(chop+0.38*swell,detail-0.48*wind);
        let crosswind=vec2f(-gradient.y,gradient.x);
        gradient=gradient*(0.55+0.38*wind)+crosswind*(broad+0.72*swell);
        gradient+=eddy*(0.059+rain.x*0.052);
        gradient+=current*(tangent*wavelet*0.017+lateral*detail*0.044);
        // Finer ripples break up the reflection between ring fronts.
        // Fade before a wavelength falls below two pixels on either axis.
        let resolved=rain.x*(1.0-smoothstep(0.007,0.043,footprint));
        if resolved>0.0 {
            // Independent, warped wave packets prevent the intersecting
            // carriers from forming a stationary grid in the sun glint.
            let phase=p*vec2f(89.0,66.0)+p.yx*vec2f(26.0,-52.0)+b.xy
                +vec2f(8.7*chop+phase_z,6.1*detail+phase_x);
            let patches=vec2f(value_noise(13.7*r+detail),value_noise(q*16.2+chop));
            let small=sin(phase+patches*5.7);
            let disturbed=vec2f(0.96*small.x+0.62*small.y,0.28*small.x-0.785*small.y);
            gradient+=resolved*(0.012*disturbed+0.024*(patches-0.5));
        }
    }
    let n = unit_or(macro_n - vec3<f32>(gradient.x, 0.0, gradient.y), macro_n);
    let v = unit_or(camera.camera_pos.xyz - input.world, up);
    let alpha = water.optics.y * water.optics.y;
    return Surface(n, v, min(1.0, sqrt(alpha * alpha + slopes.z)), footprint, downstream, 0.0);
}

// Forward mode undoes the current fitted tone curve before compositing.
// Values clipped to white in the forward pass cannot be recovered.
fn linear_color(rgb: vec3<f32>) -> vec3<f32> {
    if (water.crest_hdr.w > 0.5) { return max(rgb, vec3<f32>(0.0)); }
    let y = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let a = 2.51 - 2.43 * y;
    let b = 0.03 - 0.59 * y;
    return (sqrt(b * b + 0.56 * a * y) - b) / (2.0 * a);
}

fn output_color(rgb: vec3<f32>) -> vec4<f32> {
    let x = clamp(rgb, vec3<f32>(0.0), vec3<f32>(65000.0));
    if (water.crest_hdr.w > 0.5) { return vec4<f32>(x, 1.0); }
    let y = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    return vec4<f32>(clamp(y, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

fn fresnel(cos_theta: f32) -> f32 {
    let t = 1.0 - clamp(cos_theta, 0.0, 1.0);
    return water.optics.x + (1.0 - water.optics.x) * t * t * t * t * t;
}

// GGX D and height-correlated Smith visibility. This is the sole sun disk.
fn sun_glint(s: Surface, l: vec3<f32>) -> f32 {
    let nv = clamp(dot(s.n, s.v), 0.0001, 1.0);
    let nl = clamp(dot(s.n, l), 0.0, 1.0);
    let h = unit_or(s.v + l, s.n);
    let nh = clamp(dot(s.n, h), 0.0, 1.0);
    let a2 = s.alpha * s.alpha;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let distribution = a2 / (3.14159265 * d * d);
    let gl = nv * sqrt(a2 + (1.0 - a2) * nl * nl);
    let gv = nl * sqrt(a2 + (1.0 - a2) * nv * nv);
    let visibility = 0.5 / max(gl + gv, 1e-5);
    return distribution * visibility * nl * fresnel(dot(s.v, h));
}

// Use the very same sky and mist as dry geometry, but omit the direct
// solar disc here: sun_glint integrates the directional emitter exactly once.
fn sky_reflection(s: Surface) -> vec3<f32> {
    let ray = reflect(-s.v, s.n);
    let air = ca_air(camera.camera_pos.y, camera.sun_dir.xyz, camera.sun_color.rgb,
                     camera.sky_color.rgb, camera.ambient_color.rgb);
    let height = max(air.eye_y - CA_MIST_BASE_M, 0.0) + max(CA_MIST_HEIGHT_M, 0.01);
    let range_m = min(max(CA_MIST_RANGE_M, 0.0), height / max(-ray.y, 1e-6));
    return ca_composite(ca_transport(air, ray, range_m, 1.0, true), vec3f(0.0));
}

fn clip_uv(clip: vec4<f32>) -> vec2<f32> {
    return clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5;
}

// Project nearby facets at the same world height. The renderer clips
// reflection rows to this slab, so sampling arbitrary UV offsets could
// otherwise fetch unrendered rows along the top of the river.
fn river_facet(clip:vec4f, center:vec3f)->vec3f {
    if clip.w<=1e-5 || clip.z<0. || clip.z>clip.w || any(abs(clip.xy)>vec2f(clip.w)) {return center;}
    return textureSampleLevel(mirror_color,mirror_sampler,clip_uv(clip),0.).rgb;
}

fn planar_reflection(p: vec3<f32>, s: Surface, veil_weight: f32) -> vec3<f32> {
    let sky = sky_reflection(s);
    let river=water.waves[1].amplitude.z;
    let reach=0.45+river*min(1.65,0.067*distance(p,camera.camera_pos.xyz));
    // Along a grazing ray, a tilt along the viewing direction moves
    // the reflected tree line farther than the same tilt across the ray.
    let longitudinal=s.v.xz*dot(s.v.xz,s.n.xz);
    let shift=s.n.xz+longitudinal*(water.waves[6].amplitude.z*2.35);
    let shifted = p + vec3<f32>(shift.x, 0.0, shift.y) * reach;
    let clip = water.reflection_view_proj * vec4<f32>(shifted, 1.0);
    if (clip.w <= 1e-5 || clip.z < 0.0 || clip.z > clip.w) { return sky; }
    let uv = clip_uv(clip);
    let edge = min(uv, vec2<f32>(1.0) - uv);
    let rain=water.waves[0].amplitude.z;
    let weight = smoothstep(-0.008*river, 0.035-0.024*river, min(edge.x, edge.y));
    let mip = sqrt(s.alpha) * f32(textureNumLevels(mirror_color) - 1u);
    var rgb = textureSampleLevel(mirror_color, mirror_sampler, uv, mip).rgb;
    var planar_weight=weight;
    if river>0.0 && weight<1.0 {
        // At the outer guard band, revert to the undistorted hit before
        // falling back to a sky ray. Both points stay inside river_rows.
        let base=water.reflection_view_proj*vec4f(p,1.0);
        if base.w>1e-5 && base.z>=0.0 && base.z<=base.w && all(abs(base.xy)<vec2f(base.w)) {
            rgb=mix(textureSampleLevel(mirror_color,mirror_sampler,clip_uv(base),mip).rgb,rgb,weight);
            planar_weight=1.0;
        }
    }
    if river*rain>0.0 && weight>0.0 {
        let span=clip.w*rain*(0.012+0.078*s.alpha);
        let dx=water.reflection_view_proj[0]*span;
        let dz=water.reflection_view_proj[2]*span;
        rgb=rgb*0.32+0.17*(river_facet(clip-dx,rgb)+river_facet(clip+dx,rgb)
            +river_facet(clip-dz,rgb)+river_facet(clip+dz,rgb));
    }
    // Unresolved facets reflect a wider portion of the sky on rainy days.
    let spread=water.waves[1].amplitude.z*(0.08+0.29*rain)*(1.0-abs(s.v.y));
    // The distant reflected canopy receives the same warm aerial light
    // as the valley, strongest for rain viewed toward a low sun.
    let sun=unit_or(-camera.sun_dir.xyz,vec3f(0,1,0));
    let forward=pow(max(dot(-s.v,sun),0.0),4.0);
    let mist=river*rain*forward*(1.0-abs(s.v.y));
    let veil=vec3f(0.39,0.46,0.51)+camera.sun_color.rgb*0.46;
    return mix(mix(sky,linear_color(rgb),planar_weight*(1.0-spread)),veil,mist*0.67*veil_weight);
}

struct Body {
    bottom: vec3<f32>,
    transmittance: vec3<f32>,
    shore: f32,
    coverage: f32,
    floor_delta: vec3f,
}

fn deep_water() -> Body {
    return Body(vec3<f32>(0.0), vec3<f32>(0.0), 0.0, 1.0, vec3f(0));
}

fn unproject(uv: vec2<f32>, z: f32) -> vec4<f32> {
    let ndc = uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return camera.inv_view_proj * vec4<f32>(ndc, z, 1.0);
}

// Validate each tap separately. A shoreline pixel may share a bilinear
// footprint with a reed or a rock above the water.
fn bottom_tap(input: WaterVertex, pixel: vec2i, path: f32, size: vec2f, center: vec3f) -> vec3f {
    let z = textureLoad(opaque_depth, pixel, 0);
    if (z >= 1.0 || z <= input.position.z) { return center; }
    let h = unproject((vec2<f32>(pixel) + 0.5) / size, z);
    if (h.w <= 1e-6) { return center; }
    let q = h.xyz / h.w;
    let gap = abs(distance(q, input.world) - path);
    let limit = max(0.08, 0.55 * path);
    let valid = (1.0 - smoothstep(0.25 * limit, limit, gap))
        * smoothstep(0.0, 0.035, input.world.y - q.y);
    return mix(center, linear_color(textureLoad(opaque_color, pixel, 0).rgb), valid);
}

// One bounded screen-space offset. Reject the sky, foreground silhouettes,
// above-water geometry and discontinuities, reverting to the center sample.
fn bottom_color(input: WaterVertex, s: Surface, path: f32, size: vec2<f32>,
                center: vec3<f32>, depth: f32) -> vec3<f32> {
    // At a grazing bank the view-ray path can be long in millimetres of water.
    // Use vertical depth, not the view-ray length, to turn refraction on.
    let shore_fade = smoothstep(0.018, 0.11, depth);
    if (water.optics.w <= 0.0 || shore_fade == 0.0 || dot(s.n, s.v) <= 0.0) { return center; }
    let transmitted = refract(-s.v, s.n, water.geometry.w);
    let target_p = input.world + transmitted * min(path, 2.0);
    let clip = camera.view_proj * vec4<f32>(target_p, 1.0);
    if (clip.w <= 1e-5) { return center; }
    let uv = input.position.xy / size;
    let offset = (clip_uv(clip) - uv) * (water.optics.w * shore_fade);
    let edge = min(uv, vec2<f32>(1.0) - uv);
    let river = water.waves[1].amplitude.z > 0.0;
    // A very narrow fade compresses the projected footprint into a few
    // texel rows. Reduce that magnification on the shallow river margins.
    let fade = smoothstep(0.0, select(0.055, 0.145, river), min(edge.x, edge.y));
    let candidate = uv + offset * fade * min(1.0, 0.025 / max(length(offset), 1e-6));
    if (any(candidate < vec2<f32>(0.0)) || any(candidate >= vec2<f32>(1.0))) { return center; }
    if river && path < 4.0 {
        let q = candidate * size - 0.5;
        let lo = max(vec2i(0), vec2i(floor(q)));
        let hi = min(vec2i(size) - 1, vec2i(floor(q)) + 1);
        let f = fract(q);
        let a = bottom_tap(input, lo, path, size, center);
        let b = bottom_tap(input, vec2i(hi.x, lo.y), path, size, center);
        let c = bottom_tap(input, vec2i(lo.x, hi.y), path, size, center);
        let d = bottom_tap(input, hi, path, size, center);
        let filtered = mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
        let nearest = select(select(a, b, f.x >= 0.5), select(c, d, f.x >= 0.5), f.y >= 0.5);
        return mix(filtered, nearest, smoothstep(2.5, 4.0, path));
    }
    return bottom_tap(input, vec2i(candidate * size), path, size, center);
}

fn scene_water(input: WaterVertex, s: Surface) -> Body {
    let size = vec2<f32>(textureDimensions(opaque_depth));
    let z = textureLoad(opaque_depth, vec2<i32>(input.position.xy), 0);
    if (z >= 1.0) { return deep_water(); }
    let center = linear_color(textureLoad(opaque_color, vec2<i32>(input.position.xy), 0).rgb);
    let dry = Body(center, vec3<f32>(1.0), 0.0, 0.0, vec3f(0));
    if (z <= input.position.z) { return dry; }
    let h = unproject(input.position.xy / size, z);
    if (h.w <= 1e-6) { return dry; }
    let floor_p = h.xyz / h.w;
    let path = distance(floor_p, input.world);
    let vertical = input.world.y - floor_p.y;
    if (vertical <= 0.0) { return dry; }

    // Path length and vertical depth intentionally serve different purposes.
    let transmission = exp(-water.extinction_shore.rgb * path);
    let width = water.extinction_shore.w;
    // Foam forms in a broken band on the wet side, never as a white contour on
    // exposed rocks. Finish the contact transition within a few centimetres.
    let band = max(width, 1e-4);
    let shore = smoothstep(0.006, min(0.035, 0.28 * band) + 0.006, vertical)
        * (1.0 - smoothstep(0.32 * band, band, vertical))
        * (1.0 - smoothstep(3.0, 8.0, path)) * select(0.0, 1.0, width > 0.0);
    let fringe = clamp(0.70 * s.footprint, 0.010, 0.038);
    let coverage = smoothstep(0.0, fringe, vertical);
    let bottom = bottom_color(input, s, path, size, center, vertical);
    return Body(bottom, transmission, shore, coverage, floor_p-input.world);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let t = f * f * (3.0 - 2.0 * f);
    return mix(mix(rain_hash(i), rain_hash(i + vec2<f32>(1.0, 0.0)), t.x),
               mix(rain_hash(i + vec2<f32>(0.0, 1.0)), rain_hash(i + 1.0), t.x), t.y);
}

fn foam_mask(input: WaterVertex, body: Body, footprint: f32) -> f32 {
    let crest = water.crest_hdr.xyz;
    let factor = clamp(1.0 - input.jacobian / max(crest.x, 1e-6), 0.0, 1.0);
    let whitecap = pow(factor, crest.y) * crest.z;
    let contact = body.shore * water.scatter_foam.w;
    let foam = 1.0 - (1.0 - whitecap) * (1.0 - contact);
    if (foam < 0.001) { return 0.0; }
    let p = input.world.xz + 0.07 * sin(water.ripple_b.zw + 2.3 * input.world.zx);
    let coarse = mix(value_noise(p * 3.1), 0.5, smoothstep(0.07, 0.19, footprint));
    let fine = mix(value_noise(p * 22.0), 0.5, smoothstep(0.01, 0.03, footprint));
    let breakup = smoothstep(0.24, 0.65, 0.55 * coarse + 0.45 * fine);
    return foam * breakup;
}

struct WaterLight {
    sunlight: f32,
    air: vec4f, // incoming light, transmittance from the eye to the surface
}
const CLEAR_AIR = WaterLight(1.0, vec4f(0,0,0,1));

fn shade(input: WaterVertex, s: Surface, body: Body, reflected: vec3<f32>, light: WaterLight) -> vec4<f32> {
    let l = unit_or(-camera.sun_dir.xyz, vec3<f32>(0.0));
    let sun = camera.sun_color.rgb * smoothstep(0.0, 0.06, l.y) * light.sunlight;
    let ambient = camera.ambient_color.rgb + 0.4 * camera.sky_color.rgb;
    let scatter = water.scatter_foam.rgb * (ambient + 0.65 * sun * max(l.y, 0.0));
    // The opaque bottom has already traversed the air in the scene pass.
    // Apply aerial perspective only to radiance generated at the interface.
    let air = light.air;
    let through = mix(air.rgb + air.a * scatter, body.bottom, body.transmittance);
    let f = fresnel(dot(s.n, s.v));
    let surface = mix(through, air.rgb + air.a * reflected, f) + air.a * sun * sun_glint(s, l);
    let foam = mix(foam_mask(input, body, s.footprint),1.0,s.froth);
    let foam_rgb = vec3<f32>(0.86, 0.91, 0.92) * (ambient + sun * max(dot(s.n, l), 0.0));
    let wet = mix(surface, air.rgb + air.a * foam_rgb, foam);
    return output_color(mix(body.bottom, wet, body.coverage));
}

@fragment
fn fs_deep(input: WaterVertex) -> @location(0) vec4<f32> {
    let s = surface_at(input);
    return shade(input, s, deep_water(), sky_reflection(s), CLEAR_AIR);
}

@fragment
fn fs_scene(input: WaterVertex) -> @location(0) vec4<f32> {
    let s = surface_at(input);
    return shade(input, s, scene_water(input, s), sky_reflection(s), CLEAR_AIR);
}

@fragment
fn fs_planar(input: WaterVertex) -> @location(0) vec4<f32> {
    let s = surface_at(input);
    return shade(input, s, scene_water(input, s), planar_reflection(input.world, s, 1.0), CLEAR_AIR);
}
