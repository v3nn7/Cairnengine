use anyhow::{Context, Result, anyhow};
use std::fs;
use std::path::Path;

/// Validates a WGSL shader source string using `naga` and returns a readable error with location on failure.
pub fn validate_wgsl_source(source: &str, label: &str) -> Result<()> {
    let module = naga::front::wgsl::parse_str(source).map_err(|err| {
        anyhow!(
            "WGSL parse error in '{label}':\n{}",
            err.emit_to_string(source)
        )
    })?;

    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    validator.validate(&module).map_err(|err| {
        anyhow!(
            "WGSL validation error in '{label}':\n{}",
            err.emit_to_string(source)
        )
    })?;

    Ok(())
}

/// Loads and validates a WGSL shader file on disk.
pub fn validate_wgsl_file(path: &Path) -> Result<()> {
    let source = fs::read_to_string(path)
        .with_context(|| format!("Failed to read WGSL file: {}", path.display()))?;
    validate_wgsl_source(&source, &path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::validate_wgsl_source;

    #[test]
    fn built_in_wgsl_shaders_validate_cleanly() {
        validate_wgsl_source(include_str!("shader.wgsl"), "shader.wgsl").unwrap();
        validate_wgsl_source(include_str!("sky.wgsl"), "sky.wgsl").unwrap();
        validate_wgsl_source(&crate::forward_source::source(false), "forward/production").unwrap();
        validate_wgsl_source(&crate::forward_source::source(true), "forward/probes").unwrap();
        validate_wgsl_source(&crate::forward_source::sky_source(), "sky/production").unwrap();
    }

    #[test]
    fn invalid_wgsl_returns_error_with_location() {
        let bad = "@vertex fn vs_main() -> @builtin(position) vec4<f32> {\n    return unknown_ident;\n}\n";
        let err = validate_wgsl_source(bad, "bad.wgsl")
            .unwrap_err()
            .to_string();
        assert!(err.contains("bad.wgsl"));
        assert!(err.contains("unknown_ident"));
    }
}
