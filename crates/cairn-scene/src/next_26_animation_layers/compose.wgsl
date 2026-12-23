// One invocation per local node. The hierarchy is resolved after this pass.
struct LocalTrs {
    translation: vec4<f32>,
    rotation: vec4<f32>,
    scale: vec4<f32>,
}

struct LayerOp {
    value: LocalTrs,
    // Separate weights allow a sparse rotation-only layer to preserve T and S.
    weights: vec4<f32>,
}

@group(0) @binding(0) var<storage, read_write> locals: array<LocalTrs>;
@group(0) @binding(1) var<storage, read> operations: array<LayerOp>;

fn quat_mul(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(
        a.w * b.xyz + b.w * a.xyz + cross(a.xyz, b.xyz),
        a.w * b.w - dot(a.xyz, b.xyz)
    );
}

fn shortest_arc(a: vec4<f32>, b: vec4<f32>, weight: f32) -> vec4<f32> {
    let d = dot(a, b);
    let end = select(b, -b, d < 0.0);
    let cosine = min(1.0, abs(d));
    if cosine > 0.99999 {
        return normalize(mix(a, end, weight));
    }
    let theta = acos(cosine);
    return normalize(a * sin((1.0 - weight) * theta) + end * sin(weight * theta));
}

@compute @workgroup_size(64)
fn compose_locals(@builtin(global_invocation_id) gid: vec3<u32>) {
    let nodes = arrayLength(&locals);
    if gid.x >= nodes {
        return;
    }
    let count = arrayLength(&operations);
    if count % nodes != 0u {
        return;
    }
    var pose = locals[gid.x];
    for (var i = gid.x; i < count; i += nodes) {
        let op = operations[i];
        let w = op.weights;
        let additive = w.w != 0.0;
        if w.x > 0.0 {
            if additive {
                pose.translation += w.x * op.value.translation;
            } else {
                pose.translation = mix(pose.translation, op.value.translation, w.x);
            }
        }
        if w.y > 0.0 {
            let q = normalize(pose.rotation);
            if additive {
                let delta = shortest_arc(vec4<f32>(0.0, 0.0, 0.0, 1.0), op.value.rotation, w.y);
                pose.rotation = normalize(quat_mul(q, delta));
            } else {
                pose.rotation = shortest_arc(q, op.value.rotation, w.y);
            }
        }
        if w.z > 0.0 {
            if additive {
                let ratio = mix(vec3<f32>(1.0), op.value.scale.xyz, w.z);
                pose.scale = vec4<f32>(pose.scale.xyz * ratio, 0.0);
            } else {
                pose.scale = mix(pose.scale, op.value.scale, w.z);
            }
        }
    }
    locals[gid.x] = pose;
}
