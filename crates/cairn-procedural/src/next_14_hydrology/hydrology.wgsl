// Binding-free WGSL helpers for HydroChunk::texels. Use an unfilterable
// rgba32float sampled texture, no mips, one halo texel on all four sides.
struct CairnHydroColumn {
    surface_y: f32,
    depth: f32,
    current_xz: vec2<f32>,
}

fn cairn_hydro_load(tile: texture_2d<f32>, cell: vec2<i32>) -> CairnHydroColumn {
    let s = textureLoad(tile, cell + vec2<i32>(1), 0);
    return CairnHydroColumn(s.x, s.y, s.zw);
}

// Height of the water interval above y, clipped at the terrain face.
fn cairn_hydro_above(c: CairnHydroColumn, y: f32) -> f32 {
    return clamp(c.surface_y - y, 0.0, c.depth);
}

// One top and four possible step faces per interior column. Use triangle
// indices 0,1,2,0,2,3 for each face. The higher surface owns a shared step.
// XZ is chunk-local, Y is relative to the upload origin. Dry faces collapse.
fn cairn_hydro_vertex(
    tile: texture_2d<f32>, cell: vec2<i32>, face: u32, corner: u32,
) -> vec3<f32> {
    let c = cairn_hydro_load(tile, cell);
    let base = vec2<f32>(cell);
    if c.depth <= 0.0 {
        return vec3<f32>(base.x, c.surface_y, base.y);
    }
    let u = select(0.0, 1.0, corner == 1u || corner == 2u);
    let v = select(0.0, 1.0, corner >= 2u);
    if face == 0u {
        return vec3<f32>(base.x + v, c.surface_y, base.y + u);
    }
    let dirs = array<vec2<i32>, 4>(
        vec2<i32>(-1, 0), vec2<i32>(1, 0), vec2<i32>(0, -1), vec2<i32>(0, 1)
    );
    let step_xz = dirs[face - 1u];
    let other = cairn_hydro_load(tile, cell + step_xz);
    let n = vec2<f32>(step_xz);
    // Only a stream entering its wet receiver spills over a voxel ledge.
    // Ordinary exposed sides stop at the bed, preventing walls on dry slopes.
    let falls = all(c.current_xz == n) && other.depth > 0.0;
    let clipped = c.surface_y - cairn_hydro_above(c, other.surface_y);
    let bottom = select(clipped, min(c.surface_y, other.surface_y), falls);
    let tangent = vec2<f32>(n.y, -n.x);
    let xz = base + (vec2<f32>(1.0) + n) * 0.5 + (u - 0.5) * tangent;
    return vec3<f32>(xz.x, select(bottom, c.surface_y, v > 0.0), xz.y);
}
