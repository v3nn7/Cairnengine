// Dense ping-pong pools. Only the current live prefix is ever read or drawn.
struct Particle {
    position: vec3f,
    size: f32,
    color: vec4f,
    velocity: vec3f,
    lifetime: f32,
    age: f32,
    owner: u32,
    padding: vec2u,
}

struct Emitter {
    origin_life: vec4f,
    extents_life: vec4f,
    forward_cos: vec4f,
    gravity_drag: vec4f,
    wind_speed: vec4f,
    sizes_speed_fade: vec4f,
    plane: vec4f,
    limits: vec4u, // live cap, demand, discard previous, gradient length
    random: vec4u, // seed low/high and first request index
    colors: array<vec4f, 8>,
    times: array<f32, 8>,
}

struct Frame {
    dt: f32,
    spawn_budget: u32,
    first: u32,
    capacity: u32,
    emitters: array<Emitter>,
}

struct Slot {
    live: atomic<u32>,
    end: u32,
}

struct Counts {
    vertex_count: u32,
    instances: atomic<u32>,
    first_vertex: u32,
    first_instance: u32,
    survived: u32,
    spawned: u32,
    dropped_requests: u32,
    reserved: u32,
    slots: array<Slot>,
}

@group(0) @binding(0) var<storage, read> frame: Frame;
@group(0) @binding(1) var<storage, read> previous: array<Particle>;
@group(0) @binding(2) var<storage, read> previous_draw: vec4u;
@group(0) @binding(3) var<storage, read_write> particles: array<Particle>;
@group(0) @binding(4) var<storage, read_write> counts: Counts;
// Bound only to allocate. Never bound for storage during either indirect dispatch.
@group(0) @binding(5) var<storage, read_write> dispatches: array<u32, 6>;

fn constrain(p: ptr<function, Particle>, plane: vec2f) {
    if plane.y >= 0.0 && (*p).position.y <= plane.x {
        (*p).position.y = plane.x;
        if (*p).velocity.y < 0.0 {
            (*p).velocity.y *= -plane.y;
        }
    }
}

fn gradient(slot: u32, t: f32) -> vec4f {
    let last = frame.emitters[slot].limits.w - 1u;
    if t <= frame.emitters[slot].times[0] {
        return frame.emitters[slot].colors[0];
    }
    if t >= frame.emitters[slot].times[last] {
        return frame.emitters[slot].colors[last];
    }
    for (var i = 1u; i <= last; i++) {
        let b = frame.emitters[slot].times[i];
        if t <= b {
            let a = frame.emitters[slot].times[i - 1u];
            if b - a <= 1e-6 { return frame.emitters[slot].colors[i]; }
            return mix(frame.emitters[slot].colors[i - 1u], frame.emitters[slot].colors[i],
                       clamp((t - a) / (b - a), 0.0, 1.0));
        }
    }
    return frame.emitters[slot].colors[last];
}

@compute @workgroup_size(64)
fn update(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= previous_draw.y { return; }
    var p = previous[id.x];
    let slot = p.owner;
    let limits = frame.emitters[slot].limits;
    p.age += frame.dt;
    if limits.z != 0u || p.age >= p.lifetime { return; }

    // A lowered per-emitter limit takes effect this step, even on survivors.
    let rank = atomicAdd(&counts.slots[slot].live, 1u);
    if rank >= limits.x { return; }

    let g = frame.emitters[slot].gravity_drag;
    let drag = max(1.0 - g.w * frame.dt, 0.0);
    p.velocity = (p.velocity + g.xyz * frame.dt) * drag
               + frame.emitters[slot].wind_speed.xyz * (1.0 - drag);
    p.position += p.velocity * frame.dt;
    constrain(&p, frame.emitters[slot].plane.xy);
    let t = clamp(p.age / p.lifetime, 0.0, 1.0);
    let sizes = frame.emitters[slot].sizes_speed_fade;
    p.size = mix(sizes.x, sizes.y, t);
    p.color = gradient(slot, t);
    p.color.a *= 1.0 - sizes.w * t;
    let index = atomicAdd(&counts.instances, 1u);
    particles[index] = p;
}

// Separate dispatch: every surviving particle has reserved exactly one destination.
// This bounded scan assigns disjoint ranges in the free tail, rotating priority.
@compute @workgroup_size(1)
fn allocate() {
    let survived = atomicLoad(&counts.instances);
    let budget = min(frame.spawn_budget, frame.capacity - survived);
    let n = arrayLength(&frame.emitters);
    var spawned = 0u;
    var dropped = 0u;
    for (var i = 0u; i < n; i++) {
        let slot = (frame.first + i) % n;
        let limits = frame.emitters[slot].limits;
        let live = min(atomicLoad(&counts.slots[slot].live), limits.x);
        let grant = min(min(limits.y, limits.x - live), budget - spawned);
        spawned += grant;
        dropped += min(0xffffffffu - dropped, limits.y - grant);
        atomicStore(&counts.slots[slot].live, live + grant);
        counts.slots[slot].end = spawned;
    }
    counts.vertex_count = 6u;
    // first_vertex and first_instance were zeroed with the rest of the counters.
    atomicStore(&counts.instances, survived + spawned);
    counts.survived = survived;
    counts.spawned = spawned;
    counts.dropped_requests = dropped;
    dispatches[0] = (survived + spawned + 63u) / 64u; // next update
    dispatches[1] = 1u;
    dispatches[2] = 1u;
    dispatches[3] = (spawned + 63u) / 64u; // this step's births
    dispatches[4] = 1u;
    dispatches[5] = 1u;
}

fn hash32(v: u32) -> u32 {
    var x = (v ^ (v >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return x ^ (x >> 16u);
}

fn sample01(state: ptr<function, u32>) -> f32 {
    *state += 0x9e3779b9u;
    return f32(hash32(*state) >> 8u) * (1.0 / 16777216.0);
}

@compute @workgroup_size(64)
fn spawn(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= counts.spawned { return; }
    let n = arrayLength(&frame.emitters);
    // Upper bound of the rotated inclusive prefixes, skipping empty ranges.
    var lo = 0u;
    var hi = n;
    var start = 0u;
    while lo < hi {
        let mid = (lo + hi) / 2u;
        let end = counts.slots[(frame.first + mid) % n].end;
        if end <= id.x {
            lo = mid + 1u;
            start = end;
        } else {
            hi = mid;
        }
    }
    let slot = (frame.first + lo) % n;
    let e = frame.emitters[slot];
    // Mix the seed before combining it with the request number. XORing a raw
    // seed with the index would simply permute pairs for adjacent seeds.
    let key = hash32(e.random.x ^ hash32(e.random.y));
    var rng = hash32(key + (e.random.z + id.x - start));
    var p: Particle;
    p.owner = slot;
    p.lifetime = mix(e.origin_life.w, e.extents_life.w, sample01(&rng));
    let speed = mix(e.wind_speed.w, e.sizes_speed_fade.z, sample01(&rng));
    let forward = e.forward_cos.xyz;
    let axis = select(vec3f(1, 0, 0), vec3f(0, 1, 0), abs(forward.y) < 0.99);
    let right = normalize(cross(forward, axis));
    let up = cross(right, forward);
    let c = mix(e.forward_cos.w, 1.0, sample01(&rng));
    let s = sqrt(max(0.0, 1.0 - c * c));
    let angle = 6.28318530718 * sample01(&rng);
    p.velocity = (forward * c + (right * cos(angle) + up * sin(angle)) * s) * speed;
    let box_sample = vec3f(sample01(&rng), sample01(&rng), sample01(&rng));
    p.position = e.origin_life.xyz + (2.0 * box_sample - vec3f(1.0)) * e.extents_life.xyz;
    p.color = e.colors[0];
    p.size = e.sizes_speed_fade.x;
    constrain(&p, e.plane.xy);
    particles[counts.survived + id.x] = p;
}
