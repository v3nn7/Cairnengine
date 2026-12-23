// Local bind-pose data is immutable. The palette already includes inverse binds
// and inverse mesh transform (cairn_scene::SkinSampler).
struct BindVertex {
    position: vec3f,
    u: f32,
    normal: vec3f,
    v: f32,
    tangent: vec4f,
    joints: vec4u,
    weights: vec4f,
}

// vec3f pairs would have a 32-byte storage stride. The renderer expects 24.
struct Vertex {
    position_xy: vec2f,
    position_z_normal_x: vec2f,
    normal_yz: vec2f,
}
struct UvTangent {
    uv: vec2f,
    tangent_xy: vec2f,
    tangent_zw: vec2f,
}

@group(0) @binding(0) var<storage, read> palette: array<mat4x4f>;
@group(0) @binding(1) var<storage, read> rest: array<BindVertex>;
@group(0) @binding(2) var<storage, read_write> vertices: array<Vertex>;
@group(0) @binding(3) var<storage, read_write> uv_tangents: array<UvTangent>;

// Match skinning::compute_normal_matrix per joint, including singular scale.
fn transform_normal(m: mat3x3f, n: vec3f) -> vec3f {
    let x = cross(m[1], m[2]);
    let det = dot(x, m[0]);
    if abs(det) <= 1e-6 {
        return n;
    }
    let cofactor = mat3x3f(x, cross(m[2], m[0]), cross(m[0], m[1]));
    return (cofactor * n) / det;
}

@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= arrayLength(&rest) {
        return;
    }
    let src = rest[i];
    var p = vec3f(0.0);
    var n = vec3f(0.0);
    var linear = mat3x3f();
    // BindVertex::pack normalizes valid weights once during upload.
    var weighted = false;
    for (var slot = 0u; slot < 4u; slot++) {
        let w = src.weights[slot];
        let joint = src.joints[slot];
        if w > 0.0 && joint < arrayLength(&palette) {
            let m = palette[joint];
            let basis = mat3x3f(m[0].xyz, m[1].xyz, m[2].xyz);
            p += (m * vec4f(src.position, 1.0)).xyz * w;
            n += transform_normal(basis, src.normal) * w;
            linear += basis * w;
            weighted = true;
        }
    }

    var t = src.tangent;
    if weighted {
        let tangent = linear * t.xyz;
        // A zero handedness selects the main shader's derivative-based frame.
        t = vec4f(0.0);
        if dot(tangent, tangent) > 1e-20 {
            t = vec4f(normalize(tangent), src.tangent.w * sign(determinant(linear)));
        }
    } else {
        p = src.position;
        n = src.normal;
    }
    // Opposing rotations can cancel. Keep a usable normal for vs_main.
    if dot(n, n) <= 1e-20 {
        n = src.normal;
    }
    n = normalize(n);
    vertices[i] = Vertex(p.xy, vec2f(p.z, n.x), n.yz);
    uv_tangents[i] = UvTangent(vec2f(src.u, src.v), t.xy, t.zw);
}
