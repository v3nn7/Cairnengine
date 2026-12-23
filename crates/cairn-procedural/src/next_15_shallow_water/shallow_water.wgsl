// One CFL-limited Saint-Venant substep. Distinct source and destination buffers.
// Each vec4 stores (depth, discharge_x, discharge_z, bed_y). Depth -1 marks a wall.
struct Parameters {
    width: u32,
    rows: u32,
    dt_over_size: f32,
    pad: u32,
}

@group(0) @binding(0) var<uniform> params: Parameters;
@group(0) @binding(1) var<storage, read> current: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> next_state: array<vec4f>;

const G = 9.81;
const FILM = 1.0e-7;

fn load_cell(pos: vec2i) -> vec4f {
    if any(pos < vec2i(0)) || any(vec2u(pos) >= vec2u(params.width, params.rows)) {
        return vec4f(-1.0, 0.0, 0.0, 0.0);
    }
    return current[u32(pos.y) * params.width + u32(pos.x)];
}

fn velocity(c: vec4f) -> vec2f {
    if c.x <= FILM {
        return vec2f(0.0);
    }
    return c.yz / c.x;
}

// Gather the change in this cell from a face with outward unit normal n.
fn face(a: vec4f, b: vec4f, n: vec2f) -> vec3f {
    let va = velocity(a);
    let ua = dot(va, n);
    let ratio = params.dt_over_size;
    if b.x < 0.0 || (b.x == 0.0 && b.w - a.w >= a.x) {
        let speed = abs(ua) + sqrt(G * a.x);
        return vec3f(0.0, -ratio * dot(a.yz, n) * (ua + speed) * n);
    }

    let vb = velocity(b);
    let ub = dot(vb, n);
    let dz = b.w - a.w;
    let ha = max(0.0, a.x - max(0.0, dz));
    let hb = max(0.0, b.x - max(0.0, -dz));
    let speed = max(abs(ua) + sqrt(G * ha), abs(ub) + sqrt(G * hb));
    let from_a = 0.5 * ratio * ha * (speed + ua);
    let from_b = 0.5 * ratio * hb * (speed - ub);
    let impulse = 0.25 * ratio * G * (ha - hb) * (ha + hb);
    return vec3f(from_b - from_a, from_b * vb - from_a * va + impulse * n);
}

@compute @workgroup_size(8, 8, 1)
fn advance_water(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= params.width || id.y >= params.rows {
        return;
    }
    let i = id.y * params.width + id.x;
    let a = current[i];
    if a.x < 0.0 {
        next_state[i] = a;
        return;
    }

    let p = vec2i(id.xy);
    var state = a.xyz;
    state += face(a, load_cell(p + vec2i(-1, 0)), vec2f(-1.0, 0.0));
    state += face(a, load_cell(p + vec2i(1, 0)), vec2f(1.0, 0.0));
    state += face(a, load_cell(p + vec2i(0, -1)), vec2f(0.0, -1.0));
    state += face(a, load_cell(p + vec2i(0, 1)), vec2f(0.0, 1.0));
    if state.x <= FILM {
        state = vec3f(state.x, 0.0, 0.0);
    }
    next_state[i] = vec4f(state, a.w);
}
