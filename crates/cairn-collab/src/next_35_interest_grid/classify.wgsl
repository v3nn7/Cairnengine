// Optional local interest diagnostics. Input uses the CPU-selected hysteresis radius.
// Bind the live slice of each buffer. Each lane owns one result, with no atomics.
struct Candidate {
    position_pin: vec4<f32>,
    center_radius: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> candidates: array<Candidate>;
@group(0) @binding(1) var<storage, read_write> visible: array<u32>;

@compute @workgroup_size(64)
fn classify(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= arrayLength(&candidates) || i >= arrayLength(&visible) {
        return;
    }
    let sample = candidates[i];
    let offset = sample.position_pin.xyz - sample.center_radius.xyz;
    let radius = sample.center_radius.w;
    let inside = dot(offset, offset) <= radius * radius;
    visible[i] = select(0u, 1u, inside || sample.position_pin.w != 0.0);
}
