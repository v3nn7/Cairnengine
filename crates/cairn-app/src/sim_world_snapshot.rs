//! Offline final-frame evidence from the actual streamed terrain and water solver.
//! The render-only scene copy never enters simulation or persists a world edit.
use anyhow::{Context, Result, ensure};
use cairn_procedural::{
    next_15_shallow_water::Cell,
    voxel_chunk::CHUNK_SIZE,
    voxel_glb,
    world_simulation::{WaterPatch, WorldSimulation},
};
use cairn_render::{GpuContext, SceneRenderer, ShadingMode};
use cairn_scene::{FlyCamera, Scene};
use glam::Vec3;
use serde_json::json;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self> {
        let t = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let base = std::env::temp_dir();
        for i in 0..128 {
            let dir = base.join(format!("cairn-world-shot-{}-{t}-{i}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        anyhow::bail!("cannot reserve unique world snapshot scratch directory")
    }
    fn path(&self, file: &str) -> PathBuf {
        self.0.join(file)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        for name in ["terrain.glb", "water.glb", "final.png"] {
            let _ = fs::remove_file(self.path(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

#[derive(Default)]
struct WaterMesh {
    vertices: Vec<[f32; 3]>,
    indices: Vec<u32>,
}
impl WaterMesh {
    fn from_patch(patch: &WaterPatch, anchor: [i32; 3]) -> Result<Self> {
        let region = patch.region();
        let origin = [
            (i64::from(region.origin[0]) * CHUNK_SIZE as i64 - i64::from(anchor[0])) as f64,
            (i64::from(region.origin[1]) * CHUNK_SIZE as i64 - i64::from(anchor[2])) as f64,
        ];
        let (w, h, stride) = patch.dimensions();
        ensure!(
            w.checked_mul(h) == Some(patch.cells().len()),
            "water grid shape mismatch"
        );
        let mut mesh = Self::default();
        for (i, cell) in patch.cells().iter().enumerate() {
            mesh.add_cell(
                cell,
                [
                    origin[0] + (i % w) as f64 * f64::from(stride),
                    origin[1] + (i / w) as f64 * f64::from(stride),
                ],
                f64::from(stride),
                anchor[1],
            )?;
        }
        Ok(mesh)
    }

    // A single horizontal top face per wet finite-volume cell. No wet face is
    // added for dry/solid cells; y is read from the final solver, never the seed.
    fn add_cell(&mut self, cell: &Cell, [x, z]: [f64; 2], size: f64, anchor_y: i32) -> Result<()> {
        let Some(surface) = cell.surface_y() else {
            return Ok(());
        };
        let y = (surface - f64::from(anchor_y)) as f32;
        let (x0, x1, z0, z1) = (x as f32, (x + size) as f32, z as f32, (z + size) as f32);
        ensure!(
            [x0, x1, y, z0, z1].iter().all(|v| v.is_finite()),
            "invalid water surface coordinates"
        );
        if x0 == x1 || z0 == z1 {
            return Ok(());
        }
        let base = u32::try_from(self.vertices.len())?;
        self.vertices
            .extend([[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]]);
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        Ok(())
    }

    fn write_glb(&self, mut out: impl Write) -> Result<()> {
        ensure!(
            !self.vertices.is_empty(),
            "cannot export an empty water mesh"
        );
        let mut bin = Vec::<u8>::with_capacity(self.vertices.len() * 32 + self.indices.len() * 4);
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for v in &self.vertices {
            for axis in 0..3 {
                lo[axis] = lo[axis].min(v[axis]);
                hi[axis] = hi[axis].max(v[axis]);
            }
            for f in v.iter().copied().chain([0.0, 1.0, 0.0, v[0], v[2]]) {
                bin.extend(f.to_le_bytes());
            }
        }
        let ib = bin.len();
        for index in &self.indices {
            bin.extend(index.to_le_bytes());
        }
        let mut doc = serde_json::to_vec(&json!({
            "asset": {"version":"2.0","generator":"Cairn SWE snapshot"},
            "scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"indices":3,"material":0}]}],
            // Opaque diagnostic water surface; the geometry is solver-driven,
            // not a second procedural water shader or an invented lake.
            "materials":[{"name":"SWE depth surface","pbrMetallicRoughness":{
                "baseColorFactor":[0.045,0.30,0.40,1.0],"metallicFactor":0.0,"roughnessFactor":0.25}}],
            "buffers":[{"byteLength":bin.len()}],
            "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":ib,"byteStride":32,"target":34962},
                {"buffer":0,"byteOffset":ib,"byteLength":bin.len()-ib,"target":34963}],
            "accessors":[{"bufferView":0,"byteOffset":0,"componentType":5126,"count":self.vertices.len(),"type":"VEC3","min":lo,"max":hi},
                {"bufferView":0,"byteOffset":12,"componentType":5126,"count":self.vertices.len(),"type":"VEC3"},
                {"bufferView":0,"byteOffset":24,"componentType":5126,"count":self.vertices.len(),"type":"VEC2"},
                {"bufferView":1,"componentType":5125,"count":self.indices.len(),"type":"SCALAR"}]
        }))?;
        while doc.len() % 4 != 0 {
            doc.push(b' ');
        }
        let size = u32::try_from(28 + doc.len() + bin.len())?;
        out.write_all(b"glTF")?;
        out.write_all(&2u32.to_le_bytes())?;
        out.write_all(&size.to_le_bytes())?;
        out.write_all(&(doc.len() as u32).to_le_bytes())?;
        out.write_all(b"JSON")?;
        out.write_all(&doc)?;
        out.write_all(&(bin.len() as u32).to_le_bytes())?;
        out.write_all(b"BIN\0")?;
        out.write_all(&bin)?;
        Ok(())
    }
}

fn mesh_entity(scene: &mut Scene, name: &str, path: &Path) -> String {
    let path = path.to_string_lossy().into_owned();
    let id = scene.add_cube(name, Vec3::ZERO);
    let entity = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
    entity.mesh_path = Some(path.clone());
    entity.color = [1.; 3];
    entity.is_static = true;
    path
}

/// Use exactly the cooked meshes and the final simulation scene. Existing output
/// files are rejected; even a race creating the destination cannot be overwritten.
pub fn capture(
    world: &WorldSimulation,
    scene: &Scene,
    focus: [i32; 3],
    project_root: &Path,
    destination: &Path,
) -> Result<()> {
    ensure!(
        !destination.exists(),
        "snapshot already exists: {}",
        destination.display()
    );
    let scratch = Scratch::new()?;
    let anchor = focus.map(|n| n.checked_mul(CHUNK_SIZE as i32));
    let [Some(ax), Some(ay), Some(az)] = anchor else {
        anyhow::bail!("snapshot focus out of range")
    };
    let anchor = [ax, ay, az];
    let terrain_path = scratch.path("terrain.glb");
    voxel_glb::write_glb(
        world.runtime(),
        anchor,
        voxel_glb::terrain_color,
        File::create(&terrain_path)?,
    )?;
    let mut rendered = scene.clone();
    // Scene entities and exported meshes already share the same signed focus anchor.
    let mut generated = vec![mesh_entity(
        &mut rendered,
        "Cooked voxel terrain",
        &terrain_path,
    )];
    if let Some(water) = world.water() {
        let mesh = WaterMesh::from_patch(water, anchor)?;
        if !mesh.vertices.is_empty() {
            let path = scratch.path("water.glb");
            mesh.write_glb(File::create(&path)?)?;
            generated.push(mesh_entity(&mut rendered, "Simulated water cells", &path));
        }
    }

    let mid = CHUNK_SIZE as i32 / 2;
    let cx = ax.checked_add(mid).context("snapshot center overflow")?;
    let cz = az.checked_add(mid).context("snapshot center overflow")?;
    let ground = (i64::from(world.top_face_y([cx, cz])) - i64::from(ay)) as f32;
    let target = Vec3::new(mid as f32, ground, mid as f32);
    let position = target + Vec3::new(30., 34., 39.);
    let direction = (target - position).normalize();
    let camera = FlyCamera {
        position,
        yaw: direction.z.atan2(direction.x),
        pitch: direction.y.asin(),
        fov_y_radians: 62_f32.to_radians(),
        ..Default::default()
    };

    let png = scratch.path("final.png");
    let gpu = GpuContext::new_headless(1280, 720).context("headless GPU for world snapshot")?;
    let mut renderer = SceneRenderer::new_headless(&gpu.device);
    renderer.configure_adapter(&gpu.adapter);
    renderer.set_project_root(project_root);
    renderer.set_show_grid(false);
    // Never silently render a fallback cube instead of genuine cooked geometry.
    for mesh in generated {
        ensure!(
            renderer
                .prepare_model(&gpu.device, &gpu.queue, &mesh)
                .is_some(),
            "generated world mesh could not be imported: {mesh}"
        );
    }
    renderer.render_to_png(
        &gpu.device,
        &gpu.queue,
        1280,
        720,
        &camera,
        &rendered,
        ShadingMode::Shaded,
        &png,
    )?;
    let mut source = File::open(png)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .with_context(|| format!("creating new snapshot {}", destination.display()))?;
    let result = io::copy(&mut source, &mut file).and_then(|_| file.sync_all());
    drop(file);
    if let Err(error) = result {
        // Only this invocation created the output; no other existing file was opened for writing.
        let _ = fs::remove_file(destination);
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_geometry_respects_actual_wet_state_and_anchor() {
        let mut mesh = WaterMesh::default();
        let mut cell = Cell {
            bed: 10.0,
            solid: false,
            depth: 0.,
            discharge: [0.; 2],
        };
        mesh.add_cell(&cell, [1., 2.], 2., 8).unwrap();
        assert!(mesh.vertices.is_empty());
        cell.depth = 1.25;
        mesh.add_cell(&cell, [1., 2.], 2., 8).unwrap();
        assert_eq!(
            mesh.vertices,
            [
                [1., 3.25, 2.],
                [1., 3.25, 4.],
                [3., 3.25, 4.],
                [3., 3.25, 2.]
            ]
        );
        assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3]);
        cell.solid = true;
        mesh.add_cell(&cell, [4., 5.], 2., 8).unwrap();
        assert_eq!(mesh.vertices.len(), 4);
        let mut bin = Vec::new();
        mesh.write_glb(&mut bin).unwrap();
        assert_eq!(&bin[..4], b"glTF");
        assert_eq!(
            u32::from_le_bytes(bin[8..12].try_into().unwrap()) as usize,
            bin.len()
        );
    }
}
