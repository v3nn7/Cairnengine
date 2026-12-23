// Numeric probe, linked after the real vertex functions for isolated checks only.
@group(0) @binding(2) var<storage, read> probe_plants: array<InstanceInput>;
@group(0) @binding(3) var<storage, read_write> probe_rows: array<vec4<f32>>;

@compute @workgroup_size(1)
fn check_foliage(@builtin(global_invocation_id) id: vec3<u32>) {
    let inst = probe_plants[id.x];
    let first = id.x * 8u;
    let root = inst.model_0.w;
    let height = 1.0 / inst.model_1.w;
    let center = root + height * 0.6;
    let base = foliage_bend(root, inst);
    let bend = foliage_bend(center, inst);
    let tip = foliage_bend(root + height, inst);
    let n = vec3<f32>(0.0, 0.0, 1.0);
    let frame = foliage_frame(n, vec4<f32>(0.0, 1.0, 0.0, -1.0), inst, bend);
    let empty = foliage_frame(n, vec4<f32>(0.0), inst, bend);
    let dy = height * 0.001;
    let a = center - dy;
    let b = center + dy;
    let lo = foliage_position(vec3<f32>(0.0, a, 0.0), inst, foliage_bend(a, inst));
    let hi = foliage_position(vec3<f32>(0.0, b, 0.0), inst, foliage_bend(b, inst));
    probe_rows[first] = vec4<f32>(base.offset, length(base.dy));
    probe_rows[first + 1u] = vec4<f32>(bend.offset, empty.tangent.w);
    probe_rows[first + 2u] = vec4<f32>(inst.model_1.xyz + bend.dy, 0.0);
    probe_rows[first + 3u] = (hi - lo) / (b - a);
    probe_rows[first + 4u] = vec4<f32>(frame.n, 0.0);
    probe_rows[first + 5u] = frame.tangent;
    probe_rows[first + 6u] = vec4<f32>(tip.offset, 0.0);
    probe_rows[first + 7u] = vec4<f32>(inst.model_1.xyz + tip.dy, 0.0);
}
