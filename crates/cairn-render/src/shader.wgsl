struct CameraUniform {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    ambient_color: vec4<f32>,
    sky_color: vec4<f32>,
    debug_flags: vec4<f32>,
    point_light_pos: array<vec4<f32>, 4>,
    point_light_color: array<vec4<f32>, 4>,
    refl_box_inv: array<mat4x4<f32>, 16>,
    refl_box_color: array<vec4<f32>, 16>,
    weather: vec4<f32>,
    lamp_axis: array<vec4<f32>, 4>,
    bounce_center: array<vec4<f32>, 4>,
    bounce_color: array<vec4<f32>, 4>,
};

// glTF map flags and normal scale, emitted radiance with the alpha cutoff, and diffuse
// transmission color with its factor (KHR_materials_diffuse_transmission).
struct MaterialMaps {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
    emission: vec4<f32>,
    transmission: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

@group(1) @binding(0)
var shadow_map: texture_depth_2d;
@group(1) @binding(1)
var shadow_sampler: sampler_comparison;

@group(2) @binding(0) var color_map: texture_2d<f32>;
@group(2) @binding(1) var mr_map: texture_2d<f32>;
@group(2) @binding(2) var normal_map: texture_2d<f32>;
@group(2) @binding(3) var color_sampler: sampler;
@group(2) @binding(4) var mr_sampler: sampler;
@group(2) @binding(5) var normal_sampler: sampler;
// xyz indicate present maps, w is normalTexture.scale.
@group(2) @binding(6) var<uniform> maps: MaterialMaps;

@group(3) @binding(0) var contact_visibility: texture_2d<f32>;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct InstanceInput {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) pbr: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) @invariant clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) local_pos: vec3<f32>,
    @location(3) color: vec3<f32>,
    @location(4) light_clip_pos: vec4<f32>,
    @location(5) pbr: vec4<f32>,
    @location(6) uv: vec2<f32>,
    // Share of the pixels that this level of detail covers, as 256ths: start + 1000 * end.
    @location(9) @interpolate(flat) coverage: f32,
    @location(7) tangent: vec4<f32>,
};

@vertex
fn vs_shadow(vert: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(
        inst.model_0,
        inst.model_1,
        inst.model_2,
        inst.model_3,
    );
    return camera.light_view_proj * model * vec4<f32>(vert.position, 1.0);
}

struct DepthOnly {
    // Bit-identical to vs_main, so the lit pass can reject everything behind it.
    @builtin(position) @invariant clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_depth(vert: VertexInput, inst: InstanceInput, @location(8) uv: vec2<f32>) -> DepthOnly {
    let model = mat4x4<f32>(
        inst.model_0,
        inst.model_1,
        inst.model_2,
        inst.model_3,
    );
    let world_pos4 = model * vec4<f32>(vert.position, 1.0);
    return DepthOnly(camera.view_proj * world_pos4, uv);
}

@fragment
fn fs_depth_cutout(in: DepthOnly) {
    if (is_cut_out(in.uv)) { discard; }
}

struct CutoutShadow {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_shadow_cutout(vert: VertexInput, inst: InstanceInput, @location(8) uv: vec2<f32>) -> CutoutShadow {
    let model = mat4x4<f32>(
        inst.model_0,
        inst.model_1,
        inst.model_2,
        inst.model_3,
    );
    return CutoutShadow(camera.light_view_proj * model * vec4<f32>(vert.position, 1.0), uv);
}

@fragment
fn fs_shadow_cutout(in: CutoutShadow) {
    if (is_cut_out(in.uv)) { discard; }
}

// glTF alphaMode MASK. Distant mips average leaves with the gaps between them, so ask for
// less coverage there or a tree thins out.
fn is_cut_out(uv: vec2<f32>) -> bool {
    let texels = vec2<f32>(textureDimensions(color_map));
    let level = max(0.0, log2(max(length(dpdx(uv) * texels), length(dpdy(uv) * texels))));
    let coverage = textureSample(color_map, color_sampler, uv).a;
    return coverage < maps.emission.w * mix(1.0, 0.5, clamp(level * 0.25, 0.0, 1.0));
}

@vertex
fn vs_main(vert: VertexInput, inst: InstanceInput, @location(8) uv: vec2<f32>, @location(9) tangent: vec4<f32>) -> VertexOutput {
    let model = mat4x4<f32>(
        inst.model_0,
        inst.model_1,
        inst.model_2,
        inst.model_3,
    );

    let world_pos4 = model * vec4<f32>(vert.position, 1.0);
    let linear = mat3x3<f32>(model[0].xyz, model[1].xyz, model[2].xyz);
    let orientation = sign(determinant(linear));
    let cofactors = mat3x3<f32>(cross(linear[1], linear[2]), cross(linear[2], linear[0]), cross(linear[0], linear[1]));
    let world_normal = normalize((cofactors * vert.normal) * orientation);

    var out: VertexOutput;
    out.clip_position = camera.view_proj * world_pos4;
    out.world_pos = world_pos4.xyz;
    out.world_normal = world_normal;
    out.local_pos = vert.position;
    out.color = inst.color.rgb;
    out.coverage = inst.color.w;
    out.light_clip_pos = camera.light_view_proj * world_pos4;
    out.pbr = inst.pbr;
    out.uv = uv;
    out.tangent = vec4<f32>(linear * tangent.xyz, tangent.w * orientation);
    return out;
}

fn vogel_disk_sample(idx: i32, count: i32) -> vec2<f32> {
    let golden_angle = 2.39996323;
    let r = sqrt((f32(idx) + 0.5) / max(f32(count), 1.0));
    let theta = f32(idx) * golden_angle;
    return vec2<f32>(cos(theta), sin(theta)) * r;
}

fn sample_shadow_pcss(light_clip_pos: vec4<f32>, ndotl: f32) -> f32 {
    let proj = light_clip_pos.xyz / max(light_clip_pos.w, 0.0001);
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, 0.5 - proj.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z < 0.0 || proj.z > 1.0) {
        return 1.0;
    }

    let dims_u = textureDimensions(shadow_map);
    let dims = vec2<f32>(f32(dims_u.x), f32(dims_u.y));
    let max_coord = vec2<i32>(i32(dims_u.x) - 1, i32(dims_u.y) - 1);
    let texel = vec2<f32>(1.0) / max(dims, vec2<f32>(1.0));
    let bias = max(0.0018 * (1.0 - ndotl), 0.00045);

    // Phase 1: Blocker search using Vogel-disk depth loads for contact-hardening penumbra
    let search_radius = 8.0 * texel;
    let search_bias = bias * 1.8 + 0.0006;
    var blocker_sum = 0.0;
    var blocker_count = 0.0;
    for (var s = 0; s < 8; s = s + 1) {
        let s_uv = uv + vogel_disk_sample(s, 8) * search_radius;
        let coord = clamp(vec2<i32>(s_uv * dims), vec2<i32>(0), max_coord);
        let d = textureLoad(shadow_map, coord, 0);
        if (d < proj.z - search_bias) {
            blocker_sum += d;
            blocker_count += 1.0;
        }
    }

    if (blocker_count < 0.5) {
        return 1.0;
    }

    let avg_blocker = blocker_sum / blocker_count;
    let penumbra_ratio = clamp((proj.z - avg_blocker) * 48.0, 0.0, 1.0);
    let filter_texels = mix(0.85, 9.0, penumbra_ratio);
    let filter_radius = filter_texels * texel;
    let pcf_bias = bias + filter_texels * 0.00014 * (1.0 - ndotl * 0.7);

    // Phase 2: 12-tap Vogel-disk PCF with adaptive contact-hardened radius
    var sum = 0.0;
    for (var i = 0; i < 12; i = i + 1) {
        let offset = vogel_disk_sample(i, 12) * filter_radius;
        sum += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset, proj.z - pcf_bias);
    }
    return sum / 12.0;
}

fn intersect_unit_box(ro_l: vec3<f32>, rd_l: vec3<f32>) -> vec2<f32> {
    let safe_rd = select(
        rd_l,
        select(vec3<f32>(-1e-6), vec3<f32>(1e-6), rd_l >= vec3<f32>(0.0)),
        abs(rd_l) < vec3<f32>(1e-6),
    );
    let inv_d = 1.0 / safe_rd;
    let t0 = (-vec3<f32>(0.5) - ro_l) * inv_d;
    let t1 = (vec3<f32>(0.5) - ro_l) * inv_d;
    let tmin_v = min(t0, t1);
    let tmax_v = max(t0, t1);
    let tmin = max(max(tmin_v.x, tmin_v.y), tmin_v.z);
    let tmax = min(min(tmax_v.x, tmax_v.y), tmax_v.z);
    return vec2<f32>(tmin, tmax);
}

fn eval_sky_env(
    rd: vec3<f32>,
    sun_l: vec3<f32>,
    horizon_col: vec3<f32>,
    zenith_col: vec3<f32>,
    ground_bounce: vec3<f32>,
    roughness: f32,
) -> vec3<f32> {
    let sky_t = pow(clamp(rd.y * 1.6, 0.0, 1.0), 0.58);
    let deep_zenith = vec3<f32>(0.05, 0.14, 0.34) * camera.weather.w;
    let upper_env = mix(horizon_col * 1.12, deep_zenith, sky_t);
    // Crisp high-contrast studio/sky reflection wisps so mirror faces feel genuinely glossy
    let cloud_u = rd.x / max(rd.y + 0.16, 0.16);
    let cloud_v = rd.z / max(rd.y + 0.16, 0.16);
    let cloud_w = sin(cloud_u * 1.6 + cloud_v * 0.9) * cos(cloud_v * 1.4 - cloud_u * 0.6);
    let clouds = smoothstep(0.18, 0.78, cloud_w) * smoothstep(0.05, 0.30, rd.y) * (1.0 - roughness * 0.88);
    let refl_sun_cos = max(dot(rd, sun_l), 0.0);
    let sun_disc = smoothstep(0.9982, 0.9994, refl_sun_cos) * mix(14.0, 1.0, roughness);
    let sun_sharp = pow(refl_sun_cos, mix(720.0, 16.0, roughness)) * mix(6.0, 0.4, roughness);
    let sun_halo = pow(refl_sun_cos, mix(42.0, 4.0, roughness)) * 0.55;
    let env_sharp = select(
        mix(horizon_col * 1.12, ground_bounce, clamp(-rd.y * 2.4, 0.0, 1.0)),
        upper_env + vec3<f32>(0.34, 0.38, 0.44) * clouds * camera.weather.w,
        rd.y >= 0.0,
    ) + camera.sun_color.rgb * (sun_disc + sun_sharp + sun_halo);
    let env_blur = mix(ground_bounce, (deep_zenith + horizon_col) * 0.5, 0.5 + 0.5 * rd.y);
    return mix(env_sharp, env_blur, roughness * roughness);
}

fn box_hit_normal(p_l: vec3<f32>, inv_m: mat4x4<f32>) -> vec3<f32> {
    let ap = abs(p_l);
    var n_l = vec3<f32>(0.0, 1.0, 0.0);
    if (ap.x >= ap.y && ap.x >= ap.z) {
        n_l = vec3<f32>(sign(p_l.x), 0.0, 0.0);
    } else if (ap.y >= ap.x && ap.y >= ap.z) {
        n_l = vec3<f32>(0.0, sign(p_l.y), 0.0);
    } else {
        n_l = vec3<f32>(0.0, 0.0, sign(p_l.z));
    }
    return normalize((transpose(inv_m) * vec4<f32>(n_l, 0.0)).xyz);
}

fn build_light_tangent(sun_l: vec3<f32>) -> vec3<f32> {
    let up = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(sun_l.y) < 0.92);
    return normalize(cross(up, sun_l));
}

// Returns vec2(closest_t, chord_thickness). closest_t < 0.0 means miss.
fn trace_box_blocker_hit(ro: vec3<f32>, dir: vec3<f32>, skip_idx: i32) -> vec2<f32> {
    var best_t = -1.0;
    var best_chord = 0.0;
    let box_count = i32(camera.debug_flags.z + 0.5);
    for (var i = 0; i < 16; i = i + 1) {
        if (i >= box_count) {
            break;
        }
        if (i == skip_idx) {
            continue;
        }
        let inv_m = camera.refl_box_inv[i];
        let ro_l = (inv_m * vec4<f32>(ro, 1.0)).xyz;
        let rd_l = (inv_m * vec4<f32>(dir, 0.0)).xyz;
        let tt = intersect_unit_box(ro_l, rd_l);
        if (tt.y > tt.x && tt.x > 0.02) {
            if (best_t < 0.0 || tt.x < best_t) {
                best_t = tt.x;
                best_chord = tt.y - tt.x;
            }
        }
    }
    return vec2<f32>(best_t, best_chord);
}

// PCSS-inspired contact-hardening soft box shadow using Vogel-disk sampling
// and distance-scaled analytic silhouette feathering (noise-free without TAA).
fn trace_box_shadow_soft(ro: vec3<f32>, sun_l: vec3<f32>, skip_idx: i32, tap_count: i32) -> f32 {
    let box_count = i32(camera.debug_flags.z + 0.5);
    if (box_count <= 0) {
        return 1.0;
    }

    let tangent = build_light_tangent(sun_l);
    let bitangent = cross(sun_l, tangent);

    var eff_radius = 0.024;
    var edge_scale = 0.045;
    var edge_cap = 0.14;

    if (tap_count > 4) {
        // Phase 1: Blocker search (center + 4 cone-edge rays) to measure blocker distance
        let search_angle = 0.056;
        var blocker_sum = 0.0;
        var blocker_count = 0.0;

        let c_hit = trace_box_blocker_hit(ro, sun_l, skip_idx);
        if (c_hit.x > 0.0) {
            blocker_sum += c_hit.x;
            blocker_count += 1.0;
        }
        for (var k = 0; k < 4; k = k + 1) {
            let dk = vogel_disk_sample(k, 4) * search_angle;
            let s_dir = normalize(sun_l + tangent * dk.x + bitangent * dk.y);
            let s_hit = trace_box_blocker_hit(ro, s_dir, skip_idx);
            if (s_hit.x > 0.0) {
                blocker_sum += s_hit.x;
                blocker_count += 1.0;
            }
        }

        if (blocker_count < 0.5) {
            return 1.0;
        }

        let avg_blocker = blocker_sum / blocker_count;
        // Razor-sharp near contact points, softly feathered with blocker distance
        eff_radius = clamp(avg_blocker * 0.028, 0.006, 0.048);
        edge_scale = 0.032;
        edge_cap = 0.11;
    }

    // Phase 2: Vogel-disk sampling across adaptive sun angular radius
    var vis_sum = 0.0;
    for (var s = 0; s < 12; s = s + 1) {
        if (s >= tap_count) {
            break;
        }
        let disk = vogel_disk_sample(s, tap_count) * eff_radius;
        let dir = normalize(sun_l + tangent * disk.x + bitangent * disk.y);
        let hit = trace_box_blocker_hit(ro, dir, skip_idx);
        if (hit.x < 0.0) {
            vis_sum += 1.0;
        } else {
            let edge_soft = clamp(hit.x * edge_scale, 0.002, edge_cap);
            let silhouette_occ = smoothstep(0.0, edge_soft, hit.y);
            let far_fade = smoothstep(0.0, 24.0, hit.x) * 0.14;
            let occ = silhouette_occ * (1.0 - far_fade);
            vis_sum += 1.0 - occ;
        }
    }
    return clamp(vis_sum / max(f32(tap_count), 1.0), 0.0, 1.0);
}

// Depth-aware reconstruction of the half-resolution visibility signal; never darkens
// a remote background pixel merely because a foreground silhouette lies beside it.
fn surface_contact_visibility(p:vec3<f32>, dx:vec3<f32>, dy:vec3<f32>) -> f32 {
    if(camera.ambient_color.w<0.5){return 1.0;}
    let clip=camera.view_proj*vec4<f32>(p,1.0);
    let uv=clip.xy/clip.w*vec2<f32>(0.5,-0.5)+0.5;
    let dims=vec2<i32>(textureDimensions(contact_visibility));
    let xy=uv*vec2<f32>(dims)-0.5;
    let ij=vec2<i32>(floor(xy)); let f=fract(xy);
    let to_eye=p-camera.camera_pos.xyz; let dist=max(length(to_eye),0.0001);
    let dir=to_eye/dist;
    let tolerance=max(0.028,dist*0.003+1.8*(abs(dot(dir,dx))+abs(dot(dir,dy))));
    var sum=0.0;var weights=0.0;
    for(var y=0;y<2;y++){
        for(var x=0;x<2;x++){
            let c=clamp(ij+vec2<i32>(x,y),vec2<i32>(0),dims-1);
            let vd=textureLoad(contact_visibility,c,0).rg;
            let tent=select(1.0-f.x,f.x,x==1)*select(1.0-f.y,f.y,y==1);
            let depth_error=abs(vd.y-dist)/tolerance;
            let w=tent*exp2(-depth_error*depth_error);
            sum+=vd.x*w;
            weights+=w;
        }
    }
    // A subpixel sliver has no matching sample: don't invent a dark halo.
    return mix(1.0,(sum+0.001)/(weights+0.001),saturate(camera.ambient_color.w*2.0-1.0));
}

// Depth-aware reconstruction of the independent direct contact channel.
// The unmodified AO path reads R+G; direct SSCS uses B+G only when enabled.
fn surface_direct_contact_visibility(p:vec3f, dx:vec3f, dy:vec3f)->f32 {
    if !(camera.sun_color.w < 0.0) {return 1.0;}
    let clip=camera.view_proj*vec4f(p,1.0);
    if !(clip.w>0.00001) {return 1.0;}
    let uv=clip.xy/clip.w*vec2f(0.5,-0.5)+0.5;
    if !(all(uv>=vec2f(0.0)) && all(uv<vec2f(1.0))) {return 1.0;}
    let dims=vec2i(textureDimensions(contact_visibility));
    let xy=uv*vec2f(dims)-0.5;
    let ij=vec2i(floor(xy));let f=fract(xy);
    let eye=p-camera.camera_pos.xyz;let dist=max(length(eye),0.0001);
    let dir=eye/dist;
    let tolerance=max(0.028,dist*0.003+1.8*(abs(dot(dir,dx))+abs(dot(dir,dy))));
    var sum=0.0;var weights=0.0;
    for (var y=0;y<2;y++) { for(var x=0;x<2;x++) {
        let c=clamp(ij+vec2i(x,y),vec2i(0),dims-1);
        let sample=textureLoad(contact_visibility,c,0).rgb;
        let tent=select(1.0-f.x,f.x,x==1)*select(1.0-f.y,f.y,y==1);
        let error=abs(sample.y-dist)/tolerance;
        let w=tent*exp2(-error*error);
        sum+=sample.z*w;weights+=w;
    }}
    return clamp((sum+0.001)/(weights+0.001),0.0,1.0);
}

// Analytic ground/box and box/box contact ambient occlusion in approximate reflections only
fn eval_contact_ao(p: vec3<f32>, n: vec3<f32>, skip_idx: i32) -> f32 {
    let box_count = i32(camera.debug_flags.z + 0.5);
    var occ = 0.0;

    // Subtle analytic contact darkening where vertical/angled surfaces meet the ground plane (y = -0.05)
    let ground_h = max(p.y + 0.05, 0.0);
    let ground_facing = 1.0 - max(n.y, 0.0) * 0.85;
    let ground_ao = exp(-ground_h * 3.8) * ground_facing * 0.40;
    occ = 1.0 - (1.0 - occ) * (1.0 - ground_ao);

    if (box_count <= 0) {
        return clamp(1.0 - occ * 0.82, 0.30, 1.0);
    }

    for (var i = 0; i < 16; i = i + 1) {
        if (i >= box_count) {
            break;
        }
        if (i == skip_idx) {
            continue;
        }
        let inv_m = camera.refl_box_inv[i];
        let p_l = (inv_m * vec4<f32>(p, 1.0)).xyz;
        let max_a = max(abs(p_l.x), max(abs(p_l.y), abs(p_l.z)));
        // Skip the surface's own box (or deeply interior points)
        if (max_a <= 0.505) {
            continue;
        }
        let clamped_l = clamp(p_l, vec3<f32>(-0.5), vec3<f32>(0.5));
        let delta_l = clamped_l - p_l;

        let rx = vec3<f32>(inv_m[0].x, inv_m[1].x, inv_m[2].x);
        let ry = vec3<f32>(inv_m[0].y, inv_m[1].y, inv_m[2].y);
        let rz = vec3<f32>(inv_m[0].z, inv_m[1].z, inv_m[2].z);
        let sx2 = 1.0 / max(dot(rx, rx), 0.0001);
        let sy2 = 1.0 / max(dot(ry, ry), 0.0001);
        let sz2 = 1.0 / max(dot(rz, rz), 0.0001);
        let to_box = rx * (sx2 * delta_l.x) + ry * (sy2 * delta_l.y) + rz * (sz2 * delta_l.z);
        let d_world = length(to_box);
        if (d_world < 1.65) {
            let to_box_n = to_box / max(d_world, 0.0001);
            let facing = clamp(dot(n, to_box_n) * 0.65 + 0.35, 0.0, 1.0);
            let box_ao_i = exp(-d_world * 2.9) * facing * 0.44;
            occ = 1.0 - (1.0 - occ) * (1.0 - box_ao_i);
        }
    }

    return clamp(1.0 - occ * 0.82, 0.28, 1.0);
}

// Realistic cool sky-blue daylight bounce tint inside shadow regions
fn compute_shadow_ambient(
    base_ambient: vec3<f32>,
    sky_fill: vec3<f32>,
    shadow: f32,
    ndotl: f32,
    hemi: f32,
    contact_ao: f32,
) -> vec3<f32> {
    let lit_factor = clamp(shadow * smoothstep(0.0, 0.28, ndotl), 0.0, 1.0);
    let shadow_mask = 1.0 - lit_factor;
    let cool_sky = camera.sky_color.rgb * vec3<f32>(0.58, 0.88, 1.48) + vec3<f32>(0.04, 0.09, 0.19) * camera.weather.w;
    let sky_weight = mix(0.28, 1.0, hemi);
    let tinted = mix(
        base_ambient,
        base_ambient * vec3<f32>(0.82, 0.91, 1.12) + cool_sky * (0.14 * sky_weight),
        shadow_mask * 0.78,
    );
    return (tinted + sky_fill * 0.55) * contact_ao;
}

// Direct-light convention: RGB is incident radiance before the surface response.
// For punctual lights intensity is calibrated at one scene unit. The cutoff has
// zero slope at range; the finite emitter core prevents infinities at the source.
fn punctual_attenuation(distance_sq: f32, range: f32) -> f32 {
    let relative_sq = distance_sq / max(range * range, 1e-4);
    let window = clamp(1.0 - relative_sq * relative_sq, 0.0, 1.0);
    return window * window / max(distance_sq, 0.01);
}

// Incident light of one primary slot, with its cone and without shadows.
fn power_dir(i: i32, p: vec3<f32>) -> vec3<f32> {
    let d = camera.point_light_pos[i].xyz - p;
    return d * inverseSqrt(max(dot(d, d), 1e-10));
}
fn lamp_power(i: i32, p: vec3<f32>) -> vec3<f32> {
    let pos = camera.point_light_pos[i];
    let d = pos.xyz - p;
    let d2 = dot(d, d);
    if (d2 >= pos.w * pos.w) { return vec3<f32>(0.0); }
    let axis = camera.lamp_axis[i];
    let cone = smoothstep(0.819152, 0.906308, dot(-power_dir(i, p), axis.xyz));
    let color = camera.point_light_color[i];
    return color.rgb * (color.w * punctual_attenuation(d2, pos.w) * select(1.0, cone, axis.w > 0.5));
}
// One diffuse bounce of lamp light from the ground, divided by pi. Every lit
// spot is a Lambertian disc, which needs no probes, rays or extra passes.
fn lamp_bounce(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < min(i32(camera.debug_flags.y + 0.5), 4); i = i + 1) {
        let disc = camera.bounce_center[i];
        if (disc.w <= 0.0) { continue; }
        // Aim at the nearest part of the disc rather than its center.
        let flat_delta = p.xz - disc.xz;
        let inside = min(1.0, 0.7 * disc.w / max(length(flat_delta), 1e-3));
        let source = vec3<f32>(disc.x + flat_delta.x * inside, disc.y, disc.z + flat_delta.y * inside);
        let delta = source - p;
        let d2 = dot(delta, delta);
        let dir = delta * inverseSqrt(max(d2, 1e-6));
        let facing = 0.12 + 0.88 * max(dot(n, dir), 0.0);
        let leaving = clamp(0.15 - dir.y, 0.0, 1.0);
        let form = disc.w * disc.w / (disc.w * disc.w + d2);
        sum += camera.bounce_color[i].rgb * (facing * leaving * form / 3.14159265);
    }
    return sum;
}

// Radiance arriving from a direction at night: lit ground, glowing air around
// every lamp and the dark treeline. Gives paint, glass and puddles something
// to mirror where neither probes nor screen-space hits exist.
fn lamp_environment(p: vec3<f32>, r: vec3<f32>, roughness: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < min(i32(camera.debug_flags.y + 0.5), 4); i = i + 1) {
        let pos = camera.point_light_pos[i];
        let color = camera.point_light_color[i];
        let d = pos.xyz - p;
        let d2 = max(dot(d, d), 0.25);
        let reach = clamp(1.0 - d2 / (pos.w * pos.w * 2.2), 0.0, 1.0);
        let c = dot(r, d * inverseSqrt(d2));
        let glow = exp((c - 1.0) * mix(26.0, 5.0, roughness)) + 0.16 * exp((c - 1.0) * 2.4);
        sum += color.rgb * (color.w * reach * glow * 0.0042);
        let disc = camera.bounce_center[i];
        if (disc.w > 0.0 && r.y < -0.02) {
            let t = (disc.y - p.y) / r.y;
            let hit = p.xz + r.xz * max(t, 0.0) - disc.xz;
            let e = dot(hit, hit) / (disc.w * disc.w * mix(1.0, 2.5, roughness));
            sum += camera.bounce_color[i].rgb * (exp(-1.4 * e) * step(0.0, t) / 3.14159265);
        }
    }
    return sum;
}

// Lambert + isotropic GGX with height-correlated Smith visibility. Return f_r * N.L,
// not incident radiance: directional and punctual emitters share exactly this path.
fn direct_ggx(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, base: vec3<f32>,
              metallic: f32, roughness: f32) -> vec3<f32> {
    let nl = clamp(dot(n, l), 0.0, 1.0);
    let nv = clamp(dot(n, v), 0.0, 1.0);
    let hv = v + l;
    let h2 = dot(hv, hv);
    if (nl <= 0.0 || nv <= 0.0 || h2 < 1e-10) { return vec3<f32>(0.0); }
    let h = hv * inverseSqrt(h2);
    let nh = clamp(dot(n, h), 0.0, 1.0);
    let vh = clamp(dot(v, h), 0.0, 1.0);
    let a = max(roughness * roughness, 0.0016);
    let a2 = a * a;
    // Cross-product form avoids cancellation at a mirror highlight.
    let nh_cross = cross(n, h);
    let dterm = dot(nh_cross, nh_cross) + nh * nh * a2;
    let d = a2 / (3.14159265 * max(dterm * dterm, 1e-12));
    let g_l = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    let g_v = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let visibility = 0.5 / max(g_l + g_v, 1e-6);
    let f0 = mix(vec3<f32>(0.04), base, metallic);
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    let diffuse = (vec3<f32>(1.0) - f) * (1.0 - metallic) * base / 3.14159265;
    return nl * (diffuse + d * visibility * f);
}


fn eval_local_lights_simple(p: vec3<f32>, n: vec3<f32>, albedo: vec3<f32>) -> vec3<f32> {
    var acc = vec3<f32>(0.0);
    let pl_count = i32(camera.debug_flags.y + 0.5);
    for (var i = 0; i < 4; i = i + 1) {
        if (i >= pl_count) {
            break;
        }
        let pl_pos = camera.point_light_pos[i].xyz;
        let pl_range = max(camera.point_light_pos[i].w, 0.1);
        let to_l = pl_pos - p;
        let d2 = dot(to_l, to_l);
        if (d2 < pl_range * pl_range) {
            let pl_l = to_l * inverseSqrt(max(d2, 1e-10));
            let ndl = max(dot(n, pl_l), 0.0);
            let atten = punctual_attenuation(d2, pl_range) * camera.point_light_color[i].w;
            acc += albedo * camera.point_light_color[i].rgb * (ndl * atten / 3.14159265);
        }
    }
    return acc;
}

fn trace_scene_reflection_single(
    ro: vec3<f32>,
    rd: vec3<f32>,
    sun_l: vec3<f32>,
    horizon_col: vec3<f32>,
    zenith_col: vec3<f32>,
    ground_bounce: vec3<f32>,
    sky_fill: vec3<f32>,
    skip_idx: i32,
) -> vec4<f32> {
    var best_t = 1e9;
    var best_idx = -1;
    var hit_p = ro;
    var hit_n = vec3<f32>(0.0, 1.0, 0.0);
    var hit_col = vec3<f32>(0.0);
    var hit = false;

    let box_count = i32(camera.debug_flags.z + 0.5);
    for (var i = 0; i < 16; i = i + 1) {
        if (i >= box_count) {
            break;
        }
        if (i == skip_idx) {
            continue;
        }
        let inv_m = camera.refl_box_inv[i];
        let ro_l = (inv_m * vec4<f32>(ro, 1.0)).xyz;
        let rd_l = (inv_m * vec4<f32>(rd, 0.0)).xyz;
        let hit_tt = intersect_unit_box(ro_l, rd_l);
        if (hit_tt.y > hit_tt.x && hit_tt.x > 0.005 && hit_tt.x < best_t) {
            let p_l = ro_l + rd_l * hit_tt.x;
            let n_cand = box_hit_normal(p_l, inv_m);
            if (dot(rd, n_cand) < 0.0) {
                best_t = hit_tt.x;
                best_idx = i;
                hit_p = ro + rd * hit_tt.x;
                hit_n = n_cand;
                hit = true;
            }
        }
    }

    if (hit && best_idx >= 0) {
        let albedo = camera.refl_box_color[best_idx].rgb;
        let box_rough = clamp(camera.refl_box_color[best_idx].a, 0.04, 1.0);
        let box_ndotl = max(dot(hit_n, sun_l), 0.0);
        var sh = 0.0;
        if (box_ndotl > 0.001) {
            sh = trace_box_shadow_soft(hit_p + hit_n * 0.02, sun_l, best_idx, 4);
        }
        let refl_ao = eval_contact_ao(hit_p, hit_n, best_idx);
        let hv = normalize(sun_l - rd);
        let spec = pow(max(dot(hit_n, hv), 0.0), mix(128.0, 8.0, box_rough)) * (1.0 - box_rough) * 0.85 * sh;
        let hemi_b = 0.5 * hit_n.y + 0.5;
        let box_sky = mix(vec3<f32>(0.06, 0.075, 0.10) * camera.weather.w, horizon_col + vec3<f32>(0.12, 0.16, 0.24) * camera.weather.w, hemi_b);
        let box_amb = compute_shadow_ambient(camera.ambient_color.rgb, box_sky, sh, box_ndotl, hemi_b, refl_ao);
        let base_lit = albedo * (camera.sun_color.rgb * box_ndotl * sh + box_amb)
            + eval_local_lights_simple(hit_p, hit_n, albedo)
            + camera.sun_color.rgb * spec;
        let env_2 = eval_sky_env(reflect(rd, hit_n), sun_l, horizon_col, zenith_col, ground_bounce, box_rough);
        let sheen = pow(1.0 - max(dot(hit_n, -rd), 0.0), 4.0) * (1.0 - box_rough) * 0.45;
        let dist_fog = clamp((best_t - 12.0) / 46.0, 0.0, 1.0);
        hit_col = mix(mix(base_lit, env_2, sheen), horizon_col, dist_fog * dist_fog);
        return vec4<f32>(hit_col, f32(best_idx) + 1.0);
    }

    // Intersect analytical ground plane (y = 0.0 matching top face of default scene plane)
    if (rd.y < -0.001) {
        let tg = (0.0 - ro.y) / rd.y;
        if (tg > 0.01 && tg < best_t) {
            let gp = ro + rd * tg;
            let dist_r = length(gp.xz);
            var gcol = vec3<f32>(0.42, 0.45, 0.50);
            let g_ao = eval_contact_ao(gp, vec3<f32>(0.0, 1.0, 0.0), -1);
            gcol *= mix(1.0, g_ao, 0.38);
            let g_ndotl = max(sun_l.y, 0.0);
            var sh = 0.0;
            if (g_ndotl > 0.001) {
                sh = trace_box_shadow_soft(gp + vec3<f32>(0.0, 0.03, 0.0), sun_l, -1, 4);
            }
            let g_amb = compute_shadow_ambient(camera.ambient_color.rgb, sky_fill, sh, g_ndotl, 1.0, g_ao);
            let g_lit = gcol * (camera.sun_color.rgb * g_ndotl * sh + g_amb)
                + eval_local_lights_simple(gp, vec3<f32>(0.0, 1.0, 0.0), gcol);
            let g_fade = smoothstep(8.5, 22.0, dist_r);
            let sky_match = eval_sky_env(rd, sun_l, horizon_col, zenith_col, ground_bounce, 0.05);
            var refl_rgb = mix(g_lit, sky_match, g_fade);

            // Include infinite multi-scale editor grid in reflections only when show_grid is enabled
            if (camera.debug_flags.w > 0.5) {
                let grazing_r = smoothstep(0.005, 0.055, abs(rd.y));
                let radial_r = exp(-dist_r * 0.0025);
                let aa_minor = clamp(tg * 0.0055, 0.008, 0.075);
                let aa_major = clamp(tg * 0.0012, 0.0025, 0.045);
                let aa_axis = clamp(tg * 0.008, 0.012, 0.11);

                let g_minor = abs(fract(gp.xz - 0.5) - 0.5);
                let g_major = abs(fract(gp.xz * 0.1 - 0.5) - 0.5);
                let minor_hit = smoothstep(aa_minor, 0.0, min(g_minor.x, g_minor.y));
                let major_hit = smoothstep(aa_major, 0.0, min(g_major.x, g_major.y));
                let x_hit = smoothstep(aa_axis, 0.0, abs(gp.z));
                let z_hit = smoothstep(aa_axis, 0.0, abs(gp.x));

                let minor_f = exp(-tg * 0.036) * grazing_r;
                let major_f = exp(-tg * 0.011) * radial_r * grazing_r;
                let axis_f = exp(-tg * 0.008) * radial_r * grazing_r;

                refl_rgb = mix(refl_rgb, vec3<f32>(0.68, 0.73, 0.82), minor_hit * 0.24 * minor_f);
                refl_rgb = mix(refl_rgb, vec3<f32>(0.88, 0.91, 0.96), major_hit * 0.44 * major_f);
                refl_rgb = mix(refl_rgb, vec3<f32>(0.88, 0.22, 0.20), x_hit * 0.70 * axis_f);
                refl_rgb = mix(refl_rgb, vec3<f32>(0.22, 0.52, 0.92), z_hit * 0.70 * axis_f);
            }

            return vec4<f32>(refl_rgb, -1.0);
        }
    }

    return vec4<f32>(0.0, 0.0, 0.0, 0.0);
}

fn trace_scene_reflection(
    ro: vec3<f32>,
    rd: vec3<f32>,
    sun_l: vec3<f32>,
    horizon_col: vec3<f32>,
    zenith_col: vec3<f32>,
    ground_bounce: vec3<f32>,
    sky_fill: vec3<f32>,
) -> vec4<f32> {
    let b1 = trace_scene_reflection_single(ro, rd, sun_l, horizon_col, zenith_col, ground_bounce, sky_fill, -1);
    if (b1.a == 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    var col = b1.rgb;
    if (b1.a >= 1.0) {
        let hit_idx = i32(b1.a - 0.5);
        let box_rough = clamp(camera.refl_box_color[hit_idx].a, 0.04, 1.0);
        // Subtle 2nd-bounce blend for glossy/mirror boxes reflecting other blocks & sky
        if (box_rough < 0.35) {
            let inv_m = camera.refl_box_inv[hit_idx];
            let ro_l = (inv_m * vec4<f32>(ro, 1.0)).xyz;
            let rd_l = (inv_m * vec4<f32>(rd, 0.0)).xyz;
            let tt = intersect_unit_box(ro_l, rd_l);
            if (tt.y > tt.x && tt.x > 0.015) {
                let p_hit = ro + rd * tt.x;
                let n_hit = box_hit_normal(ro_l + rd_l * tt.x, inv_m);
                let rd2 = reflect(rd, n_hit);
                let b2 = trace_scene_reflection_single(
                    p_hit + n_hit * 0.035,
                    rd2,
                    sun_l,
                    horizon_col,
                    zenith_col,
                    ground_bounce,
                    sky_fill,
                    hit_idx,
                );
                let bounce_col = select(
                    eval_sky_env(rd2, sun_l, horizon_col, zenith_col, ground_bounce, box_rough),
                    b2.rgb,
                    b2.a != 0.0,
                );
                let w = (1.0 - box_rough / 0.35) * 0.52;
                col = mix(col, bounce_col * mix(vec3<f32>(1.0), camera.refl_box_color[hit_idx].rgb, 0.35), w);
            }
        }
    }
    // Add crisp glowing highlights for Point Lights seen in the reflection
    let pl_count = i32(camera.debug_flags.y + 0.5);
    for (var i = 0; i < 4; i = i + 1) {
        if (i >= pl_count) {
            break;
        }
        let to_pl = camera.point_light_pos[i].xyz - ro;
        let t_proj = dot(to_pl, rd);
        if (t_proj > 0.1) {
            let perp = length(to_pl - rd * t_proj);
            let glow = exp(-perp * perp * 6.0) * camera.point_light_color[i].w * 1.4;
            col += camera.point_light_color[i].rgb * glow;
        }
    }
    return vec4<f32>(col, 1.0);
}

// Two levels of detail of a model share the pixels while one fades into the other. Opaque
// instances carry their share in the alpha of the instance color, starting at 1000.
fn fades_out(pixel: vec2<f32>, coverage: f32) -> bool {
    if (coverage < 1000.0) { return false; }
    // Interleaved gradient noise. Temporal antialiasing moves it every frame.
    let noise = fract(52.9829189 * fract(dot(floor(pixel), vec2<f32>(0.06711056, 0.00583715))) + camera.bounce_color[1].w);
    let high = floor(coverage / 1000.0);
    let low = coverage - high * 1000.0;
    return noise * 256.0 < low || noise * 256.0 >= high;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    if (fades_out(in.clip_position.xy, in.coverage)) { discard; }
    let geo_n = normalize(in.world_normal);
    let normal_dx = dpdx(geo_n);
    let normal_dy = dpdy(geo_n);
    var n = geo_n;
    if (maps.emission.w > 0.0) {
        if (is_cut_out(in.uv)) { discard; }
    }
    let albedo = in.color * select(vec3<f32>(1.0), textureSample(color_map, color_sampler, in.uv).rgb, maps.x > 0.5);
    let mr = select(vec2<f32>(1.0), textureSample(mr_map, mr_sampler, in.uv).bg, maps.y > 0.5);
    // A pixel on a thin polished edge covers many normals, which sparkles without this
    // (Tokuyoshi and Kaplanyan, "Improved Geometric Specular Antialiasing").
    let bend = dot(normal_dx, normal_dx) + dot(normal_dy, normal_dy);
    let smooth_roughness = clamp(in.pbr.x * mr.y, 0.04, 1.0);
    let roughness = pow(saturate(pow(smooth_roughness, 4.0) + min(0.5 * bend, 0.18)), 0.25);
    let metallic = clamp(in.pbr.y * mr.x, 0.0, 1.0);
    let sampled = textureSample(normal_map, normal_sampler, in.uv).xyz * 2.0 - 1.0;
    let dx = dpdx(in.world_pos);
    let dy = dpdy(in.world_pos);
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    if (maps.z > 0.5) {
        var t = in.tangent.xyz;
        var handedness = in.tangent.w;
        if (abs(handedness) < 0.5) {
            // Recover dP/du and dP/dv up to a common positive scale.
            let orientation = sign(uv_dx.x * uv_dy.y - uv_dx.y * uv_dy.x);
            t = (dx * uv_dy.y - dy * uv_dx.y) * orientation;
            let b = (dy * uv_dx.x - dx * uv_dy.x) * orientation;
            handedness = sign(dot(cross(geo_n, t), b));
        }
        t -= geo_n * dot(geo_n, t);
        if (dot(t, t) > 1e-20 && abs(handedness) > 0.5) {
            t = normalize(t);
            let b = cross(geo_n, t) * sign(handedness);
            let mapped = (t * sampled.x + b * sampled.y) * maps.w + geo_n * sampled.z;
            if (dot(mapped, mapped) > 1e-10) {
                n = normalize(mapped);
            }
        }
    }
    let mat_ao = clamp(in.pbr.z, 0.0, 1.0);
    let glow = maps.emission.rgb;
    let sheet = maps.transmission;
    let use_normal_map = in.pbr.w > 0.5;

    if (use_normal_map && maps.z < 0.5) {
        // Procedural tangent-free micro-relief bump perturbation for stone/metal surfaces
        let p = in.world_pos * 14.0;
        let bump = vec3<f32>(
            sin(p.y * 1.7 + p.z * 1.3),
            sin(p.z * 1.9 + p.x * 1.1),
            sin(p.x * 1.5 + p.y * 1.4),
        ) * 0.14;
        n = normalize(n + bump);
    }

    let l = normalize(-camera.sun_dir.xyz);
    let v = normalize(camera.camera_pos.xyz - in.world_pos);
    let ndotl = max(dot(n, l), 0.0);
    let ndotv = clamp(dot(n, v), 0.0, 1.0);

    // Hemisphere sky/ground irradiance
    let hemi = 0.5 * n.y + 0.5;
    let horizon_col = camera.sky_color.rgb * 2.2 + vec3<f32>(0.16, 0.21, 0.30) * camera.weather.w;
    let sky_fill = mix(vec3<f32>(0.06, 0.075, 0.10) * camera.weather.w, horizon_col + vec3<f32>(0.12, 0.16, 0.24) * camera.weather.w, hemi);

    var base_color = albedo;
    let is_ground = abs(in.world_normal.y) > 0.95 && abs(in.world_pos.y) < 0.15;

    if (!is_ground) {
        // Subtle architectural edge bevel (fades out on smooth/metallic mirrors)
        // Only built-in unit cubes have edges at 0.5; models use the same coordinates in meters.
        let ap = abs(in.local_pos);
        let edge_dist = max(max(min(ap.x, ap.y), min(ap.y, ap.z)), min(ap.x, ap.z));
        let edge_glow = smoothstep(0.46, 0.498, edge_dist) * step(max(ap.x, max(ap.y, ap.z)), 0.501);
        let bevel_strength = 0.35 * (1.0 - metallic * 0.85) * (0.35 + roughness * 0.65);
        base_color = mix(base_color, base_color * 1.16 + vec3<f32>(0.03), edge_glow * bevel_strength);
    }

    // Environment response is view-dependent, not dependent on the last direct light.
    let f0 = mix(vec3<f32>(0.04), base_color, metallic);
    let rough_fresnel = max(vec3<f32>(1.0 - roughness), f0);
    let fresnel_v = f0 + (rough_fresnel - f0) * pow(1.0 - ndotv, 5.0);

    // Analytical sky + sun + ground reflection for true mirror / chrome metallic look
    let refl = reflect(-v, n);
    let zenith_col = camera.sky_color.rgb * vec3<f32>(0.72, 0.90, 1.38) + vec3<f32>(0.04, 0.08, 0.16) * camera.weather.w;
    let ground_bounce = camera.ambient_color.rgb * 0.42 + vec3<f32>(0.04, 0.045, 0.055) * camera.weather.w;
    var env_radiance = eval_sky_env(refl, l, horizon_col, zenith_col, ground_bounce, roughness);

    // Real-time raytraced reflections of scene blocks & ground plane (2-bounce for mirror-to-mirror + shadows + point lights)
    if ((metallic > 0.05 || ndotv < 0.65) && roughness < 0.75) {
        let rt_refl = trace_scene_reflection(
            in.world_pos + n * 0.008,
            refl,
            l,
            horizon_col,
            zenith_col,
            ground_bounce,
            sky_fill,
        );
        if (rt_refl.a > 0.5) {
            let sharpness = pow(1.0 - roughness, 1.85);
            env_radiance = mix(env_radiance, rt_refl.rgb, sharpness);
        }
    }

    let contact_ao = surface_contact_visibility(in.world_pos, dx, dy);
    // AO approximates missing indirect visibility: it must not darken direct light.
    let map_shadow = sample_shadow_pcss(in.light_clip_pos, ndotl);
    var box_shadow = 1.0;
    let box_count_main = i32(camera.debug_flags.z + 0.5);
    if (ndotl > 0.001 && box_count_main > 0) {
        box_shadow = trace_box_shadow_soft(in.world_pos + geo_n * 0.035, l, -1, 12);
    }
    let shadow = min(map_shadow, box_shadow);
    let direct_shadow = min(shadow, surface_direct_contact_visibility(in.world_pos, dx, dy));
    let sunlight = direct_ggx(n, v, l, base_color, metallic, roughness) * camera.sun_color.rgb * direct_shadow;
    let ambient = compute_shadow_ambient(
        camera.ambient_color.rgb,
        sky_fill,
        shadow,
        ndotl,
        hemi,
        mat_ao * contact_ao,
    );
    let ibl_strength = mix(0.28, 1.0, metallic) * (1.0 - roughness * roughness * 0.35);
    // Boost neutral Fresnel rim on polished metals so mirror reflections pop crisply
    let mirror_clear = smoothstep(0.75, 1.0, metallic) * smoothstep(0.25, 0.04, roughness);
    let mirror_fresnel = mix(fresnel_v, mix(fresnel_v, vec3<f32>(1.0), 0.25 + 0.55 * pow(1.0 - ndotv, 3.0)), mirror_clear);
    let ibl_ao = mat_ao * mix(1.0, contact_ao, mix(0.85, 0.35, metallic));
    env_radiance += lamp_environment(in.world_pos, refl, roughness) * (1.0 - camera.weather.w);
    let ibl_spec = env_radiance * mirror_fresnel * ibl_strength * ibl_ao;
    let diffuse_indirect = base_color * ambient * (1.0 - metallic);
    var lit = sunlight + diffuse_indirect + ibl_spec;

    // The four atlas-backed local Point / Spot lights
    let pl_count = i32(camera.debug_flags.y + 0.5);
    for (var i = 0; i < 4; i = i + 1) {
        if (i >= pl_count) {
            break;
        }
        let pl_pos = camera.point_light_pos[i].xyz;
        let pl_range = max(camera.point_light_pos[i].w, 0.1);
        let pl_col = camera.point_light_color[i].rgb;
        let pl_intensity = camera.point_light_color[i].w;
        let to_light = pl_pos - in.world_pos;
        let d2 = dot(to_light, to_light);
        if (d2 < pl_range * pl_range) {
            let pl_l = to_light * inverseSqrt(max(d2, 1e-10));
            let incoming = pl_col * (pl_intensity * punctual_attenuation(d2, pl_range));
            lit += direct_ggx(n, v, pl_l, base_color, metallic, roughness) * incoming;
        }
    }

    lit += base_color * (1.0 - metallic) * lamp_bounce(in.world_pos, n) * (mat_ao * contact_ao);
    lit += glow;
    let thin = sheet.w * (1.0 - metallic);
    if (thin > 0.0) {
        // The transmitted share leaves the reflected lobe and appears on the far side.
        let through = sheet.rgb * (max(-dot(n, l), 0.0) * map_shadow) - base_color * (ndotl * direct_shadow);
        lit += thin * (through * camera.sun_color.rgb / 3.14159265 + (0.9 * sheet.rgb - base_color) * ambient);
        for (var i = 0; i < min(pl_count, 4); i = i + 1) {
            let power = lamp_power(i, in.world_pos);
            lit += thin * sheet.rgb * power.rgb * (max(-dot(n, power_dir(i, in.world_pos)), 0.0) / 3.14159265);
        }
    }

    // Atmospheric distance fog + seamless ground-to-horizon edge fade
    let dist = length(camera.camera_pos.xyz - in.world_pos);
    let dist_fog = clamp((dist - 12.0) / 46.0, 0.0, 1.0);
    var ground_edge_fade = 0.0;
    if (is_ground) {
        ground_edge_fade = smoothstep(8.5, 22.0, length(in.world_pos.xz));
    }
    let fog = max(dist_fog * dist_fog, ground_edge_fade);
    var final_rgb = mix(lit, horizon_col, fog);

    let mode = camera.debug_flags.x;
    if (mode > 6.5) {
        // The visibility applied to direct sun above, not N dot L or local lights.
        return vec4f(vec3f(direct_shadow), 1.0);
    } else if (mode > 5.5) {
        // Includes the actual ambient fallback when no probe solution is active.
        let energy = max(diffuse_indirect, vec3f(0.0));
        return vec4f(energy / (vec3f(1.0) + energy), 1.0);
    } else if (mode > 4.5) {
        // Inverse VP's X/Y directions span the camera plane for both projections.
        // No far-plane unprojection or subtraction of large world positions.
        let forward = -normalize(cross(camera.inv_view_proj[0].xyz, camera.inv_view_proj[1].xyz));
        let z = max(dot(in.world_pos - camera.camera_pos.xyz, forward), 0.0);
        return vec4f(vec3f(z / (z + 10.0)), 1.0);
    } else if (mode > 3.5) {
        // World-space normal visualization
        return vec4<f32>(n * 0.5 + 0.5, 1.0);
    } else if (mode > 2.5) {
        // Unlit albedo mode
        return vec4<f32>(albedo, 1.0);
    } else if (mode > 0.5) {
        let ap_w = abs(in.local_pos);
        let edge_d = max(max(min(ap_w.x, ap_w.y), min(ap_w.y, ap_w.z)), min(ap_w.x, ap_w.z));
        let fw = max(fwidth(edge_d), 0.002);
        let wire_alpha = smoothstep(0.5 - fw * 2.0, 0.5 - fw * 0.4, edge_d);
        if (mode < 1.5) {
            // Wireframe mode
            let wire_col = mix(vec3<f32>(0.08, 0.10, 0.13), vec3<f32>(0.25, 0.72, 0.98), wire_alpha);
            return vec4<f32>(wire_col, 1.0);
        } else {
            // Shaded+Wire mode
            final_rgb = mix(final_rgb, vec3<f32>(0.18, 0.65, 0.95), wire_alpha * 0.75);
        }
    }

    // Shaded geometry stays linear and unclipped until the final scene-wide resolve.
    if mode < 0.5 { return vec4<f32>(final_rgb, 1.0); }
    // Wire/debug overlays are authored in display-linear space; the resolve bypasses them.
    let mapped = (final_rgb * (2.51 * final_rgb + 0.03)) / (final_rgb * (2.43 * final_rgb + 0.59) + 0.14);
    return vec4<f32>(clamp(mapped, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

struct GridOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

struct GridFragOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@vertex
fn vs_grid(@builtin(vertex_index) idx: u32) -> GridOutput {
    // Fullscreen triangle covering [-1, 1]^2
    let x = f32((idx << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(idx & 2u) * 2.0 - 1.0;
    var out: GridOutput;
    out.clip_pos = vec4<f32>(x, y, 0.0, 1.0);
    out.ndc = vec2<f32>(x, y);
    return out;
}

@fragment
fn fs_grid(in: GridOutput) -> GridFragOutput {
    let near_p = camera.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let far_p = camera.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let ro = near_p.xyz / near_p.w;
    let far_w = far_p.xyz / far_p.w;
    let rd = normalize(far_w - ro);

    // Intersect analytical editor grid plane (y = 0.002, matching Ground Plane top face y = 0.0 without z-fighting)
    let grid_y = 0.002;
    let safe_denom = select(rd.y, select(-1e-6, 1e-6, rd.y >= 0.0), abs(rd.y) < 1e-6);
    let t = (grid_y - ro.y) / safe_denom;
    let world_p = ro + rd * max(t, 0.0);
    let coord = world_p.xz;
    let major_coord = coord * 0.1;

    // Screen-space derivatives computed strictly in uniform control flow (before any discard/branch)
    let fw_minor = max(fwidth(coord), vec2<f32>(1e-5));
    let fw_major = max(fwidth(major_coord), vec2<f32>(1e-5));

    // Per-axis anti-aliased 1m minor lines with Nyquist density fade (eliminates moire/shimmering)
    let minor_dist_x = abs(fract(coord.x - 0.5) - 0.5) / fw_minor.x;
    let minor_dist_z = abs(fract(coord.y - 0.5) - 0.5) / fw_minor.y;
    let minor_nyq_x = 1.0 - smoothstep(0.18, 0.46, fw_minor.x);
    let minor_nyq_z = 1.0 - smoothstep(0.18, 0.46, fw_minor.y);
    let minor_line = max(
        (1.0 - min(minor_dist_x, 1.0)) * minor_nyq_x,
        (1.0 - min(minor_dist_z, 1.0)) * minor_nyq_z,
    );

    // Per-axis anti-aliased 10m major lines with slightly bolder stroke
    let major_dist_x = abs(fract(major_coord.x - 0.5) - 0.5) / (fw_major.x * 1.35);
    let major_dist_z = abs(fract(major_coord.y - 0.5) - 0.5) / (fw_major.y * 1.35);
    let major_nyq_x = 1.0 - smoothstep(0.20, 0.48, fw_major.x);
    let major_nyq_z = 1.0 - smoothstep(0.20, 0.48, fw_major.y);
    let major_line = max(
        (1.0 - min(major_dist_x, 1.0)) * major_nyq_x,
        (1.0 - min(major_dist_z, 1.0)) * major_nyq_z,
    );

    // Subtle red X-axis (z = 0, running along X) and blue Z-axis (x = 0, running along Z) origin lines
    let x_axis_dist = abs(coord.y) / (fw_minor.y * 1.65);
    let z_axis_dist = abs(coord.x) / (fw_minor.x * 1.65);
    let x_axis_line = 1.0 - min(x_axis_dist, 1.0);
    let z_axis_line = 1.0 - min(z_axis_dist, 1.0);

    // Smooth exponential distance fade + gentle grazing attenuation (extends seamlessly to horizon, zero hard cutoff)
    let dist = length(world_p - ro);
    let radial_fade = exp(-length(coord) * 0.0025);
    let grazing = smoothstep(0.005, 0.055, abs(rd.y));
    let minor_fade = exp(-dist * 0.036) * grazing;
    let major_fade = exp(-dist * 0.011) * radial_fade * grazing;
    let axis_fade = exp(-dist * 0.008) * radial_fade * grazing;

    // Porter-Duff Over compositing (minor -> major -> X axis -> Z axis) converted back to straight alpha
    let minor_col = vec3<f32>(0.68, 0.73, 0.82);
    let major_col = vec3<f32>(0.88, 0.91, 0.96);
    let x_axis_col = vec3<f32>(0.88, 0.22, 0.20);
    let z_axis_col = vec3<f32>(0.22, 0.52, 0.92);

    let m_a = minor_line * 0.24 * minor_fade;
    var premul = minor_col * m_a;
    var out_a = m_a;

    let mj_a = major_line * 0.46 * major_fade;
    premul = major_col * mj_a + premul * (1.0 - mj_a);
    out_a = mj_a + out_a * (1.0 - mj_a);

    let x_a = x_axis_line * 0.76 * axis_fade;
    premul = x_axis_col * x_a + premul * (1.0 - x_a);
    out_a = x_a + out_a * (1.0 - x_a);

    let z_a = z_axis_line * 0.76 * axis_fade;
    premul = z_axis_col * z_a + premul * (1.0 - z_a);
    out_a = z_a + out_a * (1.0 - z_a);

    let out_col = premul / max(out_a, 1e-4);

    let clip = camera.view_proj * vec4<f32>(world_p, 1.0);
    let ndc_z = clip.z / max(clip.w, 1e-5);
    let valid_hit = (camera.debug_flags.w > 0.5)
        && (t > 0.0)
        && (abs(rd.y) >= 1e-6)
        && (ndc_z >= 0.0)
        && (ndc_z < 1.0)
        && (out_a > 0.002);

    if (!valid_hit) {
        discard;
    }

    var out: GridFragOutput;
    out.color = vec4<f32>(out_col, clamp(out_a, 0.0, 1.0));
    out.depth = clamp(ndc_z, 0.0, 1.0);
    return out;
}
