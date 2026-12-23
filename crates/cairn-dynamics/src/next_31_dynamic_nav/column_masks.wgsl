// One 16^3 VoxelChunk per dispatch. Two little-endian u16 IDs per u32.
// Dispatch (4, 1, 1). Each lane writes one 16-bit occupancy mask.
@group(0) @binding(0) var<storage, read> voxels: array<u32, 2048>;
@group(0) @binding(1) var<storage, read_write> columns: array<u32, 256>;

@compute @workgroup_size(64)
fn column_masks(@builtin(global_invocation_id) id: vec3<u32>) {
    let col = id.x;
    if (col >= 256u || id.y != 0u || id.z != 0u) {
        return;
    }
    let shift = (col & 1u) * 16u;
    var mask = 0u;
    for (var y = 0u; y < 16u; y += 1u) {
        let pair = voxels[(col >> 1u) + y * 128u];
        if (((pair >> shift) & 0xffffu) != 0u) {
            mask |= 1u << y;
        }
    }
    columns[col] = mask;
}
