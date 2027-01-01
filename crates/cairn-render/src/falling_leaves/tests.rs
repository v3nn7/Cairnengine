use super::*;

#[test]
fn shader_validates() {
    crate::validate_wgsl_source(&source(), "falling leaves").unwrap();
}
