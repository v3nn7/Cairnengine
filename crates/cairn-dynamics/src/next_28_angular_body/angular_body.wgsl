// Read-only companion of AngularBody::gpu_lanes. No bindings or entry points:
// the caller selects its storage slot and supplies the matching linear state.
struct AngularBodyGpu {
    rotation: vec4<f32>,        // unit quaternion, xyzw, body to world
    momentum: vec4<f32>,        // world angular momentum about COM, w = 0
    inverse_inertia: vec4<f32>, // diagonal in principal axes, w = 0
}

fn cairn_angular_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn cairn_angular_world_position(
    body: AngularBodyGpu, center: vec3<f32>, local_offset: vec3<f32>
) -> vec3<f32> {
    return center + cairn_angular_rotate(body.rotation, local_offset);
}

fn cairn_angular_inverse_inertia(body: AngularBodyGpu, v: vec3<f32>) -> vec3<f32> {
    let q = body.rotation;
    let local_v = cairn_angular_rotate(vec4<f32>(-q.xyz, q.w), v);
    return cairn_angular_rotate(q, local_v * body.inverse_inertia.xyz);
}

fn cairn_angular_velocity(body: AngularBodyGpu) -> vec3<f32> {
    return cairn_angular_inverse_inertia(body, body.momentum.xyz);
}

// r is the world-space lever from COM, not a local vertex or world position.
fn cairn_angular_point_velocity(
    body: AngularBodyGpu, linear_velocity: vec3<f32>, r: vec3<f32>
) -> vec3<f32> {
    return linear_velocity + cross(cairn_angular_velocity(body), r);
}

// Rotational contribution only. Add the linear inverse mass separately.
fn cairn_angular_inverse_mass(
    body: AngularBodyGpu, r: vec3<f32>, direction: vec3<f32>
) -> f32 {
    let axis = cross(r, direction);
    return max(0.0, dot(axis, cairn_angular_inverse_inertia(body, axis)));
}
