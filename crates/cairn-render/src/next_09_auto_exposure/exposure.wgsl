// Two ordered dispatches over Cairn's unexposed, scene-linear HDR attachment.
struct Frame {
    post: vec4f,     // existing Params: manual gain, AA, encode_srgb, padding
    limits: vec4f,   // low rank, high rank, min automatic EV, max automatic EV
    timing: vec4f,   // brighten weight, darken weight, log2(middle gray), unused
}

struct History {
    post: vec4f,     // first 16 bytes become the uniform of the existing resolve
    ev: f32,
    initialized: u32,
    samples: u32,
    target_ev: f32,
}

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>, 256>;
@group(0) @binding(2) var<uniform> frame: Frame;
@group(0) @binding(3) var<storage, read_write> history: History;

// WGSL zero-initializes workgroup storage. Only nonempty bins need global atomics.
var<workgroup> tile: array<atomic<u32>, 256>;

@compute @workgroup_size(16, 16)
fn histogram(@builtin(global_invocation_id) id: vec3u,
             @builtin(local_invocation_index) lane: u32) {
    if all(id.xy < textureDimensions(scene)) {
        let rgb = textureLoad(scene, vec2i(id.xy), 0).rgb;
        // Exclude NaN/Inf by exponent bits before doing any arithmetic.
        let exponents = bitcast<vec3u>(rgb) & vec3u(0x7f800000u);
        if all(exponents != vec3u(0x7f800000u)) {
            let y = dot(max(rgb, vec3f(0.0)), vec3f(0.2126, 0.7152, 0.0722));
            if y > 0.0 {
                let index = u32(clamp(log2(y) * 8.0 + 128.5, 0.0, 255.0));
                atomicAdd(&tile[index], 1u);
            }
        }
    }
    // Include out-of-bounds lanes on the right/bottom partial tiles.
    workgroupBarrier();
    let count = atomicLoad(&tile[lane]);
    if count > 0u {
        atomicAdd(&bins[lane], count);
    }
}

var<workgroup> ranks: array<u32, 256>;
var<workgroup> weighted: array<f32, 256>;

@compute @workgroup_size(256)
fn adapt(@builtin(local_invocation_index) lane: u32) {
    let count = atomicLoad(&bins[lane]);
    ranks[lane] = count;
    workgroupBarrier();

    // Inclusive scan. All reads of the previous step finish before any writes.
    for (var stride = 1u; stride < 256u; stride *= 2u) {
        var extra = 0u;
        if lane >= stride {
            extra = ranks[lane - stride];
        }
        workgroupBarrier();
        ranks[lane] += extra;
        workgroupBarrier();
    }
    let total = ranks[255u];
    let low = f32(total) * frame.limits.x;
    let high = f32(total) * frame.limits.y;
    let begin = f32(ranks[lane] - count);
    let end = f32(ranks[lane]);
    let retained = max(0.0, min(end, high) - max(begin, low));
    weighted[lane] = retained * ((f32(lane) - 128.0) * 0.125);
    workgroupBarrier();

    for (var stride = 128u; stride > 0u; stride /= 2u) {
        if lane < stride {
            weighted[lane] += weighted[lane + stride];
        }
        workgroupBarrier();
    }

    if lane == 0u {
        let min_ev = frame.limits.z;
        let max_ev = frame.limits.w;
        history.samples = total;
        if history.initialized != 0u {
            history.ev = clamp(history.ev, min_ev, max_ev);
        }
        if total > 0u {
            let mean = weighted[0] / (high - low);
            let goal = clamp(frame.timing.z - mean, min_ev, max_ev);
            history.target_ev = goal;
            if history.initialized == 0u {
                history.ev = goal;
                history.initialized = 1u;
            } else {
                let weight = select(frame.timing.y, frame.timing.x, goal > history.ev);
                history.ev = clamp(history.ev + (goal - history.ev) * weight, min_ev, max_ev);
            }
        }
        // Keep manual compensation outside the time filter and use PostFx's
        // existing +/-16 EV range. The remaining resolve parameters pass through.
        let gain = clamp(frame.post.x * exp2(history.ev), 1.0 / 65536.0, 65536.0);
        history.post = vec4f(gain, frame.post.yzw);
    }
}
