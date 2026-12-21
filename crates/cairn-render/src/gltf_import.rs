//! Loads the first triangle mesh from a `.glb` or `.gltf` + `.bin` file
//! into the renderer's position/normal vertex layout.
//!
//! Skips skinning, textures, Draco, and data-URI buffers.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use glam::Vec3;
use serde::Deserialize;

use crate::mesh::Vertex;

const GL_FLOAT: u32 = 5126;
const GL_UNSIGNED_SHORT: u32 = 5123;
const GL_UNSIGNED_INT: u32 = 5125;
const MODE_TRIANGLES: u32 = 4;

/// CPU mesh ready to upload as an indexed triangle list.
#[derive(Debug, Clone)]
pub struct ImportedMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// Reads a `.glb` or `.gltf` file and returns the first mesh.
pub fn import_gltf_file(path: &Path) -> Result<ImportedMesh> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read glTF file '{}'", path.display()))?;
    import_gltf_bytes(&bytes, path.parent())
        .with_context(|| format!("failed to parse glTF '{}'", path.display()))
}

/// Parses glTF bytes. `base_dir` resolves external `.bin` URIs for `.gltf` files.
pub fn import_gltf_bytes(bytes: &[u8], base_dir: Option<&Path>) -> Result<ImportedMesh> {
    if bytes.len() >= 4 && &bytes[0..4] == b"glTF" {
        let (json, bin) = parse_glb(bytes)?;
        decode_mesh(&json, base_dir, Some(&bin))
    } else {
        decode_mesh(bytes, base_dir, None)
    }
}

fn parse_glb(bytes: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    if bytes.len() < 20 {
        bail!("GLB is too small");
    }
    if &bytes[0..4] != b"glTF" {
        bail!("missing GLB magic");
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != 2 {
        bail!("unsupported GLB version {version}");
    }
    let total = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if total > bytes.len() || total < 20 {
        bail!("GLB length {total} does not match the buffer");
    }
    let mut offset = 12usize;
    let mut json = None;
    let mut bin = None;
    while offset + 8 <= total {
        let len = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let ty = &bytes[offset + 4..offset + 8];
        offset += 8;
        if offset + len > total {
            bail!("GLB chunk extends past the file length");
        }
        let chunk = &bytes[offset..offset + len];
        if ty == b"JSON" {
            json = Some(chunk.to_vec());
        } else if ty == b"BIN\0" {
            bin = Some(chunk.to_vec());
        }
        offset += len;
    }
    let json = json.ok_or_else(|| anyhow::anyhow!("GLB has no JSON chunk"))?;
    Ok((json, bin.unwrap_or_default()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Doc {
    #[serde(default)]
    meshes: Vec<GltfMesh>,
    #[serde(default)]
    buffers: Vec<GltfBuffer>,
    #[serde(default)]
    buffer_views: Vec<BufferView>,
    #[serde(default)]
    accessors: Vec<Accessor>,
}

#[derive(Debug, Deserialize)]
struct GltfMesh {
    #[serde(default)]
    primitives: Vec<Primitive>,
}

#[derive(Debug, Deserialize)]
struct Primitive {
    #[serde(default)]
    attributes: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    indices: Option<usize>,
    #[serde(default = "triangles")]
    mode: u32,
}

fn triangles() -> u32 {
    MODE_TRIANGLES
}

#[derive(Debug, Deserialize)]
struct GltfBuffer {
    #[serde(default)]
    uri: Option<String>,
    #[serde(rename = "byteLength")]
    byte_length: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BufferView {
    buffer: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    #[serde(default)]
    byte_stride: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    #[serde(default)]
    buffer_view: Option<usize>,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    ty: String,
}

fn decode_mesh(
    json: &[u8],
    base_dir: Option<&Path>,
    glb_bin: Option<&[u8]>,
) -> Result<ImportedMesh> {
    let doc: Doc = serde_json::from_slice(json).context("glTF JSON")?;
    let mesh = doc
        .meshes
        .first()
        .ok_or_else(|| anyhow::anyhow!("glTF has no meshes"))?;

    let mut buffers: Vec<Option<Vec<u8>>> = Vec::with_capacity(doc.buffers.len());
    for (index, buffer) in doc.buffers.iter().enumerate() {
        if index == 0
            && let Some(bin) = glb_bin
        {
            buffers.push(Some(bin[..buffer.byte_length.min(bin.len())].to_vec()));
            continue;
        }
        let Some(uri) = buffer.uri.as_deref() else {
            buffers.push(None);
            continue;
        };
        if uri.starts_with("data:") {
            bail!("data URI buffers are not supported");
        }
        let path = resolve_uri(uri, base_dir)?;
        let bytes = std::fs::read(&path)
            .with_context(|| format!("failed to read glTF buffer '{}'", path.display()))?;
        buffers.push(Some(bytes));
    }

    let mut positions = Vec::new();
    let mut normals: Option<Vec<[f32; 3]>> = None;
    let mut indices = Vec::new();

    for primitive in &mesh.primitives {
        if primitive.mode != MODE_TRIANGLES {
            continue;
        }
        let Some(pos_index) = attr_index(&primitive.attributes, "POSITION") else {
            continue;
        };
        let prim_pos = read_vec3(&doc, &buffers, pos_index)?;
        let base = positions.len() as u32;
        let prim_indices = if let Some(accessor) = primitive.indices {
            read_indices(&doc, &buffers, accessor)?
        } else if prim_pos.len() % 3 == 0 {
            (0..prim_pos.len() as u32).collect()
        } else {
            bail!("non-indexed triangle positions are not divisible by 3");
        };
        if let Some(normal_index) = attr_index(&primitive.attributes, "NORMAL") {
            if normals.is_none() {
                normals = Some(vec![[0.0, 0.0, 0.0]; positions.len()]);
            }
            let prim_normals = read_vec3(&doc, &buffers, normal_index)?;
            if prim_normals.len() == prim_pos.len() {
                normals.as_mut().unwrap().extend(prim_normals);
            } else if let Some(dst) = normals.as_mut() {
                dst.extend(std::iter::repeat_n([0.0, 0.0, 0.0], prim_pos.len()));
            }
        } else if let Some(dst) = normals.as_mut() {
            dst.extend(std::iter::repeat_n([0.0, 0.0, 0.0], prim_pos.len()));
        }
        positions.extend(prim_pos);
        for index in prim_indices {
            indices.push(base + index);
        }
    }

    if positions.is_empty() || indices.is_empty() {
        bail!("first mesh has no triangle positions");
    }

    let mut generated = match normals {
        Some(normals) if normals.len() == positions.len() => normals,
        _ => vec![[0.0, 0.0, 0.0]; positions.len()],
    };
    let flat = flat_normals(&positions, &indices);
    for (slot, face) in generated.iter_mut().zip(flat) {
        if *slot == [0.0, 0.0, 0.0] {
            *slot = face;
        }
    }

    let vertices = positions
        .into_iter()
        .zip(generated)
        .map(|(position, normal)| Vertex { position, normal })
        .collect();

    Ok(ImportedMesh { vertices, indices })
}

fn attr_index(attrs: &serde_json::Map<String, serde_json::Value>, name: &str) -> Option<usize> {
    attrs.get(name)?.as_u64().map(|v| v as usize)
}

fn resolve_uri(uri: &str, base_dir: Option<&Path>) -> Result<PathBuf> {
    let decoded = percent_decode_uri(uri)?;
    let path = PathBuf::from(decoded);
    if path.is_absolute() {
        return Ok(path);
    }
    let Some(base) = base_dir else {
        bail!("relative buffer URI '{uri}' needs a base directory");
    };
    Ok(base.join(path))
}

fn percent_decode_uri(uri: &str) -> Result<String> {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                i += 3;
                continue;
            }
            bail!("invalid percent-encoding in buffer URI '{uri}'");
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).context("buffer URI is not UTF-8")
}

fn view_bytes<'a>(
    doc: &'a Doc,
    buffers: &'a [Option<Vec<u8>>],
    accessor_index: usize,
) -> Result<(&'a [u8], &'a Accessor, usize)> {
    let accessor = doc
        .accessors
        .get(accessor_index)
        .ok_or_else(|| anyhow::anyhow!("accessor {accessor_index} is missing"))?;
    let view_index = accessor
        .buffer_view
        .ok_or_else(|| anyhow::anyhow!("accessor {accessor_index} has no buffer view"))?;
    let view = doc
        .buffer_views
        .get(view_index)
        .ok_or_else(|| anyhow::anyhow!("buffer view {view_index} is missing"))?;
    let buffer = buffers
        .get(view.buffer)
        .and_then(|b| b.as_deref())
        .ok_or_else(|| anyhow::anyhow!("buffer {} is not loaded", view.buffer))?;
    let view_end = view
        .byte_offset
        .checked_add(view.byte_length)
        .ok_or_else(|| anyhow::anyhow!("buffer view length overflow"))?;
    let start = view
        .byte_offset
        .checked_add(accessor.byte_offset)
        .ok_or_else(|| anyhow::anyhow!("accessor offset overflow"))?;
    if start > view_end || view_end > buffer.len() {
        bail!("accessor {accessor_index} is outside its buffer view");
    }
    let stride = view.byte_stride.unwrap_or(0);
    Ok((&buffer[start..view_end], accessor, stride))
}

fn read_vec3(
    doc: &Doc,
    buffers: &[Option<Vec<u8>>],
    accessor_index: usize,
) -> Result<Vec<[f32; 3]>> {
    let (bytes, accessor, stride) = view_bytes(doc, buffers, accessor_index)?;
    if accessor.ty != "VEC3" || accessor.component_type != GL_FLOAT {
        bail!("POSITION/NORMAL accessors must be FLOAT VEC3");
    }
    let stride = if stride == 0 { 12 } else { stride };
    let mut out = Vec::with_capacity(accessor.count);
    for i in 0..accessor.count {
        let at = i * stride;
        if at + 12 > bytes.len() {
            bail!("VEC3 accessor ran past its buffer");
        }
        let x = f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let y = f32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap());
        let z = f32::from_le_bytes(bytes[at + 8..at + 12].try_into().unwrap());
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            bail!("non-finite vertex position");
        }
        out.push([x, y, z]);
    }
    Ok(out)
}

fn read_indices(doc: &Doc, buffers: &[Option<Vec<u8>>], accessor_index: usize) -> Result<Vec<u32>> {
    let (bytes, accessor, stride) = view_bytes(doc, buffers, accessor_index)?;
    if accessor.ty != "SCALAR" {
        bail!("index accessor must be SCALAR");
    }
    let width = match accessor.component_type {
        GL_UNSIGNED_SHORT => 2,
        GL_UNSIGNED_INT => 4,
        _ => bail!(
            "index component type {} is not u16 or u32",
            accessor.component_type
        ),
    };
    let stride = if stride == 0 { width } else { stride };
    if accessor.count % 3 != 0 {
        bail!("index count {} is not divisible by 3", accessor.count);
    }
    let mut out = Vec::with_capacity(accessor.count);
    for i in 0..accessor.count {
        let at = i * stride;
        if at + width > bytes.len() {
            bail!("index accessor ran past its buffer");
        }
        let index = if width == 2 {
            u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as u32
        } else {
            u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
        };
        out.push(index);
    }
    Ok(out)
}

fn flat_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let ids = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        if ids.iter().any(|i| *i >= positions.len()) {
            continue;
        }
        let a = Vec3::from(positions[ids[0]]);
        let b = Vec3::from(positions[ids[1]]);
        let c = Vec3::from(positions[ids[2]]);
        let n = (b - a).cross(c - a);
        if n.length_squared() < 1e-12 {
            continue;
        }
        let n = n.normalize().to_array();
        for id in ids {
            normals[id] = n;
        }
    }
    normals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glb_triangle_roundtrip_positions_and_index_count() {
        let mut bin = Vec::new();
        for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        for index in [0u16, 1, 2] {
            bin.extend_from_slice(&index.to_le_bytes());
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }

        let json = br#"{"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"mode":4}]}],"buffers":[{"byteLength":42}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}]}"#;
        let mut json = json.to_vec();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }

        let mut file = Vec::new();
        file.extend_from_slice(b"glTF");
        file.extend_from_slice(&2u32.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&(json.len() as u32).to_le_bytes());
        file.extend_from_slice(b"JSON");
        file.extend_from_slice(&json);
        file.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        file.extend_from_slice(b"BIN\0");
        file.extend_from_slice(&bin);
        let total = file.len() as u32;
        file[8..12].copy_from_slice(&total.to_le_bytes());

        let mesh = import_gltf_bytes(&file, None).unwrap();
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        assert_eq!(mesh.vertices.len(), 3);
        assert_eq!(mesh.vertices[1].position, [1.0, 0.0, 0.0]);
        assert!(mesh.vertices[0].normal[2] > 0.9);
    }

    #[test]
    fn gltf_external_bin_u32_indices_and_percent_encoded_uri() {
        let dir = std::env::temp_dir().join(format!(
            "cairn-gltf-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let bin_name = "mesh data.bin";
        let mut bin = Vec::new();
        for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        for index in [0u32, 1, 2] {
            bin.extend_from_slice(&index.to_le_bytes());
        }
        std::fs::write(dir.join(bin_name), &bin).unwrap();
        let json = format!(
            r#"{{"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],"buffers":[{{"uri":"mesh%20data.bin","byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":12}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},{{"bufferView":1,"componentType":5125,"count":3,"type":"SCALAR"}}]}}"#,
            bin.len()
        );
        let path = dir.join("mesh.gltf");
        std::fs::write(&path, json).unwrap();

        let mesh = import_gltf_file(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(mesh.indices, vec![0, 1, 2]);
        assert_eq!(mesh.vertices[2].position, [0.0, 0.0, 1.0]);
        assert!(mesh.vertices[0].normal[1] < -0.9);
    }

    #[test]
    fn data_uri_buffers_are_rejected() {
        let json = br#"{"meshes":[{"primitives":[{"attributes":{"POSITION":0},"mode":4}]}],"buffers":[{"uri":"data:application/octet-stream,AAAA","byteLength":4}],"bufferViews":[{"buffer":0,"byteLength":4}],"accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}]}"#;
        let err = import_gltf_bytes(json, None).unwrap_err();
        assert!(format!("{err:#}").contains("data URI"));
    }
}
