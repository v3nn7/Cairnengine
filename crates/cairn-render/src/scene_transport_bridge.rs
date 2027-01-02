//! CPU-only scene adapter for the experimental diffuse transport baker.
//!
//! Build one model snapshot when a successful import enters the renderer cache;
//! rebuild world triangles only when geometry_revision changes. No IO, GPU work,
//! ray tracing, or probe baking is performed here. Asset epoch MUST advance when
//! models are reloaded, replaced, or become available after a failed import.
use crate::{
    experimental_transport::Triangle,
    gltf_import::{ImportedMesh, MeshPart},
    mesh::unit_cube_geometry,
};
use cairn_scene::{Entity, Scene};
use glam::{Mat4, Vec3};
use std::collections::{BTreeMap, HashMap};

pub(crate) const MAX_TRANSPORT_TRIANGLES: usize = 120_000;
// Bound material averaging work even for pathological imports containing a
// separate material per triangle. Coordinate limits protect downstream BVH
// centroid and cross products from overflow.
const MAX_PARTS: usize = 4096;
const MAX_COORD: f32 = 1_000_000.0;
const MAX_HIERARCHY: usize = 64;

#[derive(Clone, Copy, Debug)]
struct Material {
    base: Vec3,
    metallic: f32,
}

impl Material {
    fn new(base: Vec3, metallic: f32) -> Option<Self> {
        (base.is_finite() && metallic.is_finite()).then_some(Self {
            base: base.clamp(Vec3::ZERO, Vec3::ONE),
            metallic: metallic.clamp(0.0, 1.0),
        })
    }

    fn diffuse(self) -> Vec3 {
        self.base * (1.0 - self.metallic)
    }
}

#[derive(Debug)]
struct LocalPart {
    vertices: Vec<[Vec3; 3]>,
    material: Material,
}

/// Successful snapshots contain actual indexed, model-space triangle positions
/// grouped by the import's primitive ranges. Invalid or over-budget data is
/// represented by `None` internally, NEVER by approximate occluder boxes.
/// Imported GPU materials override the entity tint in the current renderer,
/// so snapshots follow that same behavior.
#[derive(Debug)]
pub(crate) struct ModelSnapshot {
    parts: Option<Vec<LocalPart>>,
    triangles: usize,
}

impl ModelSnapshot {
    pub(crate) fn from_import(imported: &ImportedMesh) -> Self {
        match Self::validated(imported) {
            Some(parts) => Self {
                triangles: imported.indices.len() / 3,
                parts: Some(parts),
            },
            None => Self {
                triangles: 0,
                parts: None,
            },
        }
    }

    fn validated(imported: &ImportedMesh) -> Option<Vec<LocalPart>> {
        let n = imported.indices.len();
        if n == 0
            || !n.is_multiple_of(3)
            || n / 3 > MAX_TRANSPORT_TRIANGLES
            || imported.parts.is_empty()
            || imported.parts.len() > MAX_PARTS
        {
            return None;
        }
        let mut parts = Vec::new();
        parts.try_reserve_exact(imported.parts.len()).ok()?;
        // Imported ranges are contiguous. Reject malformed, overlapping or
        // missing ranges rather than bake only a silent subset.
        let mut end = 0usize;
        let mut means = HashMap::new();
        for part in &imported.parts {
            let from = part.indices.start as usize;
            let to = part.indices.end as usize;
            if from != end || to <= from || to > n || !(to - from).is_multiple_of(3) {
                return None;
            }
            let material = part_material(imported, part, &mut means)?;
            let mut vertices = Vec::new();
            vertices.try_reserve_exact((to - from) / 3).ok()?;
            for indices in imported.indices[from..to].as_chunks::<3>().0 {
                let mut triangle = [Vec3::ZERO; 3];
                for (p, &index) in triangle.iter_mut().zip(indices) {
                    *p = Vec3::from_array(imported.vertices.get(index as usize)?.position);
                    if !valid_position(*p) {
                        return None;
                    }
                }
                // Keep degenerate source faces in the budget; Triangle::new
                // rejects them after transformation.
                vertices.push(triangle);
            }
            parts.push(LocalPart { vertices, material });
            end = to;
        }
        (end == n).then_some(parts)
    }
}

fn valid_position(p: Vec3) -> bool {
    p.is_finite() && p.abs().max_element() <= MAX_COORD
}

// Texture RGB is sRGB (correct linear averaging); packed metallic data is
// linear. Rather than store or sample UVs on every ray, sample at most 32x32
// stratified texels per image, once per snapshot. This is a material-average
// approximation: it respects the dominant embedded texture color without
// pretending to model per-texel detail, alpha or specular transport.
fn srgb(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn mean_image(imported: &ImportedMesh, index: usize, srgb_color: bool) -> Option<Vec3> {
    let image = imported.images.get(&index)?;
    let (w, h) = image.dimensions();
    let (nx, ny) = (w.min(32), h.min(32));
    if nx == 0 || ny == 0 {
        return None;
    }
    let mut sum = Vec3::ZERO;
    for y in 0..ny {
        for x in 0..nx {
            // Midpoint of a stratum; u64 intermediates avoid overflow.
            let px = ((u64::from(2 * x + 1) * u64::from(w)) / u64::from(2 * nx)) as u32;
            let py = ((u64::from(2 * y + 1) * u64::from(h)) / u64::from(2 * ny)) as u32;
            let p = image.get_pixel(px, py).0;
            sum += if srgb_color {
                Vec3::new(srgb(p[0]), srgb(p[1]), srgb(p[2]))
            } else {
                Vec3::new(f32::from(p[0]), f32::from(p[1]), f32::from(p[2])) / 255.0
            };
        }
    }
    Some(sum / (nx * ny) as f32)
}

fn part_material(
    imported: &ImportedMesh,
    part: &MeshPart,
    means: &mut HashMap<(usize, bool), Vec3>,
) -> Option<Material> {
    let c = part.material.base_color_factor;
    let mut base = Vec3::new(c[0], c[1], c[2]);
    let mut metallic = part.material.metallic_factor;
    for (slot, srgb_color) in [(0, true), (1, false)] {
        if let Some(map) = part.maps[slot] {
            let key = (map.image, srgb_color);
            let mean = if let Some(v) = means.get(&key) {
                *v
            } else {
                let v = mean_image(imported, map.image, srgb_color)?;
                means.insert(key, v);
                v
            };
            if srgb_color {
                base *= mean;
            } else {
                metallic *= mean.z;
            }
        }
    }
    Material::new(base, metallic)
}

fn movable(e: &Entity) -> bool {
    e.rigidbody.as_ref().is_some_and(|body| !body.is_kinematic)
}

/// A simplified stand-in that only light transport sees. One such entity replaces all drawn
/// geometry in the bounce light, which makes scenes above the triangle limit possible.
pub(crate) fn is_proxy(e: &Entity) -> bool {
    e.tag.eq_ignore_ascii_case("GiProxy")
}

fn candidate(e: &Entity, proxies: bool) -> bool {
    e.visible
        && is_proxy(e) == proxies
        && e.has_mesh_renderer
        && e.camera_component.is_none()
        && e.light.is_none()
        && !e.tag.eq_ignore_ascii_case("water")
        && !e.tag.eq_ignore_ascii_case("Skinned")
        && !movable(e)
}

fn path(e: &Entity) -> Option<&str> {
    e.mesh_path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
}

fn indexed(scene: &Scene) -> Option<BTreeMap<u64, &Entity>> {
    let mut index = BTreeMap::new();
    for e in &scene.entities {
        if index.insert(e.id, e).is_some() {
            return None; // ambiguous hierarchy
        }
    }
    Some(index)
}

/// Root-to-leaf chain construction with the same parent transform order as
/// Scene::world_matrix, but detects broken references/cycles and excludes
/// geometry riding a dynamic rigidbody. Invisible parents suppress children.
fn chain<'a>(index: &BTreeMap<u64, &'a Entity>, e: &'a Entity) -> Option<Option<Vec<&'a Entity>>> {
    let mut nodes = Vec::new();
    let mut current = Some(e);
    while let Some(node) = current {
        if !node.visible || movable(node) {
            return Some(None);
        }
        if nodes.len() == MAX_HIERARCHY || nodes.iter().any(|n: &&Entity| n.id == node.id) {
            return None;
        }
        nodes.push(node);
        current = match node.parent_id {
            Some(id) => Some(*index.get(&id)?),
            None => None,
        };
    }
    nodes.reverse();
    Some(Some(nodes))
}

fn world(nodes: &[&Entity]) -> Mat4 {
    nodes
        .iter()
        .fold(Mat4::IDENTITY, |m, e| m * e.model_matrix())
}

/// Stable byte-specified FNV-1a hash; not randomized by process or map iteration.
/// Asset epoch represents imported geometry & textures (including changes at the
/// same path). No light, sun, sky or camera revision: callers track illumination
/// changes separately from the geometry BVH. Sorted IDs prevent reordering
/// entities unnecessarily invalidating cached geometry.
pub(crate) fn geometry_revision(scene: &Scene, asset_epoch: u64) -> u64 {
    let mut h = StableHash(0xcbf29ce484222325);
    h.u64(asset_epoch);
    let Some(index) = indexed(scene) else {
        h.u64(u64::MAX);
        return h.0;
    };
    let proxies = index.values().any(|e| e.visible && is_proxy(e));
    for (&id, &e) in &index {
        if !candidate(e, proxies) {
            continue;
        }
        match chain(&index, e) {
            None => {
                h.u64(id);
                h.u64(u64::MAX);
            }
            Some(None) => {}
            Some(Some(nodes)) => {
                h.u64(id);
                h.u64(nodes.len() as u64);
                for n in nodes {
                    h.u64(n.id);
                    for v in [n.position, n.rotation_deg, n.scale] {
                        for value in v.to_array() {
                            h.f32(value);
                        }
                    }
                }
                if let Some(key) = path(e) {
                    h.u64(1);
                    h.u64(key.len() as u64);
                    h.bytes(key.as_bytes());
                } else {
                    h.u64(0);
                    // Both native MeshKind variants render using unit cube.
                    for value in e.color {
                        h.f32(value);
                    }
                    h.f32(e.metallic);
                }
            }
        }
    }
    h.0
}

struct StableHash(u64);
impl StableHash {
    fn bytes(&mut self, data: &[u8]) {
        for &b in data {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x100000001b3);
        }
    }
    fn u64(&mut self, n: u64) {
        self.bytes(&n.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.bytes(&v.to_bits().to_le_bytes());
    }
}

fn push_triangle(
    result: &mut Vec<Triangle>,
    local: [Vec3; 3],
    matrix: Mat4,
    mirrored: bool,
    material: Material,
) -> Option<()> {
    let mut p = local.map(|v| matrix.transform_point3(v));
    if !p.iter().copied().all(valid_position) {
        return None;
    }
    if mirrored {
        p.swap(1, 2);
    }
    // Zero-area faces don't contribute coverage; don't manufacture an occluder.
    if let Some(t) = Triangle::new(p, material.diffuse(), Vec3::ZERO) {
        result.push(t);
    }
    Some(())
}

/// Returns complete world-space opaque geometry for transport, or None if any
/// eligible model is unavailable/malformed, a hierarchy is invalid, a bound is
/// exceeded or reserve fails. Never returns partial geometry on budget overflow.
/// Mesh names are trimmed exactly as in SceneRenderer, but never opened.
/// Native Plane uses renderer's unit-cube geometry as it exists today (not a
/// thin artificial plane). Untextured primitive tint/metallic are linear.
pub(crate) fn world_triangles<'a>(
    scene: &Scene,
    lookup: impl Fn(&str) -> Option<&'a ModelSnapshot>,
) -> Option<Vec<Triangle>> {
    let index = indexed(scene)?;
    let mut result = Vec::new();
    let mut total = 0usize;
    let (cube, cube_indices) = unit_cube_geometry();
    let proxies = index.values().any(|e| e.visible && is_proxy(e));
    for &e in index.values() {
        if !candidate(e, proxies) {
            continue;
        }
        let Some(nodes) = chain(&index, e)? else {
            continue;
        };
        let matrix = world(&nodes);
        let determinant = matrix.determinant();
        if !matrix.is_finite() || !determinant.is_finite() {
            return None;
        }
        let mirrored = determinant < 0.0;
        if let Some(key) = path(e) {
            let model = lookup(key)?;
            let parts = model.parts.as_ref()?;
            total = total.checked_add(model.triangles)?;
            if total > MAX_TRANSPORT_TRIANGLES {
                return None;
            }
            result.try_reserve(model.triangles).ok()?;
            for part in parts {
                for &local in &part.vertices {
                    push_triangle(&mut result, local, matrix, mirrored, part.material)?;
                }
            }
        } else {
            total = total.checked_add(cube_indices.len() / 3)?;
            if total > MAX_TRANSPORT_TRIANGLES {
                return None;
            }
            result.try_reserve(cube_indices.len() / 3).ok()?;
            let material = Material::new(Vec3::from_array(e.color), e.metallic)?;
            for i in cube_indices.as_chunks::<3>().0 {
                let local =
                    [i[0], i[1], i[2]].map(|ix| Vec3::from_array(cube[ix as usize].position));
                push_triangle(&mut result, local, matrix, mirrored, material)?;
            }
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experimental_transport::{Scene as TraceScene, TriangleScene};
    use cairn_scene::{MeshKind, RigidbodyComponent};

    fn scene() -> Scene {
        let mut s = Scene::default();
        s.entities.clear();
        s
    }
    fn entity(id: u64) -> Entity {
        Entity::new(id, "geometry", Vec3::ZERO, MeshKind::Cube)
    }

    #[test]
    fn a_proxy_replaces_all_drawn_geometry() {
        let mut s = scene();
        let mut drawn = entity(1);
        drawn.mesh_path = Some("too-large.glb".into());
        s.entities = vec![drawn, entity(2)];
        // The unavailable model rejects the whole scene.
        assert!(world_triangles(&s, |_| None).is_none());
        let before = geometry_revision(&s, 0);
        let mut proxy = entity(3);
        proxy.tag = "GiProxy".into();
        s.entities.push(proxy);
        assert_eq!(world_triangles(&s, |_| None).unwrap().len(), 12);
        assert_ne!(geometry_revision(&s, 0), before);
        s.entities[2].visible = false;
        assert!(world_triangles(&s, |_| None).is_none());
    }

    #[test]
    fn native_cube_mirrored_hierarchy_and_material() {
        let mut s = scene();
        let mut parent = entity(1);
        parent.has_mesh_renderer = false;
        parent.position = Vec3::new(4.0, 0.0, 0.0);
        parent.scale = Vec3::new(-2.0, 1.0, 1.0);
        let mut child = entity(2);
        child.parent_id = Some(1);
        child.color = [0.8, 0.4, 0.2];
        child.metallic = 0.5;
        s.entities = vec![parent, child];
        let tris = world_triangles(&s, |_| None).unwrap();
        assert_eq!(tris.len(), 12);
        let transport = TriangleScene::new(tris, |_| Vec3::ZERO);
        let hit = transport.trace(Vec3::new(7.0, 0.0, 0.0), -Vec3::X).unwrap();
        assert!((hit.distance - 2.0).abs() < 1e-5);
        assert!(hit.normal.dot(Vec3::X) > 0.99);
        assert!((hit.diffuse - Vec3::new(0.4, 0.2, 0.1)).length() < 1e-5);
    }

    #[test]
    fn revision_tracks_static_geometry_not_moving_or_camera() {
        let mut s = scene();
        let mut mover = entity(2);
        mover.rigidbody = Some(RigidbodyComponent::default());
        let mut camera = entity(3);
        camera.camera_component = Some(Default::default());
        s.entities = vec![entity(1), mover, camera];
        let a = geometry_revision(&s, 0);
        s.entities[1].position.x += 1.0;
        s.entities[2].position.z += 1.0;
        s.entities.reverse();
        assert_eq!(a, geometry_revision(&s, 0));
        s.entities[2].position.y += 1.0;
        assert_ne!(a, geometry_revision(&s, 0));
        assert_ne!(geometry_revision(&s, 0), geometry_revision(&s, 1));
    }

    #[test]
    fn missing_model_and_over_budget_fail_without_partial_geometry() {
        let mut s = scene();
        let mut model = entity(2);
        model.mesh_path = Some("missing.glb".into());
        s.entities = vec![entity(1), model];
        assert!(world_triangles(&s, |_| None).is_none());
        s.entities = (0..=MAX_TRANSPORT_TRIANGLES / 12)
            .map(|id| entity(id as u64))
            .collect();
        assert!(world_triangles(&s, |_| None).is_none());
    }

    #[test]
    fn imported_faces_and_linear_textured_material_are_real() {
        use crate::gltf_import::{TextureRef, TextureSampler};
        use crate::gltf_loader::GltfPbrMetallicRoughness;
        use crate::mesh::Vertex;
        let mut imported = ImportedMesh {
            vertices: vec![
                Vertex {
                    position: [0.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                },
                Vertex {
                    position: [1.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                },
                Vertex {
                    position: [0.0, 1.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                },
            ],
            indices: vec![0, 1, 2],
            uvs: vec![],
            tangents: vec![],
            images: HashMap::from([(
                0,
                image::RgbaImage::from_pixel(1, 1, image::Rgba([128, 64, 255, 255])),
            )]),
            parts: vec![MeshPart {
                indices: 0..3,
                blend: false,
                emission: [0.; 3],
                transmission: [0.; 4],
                cutoff: 0.,
                material: GltfPbrMetallicRoughness {
                    base_color_factor: [0.8, 0.9, 0.4, 1.0],
                    metallic_factor: 0.25,
                    ..Default::default()
                },
                maps: [
                    Some(TextureRef {
                        image: 0,
                        sampler: TextureSampler::default(),
                    }),
                    None,
                    None,
                ],
                normal_scale: 1.0,
            }],
            warnings: vec![],
        };
        let snapshot = ModelSnapshot::from_import(&imported);
        let mut s = scene();
        let mut e = entity(1);
        e.mesh_path = Some("  triangle.glb  ".into());
        e.color = [0.0; 3]; // GLTF material, not entity tint, is authoritative.
        s.entities = vec![e];
        let tris = world_triangles(&s, |key| (key == "triangle.glb").then_some(&snapshot)).unwrap();
        assert_eq!(tris.len(), 1);
        let trace = TriangleScene::new(tris, |_| Vec3::ZERO);
        let hit = trace.trace(Vec3::new(0.1, 0.1, 1.0), -Vec3::Z).unwrap();
        let expected = Vec3::new(srgb(128) * 0.8, srgb(64) * 0.9, 0.4) * 0.75;
        assert!((hit.diffuse - expected).length() < 1e-5);
        assert!(trace.trace(Vec3::new(0.9, 0.9, 1.0), -Vec3::Z).is_none());
        imported.indices[0] = 99;
        let invalid = ModelSnapshot::from_import(&imported);
        assert!(world_triangles(&s, |_| Some(&invalid)).is_none());
    }

    #[test]
    fn hidden_dynamic_and_water_are_not_occluders() {
        let mut s = scene();
        let mut dynamic = entity(1);
        dynamic.rigidbody = Some(RigidbodyComponent::default());
        let mut child = entity(2);
        child.parent_id = Some(1);
        let mut water = entity(3);
        water.tag = "wAtEr".into();
        let mut parent = entity(4);
        parent.visible = false;
        let mut hidden_child = entity(5);
        hidden_child.parent_id = Some(4);
        s.entities = vec![dynamic, child, water, parent, hidden_child];
        assert!(world_triangles(&s, |_| None).unwrap().is_empty());
    }
}
