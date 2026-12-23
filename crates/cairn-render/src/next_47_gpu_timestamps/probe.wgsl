// Headless test workload. Profiling production passes requires no shader changes.
@group(0) @binding(0) var<storage, read_write> output: array<f32>;

@compute @workgroup_size(64)
fn probe(@builtin(global_invocation_id) id: vec3<u32>) {
    var value = f32(id.x) * 0.001;
    for (var i = 0u; i < 32u; i++) {
        value = sin(value + 0.25);
    }
    output[id.x] = value;
}
