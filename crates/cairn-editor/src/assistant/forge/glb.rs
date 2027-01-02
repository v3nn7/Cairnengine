//! Writes finished parts as one binary glTF file with embedded textures.
use super::{Placed, Surface, Tri};
use anyhow::{Context, Result, ensure};
use glam::{Mat3, Vec2, Vec3};
use serde_json::{Value, json};
use std::{collections::HashMap, io::Cursor, sync::Arc};

#[derive(Debug, Clone, Default)]
pub struct Material {
    pub color: Vec3,
    pub surface: Surface,
    pub roughness: f32,
    pub metallic: f32,
    pub glow: f32,
    pub opacity: f32,
    pub wear: f32,
    /// Encoded color, normal and occlusion-roughness-metallic images.
    pub images: Option<Arc<[Vec<u8>; 3]>>,
}

impl PartialEq for Material {
    fn eq(&self, o: &Self) -> bool {
        let key = |m: &Self| {
            (
                m.color,
                m.surface,
                m.roughness,
                m.metallic,
                m.glow,
                m.opacity,
                m.wear,
            )
        };
        key(self) == key(o)
    }
}

impl Material {
    /// Draws the textures, if the surface needs any.
    pub fn prepare(&mut self, aged: bool) -> Result<()> {
        let wear = if aged { self.wear } else { 0.0 };
        if self.glow > 0.0 || self.opacity < 1.0 || (self.surface == Surface::Plain && wear == 0.0)
        {
            return Ok(());
        }
        let mut files: [Vec<u8>; 3] = Default::default();
        for (file, image) in files.iter_mut().zip(self.surface.paint(
            self.color,
            wear,
            self.roughness,
            self.metallic,
        )) {
            image.write_to(&mut Cursor::new(file), image::ImageFormat::Png)?;
        }
        self.images = Some(Arc::new(files));
        Ok(())
    }

    fn json(&self, texture: Option<usize>) -> Value {
        let c = self.color;
        let mut pbr = json!({
            "baseColorFactor": [c.x, c.y, c.z, 1.0],
            "roughnessFactor": self.roughness,
            "metallicFactor": self.metallic,
        });
        let mut out = json!({});
        if let Some(first) = texture {
            // The images already contain the values of the factors.
            pbr = json!({
                "baseColorTexture": {"index": first},
                "metallicRoughnessTexture": {"index": first + 2},
            });
            out["normalTexture"] = json!({"index": first + 1});
        }
        if self.opacity > 0.0 && self.opacity < 1.0 {
            pbr["baseColorFactor"] = json!([c.x, c.y, c.z, self.opacity]);
            pbr["roughnessFactor"] = json!(self.roughness.min(0.12));
            out["alphaMode"] = json!("BLEND");
        }
        if self.glow > 0.0 {
            out["emissiveFactor"] = json!([c.x, c.y, c.z]);
            out["extensions"] =
                json!({"KHR_materials_emissive_strength": {"emissiveStrength": self.glow}});
        }
        out["pbrMetallicRoughness"] = pbr;
        out
    }
}

#[derive(Default)]
struct Group {
    vertices: Vec<[f32; 8]>,
    indices: Vec<u32>,
}

pub fn write<'a>(
    list: impl Iterator<Item = (&'a Placed, &'a [Tri], usize)>,
    materials: &[Material],
    textured: bool,
) -> Result<Vec<u8>> {
    let mut groups: Vec<Group> = materials.iter().map(|_| Group::default()).collect();
    for (number, (placed, tris, material)) in list.enumerate() {
        let surface = materials[material].surface;
        add(&mut groups[material], placed, tris, surface, number as f32);
    }
    let mut bin = Vec::new();
    let (mut views, mut accessors, mut primitives) = (vec![], vec![], vec![]);
    let (mut images, mut textures, mut used) = (vec![], vec![], vec![]);
    let mut view = |bin: &mut Vec<u8>, bytes: &[u8]| {
        bin.resize(bin.len().next_multiple_of(4), 0);
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()}));
        bin.extend_from_slice(bytes);
        views.len() - 1
    };
    for (group, material) in groups
        .iter()
        .zip(materials)
        .filter(|(g, _)| !g.indices.is_empty())
    {
        let column = |from: usize, count: usize| -> Vec<u8> {
            group
                .vertices
                .iter()
                .flat_map(|v| v[from..from + count].iter().flat_map(|x| x.to_le_bytes()))
                .collect()
        };
        let (lo, hi) = group
            .vertices
            .iter()
            .fold((Vec3::MAX, Vec3::MIN), |(a, b), v| {
                let p = Vec3::from_slice(v);
                (a.min(p), b.max(p))
            });
        let first = accessors.len();
        for (from, count, kind) in [(0, 3, "VEC3"), (3, 3, "VEC3"), (6, 2, "VEC2")] {
            let at = view(&mut bin, &column(from, count));
            let mut accessor = json!({
                "bufferView": at, "componentType": 5126, "count": group.vertices.len(), "type": kind,
            });
            if from == 0 {
                accessor["min"] = json!(lo.to_array());
                accessor["max"] = json!(hi.to_array());
            }
            accessors.push(accessor);
        }
        let indices: Vec<u8> = group.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let at = view(&mut bin, &indices);
        accessors.push(json!({
            "bufferView": at, "componentType": 5125, "count": group.indices.len(), "type": "SCALAR",
        }));
        let texture = material.images.as_ref().filter(|_| textured).map(|files| {
            let first = textures.len();
            for file in files.iter() {
                let at = view(&mut bin, file);
                images.push(json!({"bufferView": at, "mimeType": "image/png"}));
                textures.push(json!({"source": images.len() - 1, "sampler": 0}));
            }
            first
        });
        primitives.push(json!({
            "attributes": {"POSITION": first, "NORMAL": first + 1, "TEXCOORD_0": first + 2},
            "indices": first + 3, "material": used.len(),
        }));
        used.push(material.json(texture));
    }
    ensure!(!primitives.is_empty(), "the model is empty");
    bin.resize(bin.len().next_multiple_of(4), 0);
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "Cairn Engine assistant"},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": primitives}], "materials": used,
        "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": bin.len()}],
    });
    if materials.iter().any(|m| m.glow > 1.0) {
        doc["extensionsUsed"] = json!(["KHR_materials_emissive_strength"]);
    }
    if !images.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(textures);
        doc["samplers"] = json!([{"magFilter": 9729, "minFilter": 9987}]);
    }
    pack(&doc, &bin)
}

/// Joins the description and the data of a model into one file.
pub fn pack(doc: &serde_json::Value, bin: &[u8]) -> Result<Vec<u8>> {
    let mut text = doc.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let total = 12 + 8 + text.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    for word in [2, u32::try_from(total)?, text.len() as u32] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&text);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(bin);
    Ok(out)
}

/// The two halves of a binary glTF file.
pub fn unpack(file: &[u8]) -> Result<(serde_json::Value, &[u8])> {
    fn chunk<'a>(at: &'a [u8], kind: &[u8]) -> Option<(&'a [u8], &'a [u8])> {
        let size = u32::from_le_bytes(at.get(..4)?.try_into().ok()?) as usize;
        let body = at.get(8..8usize.checked_add(size)?)?;
        (at.get(4..8)? == kind).then_some((body, &at[8 + size..]))
    }
    let parts = file
        .strip_prefix(b"glTF")
        .and_then(|f| f.get(8..))
        .and_then(|f| chunk(f, b"JSON"));
    let (text, rest) = parts.context("this is not a binary glTF model")?;
    let bin = chunk(rest, b"BIN\0").map_or(&[][..], |c| c.0);
    Ok((serde_json::from_slice(text)?, bin))
}

fn add(group: &mut Group, placed: &Placed, tris: &[Tri], surface: Surface, number: f32) {
    let turn = Mat3::from_mat4(placed.matrix);
    let (lo, hi) = tris
        .iter()
        .flatten()
        .fold((Vec3::MAX, Vec3::MIN), |(a, b), (p, _)| {
            (a.min(*p), b.max(*p))
        });
    let size = hi - lo;
    // Neighbors with the same paint must not show the same spots.
    let shift = Vec2::new(number * 0.37, number * 0.61);
    let mut known: HashMap<[u32; 8], u32> = HashMap::new();
    for tri in tris {
        let face = (tri[1].0 - tri[0].0).cross(tri[2].0 - tri[0].0).abs();
        let axis = (1..3).fold(0, |a, b| if face[b] > face[a] { b } else { a });
        let order = if placed.flip { [0, 2, 1] } else { [0, 1, 2] };
        for k in order {
            let (p, n) = tri[k];
            let (mut across, mut up) = match axis {
                0 => ((p.z, size.z), (p.y, size.y)),
                1 => ((p.x, size.x), (p.z, size.z)),
                _ => ((p.x, size.x), (p.y, size.y)),
            };
            // Wood grain follows the long side.
            if surface == Surface::Wood && up.1 > across.1 {
                std::mem::swap(&mut across, &mut up);
            }
            let uv = Vec2::new(across.0, -up.0) / surface.repeat() + shift;
            let p = placed.matrix.transform_point3(p);
            let n = (turn * n).normalize_or(Vec3::Y);
            let v = [p.x, p.y, p.z, n.x, n.y, n.z, uv.x, uv.y];
            let next = group.vertices.len() as u32;
            let index = *known.entry(v.map(|x| (x + 0.0).to_bits())).or_insert(next);
            if index == next {
                group.vertices.push(v);
            }
            group.indices.push(index);
        }
    }
}
