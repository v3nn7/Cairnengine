//! Portable GLB 2.0 preflight for Cairn's static metallic-roughness pipeline.
//!
//! [check] never follows URIs. [pack] resolves local resources explicitly and
//! returns a validated, self-contained candidate without writing to disk.
mod image;
pub mod incremental;
mod pack;
mod validate;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

pub use pack::pack;

/// Stable, path-independent inventory. Locations in diagnostics use glTF indices.
#[derive(Default, Debug, Serialize)]
pub struct Report {
    pub bytes: usize,
    pub sha256: String,
    pub meshes: usize,
    pub primitives: usize,
    /// Triangles in the mesh definitions, before node instancing.
    pub triangles: u64,
    pub materials: Vec<Material>,
    pub textures: usize,
    pub images: Vec<Image>,
    pub rgba8_bytes: u64,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Material {
    pub name: String,
    pub base_color_factor: [f32; 4],
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    pub normal_scale: f32,
    pub maps: Vec<Map>,
}

#[derive(Debug, Serialize)]
pub struct Map {
    pub slot: &'static str,
    pub color_space: &'static str,
    pub texture: usize,
    pub image: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Image {
    pub name: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    /// Absolute start of the encoded PNG/JPEG bytes in the inspected GLB.
    pub byte_offset: Option<usize>,
    pub bytes: usize,
    pub sha256: String,
}

fn digest(data: &[u8]) -> String {
    use std::fmt::Write;
    crate::sha256(data)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            write!(s, "{b:02x}").unwrap();
            s
        })
}

/// Inspect one GLB in memory. Invalid assets also produce a report.
/// The image checks cover container structure and dimensions, not pixel decoding.
#[must_use]
pub fn check(bytes: &[u8]) -> Report {
    let mut report = Report {
        bytes: bytes.len(),
        sha256: digest(bytes),
        ..Report::default()
    };
    if let Err(err) = Container::parse(bytes).and_then(|glb| validate::inspect(glb, &mut report)) {
        report.errors.push(format!("{err:#}"));
    }
    report
}

struct Container<'a> {
    json: &'a [u8],
    bin: Option<&'a [u8]>,
    // Unknown extension chunks must survive a repack unchanged.
    trailing: &'a [u8],
}

impl<'a> Container<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self> {
        fn word(data: &[u8]) -> usize {
            u32::from_le_bytes(data[..4].try_into().unwrap()) as usize
        }
        ensure!(
            bytes.len() >= 20 && bytes.starts_with(b"glTF"),
            "expected a GLB header and JSON chunk"
        );
        ensure!(
            word(&bytes[4..]) == 2,
            "unsupported GLB version (expected 2)"
        );
        ensure!(word(&bytes[8..]) == bytes.len(), "GLB file length mismatch");
        let mut remaining = &bytes[12..];
        let mut json = None;
        let mut bin = None;
        let mut trailing = &[][..];
        while !remaining.is_empty() {
            let header = remaining.get(..8).context("truncated GLB chunk header")?;
            let size = word(header);
            ensure!(size.is_multiple_of(4), "unaligned GLB chunk");
            let (payload, rest) = remaining[8..]
                .split_at_checked(size)
                .context("truncated GLB chunk")?;
            match &header[4..] {
                b"JSON" if json.is_none() => json = Some(payload),
                _ if json.is_none() => anyhow::bail!("first GLB chunk must be JSON"),
                b"JSON" => anyhow::bail!("duplicate GLB JSON chunk"),
                b"BIN\0" => {
                    ensure!(
                        bin.is_none() && trailing.is_empty(),
                        "GLB BIN must be the second chunk and occur only once"
                    );
                    bin = Some(payload);
                }
                _ if trailing.is_empty() => trailing = remaining,
                _ => {}
            }
            remaining = rest;
        }
        Ok(Self {
            json: json.context("missing JSON")?,
            bin,
            trailing,
        })
    }
}

#[cfg(test)]
mod tests;
