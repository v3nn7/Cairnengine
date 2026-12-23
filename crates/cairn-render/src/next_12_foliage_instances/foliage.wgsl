// Append to shader.wgsl. Rows are FoliageWindConfig::to_gpu_uniform, in order.
struct FoliageWind {
    dir_strength: vec4<f32>,
    gust: vec4<f32>,
    freq_amp: vec4<f32>,
    misc: vec4<f32>,
}
@group(0) @binding(1) var<uniform> foliage_wind: FoliageWind;

// Same smoothed periodic triangle and travelling gusts as foliage_wind.rs.
// Sample once at the plant's root, so no derivative of the gust field is omitted.
fn foliage_wave(cycles: f32) -> f32 {
    let u = abs(fract(cycles + 0.5) * 2.0 - 1.0);
    return u * u * (3.0 - 2.0 * u);
}

fn foliage_gust(root: vec2<f32>, dir: vec2<f32>, time: f32) -> f32 {
    let g = foliage_wind.gust;
    let secondary = dir * 0.8 + vec2<f32>(-dir.y, dir.x) * 0.6;
    let a = foliage_wave((dot(root, dir) - g.x * time) / g.y);
    let b = foliage_wave((dot(root, secondary) - 1.27 * g.x * time) / (0.53 * g.y));
    return pow(clamp(mix(a, b, 0.5 * g.w), 0.0, 1.0), g.z);
}

struct FoliageBend {
    offset: vec3<f32>,
    dy: vec3<f32>, // d(world offset)/d(local y)
}

fn foliage_bend(y: f32, inst: InstanceInput) -> FoliageBend {
    let root_y = inst.model_0.w;
    let inv_height = inst.model_1.w;
    let seed = inst.model_2.w;
    let flex = inst.model_3.w;
    let w = foliage_wind.dir_strength;
    let misc = foliage_wind.misc;
    let h = clamp((y - root_y) * inv_height, 0.0, 1.0);
    if (h == 0.0 || flex == 0.0 || misc.z <= 0.0 || w.z + w.w <= 0.0 || all(w.xy == vec2<f32>(0.0))) {
        return FoliageBend(vec3<f32>(0.0), vec3<f32>(0.0));
    }

    let time = misc.w;
    let f = foliage_wind.freq_amp;
    let root = inst.model_3.xz + inst.model_1.xz * root_y;
    let gust = foliage_gust(root, w.xy, time);
    let force = (w.z + w.w * gust) * flex;
    let dir = vec3<f32>(w.x, 0.0, w.y);
    let side = vec3<f32>(-w.y, 0.0, w.x);
    let t = time * f.x + seed * 1.73;
    let main = 0.44 + 0.56 * foliage_wave(t);
    let across = 0.14 * (2.0 * foliage_wave(t * 0.67 + 0.31) - 1.0);
    var sway = (dir * main + side * across) * force;

    // Height-only branch and leaf response for meshes without painted weights.
    // Displacement must agree across UV and hard-normal seams.
    let branch = (2.0 * foliage_wave(time * f.y + seed * 3.17) - 1.0) * f.w;
    let flutter = (2.0 * foliage_wave(time * f.z + seed * 5.13) - 1.0) * misc.x;
    var detail = (dir * branch + side * flutter) * flex * (0.35 + 0.65 * gust);

    // Keep lateral motion parallel to local XZ, including on tilted or mirrored
    // terrain. Limit the downward derivative to 80% of the projected growth axis
    // so even short blades in storm presets cannot fold through their roots.
    let axis = normalize(cross(inst.model_2.xyz, inst.model_0.xyz));
    let up = axis * sign(dot(axis, inst.model_1.xyz));
    let height = dot(up, inst.model_1.xyz) / inv_height;
    sway -= up * dot(up, sway);
    detail -= up * dot(up, detail);
    let drop = min(0.2 * height, misc.y * dot(sway, sway) * flex);
    let crown = detail - up * drop;

    // Constant over this instance. Keeps the analytic derivative exact after
    // clamping and bounds the whole canopy by misc.z for chunk culling.
    let gain = min(1.0, misc.z / max(length(sway) + length(crown), 1e-12));
    let h2 = h * h;
    return FoliageBend(
        (sway + crown * h2) * (gain * h2),
        (sway + crown * (2.0 * h2)) * (2.0 * gain * h * inv_height)
    );
}

fn foliage_position(p: vec3<f32>, inst: InstanceInput, bend: FoliageBend) -> vec4<f32> {
    let model = mat3x3<f32>(inst.model_0.xyz, inst.model_1.xyz, inst.model_2.xyz);
    return vec4<f32>(model * p + inst.model_3.xyz + bend.offset, 1.0);
}

struct FoliageFrame {
    n: vec3<f32>,
    tangent: vec4<f32>,
}

fn foliage_frame(n: vec3<f32>, tangent: vec4<f32>, inst: InstanceInput, bend: FoliageBend) -> FoliageFrame {
    // J = M + [0, dOffset/dy, 0]. Transform normals by J^-T and tangents by J.
    let x = inst.model_0.xyz;
    let y = inst.model_1.xyz + bend.dy;
    let z = inst.model_2.xyz;
    let cof = mat3x3<f32>(cross(y, z), cross(z, x), cross(x, y));
    let orientation = sign(dot(y, cof[1]));
    let local_n = select(vec3<f32>(0.0, 1.0, 0.0), n, dot(n, n) > 1e-20);
    let normal = normalize((cof * local_n) * orientation);
    let t = mat3x3<f32>(x, y, z) * tangent.xyz;
    let projected = t - normal * dot(normal, t);
    // w=0 requests the existing fragment shader's UV-derivative fallback.
    let hand = select(0.0, tangent.w * orientation, dot(projected, projected) > 1e-20);
    return FoliageFrame(normal, vec4<f32>(projected, hand));
}

@vertex
fn vs_foliage(vert: VertexInput, inst: InstanceInput,
              @location(8) uv: vec2<f32>, @location(9) tangent: vec4<f32>) -> VertexOutput {
    let bend = foliage_bend(vert.position.y, inst);
    let pos = foliage_position(vert.position, inst, bend);
    let frame = foliage_frame(vert.normal, tangent, inst, bend);
    var out: VertexOutput;
    out.clip_position = camera.view_proj * pos;
    out.world_pos = pos.xyz;
    out.world_normal = frame.n;
    out.local_pos = vert.position;
    out.color = inst.color.rgb;
    out.light_clip_pos = camera.light_view_proj * pos;
    out.pbr = inst.pbr;
    out.uv = uv;
    out.tangent = frame.tangent;
    return out;
}

@vertex
fn vs_foliage_shadow(vert: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    let bend = foliage_bend(vert.position.y, inst);
    return camera.light_view_proj * foliage_position(vert.position, inst, bend);
}

// Matches the input of geom_fs in contact_visibility.wgsl.
struct FoliageContact {
    @builtin(position) pos: vec4<f32>,
    @location(0) normal: vec3<f32>,
}

@vertex
fn vs_foliage_contact(vert: VertexInput, inst: InstanceInput) -> FoliageContact {
    let bend = foliage_bend(vert.position.y, inst);
    let pos = foliage_position(vert.position, inst, bend);
    let frame = foliage_frame(vert.normal, vec4<f32>(0.0), inst, bend);
    return FoliageContact(camera.view_proj * pos, frame.n);
}
