// One tile covers at most 64 consecutive instances of a single indexed draw.
// The three dispatches run in order. Only a tile's two shared masks use atomics.
struct View {
    planes: array<vec4f, 6>,
    draw_count: u32,
}

struct Batch {
    center: vec3f,
    first: u32,
    extent: vec3f,
    count: u32,
    first_index: u32,
    index_count: u32,
    base_vertex: i32,
    first_tile: u32,
}

struct Tile {
    draw: u32,
    prefix: u32,
    mask: vec2u,
}

// Same 96 bytes as mesh::InstanceRaw and the scene's instance vertex stream.
struct Instance {
    model: mat4x4f,
    color: vec4f,
    pbr: vec4f,
}

struct IndexedArgs {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> source: array<Instance>;
@group(0) @binding(2) var<storage, read> batches: array<Batch>;
@group(0) @binding(3) var<storage, read_write> tiles: array<Tile>;
@group(0) @binding(4) var<storage, read_write> args: array<IndexedArgs>;
@group(0) @binding(5) var<storage, read_write> compacted: array<Instance>;

fn intersects(batch: Batch, model: mat4x4f) -> bool {
    if batch.extent.x < 0.0 { return true; } // Unknown local bounds.
    let center = (model * vec4f(batch.center, 1.0)).xyz;
    // abs(M) * e encloses all eight corners under affine scale, shear and rotation.
    let extent = abs(model[0].xyz) * batch.extent.x
               + abs(model[1].xyz) * batch.extent.y
               + abs(model[2].xyz) * batch.extent.z;
    for (var i = 0u; i < 6u; i++) {
        let plane = view.planes[i];
        let distance = dot(plane.xyz, center) + plane.w;
        let radius = dot(abs(plane.xyz), extent);
        // Allow for roundoff in the plane test, especially near large coordinates.
        let tolerance = 2e-6 * (1.0 + abs(plane.w) + dot(abs(plane.xyz), abs(center)) + radius);
        if distance + radius < -tolerance { return false; }
    }
    return true;
}

// WGSL zero-initializes these per workgroup. Each lane owns exactly one bit.
var<workgroup> bits: array<atomic<u32>, 2>;

@compute @workgroup_size(64)
fn classify(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let batch = batches[tiles[group.x].draw];
    let local = (group.x - batch.first_tile) * 64u + lane;
    if local < batch.count {
        if intersects(batch, source[batch.first + local].model) {
            atomicOr(&bits[lane / 32u], 1u << (lane % 32u));
        }
    }
    workgroupBarrier();
    if lane == 0u {
        tiles[group.x].mask = vec2u(atomicLoad(&bits[0]), atomicLoad(&bits[1]));
    }
}

// One invocation per draw scans only its own tile counts (at most 4096).
@compute @workgroup_size(64)
fn prepare(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= view.draw_count { return; }
    let batch = batches[id.x];
    let end = batch.first_tile + (batch.count + 63u) / 64u;
    var total = 0u;
    for (var i = batch.first_tile; i < end; i++) {
        tiles[i].prefix = total;
        let counts = countOneBits(tiles[i].mask);
        total += counts.x + counts.y;
    }
    // Each draw binds its own vertex slice. INDIRECT_FIRST_INSTANCE is optional.
    args[id.x] = IndexedArgs(batch.index_count, total, batch.first_index, batch.base_vertex, 0u);
}

@compute @workgroup_size(64)
fn scatter(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let tile = tiles[group.x];
    let batch = batches[tile.draw];
    let local = (group.x - batch.first_tile) * 64u + lane;
    if local >= batch.count { return; }

    let mask = tile.mask[lane / 32u];
    let bit = 1u << (lane % 32u);
    let earlier = tile.prefix + select(0u, countOneBits(tile.mask.x), lane >= 32u)
                              + countOneBits(mask & (bit - 1u));
    if (mask & bit) != 0u {
        compacted[batch.first + earlier] = source[batch.first + local];
    } else {
        // Hidden lanes own unique trailing slots, so even the unused tail is deterministic.
        let tail = batch.first + args[tile.draw].instance_count;
        compacted[tail + (local - earlier)] = Instance();
    }
}
