// Same order and 16-byte alignment as Record and Params in mod.rs.
struct Rp52Record {
    origin_radius: vec4f,
    lower_fade: vec4f,
    upper_box: vec4f,
    gain_lod: vec4f,
}
struct Rp52Params {
    counts: vec4u, // active slots, maximum mip count, reserved, reserved
    records: array<Rp52Record, 16>,
}
