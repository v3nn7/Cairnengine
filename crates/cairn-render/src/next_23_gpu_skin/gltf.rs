//! Mesh-local counterpart of cairn_scene::gltf_rig. The static importer bakes
//! world matrices and may split vertices, breaking JOINTS_0 correspondence.
use super::Influence;
use crate::{
    gltf_loader::{GltfHeader, GltfMesh},
    gltf_mesh_builder::{BuiltGltfMesh, GltfPrimitiveInput, build_gltf_mesh},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, de::IgnoredAny};

/// Geometry for one mesh node. Use skin_id and the same mesh node with
/// decode_gltf_skin or decode_gltf_skin_for_scene.
pub struct SkinGeometry {
    pub skin_id: usize,
    pub mesh: BuiltGltfMesh,
    pub influences: Vec<Influence>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    asset: GltfHeader,
    nodes: Vec<Node>,
    meshes: Vec<GltfMesh>,
    accessors: Vec<Accessor>,
    buffer_views: Vec<View>,
    buffers: Vec<Buffer>,
    #[serde(default)]
    extensions_required: Vec<String>,
}

#[derive(Deserialize)]
struct Node {
    mesh: Option<usize>,
    skin: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Buffer {
    byte_length: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    buffer: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    byte_stride: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: Option<usize>,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
    #[serde(rename = "type")]
    kind: String,
    count: usize,
    #[serde(default)]
    normalized: bool,
    sparse: Option<IgnoredAny>,
}

// glTF componentType and normalized flag. Integer weights and UVs must be UNORM.
const FLOAT: &[(u32, bool)] = &[(5126, false)];
const UNIT: &[(u32, bool)] = &[(5126, false), (5121, true), (5123, true)];
const JOINTS: &[(u32, bool)] = &[(5121, false), (5123, false)];
const INDICES: &[(u32, bool)] = &[(5121, false), (5123, false), (5125, false)];

fn unsigned(bytes: &[u8]) -> u32 {
    match bytes {
        [a] => u32::from(*a),
        [a, b] => u32::from(u16::from_le_bytes([*a, *b])),
        [a, b, c, d] => u32::from_le_bytes([*a, *b, *c, *d]),
        _ => unreachable!("validated component width"),
    }
}

fn scalar(bytes: &[u8]) -> f32 {
    match bytes.len() {
        1 => unsigned(bytes) as f32 / 255.0,
        2 => unsigned(bytes) as f32 / 65535.0,
        _ => f32::from_bits(unsigned(bytes)),
    }
}

struct Reader<'a> {
    doc: &'a Document,
    buffers: &'a [&'a [u8]],
}

impl Reader<'_> {
    fn accessor(&self, id: usize) -> Result<&Accessor> {
        self.doc.accessors.get(id).context("unknown glTF accessor")
    }

    /// Dense rows only. Check declared buffer, view and strided span before allocating.
    fn read<const N: usize, T>(
        &self,
        id: usize,
        count: usize,
        allowed: &[(u32, bool)],
        decode: fn(&[u8]) -> T,
    ) -> Result<Vec<[T; N]>> {
        let a = self.accessor(id)?;
        let shape = match N {
            1 => "SCALAR",
            2 => "VEC2",
            3 => "VEC3",
            4 => "VEC4",
            _ => unreachable!(),
        };
        ensure!(
            a.kind == shape
                && a.count == count
                && count > 0
                && a.sparse.is_none()
                && allowed.contains(&(a.component_type, a.normalized)),
            "invalid or unsupported {shape} accessor {id}"
        );
        let width = match a.component_type {
            5121 => 1,
            5123 => 2,
            _ => 4,
        };
        let view = self
            .doc
            .buffer_views
            .get(a.buffer_view.context("missing bufferView")?)
            .context("unknown bufferView")?;
        let limit = self
            .doc
            .buffers
            .get(view.buffer)
            .context("unknown buffer")?
            .byte_length;
        let data = self.buffers.get(view.buffer).context("unresolved buffer")?;
        let end = view
            .byte_offset
            .checked_add(view.byte_length)
            .context("view overflow")?;
        ensure!(
            end <= limit && limit <= data.len(),
            "invalid glTF buffer length"
        );
        let stride = view.byte_stride.unwrap_or(N * width);
        ensure!(
            stride >= N * width
                && stride <= 252
                && view.byte_stride.is_none_or(|n| N != 1 && n % 4 == 0)
                && a.byte_offset % width == 0
                && view.byte_offset % width == 0
                && (N == 1 || (a.byte_offset % 4 == 0 && stride % 4 == 0)),
            "invalid stride or alignment for accessor {id}"
        );
        let span = (count - 1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(N * width))
            .and_then(|n| n.checked_add(a.byte_offset))
            .context("accessor overflow")?;
        ensure!(span <= view.byte_length, "accessor {id} exceeds bufferView");
        let rows = &data[view.byte_offset + a.byte_offset..view.byte_offset + span];
        Ok(rows
            .chunks(stride)
            .map(|row| std::array::from_fn(|i| decode(&row[i * width..(i + 1) * width])))
            .collect())
    }
}

/// Decode only the selected node's triangle primitives, without file or URI I/O.
/// Buffers are the same resolved payloads used by cairn_scene::gltf_rig.
pub fn decode_skin_geometry(
    json: &[u8],
    buffers: &[&[u8]],
    mesh_node: usize,
) -> Result<SkinGeometry> {
    let doc: Document = serde_json::from_slice(json).context("invalid glTF geometry JSON")?;
    ensure!(
        doc.asset.version == "2.0" && doc.extensions_required.is_empty(),
        "expected glTF 2.0 without required extensions"
    );
    let node = doc.nodes.get(mesh_node).context("unknown mesh node")?;
    let skin_id = node.skin.context("node has no skin")?;
    let mesh = doc
        .meshes
        .get(node.mesh.context("node has no mesh")?)
        .context("unknown mesh")?;
    let reader = Reader { doc: &doc, buffers };
    let mut primitives = Vec::new();
    let mut influences = Vec::new();
    let mut index_count = 0;
    for primitive in &mesh.primitives {
        let attrs = &primitive.attributes;
        ensure!(
            !attrs.keys().any(|k| {
                (k.starts_with("JOINTS_") || k.starts_with("WEIGHTS_"))
                    && k != "JOINTS_0"
                    && k != "WEIGHTS_0"
            }),
            "more than four influences per vertex are unsupported"
        );
        let required = |name: &str| {
            attrs
                .get(name)
                .copied()
                .with_context(|| format!("missing {name} on skinned primitive"))
        };
        let position = required("POSITION")?;
        let count = reader.accessor(position)?.count;
        let indices = match primitive.indices {
            Some(i) => reader.accessor(i)?.count,
            None => count,
        };
        // Match the static importer's model budget even when accessors are reused.
        ensure!(
            count <= 4_000_000 - influences.len() && indices <= 12_000_000 - index_count,
            "skinned model exceeds geometry budget"
        );
        index_count += indices;
        let joints = reader.read::<4, _>(required("JOINTS_0")?, count, JOINTS, unsigned)?;
        let weights = reader.read::<4, _>(required("WEIGHTS_0")?, count, UNIT, scalar)?;
        influences.extend(
            joints
                .into_iter()
                .zip(weights)
                .map(|(joints, weights)| Influence { joints, weights }),
        );
        primitives.push(GltfPrimitiveInput {
            positions: reader.read(position, count, FLOAT, scalar)?,
            normals: attrs
                .get("NORMAL")
                .map(|&id| reader.read(id, count, FLOAT, scalar))
                .transpose()?,
            uvs: attrs
                .get("TEXCOORD_0")
                .map(|&id| reader.read(id, count, UNIT, scalar))
                .transpose()?,
            tangents: attrs
                .get("TANGENT")
                .map(|&id| reader.read(id, count, FLOAT, scalar))
                .transpose()?,
            indices: primitive
                .indices
                .map(|id| {
                    reader
                        .read::<1, _>(id, indices, INDICES, unsigned)
                        .map(Vec::into_flattened)
                })
                .transpose()?,
            material_index: primitive.material,
            mode: primitive.mode,
        });
    }
    let mesh = build_gltf_mesh(&primitives, &Default::default())?;
    Ok(SkinGeometry {
        skin_id,
        mesh,
        influences,
    })
}
