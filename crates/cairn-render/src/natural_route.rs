//! Explicit opt-in routing for natural surfaces. No asset-name guessing.

/// Existing instance pbr.w is a boolean (0 or 1) for procedural relief.
/// Reserve bit 1 for the wet-rock route; values stay exactly representable.
/// Only builtin geometry is accepted until glTF import preserves alpha mode
/// and double-sided metadata through to draw preparation.
pub fn instance_flags(tag: &str, procedural_relief: bool, imported: bool) -> f32 {
    let relief = u8::from(procedural_relief);
    let wet = !imported && tag.trim().eq_ignore_ascii_case("wet-rock");
    (relief | (u8::from(wet) << 1)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicitly_opted_in_and_preserves_relief_bit() {
        assert_eq!(instance_flags("wet-rock", false, false), 2.0);
        assert_eq!(instance_flags(" Wet-Rock ", true, false), 3.0);
        assert_eq!(instance_flags("stone", false, false), 0.0);
        assert_eq!(instance_flags("wet-rock-ish", true, false), 1.0);
        assert_eq!(instance_flags("wet-rock", true, true), 1.0);
        assert_eq!(instance_flags("leaf", true, true), 1.0);
    }
}
