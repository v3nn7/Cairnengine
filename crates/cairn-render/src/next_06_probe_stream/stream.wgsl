// The logical volume is continuous across chunks. Remap each corner
// independently so the transport filter also spans the physical ring seam.
fn stream_probe_index(p: vec3<u32>, dims: vec3<u32>) -> u32 {
    let side = dims.x / STREAM_WIDTH;
    let tile = p.xz / vec2<u32>(side);
    let local = p.xz % vec2<u32>(side);
    let page = transport_grid.stream_pages[tile.x + STREAM_WIDTH * tile.y];
    let offset = local.x + side * (p.y + dims.y * local.y);
    let missing = transport_grid.dimensions_count.w;
    // Never read a recycled slot or the unuploaded suffix of a partial page.
    if (offset >= page.y || page.x >= missing || offset >= missing - page.x) {
        return missing;
    }
    return page.x + offset;
}
