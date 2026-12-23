// One thread per joint. Shared bodies are read-only across all workgroups.
struct Pose {
    center: vec4f,
    rotation: vec4f, // xyzw
}

struct Link {
    a: u32,
    b: u32,
    flags: u32,
    rest: f32,
    anchor_a: vec4f, // w = position tolerance
    anchor_b: vec4f, // w = angle tolerance
    axis_a: vec4f,   // w = lower stop, or whole quaternion for a weld
    axis_b: vec4f,   // w = upper stop
    ref_a: vec4f,
    ref_b: vec4f,
}

@group(0) @binding(0) var<storage, read> poses: array<Pose>;
@group(0) @binding(1) var<storage, read> links: array<Link>;
@group(0) @binding(2) var<storage, read_write> residuals: array<vec4f>;

fn rotate(q: vec4f, v: vec3f) -> vec3f {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn product(a: vec4f, b: vec4f) -> vec4f {
    return vec4f(a.w * b.xyz + b.w * a.xyz + cross(a.xyz, b.xyz),
                 a.w * b.w - dot(a.xyz, b.xyz));
}

@compute @workgroup_size(64)
fn measure_joints(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= arrayLength(&links) || i >= arrayLength(&residuals) {
        return;
    }
    let j = links[i];
    if j.a == j.b || j.a >= arrayLength(&poses) || j.b >= arrayLength(&poses) {
        residuals[i] = vec4f(0.0, 0.0, 0.0, -1.0);
        return;
    }
    let a = poses[j.a];
    let b = poses[j.b];
    var position = 0.0;
    var alignment = 0.0;
    var limit = 0.0;
    if (j.flags & 1u) != 0u {
        let pa = a.center.xyz + rotate(a.rotation, j.anchor_a.xyz);
        let pb = b.center.xyz + rotate(b.rotation, j.anchor_b.xyz);
        position = abs(distance(pa, pb) - j.rest);
    }
    if (j.flags & 8u) != 0u {
        let expected = product(a.rotation, j.axis_a);
        let delta = product(b.rotation, vec4f(-expected.xyz, expected.w));
        alignment = 2.0 * atan2(length(delta.xyz), abs(delta.w));
    }
    if (j.flags & 6u) != 0u {
        let u = normalize(rotate(a.rotation, j.axis_a.xyz));
        if (j.flags & 2u) != 0u {
            let v = rotate(b.rotation, j.axis_b.xyz);
            alignment = atan2(length(cross(u, v)), dot(u, v));
        }
        if (j.flags & 4u) != 0u {
            let ra = rotate(a.rotation, j.ref_a.xyz);
            let rb = rotate(b.rotation, j.ref_b.xyz);
            let x = ra - u * dot(u, ra);
            let y = rb - u * dot(u, rb);
            var twist = 0.0;
            if dot(x, x) > 0.0 && dot(y, y) > 0.0 {
                twist = atan2(dot(cross(x, y), u), dot(x, y));
            }
            limit = abs(twist - clamp(twist, j.axis_a.w, j.axis_b.w));
        }
    }
    let ok = position <= j.anchor_a.w && max(alignment, limit) <= j.anchor_b.w;
    residuals[i] = vec4f(position, alignment, limit, select(0.0, 1.0, ok));
}
