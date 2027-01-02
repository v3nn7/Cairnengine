//! Static glTF scenes baked into model space, with one index range per primitive.

use std::path::{Path, PathBuf};

use crate::gltf_loader::{
    GltfAlphaMode, GltfMaterial, GltfMesh, GltfNode, GltfPbrMetallicRoughness, GltfScene,
};
use anyhow::{Context, Result, bail, ensure};
use cairn_base::texture_import_budget as texture_budget;
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;

use crate::mesh::Vertex;

/// Images decoded at once. Each needs its full size in memory for a moment.
const DECODERS: usize = 8;
const GL_FLOAT: u32 = 5126;
const GL_UNSIGNED_SHORT: u32 = 5123;
const GL_UNSIGNED_INT: u32 = 5125;
const MODE_TRIANGLES: u32 = 4;

/// CPU mesh ready to upload as an indexed triangle list.
#[derive(Debug, Clone)]
pub struct ImportedMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// TEXCOORD_0 parallel to vertices.
    pub uvs: Vec<[f32; 2]>,
    /// Zero w selects the derivative-based tangent frame.
    pub tangents: Vec<[f32; 4]>,
    pub images: std::collections::HashMap<usize, image::RgbaImage>,
    pub parts: Vec<MeshPart>,
    pub warnings: Vec<String>,
}

impl ImportedMesh {
    /// Middle of each part's bounding box in model space.
    pub fn part_centers(&self) -> Vec<Vec3> {
        let center = |part: &MeshPart| {
            let range = part.indices.start as usize..part.indices.end as usize;
            let mut points = self.indices[range]
                .iter()
                .map(|&i| Vec3::from(self.vertices[i as usize].position));
            let first = points.next().unwrap_or_default();
            let (min, max) = points.fold((first, first), |(a, b), p| (a.min(p), b.max(p)));
            (min + max) * 0.5
        };
        self.parts.iter().map(center).collect()
    }

    /// Bounds of the drawn geometry in model space.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut positions = self
            .indices
            .iter()
            .map(|&i| Vec3::from(self.vertices[i as usize].position));
        let first = positions.next()?;
        Some(positions.fold((first, first), |(min, max), p| (min.min(p), max.max(p))))
    }
}

#[derive(Debug, Clone)]
pub struct MeshPart {
    pub indices: std::ops::Range<u32>,
    pub material: GltfPbrMetallicRoughness,
    /// Base color, metallic-roughness and normal, in shader binding order.
    pub maps: [Option<TextureRef>; 3],
    pub normal_scale: f32,
    /// glTF `alphaMode: BLEND`.
    pub blend: bool,
    /// Emitted linear radiance.
    pub emission: [f32; 3],
    /// Color and factor of `KHR_materials_diffuse_transmission`.
    pub transmission: [f32; 4],
    /// glTF `alphaMode: MASK`. Zero draws the whole surface.
    pub cutoff: f32,
}

impl MeshPart {
    /// Needs no material bindings of its own.
    pub(crate) fn is_plain(&self) -> bool {
        self.maps == [None; 3] && self.emission == [0.; 3] && self.transmission[3] == 0.
    }
    /// Everything that distinguishes two material bindings.
    pub(crate) fn binding_key(&self) -> ([Option<TextureRef>; 3], [u32; 9]) {
        let [a, b, c] = self.emission;
        let [r, g, t, f] = self.transmission;
        let values = [self.normal_scale, a, b, c, r, g, t, f, self.cutoff];
        (self.maps, values.map(f32::to_bits))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureRef {
    pub image: usize,
    pub sampler: TextureSampler,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextureSampler {
    pub wrap_s: Option<u32>,
    pub wrap_t: Option<u32>,
    pub min_filter: Option<u32>,
    pub mag_filter: Option<u32>,
}

#[derive(Deserialize, Debug)]
struct Texture {
    source: Option<usize>,
    sampler: Option<usize>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct ImageSource {
    buffer_view: Option<usize>,
    mime_type: Option<String>,
    uri: Option<String>,
}

/// Reads a `.glb` or `.gltf` file and imports its active scene.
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

pub(crate) fn parse_glb(bytes: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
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
    if total != bytes.len() || total < 20 {
        bail!("GLB length {total} does not match the buffer");
    }
    let mut offset = 12usize;
    let mut json = None;
    let mut bin = None;
    while offset + 8 <= total {
        let len = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let ty = &bytes[offset + 4..offset + 8];
        offset += 8;
        if len > total - offset || !len.is_multiple_of(4) {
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
    ensure!(offset == total, "truncated GLB chunk header");
    let json = json.ok_or_else(|| anyhow::anyhow!("GLB has no JSON chunk"))?;
    Ok((json, bin.unwrap_or_default()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Doc {
    #[serde(default)]
    images: Vec<ImageSource>,
    #[serde(default)]
    textures: Vec<Texture>,
    #[serde(default)]
    samplers: Vec<TextureSampler>,
    scene: Option<usize>,
    #[serde(default)]
    scenes: Vec<GltfScene>,
    #[serde(default)]
    nodes: Vec<GltfNode>,
    #[serde(default)]
    materials: Vec<GltfMaterial>,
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
    normalized: bool,
    sparse: Option<serde_json::Value>,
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
    let raw: serde_json::Value = serde_json::from_slice(json).context("glTF JSON")?;
    let mut warnings = Vec::new();
    if let Some(asset) = raw.get("asset") {
        ensure!(asset["version"] == "2.0", "expected glTF 2.0");
    }
    ensure!(
        raw["extensionsRequired"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "unsupported required glTF extensions: {}",
        raw["extensionsRequired"]
    );
    if raw["meshes"].as_array().into_iter().flatten().any(|m| {
        m["primitives"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| p.get("targets").is_some())
    }) {
        warnings.push("Morph targets ignored, using base geometry".into());
    }
    for field in ["animations", "skins", "cameras", "extensionsUsed"] {
        if raw[field].as_array().is_some_and(|v| !v.is_empty()) {
            warnings.push(format!("Static import ignores {field}"));
        }
    }
    for node in raw["nodes"].as_array().into_iter().flatten() {
        ensure!(
            node.get("matrix").is_none()
                || ["translation", "rotation", "scale"]
                    .iter()
                    .all(|k| node.get(k).is_none()),
            "node mixes matrix and TRS"
        );
    }
    for name in ["occlusionTexture", "emissiveTexture"] {
        if raw["materials"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|m| m.get(name).is_some())
        {
            warnings.push(format!("Ignoring unsupported {name}"));
        }
    }
    let doc: Doc = serde_json::from_value(raw).context("glTF structure")?;
    ensure!(!doc.meshes.is_empty(), "glTF has no meshes");
    if doc.scenes.len() > 1 {
        warnings.push("Only the active glTF scene is imported".into());
    }
    if doc
        .materials
        .iter()
        .any(|m| m.alpha_mode == GltfAlphaMode::Mask)
    {
        warnings.push("Lamps see alpha MASK cutouts as whole surfaces in their shadows".into());
    }
    let mut buffers: Vec<Option<Vec<u8>>> = Vec::with_capacity(doc.buffers.len());
    ensure!(
        glb_bin.is_none() || doc.buffers.len() == 1,
        "GLB must contain a single embedded buffer"
    );
    for (index, buffer) in doc.buffers.iter().enumerate() {
        if index == 0
            && let Some(bin) = glb_bin
        {
            ensure!(
                buffer.uri.is_none() && buffer.byte_length <= bin.len(),
                "invalid GLB binary buffer length or URI"
            );
            buffers.push(Some(bin[..buffer.byte_length].to_vec()));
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
        ensure!(bytes.len() >= buffer.byte_length, "truncated glTF buffer");
        buffers.push(Some(bytes[..buffer.byte_length].to_vec()));
    }

    let mut out = ImportedMesh {
        vertices: vec![],
        indices: vec![],
        uvs: vec![],
        tangents: vec![],
        images: Default::default(),
        parts: vec![],
        warnings,
    };
    for (mesh_id, world) in mesh_instances(&doc)? {
        let mesh = doc.meshes.get(mesh_id).context("missing node mesh")?;
        ensure!(
            !mesh.primitives.is_empty(),
            "mesh {mesh_id} has no primitives"
        );
        for (i, prim) in mesh.primitives.iter().enumerate() {
            if prim.mode != MODE_TRIANGLES {
                out.warnings.push(format!(
                    "Skipped mesh {mesh_id} primitive {i}: mode {} is not TRIANGLES",
                    prim.mode
                ));
                continue;
            }
            append_primitive(&mut out, &doc, &buffers, prim, world)
                .with_context(|| format!("mesh {mesh_id}, primitive {i}"))?;
        }
    }
    ensure!(
        !out.indices.is_empty(),
        "active scene has no supported triangles"
    );
    decode_material_images(&mut out, &doc, &buffers)?;
    out.warnings.sort();
    out.warnings.dedup();
    Ok(out)
}

fn mesh_instances(doc: &Doc) -> Result<Vec<(usize, Mat4)>> {
    if doc.nodes.is_empty() && doc.scenes.is_empty() && doc.scene.is_none() {
        // Older mesh-only files have no scene graph.
        return Ok((0..doc.meshes.len()).map(|i| (i, Mat4::IDENTITY)).collect());
    }
    let roots = if doc.scenes.is_empty() && doc.scene.is_none() {
        let mut child = vec![false; doc.nodes.len()];
        for &i in doc.nodes.iter().flat_map(|n| &n.children) {
            *child.get_mut(i).context("invalid child node")? = true;
        }
        (0..doc.nodes.len()).filter(|&i| !child[i]).collect()
    } else {
        doc.scenes
            .get(doc.scene.unwrap_or(0))
            .context("missing active scene")?
            .nodes
            .clone()
    };
    let mut stack: Vec<_> = roots
        .into_iter()
        .rev()
        .map(|i| (i, Mat4::IDENTITY))
        .collect();
    let mut visited = vec![false; doc.nodes.len()];
    let mut result = Vec::new();
    while let Some((i, parent)) = stack.pop() {
        let n = doc.nodes.get(i).context("missing glTF node")?;
        ensure!(!visited[i], "cycle or repeated node {i}");
        visited[i] = true;
        let local = if let Some(matrix) = &n.matrix {
            Mat4::from_cols_array(matrix)
        } else {
            let q = Quat::from_array(n.rotation);
            ensure!(
                (q.length_squared() - 1.).abs() < 0.001,
                "invalid node rotation"
            );
            Mat4::from_scale_rotation_translation(
                n.scale.into(),
                q.normalize(),
                n.translation.into(),
            )
        };
        let world = parent * local;
        ensure!(
            world.is_finite() && world.row(3) == glam::Vec4::W,
            "invalid transform for node {i}"
        );
        if let Some(id) = n.mesh {
            result.push((id, world));
        }
        stack.extend(n.children.iter().rev().map(|&j| (j, world)));
    }
    ensure!(
        !doc.scenes.is_empty() || visited.iter().all(|&v| v),
        "cycle in node hierarchy"
    );
    Ok(result)
}

fn resolve_map(
    out: &mut ImportedMesh,
    doc: &Doc,
    info: &crate::gltf_loader::GltfTextureInfo,
) -> Result<Option<TextureRef>> {
    let texture = doc.textures.get(info.index).context("missing texture")?;
    let image = texture.source.context("missing texture source")?;
    let src = doc.images.get(image).context("missing source image")?;
    if src.uri.is_some() {
        ensure!(src.buffer_view.is_none(), "image mixes URI and bufferView");
        out.warnings.push(format!(
            "Skipped image {image}: URI images are unsupported, using material factors."
        ));
        return Ok(None);
    }
    if info.tex_coord != 0 {
        // Meshes carry one set of coordinates. Showing the map with the wrong one is worse.
        out.warnings.push(format!(
            "Skipped texture {}: only TEXCOORD_0 is supported, using material factors",
            info.index
        ));
        return Ok(None);
    }
    let sampler = match texture.sampler {
        Some(i) => *doc.samplers.get(i).context("missing sampler")?,
        None => TextureSampler::default(),
    };
    ensure!(
        [sampler.wrap_s, sampler.wrap_t]
            .into_iter()
            .flatten()
            .all(|v| matches!(v, 33071 | 33648 | 10497))
            && matches!(sampler.mag_filter, None | Some(9728 | 9729))
            && matches!(sampler.min_filter, None | Some(9728 | 9729 | 9984..=9987)),
        "invalid texture sampler"
    );
    Ok(Some(TextureRef { image, sampler }))
}

/// The actual embedded range, not a texture index or sampler, identifies
/// reusable encoded data. Different MIME tags still have to validate.
type ImageRange = (usize, usize, usize, u8);

fn embedded_image<'a>(
    doc: &Doc,
    buffers: &'a [Option<Vec<u8>>],
    id: usize,
) -> Result<(ImageRange, &'a [u8], image::ImageFormat)> {
    let src = doc.images.get(id).context("missing source image")?;
    let (format, mime) = match src.mime_type.as_deref() {
        Some("image/png") => (image::ImageFormat::Png, 1),
        Some("image/jpeg") => (image::ImageFormat::Jpeg, 2),
        _ => bail!("expected embedded PNG or JPEG"),
    };
    let view = doc
        .buffer_views
        .get(src.buffer_view.context("missing image bufferView")?)
        .context("invalid image bufferView")?;
    ensure!(
        view.byte_stride.is_none(),
        "image bufferView cannot be strided"
    );
    let data = buffers
        .get(view.buffer)
        .and_then(Option::as_deref)
        .and_then(|b| b.get(view.byte_offset..))
        .and_then(|b| b.get(..view.byte_length))
        .context("image outside buffer")?;
    Ok((
        (view.buffer, view.byte_offset, view.byte_length, mime),
        data,
        format,
    ))
}

fn bounded_image_reader(
    data: &[u8],
    format: image::ImageFormat,
) -> image::ImageReader<std::io::Cursor<&[u8]>> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(texture_budget::MAX_EDGE);
    limits.max_image_height = Some(texture_budget::MAX_EDGE);
    limits.max_alloc = Some(texture_budget::DECODE_BUDGET);
    reader.limits(limits);
    reader
}

fn reduce_material_image(source: &image::RgbaImage, shifts: u8, srgb: bool) -> image::RgbaImage {
    debug_assert!(shifts > 0);
    let mut reduced = crate::gltf_textures::downsample(source, srgb);
    for _ in 1..shifts {
        reduced = crate::gltf_textures::downsample(&reduced, srgb);
    }
    reduced
}

/// Plan all active material images before allocating their pixel data.
/// Aliases share a canonical image ID; samplers and per-part map slots are
/// untouched. A few sources are decoded at a time, each with the original hard decode cap.
fn decode_material_images(
    out: &mut ImportedMesh,
    doc: &Doc,
    buffers: &[Option<Vec<u8>>],
) -> Result<()> {
    use std::collections::{BTreeMap, HashMap};
    let mut uses = BTreeMap::<usize, u8>::new();
    for part in &out.parts {
        for (slot, map) in part.maps.iter().enumerate() {
            if let Some(map) = map {
                *uses.entry(map.image).or_default() |= if slot == 0 { 1 } else { 2 };
            }
        }
    }
    ensure!(
        uses.len() <= texture_budget::MAX_IMAGES,
        "too many referenced images"
    );
    let mut ranges = HashMap::<ImageRange, usize>::new();
    let mut aliases = HashMap::<usize, usize>::new();
    let mut unique = BTreeMap::<usize, u8>::new();
    for (id, flags) in uses {
        let (key, _, _) =
            embedded_image(doc, buffers, id).with_context(|| format!("image {id}"))?;
        let canonical = *ranges.entry(key).or_insert(id);
        aliases.insert(id, canonical);
        *unique.entry(canonical).or_default() |= flags;
    }
    // Dimension-only first pass; a malformed oversized header still fails.
    let mut sources = Vec::with_capacity(unique.len());
    for (&id, &flags) in &unique {
        let (_, data, format) = embedded_image(doc, buffers, id)?;
        let (width, height) = bounded_image_reader(data, format)
            .into_dimensions()
            .with_context(|| format!("invalid embedded image header for image {id}"))?;
        sources.push(texture_budget::Source {
            width,
            height,
            variants: flags.count_ones() as u8,
        });
    }
    let plan = texture_budget::plan(&sources)?;
    let mut srgb_aliases = HashMap::new();
    let mut next_slot = doc.images.len();
    let mut retained_bytes = 0u64;
    let mut reduced_count = 0;
    let jobs: Vec<_> = unique.iter().zip(&sources).zip(&plan.shifts).collect();
    // The image in its final size, and its color version if both kinds of slots use it.
    let decode = |&(((&id, &flags), source), &shift): &((_, &texture_budget::Source), _)| {
        let (_, data, format) = embedded_image(doc, buffers, id)?;
        let decoded = bounded_image_reader(data, format)
            .decode()
            .with_context(|| format!("invalid embedded image {id}"))?
            .into_rgba8();
        ensure!(
            decoded.dimensions() == (source.width, source.height),
            "image header changed during decoding"
        );
        if shift == 0 {
            return Ok((decoded, None));
        }
        // Distinct reduction filters are necessary for the same encoded
        // image used in both sRGB and linear slots. Source is decoded once.
        let color = (flags == 3).then(|| reduce_material_image(&decoded, shift, true));
        Ok((reduce_material_image(&decoded, shift, flags == 1), color))
    };
    let images = crate::parallel::map(&jobs, DECODERS, decode);
    for (result, &(((&id, _), _), &shift)) in images.into_iter().zip(&jobs) {
        let (image, color) = result?;
        reduced_count += usize::from(shift != 0);
        retained_bytes += image.as_raw().len() as u64;
        out.images.insert(id, image);
        if let Some(color) = color {
            retained_bytes += color.as_raw().len() as u64;
            out.images.insert(next_slot, color);
            srgb_aliases.insert(id, next_slot);
            next_slot = next_slot.checked_add(1).context("image index overflow")?;
        }
    }
    ensure!(
        retained_bytes <= plan.rgba8_with_mips,
        "decoded images exceeded planned storage"
    );
    for part in &mut out.parts {
        for (slot, map) in part.maps.iter_mut().enumerate() {
            if let Some(map) = map {
                let id = aliases[&map.image];
                map.image = if slot == 0 {
                    srgb_aliases.get(&id).copied().unwrap_or(id)
                } else {
                    id
                };
            }
        }
    }
    if reduced_count != 0 {
        out.warnings.push(format!(
            "Texture budget: reduced {reduced_count} source image(s) to fit 512 MiB including mipmaps (planned {} MiB); original asset unchanged",
            plan.rgba8_with_mips.div_ceil(1 << 20)
        ));
    }
    Ok(())
}

fn append_primitive(
    out: &mut ImportedMesh,
    doc: &Doc,
    buffers: &[Option<Vec<u8>>],
    prim: &crate::gltf_loader::GltfPrimitive,
    world: Mat4,
) -> Result<()> {
    for name in prim.attributes.keys() {
        if !matches!(
            name.as_str(),
            "POSITION" | "NORMAL" | "TEXCOORD_0" | "TANGENT"
        ) {
            out.warnings.push(format!("Ignoring attribute {name}"));
        }
    }
    let material = match prim.material {
        Some(id) => doc
            .materials
            .get(id)
            .context("missing material")?
            .pbr_metallic_roughness
            .clone(),
        None => GltfPbrMetallicRoughness::default(),
    };
    ensure!(
        material
            .base_color_factor
            .into_iter()
            .chain([material.metallic_factor, material.roughness_factor])
            .all(|x| (0.0..=1.0).contains(&x)),
        "PBR factor outside 0..1"
    );
    let pos = read_vec3(
        doc,
        buffers,
        *prim
            .attributes
            .get("POSITION")
            .context("missing POSITION")?,
    )?;
    let mut idx = if let Some(id) = prim.indices {
        read_indices(doc, buffers, id)?
    } else {
        ensure!(pos.len() % 3 == 0, "incomplete triangle");
        (0..u32::try_from(pos.len())?).collect()
    };
    ensure!(
        idx.iter().all(|&i| (i as usize) < pos.len()),
        "index outside POSITION accessor"
    );
    let uv = prim
        .attributes
        .get("TEXCOORD_0")
        .map(|&i| read_uv(doc, buffers, i))
        .transpose()?;
    let normal = prim
        .material
        .and_then(|id| doc.materials[id].normal_texture.as_ref());
    let normal_scale = normal.map_or(1., |m| m.scale);
    ensure!(normal_scale.is_finite(), "invalid normal scale");
    let mut maps = [None; 3];
    for (slot, info) in [
        material.base_color_texture.as_ref(),
        material.metallic_roughness_texture.as_ref(),
        normal.map(|m| &m.info),
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(info) = info {
            maps[slot] =
                resolve_map(out, doc, info).with_context(|| format!("texture {}", info.index))?;
            ensure!(
                maps[slot].is_none() || uv.is_some(),
                "textured primitive requires TEXCOORD_0"
            );
        }
    }
    let tangents = prim
        .attributes
        .get("TANGENT")
        .map(|&i| read_tangents(doc, buffers, i, pos.len()))
        .transpose()?;
    let normals = prim
        .attributes
        .get("NORMAL")
        .map(|&i| read_vec3(doc, buffers, i))
        .transpose()?;
    ensure!(
        uv.as_ref().is_none_or(|v| v.len() == pos.len())
            && normals.as_ref().is_none_or(|v| v.len() == pos.len()),
        "attribute count mismatch"
    );
    let det = world.determinant();
    ensure!(det.is_finite() && det != 0.0, "singular node transform");
    let normal_matrix = world.inverse().transpose();
    if det < 0.0 {
        for t in idx.as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
    }
    let start = u32::try_from(out.indices.len())?;
    // Split shared vertices for flat shading when the file omits normals.
    let count = if normals.is_some() {
        pos.len()
    } else {
        idx.len()
    };
    ensure!(
        out.vertices.len() + count <= 4_000_000 && out.indices.len() + idx.len() <= 12_000_000,
        "static model exceeds geometry budget"
    );
    let base = out.vertices.len() as u32;
    let mut push = |i: usize, n: Vec3| -> Result<()> {
        let position = world.transform_point3(pos[i].into());
        ensure!(
            position.is_finite() && n.is_finite() && n.length_squared() > 0.0,
            "invalid transformed vertex or normal"
        );
        out.vertices.push(Vertex {
            position: position.to_array(),
            normal: n.to_array(),
        });
        let tangent = if let Some(ts) = &tangents {
            let [x, y, z, w] = ts[i];
            let t = world
                .transform_vector3(Vec3::new(x, y, z))
                .try_normalize()
                .context("invalid tangent")?;
            t.extend(w * det.signum()).to_array()
        } else {
            [0.; 4]
        };
        out.tangents.push(tangent);
        out.uvs.push(uv.as_ref().map_or([0.; 2], |v| v[i]));
        Ok(())
    };
    if let Some(ns) = normals {
        for (i, n) in ns.into_iter().enumerate() {
            push(
                i,
                normal_matrix
                    .transform_vector3(n.into())
                    .normalize_or_zero(),
            )?;
        }
        out.indices.extend(idx.into_iter().map(|i| base + i));
    } else {
        for t in idx.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| world.transform_point3(pos[i as usize].into()));
            let n = (b - a)
                .cross(c - a)
                .try_normalize()
                .context("degenerate triangle without normals")?;
            for &i in t {
                push(i as usize, n)?;
            }
        }
        out.indices.extend(base..base + count as u32);
    }
    let source = prim.material.map(|id| &doc.materials[id]);
    let (emission, transmission) =
        source.map_or(([0.; 3], [0.; 4]), |m| (m.emission(), m.transmission()));
    if source
        .and_then(|m| m.extensions.diffuse_transmission.as_ref())
        .is_some_and(|t| {
            t.diffuse_transmission_texture.is_some()
                || t.diffuse_transmission_color_texture.is_some()
        })
    {
        out.warnings
            .push("Diffuse transmission textures are ignored, using the factors".into());
    }
    if source.is_some_and(|m| m.double_sided) || transmission[3] > 0. {
        // Back faces are culled, so surfaces visible from both sides get their own.
        let first = out.vertices.len() as u32;
        let front = out.indices[start as usize..].to_vec();
        for i in base as usize..first as usize {
            let mut vertex = out.vertices[i];
            vertex.normal = vertex.normal.map(|v| -v);
            out.vertices.push(vertex);
            out.uvs.push(out.uvs[i]);
            out.tangents.push(out.tangents[i]);
        }
        for t in front.as_chunks::<3>().0 {
            out.indices
                .extend([t[0], t[2], t[1]].map(|i| i - base + first));
        }
    }
    out.parts.push(MeshPart {
        emission,
        transmission,
        cutoff: source
            .filter(|m| m.alpha_mode == GltfAlphaMode::Mask && maps[0].is_some())
            .map_or(0., |m| m.alpha_cutoff.clamp(0.001, 1.)),
        indices: start..out.indices.len() as u32,
        material,
        maps,
        normal_scale,
        blend: prim
            .material
            .is_some_and(|id| doc.materials[id].alpha_mode == GltfAlphaMode::Blend),
    });
    Ok(())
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
    ensure!(accessor.sparse.is_none(), "sparse accessors unsupported");
    ensure!(
        accessor.count > 0 && accessor.count <= 12_000_000,
        "invalid or excessive accessor count"
    );
    let stride = view.byte_stride.unwrap_or(0);
    ensure!(
        view.byte_stride.is_none() || (4..=252).contains(&stride) && stride % 4 == 0,
        "invalid byteStride"
    );
    Ok((&buffer[start..view_end], accessor, stride))
}

fn read_tangents(
    doc: &Doc,
    buffers: &[Option<Vec<u8>>],
    i: usize,
    count: usize,
) -> Result<Vec<[f32; 4]>> {
    let (bytes, a, stride) = view_bytes(doc, buffers, i)?;
    let stride = if stride == 0 { 16 } else { stride };
    ensure!(
        a.ty == "VEC4"
            && a.component_type == GL_FLOAT
            && a.count == count
            && stride >= 16
            && (count - 1) * stride + 16 <= bytes.len(),
        "invalid TANGENT accessor"
    );
    bytes
        .chunks(stride)
        .take(count)
        .map(|v| {
            let t: [f32; 4] = std::array::from_fn(|j| {
                f32::from_le_bytes(v[j * 4..j * 4 + 4].try_into().unwrap())
            });
            ensure!(
                t.iter().all(|f| f.is_finite()) && t[3].abs() == 1.0,
                "invalid tangent handedness or direction"
            );
            Ok(t)
        })
        .collect()
}

fn read_uv(doc: &Doc, buffers: &[Option<Vec<u8>>], i: usize) -> Result<Vec<[f32; 2]>> {
    let (bytes, a, stride) = view_bytes(doc, buffers, i)?;
    ensure!(a.ty == "VEC2", "TEXCOORD_0 must be VEC2");
    let width = match (a.component_type, a.normalized) {
        (GL_FLOAT, false) => 8,
        (5121, true) => 2,
        (GL_UNSIGNED_SHORT, true) => 4,
        _ => bail!("unsupported UV encoding"),
    };
    let step = if stride == 0 { width } else { stride };
    ensure!(
        step >= width && (a.count - 1) * step + width <= bytes.len(),
        "invalid UV range"
    );
    bytes
        .chunks(step)
        .take(a.count)
        .map(|v| {
            let uv = [0, 1].map(|j| match width {
                2 => v[j] as f32 / 255.,
                4 => u16::from_le_bytes([v[j * 2], v[j * 2 + 1]]) as f32 / 65535.,
                _ => f32::from_le_bytes(v[j * 4..j * 4 + 4].try_into().unwrap()),
            });
            ensure!(uv.iter().all(|x| x.is_finite()), "non-finite UV");
            Ok(uv)
        })
        .collect()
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
    ensure!(
        stride >= 12 && (accessor.count - 1) * stride + 12 <= bytes.len(),
        "invalid VEC3 range"
    );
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
        5121 => 1,
        GL_UNSIGNED_SHORT => 2,
        GL_UNSIGNED_INT => 4,
        _ => bail!(
            "index component type {} is not u8, u16 or u32",
            accessor.component_type
        ),
    };
    let stride = if stride == 0 { width } else { stride };
    ensure!(
        stride >= width && (accessor.count - 1) * stride + width <= bytes.len(),
        "invalid index range"
    );
    if accessor.count % 3 != 0 {
        bail!("index count {} is not divisible by 3", accessor.count);
    }
    let mut out = Vec::with_capacity(accessor.count);
    for i in 0..accessor.count {
        let at = i * stride;
        if at + width > bytes.len() {
            bail!("index accessor ran past its buffer");
        }
        let index = if width == 1 {
            bytes[at] as u32
        } else if width == 2 {
            u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as u32
        } else {
            u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
        };
        out.push(index);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARCH: &[u8] = include_bytes!("../../../examples/stone-arch/assets/arch.glb");

    #[test]
    fn arch_draws_indexed_stone_and_nonindexed_bronze_with_nested_transform() {
        let mesh = import_gltf_bytes(ARCH, None).unwrap();
        assert!(mesh.warnings.is_empty());
        assert_eq!(mesh.parts.len(), 3);
        let stone = &mesh.parts[0];
        let band = &mesh.parts[1];
        let diamond = &mesh.parts[2];
        assert_eq!(stone.material.roughness_factor, 0.86);
        assert_eq!(stone.material.metallic_factor, 0.);
        assert_eq!(band.material, diamond.material);
        assert_eq!(diamond.material.base_color_factor, [0.96, 0.39, 0.08, 1.]);
        assert_eq!(diamond.material.metallic_factor, 0.85);
        assert_eq!(diamond.material.roughness_factor, 0.26);
        assert_eq!(stone.indices.end, band.indices.start);
        assert_eq!(band.indices.end, diamond.indices.start);
        assert_eq!(diamond.indices.len(), 84);
        assert_eq!(diamond.indices.end as usize, mesh.indices.len());
        let i = mesh.indices[diamond.indices.start as usize] as usize;
        assert_eq!(mesh.uvs[i + 1], [1., 0.]);
        let rotation = Mat4::from_rotation_y(0.3);
        let expected = rotation.transform_point3(Vec3::new(0., 4.2 - 0.306, 0.635));
        assert!(expected.abs_diff_eq(mesh.vertices[i].position.into(), 1e-5));
        assert!(
            rotation
                .transform_vector3(Vec3::Z)
                .abs_diff_eq(mesh.vertices[i].normal.into(), 1e-5)
        );
    }

    #[test]
    fn embedded_maps_are_shared_and_keep_linear_channel_data() {
        let model = import_gltf_bytes(ARCH, None).unwrap();
        assert_eq!(model.images.len(), 6);
        let stone = &model.parts[0];
        let bronze = &model.parts[1];
        assert_eq!(stone.maps.map(|m| m.unwrap().image), [0, 1, 2]);
        assert_eq!(bronze.maps.map(|m| m.unwrap().image), [3, 4, 5]);
        assert_eq!(model.parts[2].maps, bronze.maps);
        assert_eq!(stone.normal_scale, 0.85);
        assert_eq!(bronze.normal_scale, 0.7);
        let mr = &model.images[&1];
        assert_eq!(mr.dimensions(), (128, 128));
        assert!(mr.pixels().all(|p| p[0] == 255 && p[1] > 0 && p[2] == 0));
        assert!(model.images[&2].pixels().any(|p| p[0] > 140 && p[2] > 200));
        assert_eq!(model.tangents.len(), model.vertices.len());
    }

    #[test]
    fn exact_embedded_ranges_share_the_same_canonical_image() {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            3,
            image::Rgba([64, 128, 192, 255]),
        ))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
        let data = bytes.into_inner();
        let doc = serde_json::from_value::<Doc>(serde_json::json!({
            "buffers": [{"byteLength":data.len()}],
            "bufferViews": [
                {"buffer":0, "byteLength":data.len()},
                {"buffer":0, "byteLength":data.len()}
            ],
            "images": [
                {"bufferView":0,"mimeType":"image/png"},
                {"bufferView":1,"mimeType":"image/png"}
            ]
        }))
        .unwrap();
        let repeat = TextureSampler::default();
        let clamp = TextureSampler {
            wrap_s: Some(33071),
            ..repeat
        };
        let mut mesh = ImportedMesh {
            vertices: vec![],
            indices: vec![],
            uvs: vec![],
            tangents: vec![],
            images: Default::default(),
            warnings: vec![],
            parts: vec![MeshPart {
                indices: 0..0,
                material: GltfPbrMetallicRoughness::default(),
                normal_scale: 1.0,
                blend: false,
                emission: [0.; 3],
                transmission: [0.; 4],
                cutoff: 0.,
                maps: [
                    Some(TextureRef {
                        image: 0,
                        sampler: repeat,
                    }),
                    Some(TextureRef {
                        image: 1,
                        sampler: clamp,
                    }),
                    None,
                ],
            }],
        };
        decode_material_images(&mut mesh, &doc, &[Some(data)]).unwrap();
        assert_eq!(mesh.images.len(), 1);
        assert_eq!(mesh.parts[0].maps[0].unwrap().image, 0);
        assert_eq!(mesh.parts[0].maps[1].unwrap().image, 0);
        assert_eq!(mesh.parts[0].maps[1].unwrap().sampler, clamp);
        assert_eq!(mesh.images[&0].dimensions(), (4, 3));
        assert_eq!(mesh.images[&0].get_pixel(0, 0).0, [64, 128, 192, 255]);
    }

    #[test]
    fn material_reduction_uses_the_correct_transfer_function() {
        let picture = image::RgbaImage::from_fn(2, 2, |x, y| {
            let v = if (x + y) % 2 == 0 { 0 } else { 255 };
            image::Rgba([v, v, v, 255])
        });
        let color = reduce_material_image(&picture, 1, true);
        let packed = reduce_material_image(&picture, 1, false);
        assert_eq!(color.dimensions(), (1, 1));
        assert_eq!(packed.get_pixel(0, 0).0, [128, 128, 128, 255]);
        assert!(color.get_pixel(0, 0).0[0] > 180);
        assert_eq!(color.get_pixel(0, 0).0[3], 255);
    }

    #[test]
    fn bad_texture_references_missing_uv_and_invalid_png_are_errors() {
        let (json, mut bin) = parse_glb(ARCH).unwrap();
        let original: serde_json::Value = serde_json::from_slice(&json).unwrap();
        for (ptr, value, reason) in [
            (
                "/textures/0/source",
                serde_json::json!(999),
                "missing source image",
            ),
            (
                "/images/0/bufferView",
                serde_json::json!(999),
                "invalid image bufferView",
            ),
            (
                "/images/0/mimeType",
                serde_json::json!("image/gif"),
                "PNG or JPEG",
            ),
            (
                "/meshes/0/primitives/0/attributes",
                serde_json::json!({"POSITION":0}),
                "requires TEXCOORD_0",
            ),
        ] {
            let mut doc = original.clone();
            *doc.pointer_mut(ptr).unwrap() = value;
            let err =
                decode_mesh(&serde_json::to_vec(&doc).unwrap(), None, Some(&bin)).unwrap_err();
            assert!(format!("{err:#}").contains(reason), "{err:#}");
        }
        let view = original["images"][0]["bufferView"].as_u64().unwrap() as usize;
        let offset = original["bufferViews"][view]["byteOffset"]
            .as_u64()
            .unwrap() as usize;
        bin[offset] = 0;
        let err = decode_mesh(&json, None, Some(&bin)).unwrap_err();
        assert!(format!("{err:#}").contains("image header"));
    }

    #[test]
    fn second_uv_set_drops_only_its_texture() {
        let (json, bin) = parse_glb(ARCH).unwrap();
        let mut doc: serde_json::Value = serde_json::from_slice(&json).unwrap();
        doc["materials"][0]["normalTexture"] = serde_json::json!({"index":2,"texCoord":1});
        let model = decode_mesh(&serde_json::to_vec(&doc).unwrap(), None, Some(&bin)).unwrap();
        let part = &model.parts[0];
        assert!(part.maps[0].is_some() && part.maps[1].is_some());
        assert!(part.maps[2].is_none());
        assert!(model.warnings.iter().any(|w| w.contains("TEXCOORD_0")));
    }

    #[test]
    fn uri_image_keeps_material_factors_and_other_maps() {
        let (json, bin) = parse_glb(ARCH).unwrap();
        let mut doc: serde_json::Value = serde_json::from_slice(&json).unwrap();
        doc["images"][0] = serde_json::json!({"uri":"legacy.png"});
        let model = decode_mesh(&serde_json::to_vec(&doc).unwrap(), None, Some(&bin)).unwrap();
        let part = &model.parts[0];
        assert!(part.maps[0].is_none());
        assert!(part.maps[1].is_some() && part.maps[2].is_some());
        assert_eq!(part.material.base_color_factor, [0.62, 0.49, 0.35, 1.0]);
        assert!(!model.images.contains_key(&0));
        assert!(
            model
                .warnings
                .iter()
                .any(|w| w.contains("URI images are unsupported"))
        );
    }

    #[test]
    fn jpeg_and_default_normal_scale() {
        let (json, mut bin) = parse_glb(ARCH).unwrap();
        let mut doc: serde_json::Value = serde_json::from_slice(&json).unwrap();
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpg)
            .encode(&[180, 90, 35], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        let view = doc["images"][0]["bufferView"].as_u64().unwrap() as usize;
        doc["images"][0]["mimeType"] = serde_json::json!("image/jpeg");
        doc["bufferViews"][view] =
            serde_json::json!({"buffer":0,"byteOffset":bin.len(),"byteLength":jpg.len()});
        bin.extend(jpg);
        doc["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
        doc["materials"][0]["normalTexture"] = serde_json::json!({"index":2});
        let model = decode_mesh(&serde_json::to_vec(&doc).unwrap(), None, Some(&bin)).unwrap();
        assert_eq!(model.images[&0].dimensions(), (1, 1));
        assert_eq!(model.parts[0].normal_scale, 1.);
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn each_map_changes_the_headless_render() -> Result<()> {
        use crate::{GpuContext, SceneRenderer, ShadingMode};
        use cairn_scene::{FlyCamera, Scene};
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/stone-arch");
        let mut scene = Scene::load(&root.join("arch.cairn"))?;
        let gpu = GpuContext::new_headless(384, 216)?;
        let mut renderer = SceneRenderer::new_headless(&gpu.device);
        renderer.set_show_grid(false);
        let dir = std::env::temp_dir().join(format!("cairn-maps-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        renderer.set_project_root(&dir);
        let (json, bin) = parse_glb(ARCH)?;
        let mut render = |name: &str, mode| -> Result<Vec<u8>> {
            let mut doc: serde_json::Value = serde_json::from_slice(&json)?;
            for material in doc["materials"].as_array_mut().unwrap() {
                // Keep the normal-map signal measurable after mip filtering at this test resolution.
                material["normalTexture"]["scale"] = serde_json::json!(6.0);
                if name == "normalTexture" {
                    material.as_object_mut().unwrap().remove(name);
                } else {
                    material["pbrMetallicRoughness"]
                        .as_object_mut()
                        .unwrap()
                        .remove(name);
                }
            }
            let mut header = serde_json::to_vec(&doc)?;
            header.resize(header.len().next_multiple_of(4), b' ');
            let mut file = ARCH[..20].to_vec();
            file[8..12].copy_from_slice(&((28 + header.len() + bin.len()) as u32).to_le_bytes());
            file[12..16].copy_from_slice(&(header.len() as u32).to_le_bytes());
            file.extend(header);
            file.extend((bin.len() as u32).to_le_bytes());
            file.extend(b"BIN\0");
            file.extend_from_slice(&bin);
            let path = format!("{name}.glb");
            std::fs::write(dir.join(&path), file)?;
            scene.entities[1].mesh_path = Some(path);
            let output = dir.join("frame.png");
            renderer.render_to_png(
                &gpu.device,
                &gpu.queue,
                384,
                216,
                &FlyCamera::default(),
                &scene,
                mode,
                &output,
            )?;
            Ok(image::open(output)?.into_rgb8().into_raw())
        };
        for (map, mode) in [
            ("baseColorTexture", ShadingMode::Unlit),
            ("metallicRoughnessTexture", ShadingMode::Shaded),
            ("normalTexture", ShadingMode::Normals),
        ] {
            let full = render("full", mode)?;
            let disabled = render(map, mode)?;
            let changed = full
                .iter()
                .zip(disabled)
                .filter(|(a, b)| a.abs_diff(*b) > 2)
                .count();
            assert!(changed > 100, "{map} affected only {changed} channels");
        }
        // A replacement under the same asset path is picked up by the editor's Reload models.
        scene.entities[1].mesh_path = Some("full.glb".to_owned());
        let output = dir.join("frame.png");
        let render_current = |renderer: &mut SceneRenderer| -> Result<Vec<u8>> {
            renderer.render_to_png(
                &gpu.device,
                &gpu.queue,
                384,
                216,
                &FlyCamera::default(),
                &scene,
                ShadingMode::Unlit,
                &output,
            )?;
            Ok(image::open(&output)?.into_rgb8().into_raw())
        };
        let original = render_current(&mut renderer)?;
        std::fs::copy(dir.join("baseColorTexture.glb"), dir.join("full.glb"))?;
        assert_eq!(original, render_current(&mut renderer)?);
        renderer.reload_project_models();
        assert_ne!(original, render_current(&mut renderer)?);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn malformed_assets_fail_before_upload() {
        assert!(import_gltf_bytes(&ARCH[..ARCH.len() - 1], None).is_err());
        let (json, bin) = parse_glb(ARCH).unwrap();
        let original: serde_json::Value = serde_json::from_slice(&json).unwrap();
        for (ptr, value, reason) in [
            ("/nodes/1/children/0", 0, "cycle"),
            ("/accessors/0/count", usize::MAX, "count"),
            ("/meshes/0/primitives/0/material", 999, "material"),
        ] {
            let mut doc = original.clone();
            *doc.pointer_mut(ptr).unwrap() = serde_json::json!(value);
            let e = decode_mesh(&serde_json::to_vec(&doc).unwrap(), None, Some(&bin)).unwrap_err();
            assert!(format!("{e:#}").contains(reason), "{e:#}");
        }
        let mut bad = bin;
        let offset = original["bufferViews"][3]["byteOffset"].as_u64().unwrap() as usize;
        bad[offset..offset + 2].fill(255);
        assert!(
            format!("{:#}", decode_mesh(&json, None, Some(&bad)).unwrap_err())
                .contains("index outside")
        );
    }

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
