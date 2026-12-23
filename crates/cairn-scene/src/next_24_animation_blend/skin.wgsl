// Pre-skin before both shadow and main passes. Scalar arrays preserve the
// renderer's two tightly packed 24-byte vertex streams (vec3 would add padding).
struct Vertex {
    position: array<f32, 3>,
    normal: array<f32, 3>,
}
struct Surface {
    uv: array<f32, 2>,
    tangent: array<f32, 4>,
}
struct Influence {
    joints: vec4<u32>,
    weights: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(1) var<storage, read> surfaces: array<Surface>;
@group(0) @binding(2) var<storage, read> influences: array<Influence>;
@group(0) @binding(3) var<storage, read> palette: array<mat4x4<f32>>;
@group(0) @binding(4) var<storage, read_write> posed_vertices: array<Vertex>;
@group(0) @binding(5) var<storage, read_write> posed_surfaces: array<Surface>;

fn unit_or(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let len2 = dot(v, v);
    if (len2 > 1e-20 && len2 < 3.4028234e38) {
        return v * inverseSqrt(len2);
    }
    return fallback;
}

@compute @workgroup_size(64)
fn skin_pose(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= arrayLength(&vertices) || i >= arrayLength(&surfaces)
        || i >= arrayLength(&posed_vertices) || i >= arrayLength(&posed_surfaces)) {
        return;
    }
    let v = vertices[i];
    let s = surfaces[i];
    var inf: Influence;
    if (i < arrayLength(&influences)) {
        inf = influences[i];
    }

    // Ignore missing joints and renormalize surviving influences.
    var weights = vec4<f32>(0.0);
    for (var k = 0u; k < 4u; k++) {
        let w = inf.weights[k];
        if (inf.joints[k] < arrayLength(&palette) && w > 0.0 && w <= 3.4028234e38) {
            weights[k] = w;
        }
    }
    let peak = max(max(weights.x, weights.y), max(weights.z, weights.w));
    if (peak <= 0.0) {
        posed_vertices[i] = v;
        posed_surfaces[i] = s;
        return;
    }
    weights /= peak;
    weights /= dot(weights, vec4<f32>(1.0));
    // These weights are per-vertex influences, after CPU clip blending in local TRS.
    var skin: mat4x4<f32>;
    for (var k = 0u; k < 4u; k++) {
        if (weights[k] > 0.0) {
            skin += palette[inf.joints[k]] * weights[k];
        }
    }
    let p = (skin * vec4<f32>(v.position[0], v.position[1], v.position[2], 1.0)).xyz;
    let linear = mat3x3<f32>(skin[0].xyz, skin[1].xyz, skin[2].xyz);
    let cof = mat3x3<f32>(cross(linear[1], linear[2]), cross(linear[2], linear[0]),
                          cross(linear[0], linear[1]));
    let parity = select(1.0, -1.0, dot(linear[0], cof[0]) < 0.0);
    let n0 = vec3<f32>(v.normal[0], v.normal[1], v.normal[2]);
    let n = unit_or((cof * n0) * parity, unit_or(n0, vec3<f32>(0.0, 1.0, 0.0)));
    let t0 = linear * vec3<f32>(s.tangent[0], s.tangent[1], s.tangent[2]);
    let axis = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
    let t = unit_or(t0 - n * dot(n, t0), normalize(cross(axis, n)));

    posed_vertices[i] = Vertex(array(p.x, p.y, p.z), array(n.x, n.y, n.z));
    posed_surfaces[i] = Surface(s.uv, array(t.x, t.y, t.z, s.tangent[3] * parity));
}
