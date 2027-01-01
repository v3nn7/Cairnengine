//! Turns scene meshes into the flat buffers and texture layers of the path tracer.
use super::bvh::{self, Item, Node};
use crate::gltf_import::{ImportedMesh, TextureRef};
use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec2, Vec3};
use image::RgbaImage;
use std::{collections::HashMap, path::PathBuf, sync::Arc};

/// Storage bindings are limited to 128 MiB on every supported GPU.
pub(super) const MAX_TRIANGLES: usize = (128 << 20) / std::mem::size_of::<Shading>();
/// Edge lengths of the texture arrays.
pub(super) const CLASSES: [u32; 3] = [1024, 512, 128];
const MAX_LAYERS: usize = 256;
const TEXTURE_BUDGET: u64 = 512 << 20;
const NONE: u32 = u32::MAX;

/// Base color of a triangle carries alpha: shadow and camera rays have to test it.
pub(super) const ALPHA_TESTED: u32 = 1 << 31;

/// First corner and both edges.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct Triangle {
    pub corner: [f32; 3],
    pub edge_a: [f32; 3],
    pub edge_b: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct Shading {
    pub uv: [[f32; 2]; 3],
    /// Octahedral, two snorm16 each.
    pub normals: [u32; 3],
    /// Material index and `ALPHA_TESTED`.
    pub material: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct Material {
    pub base: [f32; 4],
    /// Emitted radiance, then the alpha cutoff. A negative cutoff blends.
    pub emission: [f32; 4],
    /// Diffuse transmission color and factor.
    pub sheet: [f32; 4],
    pub roughness: f32,
    pub metallic: f32,
    pub normal_scale: f32,
    /// Wrap modes of u and v, two bits each: repeat, clamp, mirror.
    pub wrap: u32,
    /// Class and layer of the base color and of the normal/roughness/metallic map.
    pub maps: [u32; 4],
}

#[derive(Clone)]
pub(super) enum Shape {
    Cube,
    Model(PathBuf),
}

/// One drawn entity.
#[derive(Clone)]
pub(super) struct Instance {
    pub shape: Shape,
    pub world: Mat4,
    pub color: Vec3,
    pub roughness: f32,
    pub metallic: f32,
    pub opacity: f32,
}

/// All mip levels of all layers, layer by layer as `wgpu::util::TextureDataOrder::LayerMajor`.
#[derive(Default)]
pub(super) struct Layers {
    pub count: u32,
    pub data: Vec<u8>,
}

#[derive(Default)]
pub(super) struct World {
    pub nodes: Vec<Node>,
    pub triangles: Vec<Triangle>,
    pub shading: Vec<Shading>,
    pub materials: Vec<Material>,
    pub color: [Layers; 3],
    pub surface: [Layers; 3],
}

pub(super) type Meshes = HashMap<PathBuf, Option<Arc<ImportedMesh>>>;

type Maps = [Option<TextureRef>; 3];

/// A texture of one model: base color, or normal map with roughness and metallic.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Source {
    model: PathBuf,
    images: [Option<usize>; 2],
    surface: bool,
}

fn octahedral(n: Vec3) -> u32 {
    let n = n.normalize_or(Vec3::Y);
    let p = n / (n.x.abs() + n.y.abs() + n.z.abs());
    let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
    let q = if p.z >= 0.0 {
        Vec2::new(p.x, p.y)
    } else {
        Vec2::new((1.0 - p.y.abs()) * sign(p.x), (1.0 - p.x.abs()) * sign(p.y))
    };
    let pack = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16 as u32;
    pack(q.x) | pack(q.y) << 16
}

fn wrap(map: Option<TextureRef>) -> u32 {
    let mode = |v| match v {
        Some(33071) => 1,
        Some(33648) => 2,
        _ => 0,
    };
    map.map_or(0, |m| mode(m.sampler.wrap_s) | mode(m.sampler.wrap_t) << 2)
}

/// Imports missing models, then flattens every instance into world space.
pub(super) fn build(instances: &[Instance], meshes: &mut Meshes) -> Result<World, String> {
    for i in instances {
        if let Shape::Model(path) = &i.shape
            && !meshes.contains_key(path)
        {
            let mesh = crate::gltf_import::import_gltf_file(path)
                .inspect_err(|e| log::warn!("Path tracing skips a model: {e:#}"))
                .ok();
            meshes.insert(path.clone(), mesh.map(Arc::new));
        }
    }
    let mut world = World::default();
    let mut sources: HashMap<Source, (usize, [f32; 2])> = HashMap::new();
    let mut order: Vec<Source> = Vec::new();
    let mut materials: HashMap<[u32; 20], u32> = HashMap::new();
    let (cube, cube_indices) = crate::mesh::unit_cube_geometry();
    for i in instances {
        let normals = Mat3::from_mat4(i.world);
        let cofactors = Mat3::from_cols(
            normals.y_axis.cross(normals.z_axis),
            normals.z_axis.cross(normals.x_axis),
            normals.x_axis.cross(normals.y_axis),
        ) * if normals.determinant() < 0.0 {
            -1.0
        } else {
            1.0
        };
        let add = |world: &mut World, corners: [(Vec3, Vec3, [f32; 2]); 3], material: u32| -> f32 {
            let p = corners.map(|c| i.world.transform_point3(c.0));
            let (a, b) = (p[1] - p[0], p[2] - p[0]);
            let area = a.cross(b).length() * 0.5;
            if !area.is_finite() || area <= 1e-14 || p[0].abs().max_element() > 1e6 {
                return 0.0;
            }
            world.triangles.push(Triangle {
                corner: p[0].to_array(),
                edge_a: a.to_array(),
                edge_b: b.to_array(),
            });
            world.shading.push(Shading {
                uv: corners.map(|c| c.2),
                normals: corners.map(|c| octahedral(cofactors * c.1)),
                material,
            });
            area
        };
        let mut material = |world: &mut World, m: Material| {
            let key: [u32; 20] = bytemuck::cast(m);
            let id = *materials.entry(key).or_insert_with(|| {
                world.materials.push(m);
                world.materials.len() as u32 - 1
            });
            let tested = m.emission[3] != 0.0;
            id | if tested { ALPHA_TESTED } else { 0 }
        };
        let see_through = i.opacity < 1.0;
        match &i.shape {
            Shape::Cube => {
                let id = material(
                    &mut world,
                    Material {
                        base: i.color.extend(i.opacity).to_array(),
                        emission: [0.0, 0.0, 0.0, if see_through { -1.0 } else { 0.0 }],
                        sheet: [0.0; 4],
                        roughness: i.roughness,
                        metallic: i.metallic,
                        normal_scale: 1.0,
                        wrap: 0,
                        maps: [NONE; 4],
                    },
                );
                for t in cube_indices.as_chunks::<3>().0 {
                    let c = t.map(|k| {
                        let v = cube[k as usize];
                        (Vec3::from(v.position), Vec3::from(v.normal), [0.0; 2])
                    });
                    add(&mut world, c, id);
                }
            }
            Shape::Model(path) => {
                let Some(Some(mesh)) = meshes.get(path) else {
                    continue;
                };
                for part in &mesh.parts {
                    let maps: Maps = part.maps;
                    let image = |k: usize| maps[k].map(|m| m.image);
                    let mut slot = |images: [Option<usize>; 2], surface| {
                        if images == [None; 2] {
                            return NONE;
                        }
                        let source = Source {
                            model: path.clone(),
                            images,
                            surface,
                        };
                        let next = order.len();
                        sources
                            .entry(source.clone())
                            .or_insert_with(|| {
                                order.push(source);
                                (next, [0.0; 2])
                            })
                            .0 as u32
                    };
                    let color = slot([image(0), None], false);
                    let surface = slot([image(2), image(1)], true);
                    let mut base = part.material.base_color_factor;
                    base[3] = if part.blend { base[3] } else { 1.0 } * i.opacity;
                    let [r, g, b] = part.emission;
                    let blends = part.blend || see_through;
                    let id = material(
                        &mut world,
                        Material {
                            base,
                            emission: [r, g, b, if blends { -1.0 } else { part.cutoff }],
                            sheet: part.transmission,
                            roughness: part.material.roughness_factor,
                            metallic: part.material.metallic_factor,
                            normal_scale: part.normal_scale,
                            wrap: wrap(maps[0].or(maps[2]).or(maps[1])),
                            maps: [color, surface, u32::from(part.blend), 0],
                        },
                    );
                    let mut area = [0.0; 2];
                    let range = part.indices.start as usize..part.indices.end as usize;
                    for t in mesh.indices[range].as_chunks::<3>().0 {
                        let c = t.map(|k| {
                            let v = &mesh.vertices[k as usize];
                            (
                                Vec3::from(v.position),
                                Vec3::from(v.normal),
                                mesh.uvs[k as usize],
                            )
                        });
                        let uv = c.map(|c| Vec2::from(c.2));
                        area[0] += add(&mut world, c, id);
                        area[1] += (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]).abs() * 0.5;
                    }
                    for s in [color, surface] {
                        if s != NONE {
                            let total = &mut sources.get_mut(&order[s as usize]).unwrap().1;
                            *total = [total[0] + area[0], total[1] + area[1]];
                        }
                    }
                }
            }
        }
        if world.triangles.len() > MAX_TRIANGLES {
            return Err(format!("more than {MAX_TRIANGLES} triangles"));
        }
    }
    let slots = pack_textures(&mut world, &sources, &order, meshes);
    for m in &mut world.materials {
        for k in 0..2 {
            if m.maps[k] != NONE {
                m.maps[k] = slots[m.maps[k] as usize];
            }
        }
    }
    let mut items: Vec<_> = (0..)
        .zip(&world.triangles)
        .map(|(id, t)| {
            let p = Vec3::from(t.corner);
            Item::new(id, [p, p + Vec3::from(t.edge_a), p + Vec3::from(t.edge_b)])
        })
        .collect();
    world.nodes = bvh::build(&mut items);
    world.triangles = items
        .iter()
        .map(|i| world.triangles[i.id as usize])
        .collect();
    world.shading = items.iter().map(|i| world.shading[i.id as usize]).collect();
    Ok(world)
}

fn mip_bytes(edge: u32) -> u64 {
    (0..=edge.ilog2())
        .map(|k| 4 * u64::from(edge >> k).pow(2))
        .sum()
}

/// Assigns a class to every source, finest ones first to shrink, and returns their slots.
fn choose(sizes: &[(u32, f32)], surface: &[bool]) -> Vec<(usize, u32)> {
    let mut class: Vec<usize> = sizes
        .iter()
        .map(|&(edge, _)| CLASSES.iter().rposition(|&c| edge <= c).unwrap_or(0))
        .collect();
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|&a, &b| sizes[b].1.total_cmp(&sizes[a].1));
    let fits = |class: &[usize]| {
        let total: u64 = class.iter().map(|&c| mip_bytes(CLASSES[c])).sum();
        let crowded = [false, true].iter().any(|s| {
            (0..CLASSES.len()).any(|c| {
                (0..class.len())
                    .filter(|&i| surface[i] == *s && class[i] == c)
                    .count()
                    > MAX_LAYERS
            })
        });
        total <= TEXTURE_BUDGET && !crowded
    };
    'shrink: for from in 0..CLASSES.len() - 1 {
        for &i in &order {
            if fits(&class) {
                break 'shrink;
            }
            if class[i] == from {
                class[i] += 1;
            }
        }
    }
    let mut used = [[0; CLASSES.len()]; 2];
    class
        .iter()
        .zip(surface)
        .map(|(&c, &s)| {
            let n = &mut used[usize::from(s)][c];
            *n += 1;
            // Too many materials even for the smallest class share its last layer.
            (c, (*n - 1).min(MAX_LAYERS as u32 - 1))
        })
        .collect()
}

fn pack_textures(
    world: &mut World,
    sources: &HashMap<Source, (usize, [f32; 2])>,
    order: &[Source],
    meshes: &Meshes,
) -> Vec<u32> {
    let mesh = |s: &Source| meshes[&s.model].as_ref().unwrap();
    let edge = |s: &Source| {
        let images = s.images.iter().flatten();
        images
            .filter_map(|i| mesh(s).images.get(i))
            .map(|i| i.width().max(i.height()))
            .max()
            .unwrap_or(1)
    };
    // Texels per square meter: what is stored finest loses detail first.
    let density = |s: &Source| {
        let [area, uv] = sources[s].1;
        (edge(s) as f32).powi(2) * uv / area.max(1e-6)
    };
    let sizes: Vec<_> = order.iter().map(|s| (edge(s), density(s))).collect();
    let surface: Vec<_> = order.iter().map(|s| s.surface).collect();
    let slots = choose(&sizes, &surface);
    let mut pixels: Vec<Vec<u8>> = vec![Vec::new(); order.len()];
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let done = std::sync::Mutex::new(&mut pixels);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(order.len()) {
            scope.spawn(|| {
                loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(s) = order.get(k) else { break };
                    let image = |slot: usize| s.images[slot].and_then(|i| mesh(s).images.get(&i));
                    let size = CLASSES[slots[k].0];
                    let level = if s.surface {
                        combine(image(0), image(1), size)
                    } else {
                        image(0).map_or_else(
                            || RgbaImage::from_pixel(size, size, image::Rgba([255; 4])),
                            |i| fit(i, size, true),
                        )
                    };
                    let chain = mip_chain(level, !s.surface);
                    done.lock().unwrap()[k] = chain;
                }
            });
        }
    });
    for ((chain, &(class, layer)), s) in pixels.into_iter().zip(&slots).zip(order) {
        let layers = if s.surface {
            &mut world.surface[class]
        } else {
            &mut world.color[class]
        };
        if layer == layers.count {
            layers.count += 1;
            layers.data.extend_from_slice(&chain);
        }
    }
    slots
        .iter()
        .map(|&(class, layer)| (class as u32) << 16 | layer)
        .collect()
}

/// Square copy with edge `size`. Halving averages light, not display values.
fn fit(image: &RgbaImage, size: u32, srgb: bool) -> RgbaImage {
    let mut out = std::borrow::Cow::Borrowed(image);
    while out.width() >= 2 * size && out.height() >= 2 * size {
        out = std::borrow::Cow::Owned(crate::gltf_textures::downsample(&out, srgb));
    }
    if out.dimensions() == (size, size) {
        return out.into_owned();
    }
    image::imageops::resize(&*out, size, size, image::imageops::FilterType::Triangle)
}

/// Normal x and y, roughness and metallic in one texture.
fn combine(normal: Option<&RgbaImage>, surface: Option<&RgbaImage>, size: u32) -> RgbaImage {
    let normal = normal.map(|i| fit(i, size, false));
    let surface = surface.map(|i| fit(i, size, false));
    RgbaImage::from_fn(size, size, |x, y| {
        let n = normal.as_ref().map_or([128; 4], |i| i.get_pixel(x, y).0);
        let s = surface.as_ref().map_or([255; 4], |i| i.get_pixel(x, y).0);
        image::Rgba([n[0], n[1], s[1], s[2]])
    })
}

fn mip_chain(mut level: RgbaImage, srgb: bool) -> Vec<u8> {
    let mut data = Vec::with_capacity(mip_bytes(level.width()) as usize);
    loop {
        data.extend_from_slice(level.as_raw());
        if level.width() == 1 {
            return data;
        }
        level = crate::gltf_textures::downsample(&level, srgb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(at: Vec3, opacity: f32) -> Instance {
        Instance {
            shape: Shape::Cube,
            world: Mat4::from_translation(at),
            color: Vec3::new(0.2, 0.4, 0.6),
            roughness: 0.5,
            metallic: 0.0,
            opacity,
        }
    }

    #[test]
    fn instances_share_materials_and_mark_see_through_surfaces() {
        let scene = [
            cube(Vec3::ZERO, 1.0),
            cube(Vec3::X * 3.0, 1.0),
            cube(Vec3::X * 6.0, 0.5),
        ];
        let w = build(&scene, &mut Meshes::new()).unwrap();
        assert_eq!((w.triangles.len(), w.shading.len()), (36, 36));
        assert_eq!(w.materials.len(), 2);
        let tested = w.shading.iter().filter(|s| s.material & ALPHA_TESTED != 0);
        assert_eq!(tested.count(), 12);
        assert!(!w.nodes.is_empty());
    }

    #[test]
    fn model_textures_end_up_in_their_layers() {
        let path = PathBuf::from("arch.glb");
        let mesh = crate::gltf_import::import_gltf_bytes(
            include_bytes!("../../../../examples/rainy-night/assets/offroader.glb"),
            None,
        )
        .unwrap();
        let textured = mesh.parts.iter().filter(|p| p.maps != [None; 3]).count();
        let mut meshes = Meshes::from([(path.clone(), Some(Arc::new(mesh)))]);
        let mut i = cube(Vec3::ZERO, 1.0);
        i.shape = Shape::Model(path);
        let w = build(&[i], &mut meshes).unwrap();
        let used = w.materials.iter().filter(|m| m.maps[..2] != [NONE; 2]);
        assert_eq!(used.count() > 0, textured > 0);
        for (layers, edge) in w.color.iter().chain(&w.surface).zip(CLASSES.repeat(2)) {
            assert_eq!(
                layers.data.len() as u64,
                u64::from(layers.count) * mip_bytes(edge)
            );
        }
    }

    #[test]
    fn the_finest_textures_shrink_first() {
        // 120 textures of 1024 need 640 MiB.
        let sizes: Vec<_> = (0..120).map(|i| (1024, i as f32)).collect();
        let slots = choose(&sizes, &[false; 120]);
        let total: u64 = slots.iter().map(|s| mip_bytes(CLASSES[s.0])).sum();
        assert!(total <= TEXTURE_BUDGET && total > TEXTURE_BUDGET * 9 / 10);
        assert!(slots[119].0 > 0 && slots[0].0 == 0);
        // Layers of one class are numbered without gaps.
        let mut layers: Vec<_> = slots.iter().filter(|s| s.0 == 0).map(|s| s.1).collect();
        layers.sort_unstable();
        assert!(layers.iter().copied().eq(0..layers.len() as u32));
    }

    #[test]
    fn octahedral_normals_survive_packing() {
        for n in [Vec3::Y, Vec3::NEG_Z, Vec3::new(0.3, -0.5, -0.8).normalize()] {
            let bits = octahedral(n);
            let p = Vec2::new(
                (bits as u16 as i16) as f32 / 32767.0,
                ((bits >> 16) as u16 as i16) as f32 / 32767.0,
            );
            let mut v = Vec3::new(p.x, p.y, 1.0 - p.x.abs() - p.y.abs());
            let t = (-v.z).max(0.0);
            v.x += if v.x >= 0.0 { -t } else { t };
            v.y += if v.y >= 0.0 { -t } else { t };
            assert!(v.normalize().distance(n) < 1e-3, "{n} became {v}");
        }
    }
}
