//! Wavefront `.obj` mesh and `.mtl` material library parser.
//!
//! Supports:
//! - Vertex positions (`v`), texture coordinates (`vt`), and normals (`vn`)
//! - All face vertex reference forms: `v`, `v/vt`, `v//vn`, and `v/vt/vn`
//! - 1-based positive and relative negative indices
//! - Polygon fan triangulation for n-gons (`n >= 3`)
//! - Area-weighted smooth normal generation
//! - Vertex deduplication by `(position, uv, normal)` index triplet
//! - Object (`o`), group (`g`), `mtllib`, and `usemtl` submesh splitting
//! - Wavefront `.mtl` material parsing (`Ka`, `Kd`, `Ks`, `Ke`, `Ns`, `d`, `Tr`, `Ni`, `illum`, and texture maps)

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::path::Path;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Errors produced while parsing or loading Wavefront `.obj` or `.mtl` data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ObjError {
    /// A floating-point token failed to parse.
    ParseFloat { line: usize, value: String },
    /// An integer token failed to parse.
    ParseInt { line: usize, value: String },
    /// A directive was missing one or more required arguments.
    MissingField { line: usize, keyword: String },
    /// A face vertex index was zero or out of bounds for its attribute array.
    InvalidIndex {
        line: usize,
        index: i32,
        len: usize,
        kind: String,
    },
    /// A face directive was malformed (for example fewer than 3 vertices).
    InvalidFace { line: usize, message: String },
    /// An I/O error occurred while reading a file from disk.
    Io { path: String, message: String },
}

impl fmt::Display for ObjError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParseFloat { line, value } => {
                write!(f, "line {line}: invalid float '{value}'")
            }
            Self::ParseInt { line, value } => {
                write!(f, "line {line}: invalid integer '{value}'")
            }
            Self::MissingField { line, keyword } => {
                write!(f, "line {line}: missing required field for '{keyword}'")
            }
            Self::InvalidIndex {
                line,
                index,
                len,
                kind,
            } => {
                write!(
                    f,
                    "line {line}: {kind} index {index} out of bounds (len {len})"
                )
            }
            Self::InvalidFace { line, message } => {
                write!(f, "line {line}: invalid face: {message}")
            }
            Self::Io { path, message } => {
                write!(f, "failed to read '{path}': {message}")
            }
        }
    }
}

impl std::error::Error for ObjError {}

/// Options controlling how a Wavefront `.obj` file is parsed and processed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjLoadOptions {
    /// Generate area-weighted smooth normals when the source omits normals.
    pub generate_normals_if_missing: bool,
    /// Flip the vertical texture coordinate (`v = 1.0 - v`).
    pub flip_v: bool,
    /// Reuse vertices that share identical `(position, uv, normal)` indices.
    pub deduplicate_vertices: bool,
}

impl Default for ObjLoadOptions {
    fn default() -> Self {
        Self {
            generate_normals_if_missing: true,
            flip_v: false,
            deduplicate_vertices: true,
        }
    }
}

/// A single vertex emitted by the `.obj` parser.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ObjVertex {
    /// Local-space position.
    pub position: Vec3,
    /// Unit-length vertex normal (or `Vec3::ZERO` if omitted and generation disabled).
    pub normal: Vec3,
    /// Texture coordinates (`Vec2::ZERO` if omitted).
    pub uv: Vec2,
}

/// A contiguous triangle range within an [`ObjMesh`] sharing a name and material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjSubmesh {
    /// Object or group name (`"default"` when unnamed).
    pub name: String,
    /// Material name referenced by `usemtl`, if any.
    pub material: Option<String>,
    /// Starting index inside [`ObjMesh::indices`].
    pub index_offset: usize,
    /// Number of indices (always a multiple of 3).
    pub index_count: usize,
}

/// Material definition parsed from a Wavefront `.mtl` library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjMaterial {
    /// Material identifier declared by `newmtl`.
    pub name: String,
    /// Ambient reflectance (`Ka`).
    pub ambient: [f32; 3],
    /// Diffuse reflectance (`Kd`).
    pub diffuse: [f32; 3],
    /// Specular reflectance (`Ks`).
    pub specular: [f32; 3],
    /// Emissive radiance (`Ke`).
    pub emissive: [f32; 3],
    /// Specular exponent (`Ns`).
    pub shininess: f32,
    /// Opacity (`d`, or `1.0 - Tr`).
    pub opacity: f32,
    /// Index of refraction (`Ni`).
    pub ior: f32,
    /// Illumination model (`illum`).
    pub illum: u32,
    /// Ambient texture map path (`map_Ka`).
    pub ambient_map: Option<String>,
    /// Diffuse/albedo texture map path (`map_Kd`).
    pub diffuse_map: Option<String>,
    /// Specular texture map path (`map_Ks`).
    pub specular_map: Option<String>,
    /// Emissive texture map path (`map_Ke`).
    pub emissive_map: Option<String>,
    /// Normal or bump map path (`map_Bump`, `bump`, or `norm`).
    pub normal_map: Option<String>,
    /// Roughness map path (`map_Pr`).
    pub roughness_map: Option<String>,
    /// Metallic map path (`map_Pm`).
    pub metallic_map: Option<String>,
    /// Alpha/opacity map path (`map_d`).
    pub alpha_map: Option<String>,
}

impl Default for ObjMaterial {
    fn default() -> Self {
        Self {
            name: String::new(),
            ambient: [0.2, 0.2, 0.2],
            diffuse: [0.8, 0.8, 0.8],
            specular: [0.0, 0.0, 0.0],
            emissive: [0.0, 0.0, 0.0],
            shininess: 0.0,
            opacity: 1.0,
            ior: 1.0,
            illum: 2,
            ambient_map: None,
            diffuse_map: None,
            specular_map: None,
            emissive_map: None,
            normal_map: None,
            roughness_map: None,
            metallic_map: None,
            alpha_map: None,
        }
    }
}

/// Collection of materials loaded from one or more Wavefront `.mtl` files.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MtlLibrary {
    /// Materials keyed by their `newmtl` name in deterministic sorted order.
    pub materials: BTreeMap<String, ObjMaterial>,
}

impl MtlLibrary {
    /// Parse a Wavefront `.mtl` source string into a material library.
    pub fn parse(source: &str) -> Result<Self, ObjError> {
        parse_mtl(source)
    }

    /// Read and parse a Wavefront `.mtl` file from disk.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, ObjError> {
        load_mtl_file(path)
    }

    /// Look up a material by name.
    pub fn get(&self, name: &str) -> Option<&ObjMaterial> {
        self.materials.get(name)
    }
}

/// Triangulated mesh data parsed from a Wavefront `.obj` source.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ObjMesh {
    /// Interleaved vertices.
    pub vertices: Vec<ObjVertex>,
    /// Triangle index list (length is always a multiple of 3).
    pub indices: Vec<u32>,
    /// Submesh ranges grouped by object/group name and material.
    pub submeshes: Vec<ObjSubmesh>,
    /// Material library filenames referenced via `mtllib`.
    pub mtl_libs: Vec<String>,
    /// Loaded material definitions referenced by this mesh.
    pub materials: BTreeMap<String, ObjMaterial>,
    /// `true` if every emitted vertex originally had an explicit `vn` normal.
    pub has_normals: bool,
    /// `true` if at least one emitted vertex had an explicit `vt` coordinate.
    pub has_uvs: bool,
}

impl ObjMesh {
    /// Number of vertices in the mesh.
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Number of triangles in the mesh.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Axis-aligned bounding box `(min, max)` of vertex positions, or `None` if empty.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = self.vertices.first()?.position;
        let mut min = first;
        let mut max = first;
        for v in &self.vertices[1..] {
            min = min.min(v.position);
            max = max.max(v.position);
        }
        Some((min, max))
    }

    /// Merge materials from an [`MtlLibrary`] into this mesh.
    pub fn attach_mtl(&mut self, library: MtlLibrary) {
        self.materials.extend(library.materials);
    }

    /// Recompute area-weighted smooth vertex normals from the triangle index buffer.
    ///
    /// Vertices with zero accumulated normal (degenerate or isolated triangles)
    /// fall back to `Vec3::Y`.
    pub fn generate_smooth_normals(&mut self) {
        let mut accum = vec![Vec3::ZERO; self.vertices.len()];

        for tri in self.indices.as_chunks::<3>().0 {
            let i0 = tri[0] as usize;
            let i1 = tri[1] as usize;
            let i2 = tri[2] as usize;
            if i0 >= self.vertices.len() || i1 >= self.vertices.len() || i2 >= self.vertices.len() {
                continue;
            }
            let p0 = self.vertices[i0].position;
            let p1 = self.vertices[i1].position;
            let p2 = self.vertices[i2].position;
            let area_normal = (p1 - p0).cross(p2 - p0);
            accum[i0] += area_normal;
            accum[i1] += area_normal;
            accum[i2] += area_normal;
        }

        for (vertex, sum) in self.vertices.iter_mut().zip(accum) {
            vertex.normal = if sum.length_squared() > 1e-12 {
                sum.normalize()
            } else {
                Vec3::Y
            };
        }
        self.has_normals = !self.vertices.is_empty();
    }
}

/// Parse a Wavefront `.obj` string using [`ObjLoadOptions::default`].
pub fn parse_obj(source: &str) -> Result<ObjMesh, ObjError> {
    parse_obj_with_options(source, ObjLoadOptions::default())
}

/// Parse a Wavefront `.obj` string with explicit [`ObjLoadOptions`].
pub fn parse_obj_with_options(source: &str, options: ObjLoadOptions) -> Result<ObjMesh, ObjError> {
    let mut positions: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<Vec2> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();

    let mut vertices: Vec<ObjVertex> = Vec::new();
    let mut vertex_has_normal: Vec<bool> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut submeshes: Vec<ObjSubmesh> = Vec::new();
    let mut mtl_libs: Vec<String> = Vec::new();

    let mut dedup: HashMap<(usize, Option<usize>, Option<usize>), u32> = HashMap::new();

    let mut current_name = String::from("default");
    let mut current_material: Option<String> = None;
    let mut submesh_start = 0usize;
    let mut has_any_uv = false;
    let mut all_have_normals = true;

    let flush_submesh = |submeshes: &mut Vec<ObjSubmesh>,
                         name: &str,
                         material: &Option<String>,
                         start: &mut usize,
                         total_indices: usize| {
        if total_indices > *start {
            submeshes.push(ObjSubmesh {
                name: name.to_owned(),
                material: material.clone(),
                index_offset: *start,
                index_count: total_indices - *start,
            });
            *start = total_indices;
        }
    };

    for (line_idx, raw_line) in source.lines().enumerate() {
        let line_no = line_idx + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }

        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };

        match keyword {
            "v" => {
                let x = parse_next_f32(&mut parts, line_no, "v")?;
                let y = parse_next_f32(&mut parts, line_no, "v")?;
                let z = parse_next_f32(&mut parts, line_no, "v")?;
                let w = match parts.next() {
                    Some(token) => parse_f32(token, line_no)?,
                    None => 1.0,
                };
                let pos = if w != 0.0 && (w - 1.0).abs() > f32::EPSILON {
                    Vec3::new(x / w, y / w, z / w)
                } else {
                    Vec3::new(x, y, z)
                };
                positions.push(pos);
            }
            "vt" => {
                let u = parse_next_f32(&mut parts, line_no, "vt")?;
                let raw_v = match parts.next() {
                    Some(token) => parse_f32(token, line_no)?,
                    None => 0.0,
                };
                let v = if options.flip_v { 1.0 - raw_v } else { raw_v };
                uvs.push(Vec2::new(u, v));
            }
            "vn" => {
                let x = parse_next_f32(&mut parts, line_no, "vn")?;
                let y = parse_next_f32(&mut parts, line_no, "vn")?;
                let z = parse_next_f32(&mut parts, line_no, "vn")?;
                let n = Vec3::new(x, y, z);
                normals.push(if n.length_squared() > 1e-12 {
                    n.normalize()
                } else {
                    Vec3::ZERO
                });
            }
            "f" => {
                let tokens: Vec<&str> = parts.collect();
                if tokens.len() < 3 {
                    return Err(ObjError::InvalidFace {
                        line: line_no,
                        message: format!("expected at least 3 vertices, found {}", tokens.len()),
                    });
                }

                let mut face_indices = Vec::with_capacity(tokens.len());
                for token in tokens {
                    let (pi, ti, ni) = parse_face_vertex(
                        token,
                        line_no,
                        positions.len(),
                        uvs.len(),
                        normals.len(),
                    )?;

                    if ti.is_some() {
                        has_any_uv = true;
                    }
                    if ni.is_none() {
                        all_have_normals = false;
                    }

                    let out_index = if options.deduplicate_vertices {
                        if let Some(&existing) = dedup.get(&(pi, ti, ni)) {
                            existing
                        } else {
                            let idx = u32::try_from(vertices.len()).map_err(|_| {
                                ObjError::InvalidFace {
                                    line: line_no,
                                    message: "vertex count exceeds u32::MAX".to_owned(),
                                }
                            })?;
                            vertices.push(ObjVertex {
                                position: positions[pi],
                                normal: ni.map_or(Vec3::ZERO, |i| normals[i]),
                                uv: ti.map_or(Vec2::ZERO, |i| uvs[i]),
                            });
                            vertex_has_normal.push(ni.is_some());
                            dedup.insert((pi, ti, ni), idx);
                            idx
                        }
                    } else {
                        let idx =
                            u32::try_from(vertices.len()).map_err(|_| ObjError::InvalidFace {
                                line: line_no,
                                message: "vertex count exceeds u32::MAX".to_owned(),
                            })?;
                        vertices.push(ObjVertex {
                            position: positions[pi],
                            normal: ni.map_or(Vec3::ZERO, |i| normals[i]),
                            uv: ti.map_or(Vec2::ZERO, |i| uvs[i]),
                        });
                        vertex_has_normal.push(ni.is_some());
                        idx
                    };

                    face_indices.push(out_index);
                }

                // Fan triangulation: (0, i, i + 1)
                let anchor = face_indices[0];
                for i in 1..(face_indices.len() - 1) {
                    indices.push(anchor);
                    indices.push(face_indices[i]);
                    indices.push(face_indices[i + 1]);
                }
            }
            "o" | "g" => {
                let name = line[keyword.len()..].trim();
                let next_name = if name.is_empty() { "default" } else { name };
                if next_name != current_name {
                    flush_submesh(
                        &mut submeshes,
                        &current_name,
                        &current_material,
                        &mut submesh_start,
                        indices.len(),
                    );
                    current_name = next_name.to_owned();
                }
            }
            "usemtl" => {
                let mat = line[keyword.len()..].trim();
                let next_mat = if mat.is_empty() {
                    None
                } else {
                    Some(mat.to_owned())
                };
                if next_mat != current_material {
                    flush_submesh(
                        &mut submeshes,
                        &current_name,
                        &current_material,
                        &mut submesh_start,
                        indices.len(),
                    );
                    current_material = next_mat;
                }
            }
            "mtllib" => {
                let lib = line[keyword.len()..].trim();
                if !lib.is_empty() {
                    mtl_libs.push(lib.to_owned());
                }
            }
            _ => {
                // Ignore unsupported or metadata directives (e.g. `s`, `l`, `p`, `vp`).
            }
        }
    }

    flush_submesh(
        &mut submeshes,
        &current_name,
        &current_material,
        &mut submesh_start,
        indices.len(),
    );

    let mut mesh = ObjMesh {
        vertices,
        indices,
        submeshes,
        mtl_libs,
        materials: BTreeMap::new(),
        has_normals: false,
        has_uvs: has_any_uv,
    };

    if mesh.vertices.is_empty() {
        mesh.has_normals = false;
    } else if all_have_normals {
        mesh.has_normals = true;
    } else if options.generate_normals_if_missing {
        generate_missing_smooth_normals(&mut mesh, &vertex_has_normal);
    } else {
        mesh.has_normals = false;
    }

    Ok(mesh)
}

/// Parse a Wavefront `.mtl` material library string.
pub fn parse_mtl(source: &str) -> Result<MtlLibrary, ObjError> {
    let mut materials: BTreeMap<String, ObjMaterial> = BTreeMap::new();
    let mut current: Option<ObjMaterial> = None;

    for (line_idx, raw_line) in source.lines().enumerate() {
        let line_no = line_idx + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }

        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };

        if keyword == "newmtl" {
            let name = line[keyword.len()..].trim();
            if name.is_empty() {
                return Err(ObjError::MissingField {
                    line: line_no,
                    keyword: "newmtl".to_owned(),
                });
            }
            if let Some(prev) = current.take() {
                materials.insert(prev.name.clone(), prev);
            }
            current = Some(ObjMaterial {
                name: name.to_owned(),
                ..ObjMaterial::default()
            });
            continue;
        }

        let Some(mat) = current.as_mut() else {
            continue;
        };

        match keyword {
            "Ka" => mat.ambient = parse_mtl_color(&mut parts, line_no, "Ka")?,
            "Kd" => mat.diffuse = parse_mtl_color(&mut parts, line_no, "Kd")?,
            "Ks" => mat.specular = parse_mtl_color(&mut parts, line_no, "Ks")?,
            "Ke" => mat.emissive = parse_mtl_color(&mut parts, line_no, "Ke")?,
            "Ns" => mat.shininess = parse_next_f32(&mut parts, line_no, "Ns")?,
            "d" => mat.opacity = parse_next_f32(&mut parts, line_no, "d")?,
            "Tr" => mat.opacity = 1.0 - parse_next_f32(&mut parts, line_no, "Tr")?,
            "Ni" => mat.ior = parse_next_f32(&mut parts, line_no, "Ni")?,
            "illum" => {
                let token = parts.next().ok_or_else(|| ObjError::MissingField {
                    line: line_no,
                    keyword: "illum".to_owned(),
                })?;
                mat.illum = token.parse::<u32>().map_err(|_| ObjError::ParseInt {
                    line: line_no,
                    value: token.to_owned(),
                })?;
            }
            "map_Ka" => mat.ambient_map = parse_map_path(line[keyword.len()..].trim()),
            "map_Kd" => mat.diffuse_map = parse_map_path(line[keyword.len()..].trim()),
            "map_Ks" => mat.specular_map = parse_map_path(line[keyword.len()..].trim()),
            "map_Ke" => mat.emissive_map = parse_map_path(line[keyword.len()..].trim()),
            "map_Bump" | "bump" | "norm" => {
                mat.normal_map = parse_map_path(line[keyword.len()..].trim());
            }
            "map_Pr" => mat.roughness_map = parse_map_path(line[keyword.len()..].trim()),
            "map_Pm" => mat.metallic_map = parse_map_path(line[keyword.len()..].trim()),
            "map_d" => mat.alpha_map = parse_map_path(line[keyword.len()..].trim()),
            _ => {
                // Ignore unsupported MTL directives.
            }
        }
    }

    if let Some(last) = current.take() {
        materials.insert(last.name.clone(), last);
    }

    Ok(MtlLibrary { materials })
}

/// Read and parse a Wavefront `.obj` file using [`ObjLoadOptions::default`].
pub fn load_obj_file(path: impl AsRef<Path>) -> Result<ObjMesh, ObjError> {
    load_obj_file_with_options(path, ObjLoadOptions::default())
}

/// Read and parse a Wavefront `.obj` file and any referenced `.mtl` libraries.
pub fn load_obj_file_with_options(
    path: impl AsRef<Path>,
    options: ObjLoadOptions,
) -> Result<ObjMesh, ObjError> {
    let path = path.as_ref();
    let source = fs::read_to_string(path).map_err(|err| ObjError::Io {
        path: path.display().to_string(),
        message: err.to_string(),
    })?;

    let mut mesh = parse_obj_with_options(&source, options)?;
    if let Some(parent) = path.parent() {
        for lib_name in mesh.mtl_libs.clone() {
            let mtl_path = parent.join(&lib_name);
            if mtl_path.exists() {
                let lib = load_mtl_file(&mtl_path)?;
                mesh.attach_mtl(lib);
            }
        }
    }
    Ok(mesh)
}

/// Read and parse a Wavefront `.mtl` file from disk.
pub fn load_mtl_file(path: impl AsRef<Path>) -> Result<MtlLibrary, ObjError> {
    let path = path.as_ref();
    let source = fs::read_to_string(path).map_err(|err| ObjError::Io {
        path: path.display().to_string(),
        message: err.to_string(),
    })?;
    parse_mtl(&source)
}

fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(pos) => &line[..pos],
        None => line,
    }
}

fn parse_f32(token: &str, line: usize) -> Result<f32, ObjError> {
    token.parse::<f32>().map_err(|_| ObjError::ParseFloat {
        line,
        value: token.to_owned(),
    })
}

fn parse_next_f32<'a>(
    parts: &mut impl Iterator<Item = &'a str>,
    line: usize,
    keyword: &str,
) -> Result<f32, ObjError> {
    let token = parts.next().ok_or_else(|| ObjError::MissingField {
        line,
        keyword: keyword.to_owned(),
    })?;
    parse_f32(token, line)
}

fn parse_mtl_color<'a>(
    parts: &mut impl Iterator<Item = &'a str>,
    line: usize,
    keyword: &str,
) -> Result<[f32; 3], ObjError> {
    let r = parse_next_f32(parts, line, keyword)?;
    let Some(g_token) = parts.next() else {
        // Wavefront MTL allows a single grayscale value.
        return Ok([r, r, r]);
    };
    let g = parse_f32(g_token, line)?;
    let b = parse_next_f32(parts, line, keyword)?;
    Ok([r, g, b])
}

fn parse_map_path(rest: &str) -> Option<String> {
    if rest.is_empty() {
        return None;
    }
    // Skip common leading option flags such as `-bm 1.0`, `-s 1 1 1`, `-o 0 0 0`.
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            "-bm" | "-boost" | "-clamp" | "-imfchan" | "-mm" | "-texres" | "-type" => {
                i += 2;
            }
            "-blendu" | "-blendv" | "-cc" => {
                i += 2;
            }
            "-o" | "-s" | "-t" => {
                i += 4;
            }
            _ => break,
        }
    }
    if i >= tokens.len() {
        return None;
    }
    Some(tokens[i..].join(" "))
}

fn resolve_index(
    token: &str,
    line: usize,
    len: usize,
    kind: &'static str,
) -> Result<usize, ObjError> {
    let raw = token.parse::<i32>().map_err(|_| ObjError::ParseInt {
        line,
        value: token.to_owned(),
    })?;
    if raw == 0 {
        return Err(ObjError::InvalidIndex {
            line,
            index: raw,
            len,
            kind: kind.to_owned(),
        });
    }

    let resolved = if raw > 0 {
        i64::from(raw) - 1
    } else {
        len as i64 + i64::from(raw)
    };

    if resolved < 0 || resolved >= len as i64 {
        return Err(ObjError::InvalidIndex {
            line,
            index: raw,
            len,
            kind: kind.to_owned(),
        });
    }

    Ok(resolved as usize)
}

fn parse_face_vertex(
    token: &str,
    line: usize,
    pos_len: usize,
    uv_len: usize,
    norm_len: usize,
) -> Result<(usize, Option<usize>, Option<usize>), ObjError> {
    let mut segments = token.split('/');
    let pos_token = segments.next().ok_or_else(|| ObjError::InvalidFace {
        line,
        message: format!("empty vertex reference '{token}'"),
    })?;
    if pos_token.is_empty() {
        return Err(ObjError::InvalidFace {
            line,
            message: format!("missing position index in '{token}'"),
        });
    }
    let pos_idx = resolve_index(pos_token, line, pos_len, "position")?;

    let uv_idx = match segments.next() {
        Some("") | None => None,
        Some(t) => Some(resolve_index(t, line, uv_len, "texcoord")?),
    };

    let norm_idx = match segments.next() {
        Some("") | None => None,
        Some(t) => Some(resolve_index(t, line, norm_len, "normal")?),
    };

    if segments.next().is_some() {
        return Err(ObjError::InvalidFace {
            line,
            message: format!("too many '/' separators in '{token}'"),
        });
    }

    Ok((pos_idx, uv_idx, norm_idx))
}

fn generate_missing_smooth_normals(mesh: &mut ObjMesh, vertex_has_normal: &[bool]) {
    let mut accum = vec![Vec3::ZERO; mesh.vertices.len()];

    for tri in mesh.indices.as_chunks::<3>().0 {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let p0 = mesh.vertices[i0].position;
        let p1 = mesh.vertices[i1].position;
        let p2 = mesh.vertices[i2].position;
        let area_normal = (p1 - p0).cross(p2 - p0);
        accum[i0] += area_normal;
        accum[i1] += area_normal;
        accum[i2] += area_normal;
    }

    for (idx, vertex) in mesh.vertices.iter_mut().enumerate() {
        if !vertex_has_normal[idx] {
            let sum = accum[idx];
            vertex.normal = if sum.length_squared() > 1e-12 {
                sum.normalize()
            } else {
                Vec3::Y
            };
        }
    }
    mesh.has_normals = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: Vec3, b: Vec3, eps: f32) -> bool {
        (a - b).length() <= eps
    }

    #[test]
    fn parses_triangle_with_positions_uvs_and_normals() {
        let src = r#"
            # Simple right triangle
            mtllib test.mtl
            o tri
            usemtl mat_a
            v 0.0 0.0 0.0
            v 1.0 0.0 0.0
            v 0.0 1.0 0.0
            vt 0.0 0.0
            vt 1.0 0.0
            vt 0.0 1.0
            vn 0.0 0.0 1.0
            f 1/1/1 2/2/1 3/3/1
        "#;

        let mesh = parse_obj(src).expect("should parse valid triangle");
        assert_eq!(mesh.vertex_count(), 3);
        assert_eq!(mesh.triangle_count(), 1);
        assert!(mesh.has_normals);
        assert!(mesh.has_uvs);
        assert_eq!(mesh.mtl_libs, vec!["test.mtl"]);
        assert_eq!(mesh.submeshes.len(), 1);
        assert_eq!(mesh.submeshes[0].name, "tri");
        assert_eq!(mesh.submeshes[0].material.as_deref(), Some("mat_a"));
        assert_eq!(mesh.submeshes[0].index_offset, 0);
        assert_eq!(mesh.submeshes[0].index_count, 3);
        assert!(approx_eq(mesh.vertices[0].normal, Vec3::Z, 1e-5));
        assert_eq!(mesh.bounds(), Some((Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0))));
    }

    #[test]
    fn supports_negative_indices_and_all_face_formats() {
        let src = r#"
            v 0 0 0
            v 1 0 0
            v 0 1 0
            vt 0 0
            vt 1 0
            vt 0 1
            vn 0 0 1
            f -3/-3/-1 -2/-2/-1 -1/-1/-1
            f 1//1 2//1 3//1
            f 1/1 2/2 3/3
            f 1 2 3
        "#;

        let mesh = parse_obj(src).expect("should parse all face formats");
        assert_eq!(mesh.triangle_count(), 4);
        assert_eq!(mesh.indices.len(), 12);
    }

    #[test]
    fn fan_triangulates_quad_and_pentagon() {
        let src = r#"
            v 0 0 0
            v 1 0 0
            v 1 1 0
            v 0 1 0
            v -1 0.5 0
            f 1 2 3 4
            f 1 2 3 4 5
        "#;

        let mesh = parse_obj(src).expect("should fan-triangulate polygons");
        // Quad -> 2 tris, pentagon -> 3 tris
        assert_eq!(mesh.triangle_count(), 5);
        assert_eq!(
            mesh.indices,
            vec![0, 1, 2, 0, 2, 3, 0, 1, 2, 0, 2, 3, 0, 3, 4]
        );
    }

    #[test]
    fn generates_smooth_normals_for_shared_vertices() {
        let src = r#"
            # Two triangles meeting along the Y axis forming a 90-degree corner
            v 0 0 0
            v 1 0 0
            v 0 1 0
            v 0 0 1
            f 1 2 3
            f 1 3 4
        "#;

        let mesh = parse_obj(src).expect("should generate smooth normals");
        assert!(mesh.has_normals);
        assert_eq!(mesh.vertex_count(), 4);
        // Face 1 normal is +Z, face 2 normal is +X. Shared vertices 0 and 2 average to (1,0,1).normalize().
        let expected = Vec3::new(1.0, 0.0, 1.0).normalize();
        assert!(approx_eq(mesh.vertices[0].normal, expected, 1e-4));
        assert!(approx_eq(mesh.vertices[2].normal, expected, 1e-4));
        assert!(approx_eq(mesh.vertices[1].normal, Vec3::Z, 1e-4));
        assert!(approx_eq(mesh.vertices[3].normal, Vec3::X, 1e-4));
    }

    #[test]
    fn flips_v_coordinate_when_requested() {
        let src = r#"
            v 0 0 0
            v 1 0 0
            v 0 1 0
            vt 0.25 0.2
            f 1/1 2/1 3/1
        "#;
        let opts = ObjLoadOptions {
            flip_v: true,
            ..ObjLoadOptions::default()
        };
        let mesh = parse_obj_with_options(src, opts).expect("should parse with flip_v");
        assert!((mesh.vertices[0].uv.x - 0.25).abs() < 1e-5);
        assert!((mesh.vertices[0].uv.y - 0.8).abs() < 1e-5);
    }

    #[test]
    fn skips_normal_generation_when_disabled() {
        let src = r#"
            v 0 0 0
            v 1 0 0
            v 0 1 0
            f 1 2 3
        "#;
        let opts = ObjLoadOptions {
            generate_normals_if_missing: false,
            ..ObjLoadOptions::default()
        };
        let mesh = parse_obj_with_options(src, opts).expect("should parse without normals");
        assert!(!mesh.has_normals);
        assert_eq!(mesh.vertices[0].normal, Vec3::ZERO);
    }

    #[test]
    fn splits_submeshes_on_object_and_material_change() {
        let src = r#"
            v 0 0 0
            v 1 0 0
            v 0 1 0
            o first
            usemtl red
            f 1 2 3
            usemtl blue
            f 1 2 3
            o second
            f 1 2 3
        "#;
        let mesh = parse_obj(src).expect("should split submeshes");
        assert_eq!(mesh.submeshes.len(), 3);
        assert_eq!(mesh.submeshes[0].name, "first");
        assert_eq!(mesh.submeshes[0].material.as_deref(), Some("red"));
        assert_eq!(mesh.submeshes[1].name, "first");
        assert_eq!(mesh.submeshes[1].material.as_deref(), Some("blue"));
        assert_eq!(mesh.submeshes[2].name, "second");
        assert_eq!(mesh.submeshes[2].material.as_deref(), Some("blue"));
    }

    #[test]
    fn rejects_invalid_faces_and_indices() {
        let too_few = "v 0 0 0\nv 1 0 0\nf 1 2\n";
        assert!(matches!(
            parse_obj(too_few),
            Err(ObjError::InvalidFace { .. })
        ));

        let zero_idx = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 0 1 2\n";
        assert!(matches!(
            parse_obj(zero_idx),
            Err(ObjError::InvalidIndex { .. })
        ));

        let out_of_bounds = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 9\n";
        assert!(matches!(
            parse_obj(out_of_bounds),
            Err(ObjError::InvalidIndex { .. })
        ));
    }

    #[test]
    fn parses_mtl_library_properties_and_maps() {
        let src = r#"
            # Example material
            newmtl stone_wall
            Ka 0.1 0.1 0.1
            Kd 0.5 0.6 0.7
            Ks 0.2
            Ke 0.0 0.0 0.0
            Ns 64.0
            Tr 0.25
            Ni 1.45
            illum 2
            map_Kd textures/stone_albedo.png
            map_Bump -bm 0.5 textures/stone_normal.png
            map_Pr textures/stone_roughness.png
            map_Pm textures/stone_metal.png
        "#;

        let lib = parse_mtl(src).expect("should parse valid MTL");
        let mat = lib.get("stone_wall").expect("material should exist");
        assert_eq!(mat.ambient, [0.1, 0.1, 0.1]);
        assert_eq!(mat.diffuse, [0.5, 0.6, 0.7]);
        assert_eq!(mat.specular, [0.2, 0.2, 0.2]);
        assert!((mat.shininess - 64.0).abs() < 1e-5);
        assert!((mat.opacity - 0.75).abs() < 1e-5);
        assert!((mat.ior - 1.45).abs() < 1e-5);
        assert_eq!(mat.illum, 2);
        assert_eq!(
            mat.diffuse_map.as_deref(),
            Some("textures/stone_albedo.png")
        );
        assert_eq!(mat.normal_map.as_deref(), Some("textures/stone_normal.png"));
        assert_eq!(
            mat.roughness_map.as_deref(),
            Some("textures/stone_roughness.png")
        );
        assert_eq!(
            mat.metallic_map.as_deref(),
            Some("textures/stone_metal.png")
        );
    }

    #[test]
    fn serializes_and_deserializes_with_serde_json() {
        let mut mesh = parse_obj("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").expect("parse");
        mesh.attach_mtl(parse_mtl("newmtl m\nKd 1 0 0\n").expect("parse mtl"));
        let json = serde_json::to_string(&mesh).expect("serialize");
        let roundtrip: ObjMesh = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(roundtrip, mesh);
    }
}
