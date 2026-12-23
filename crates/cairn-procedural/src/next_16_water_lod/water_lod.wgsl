// Same storage as advance_water: (h, qx, qz, bed), h = -1 for a wall.
// One invocation owns a 2 x 2 footprint. Never bind a source as the destination.
@group(0) @binding(0) var<uniform> params: vec4u; // fine width, rows, refine, unused
@group(0) @binding(1) var<storage, read> fine: array<vec4f>;
@group(0) @binding(2) var<storage, read> coarse: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> result: array<vec4f>;
@group(0) @binding(4) var<storage, read_write> errors: atomic<u32>;

const MIXED_WALL = 1u;
const INVALID_STATE = 2u;
const CHANGED_TERRAIN = 4u;
const INVALID_GRID = 8u;

fn valid_cell(c: vec4f) -> bool {
    // Leave headroom for four-way sums. Check exponent bits before arithmetic.
    if any((bitcast<vec4u>(c) & vec4u(0x7f800000u)) == vec4u(0x7f800000u)) {
        return false;
    }
    if any(abs(c) > vec4f(4.0e37)) {
        return false;
    }
    return c.x > 0.0 || ((c.x == -1.0 || c.x == 0.0) && all(c.yz == vec2f(0.0)));
}

@compute @workgroup_size(8, 8, 1)
fn water_lod(@builtin(global_invocation_id) id: vec3u) {
    let size = params.xy;
    let count = size.x * size.y;
    let up = params.z == 1u;
    if any(size == vec2u(0u)) || any((size & vec2u(1u)) != vec2u(0u))
       || count / size.x != size.y || params.z > 1u
       || arrayLength(&fine) < count || (up && arrayLength(&coarse) < count / 4u)
       || arrayLength(&result) < select(count / 4u, count, up) {
        atomicOr(&errors, INVALID_GRID);
        return;
    }
    if any(id.xy >= size / 2u) || id.z != 0u {
        return;
    }

    let p = id.y * (size.x / 2u) + id.x;
    let first = id.y * (2u * size.x) + id.x * 2u;
    let index = vec4u(first) + vec4u(0u, 1u, size.x, size.x + 1u);
    var old: array<vec4f, 4>;
    var sum = vec3f(0.0);
    var wet_bed = 0.0;
    var wet_count = 0.0;
    var floor_y = fine[first].w;
    let wall = fine[first].x < 0.0;
    for (var i = 0u; i < 4u; i++) {
        let c = fine[index[i]];
        if !valid_cell(c) {
            atomicOr(&errors, INVALID_STATE);
            return;
        }
        if (c.x < 0.0) != wall {
            atomicOr(&errors, MIXED_WALL);
            return;
        }
        old[i] = c;
        floor_y = min(floor_y, c.w);
        if c.x > 0.0 {
            sum += c.xyz;
            wet_bed += c.w;
            wet_count += 1.0;
        }
    }
    var previous = vec4f(sum * 0.25, floor_y);
    if wall {
        previous.x = -1.0;
    } else if wet_count > 0.0 {
        previous.w = wet_bed / wet_count + (sum.x / wet_count - previous.x);
        if previous.x * 4.0 != sum.x || previous.x == 0.0 {
            atomicOr(&errors, INVALID_STATE);
            return;
        }
    }
    if !valid_cell(previous) {
        atomicOr(&errors, INVALID_STATE);
        return;
    }
    if !up {
        result[p] = previous;
        return;
    }

    let parent = coarse[p];
    if !valid_cell(parent) {
        atomicOr(&errors, INVALID_STATE);
        return;
    }
    if parent.w != previous.w || (parent.x < 0.0) != wall {
        atomicOr(&errors, CHANGED_TERRAIN);
        return;
    }
    if all(parent == previous) {
        for (var i = 0u; i < 4u; i++) {
            result[index[i]] = old[i];
        }
        return;
    }

    // Insertion sort of the four activation heights. The lowest column is
    // last to be written, so it absorbs the local floating point residual.
    var sill: vec4f;
    var order = vec4u(0u, 1u, 2u, 3u);
    for (var i = 0u; i < 4u; i++) {
        let c = old[i];
        sill[i] = select(max(0.0, (c.w - previous.w) - previous.x), -c.x, c.x > 0.0);
        var k = i;
        while k > 0u && sill[order[k - 1u]] > sill[i] {
            order[k] = order[k - 1u];
            k--;
        }
        order[k] = i;
    }

    let total = 4.0 * parent.xyz;
    var rest = total.x;
    var wet = 1u;
    while wet < 4u {
        let cost = f32(wet) * (sill[order[wet]] - sill[order[wet - 1u]]);
        if rest <= cost {
            break;
        }
        rest -= cost;
        wet++;
    }
    let rise = rest / f32(wet);
    let top = sill[order[wet - 1u]];
    var left = total;
    for (var rank = 3u; rank > 0u; rank--) {
        let i = order[rank];
        var h = old[i].x;
        if parent.x != previous.x {
            let demand = select(0.0, (top - sill[i]) + rise, rank < wet);
            // The stored amount is the representable difference in remaining
            // volume, even when demand itself is between two representable sums.
            let remaining = max(0.0, left.x - demand);
            h = left.x - remaining;
            left.x = remaining;
        }
        var q = vec2f(0.0);
        if total.x > 0.0 {
            q = total.yz * (h / total.x);
        }
        let child = vec4f(h, q, old[i].w);
        if !valid_cell(child) {
            atomicOr(&errors, INVALID_STATE);
            return;
        }
        result[index[i]] = child;
        left.y -= q.x;
        left.z -= q.y;
    }
    if parent.x == previous.x {
        left.x = old[order[0]].x;
    }
    let last = vec4f(left, old[order[0]].w);
    if !valid_cell(last) {
        atomicOr(&errors, INVALID_STATE);
        return;
    }
    result[index[order[0]]] = last;
}
