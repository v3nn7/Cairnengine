// Optional glTF material feedback. One local slot per texture binding.
// Initialize the words with FeedbackSlot::encode before a capture.
// Storage layout is five u32 words per slot, including the two atomic words.
struct CairnMipSlot {
    width: u32,
    height: u32,
    levels: u32,
    finest: atomic<u32>,
    samples: atomic<u32>,
}

@group(2) @binding(7)
var<storage, read_write> cairn_mip_slots: array<CairnMipSlot>;

// Call from uniform fragment control flow. Derivatives refer to the original
// image even when the material currently uses a coarse tail or a dummy view.
fn cairn_track_mip(slot: u32, uv: vec2<f32>, pixel: vec2<f32>, bias: f32) {
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    // One invocation per 4x4 screen tile limits atomic traffic.
    if (slot >= arrayLength(&cairn_mip_slots) ||
        any((vec2<u32>(pixel) & vec2<u32>(3u)) != vec2<u32>(0u))) {
        return;
    }
    let levels = cairn_mip_slots[slot].levels;
    if (levels == 0u) {
        return;
    }
    let size = vec2<f32>(f32(cairn_mip_slots[slot].width), f32(cairn_mip_slots[slot].height));
    let gx = dx * size;
    let gy = dy * size;
    let rho2 = max(max(dot(gx, gx), dot(gy, gy)), 1e-12);
    let lod = clamp(0.5 * log2(rho2) + bias, 0.0, f32(levels - 1u));
    atomicMin(&cairn_mip_slots[slot].finest, u32(floor(lod)));
    atomicAdd(&cairn_mip_slots[slot].samples, 1u);
}

// Only for explicit LOD lookups. Implicit textureSample already sees the
// dimensions of the current compact allocation, so it needs no extra bias.
fn cairn_tail_lod(original_lod: f32, first_mip: u32, resident_count: u32) -> f32 {
    return clamp(original_lod - f32(first_mip), 0.0, f32(max(resident_count, 1u) - 1u));
}
