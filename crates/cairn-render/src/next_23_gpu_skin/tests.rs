use super::*;
use crate::skinning::{BonePalette, MAX_BONES, skin_vertex_lbs};
use cairn_scene::gltf_rig::decode_gltf_skin;
use glam::Vec3;

const JSON: &[u8] = include_bytes!("../../../cairn-scene/examples/joint_palette.gltf");
const BIN: &[u8] = include_bytes!("../../../cairn-scene/examples/joint_palette.bin");

#[test]
fn shader_matches_compute_and_vertex_layouts() {
    crate::shader_check::validate_wgsl_source(WGSL, "skin.wgsl").unwrap();
    let module = naga::front::wgsl::parse_str(WGSL).unwrap();
    let entry = &module.entry_points[0];
    assert_eq!(entry.name, "skin");
    assert_eq!(entry.stage, naga::ShaderStage::Compute);
    assert_eq!(entry.workgroup_size, [WORKGROUP_SIZE, 1, 1]);
    let mut strides = [0; 4];
    for (_, global) in module.global_variables.iter() {
        let binding = global.binding.as_ref().unwrap();
        assert_eq!(binding.group, 0);
        let naga::TypeInner::Array { stride, .. } = module.types[global.ty].inner else {
            panic!("expected array binding");
        };
        strides[binding.binding as usize] = stride;
    }
    assert_eq!(strides, [64, 80, 24, 24]);
    assert_eq!(Vertex::layout().array_stride, 24);
    assert_eq!(std::mem::offset_of!(BindVertex, influence), 48);
}

#[test]
fn limits_palette_and_tail_group_are_checked_before_upload() {
    let mut limits = wgpu::Limits::default();
    assert!(Layout::checked(&limits, 0, 1).is_err());
    assert!(Layout::checked(&limits, 1, 0).is_err());
    assert!(Layout::checked(&limits, 1, MAX_BONES + 1).is_err());
    assert!(Layout::checked(&limits, usize::MAX, 1).is_err());
    let layout = Layout::checked(&limits, 65, 1).unwrap();
    assert_eq!(layout.groups, 2);
    assert_eq!(layout.stream_bytes, 65 * 24);
    assert!(layout.palette_bytes(&[]).is_err());
    assert!(layout.palette_bytes(&[Mat4::IDENTITY; 2]).is_err());
    assert!(layout.palette_bytes(&[Mat4::NAN]).is_err());
    let matrix = [Mat4::from_translation(Vec3::new(3., 4., 5.))];
    let floats: &[f32] = bytemuck::cast_slice(layout.palette_bytes(&matrix).unwrap());
    assert_eq!(&floats[12..], &[3., 4., 5., 1.]);
    limits.max_compute_workgroups_per_dimension = 1;
    assert!(Layout::checked(&limits, 65, 1).is_err());
    assert!(Layout::checked(&limits, 64, 1).is_ok());
    limits.max_storage_buffer_binding_size = 100;
    assert!(Layout::checked(&limits, 1, 2).is_err());
    assert!(Layout::checked(&limits, 2, 1).is_err());
}

#[test]
fn rejects_invalid_influences_but_accepts_unused_indices() {
    let data = decode_skin_geometry(JSON, &[BIN], 0).unwrap();
    let mut vertex = data.mesh.vertices[0];
    let mut influence = Influence {
        joints: [u32::MAX; 4],
        weights: [0.; 4],
    };
    assert!(BindVertex::pack(&vertex, influence, 2).is_ok());
    influence.weights[0] = 1.;
    assert!(BindVertex::pack(&vertex, influence, 2).is_err());
    influence.joints[0] = 0;
    for w in [-1., f32::NAN, f32::INFINITY] {
        influence.weights[0] = w;
        assert!(BindVertex::pack(&vertex, influence, 2).is_err());
    }
    vertex.normal = [0.; 3];
    assert!(BindVertex::pack(&vertex, data.influences[0], 2).is_err());
}

#[test]
fn fixture_stays_in_mesh_space_and_uses_palette_order() {
    let data = decode_skin_geometry(JSON, &[BIN], 0).unwrap();
    let (rig, clip) = decode_gltf_skin(JSON, &[BIN], data.skin_id, 0, Some(0)).unwrap();
    assert_eq!(data.mesh.indices, [0, 1, 2]);
    assert_eq!(data.mesh.vertices[2].position, [0., 2., 0.]);
    assert_eq!(data.influences[0].joints[0], 1);
    assert_eq!(data.influences[2].joints[0], 0);
    let mut sampler = rig.bind_clip(&clip).unwrap();
    let layout = Layout::checked(&Default::default(), 3, rig.joint_count()).unwrap();
    assert_eq!(
        layout
            .palette_bytes(sampler.sample_at(2.).unwrap())
            .unwrap()
            .len(),
        128
    );
}

#[test]
fn interleaved_unorm8_attributes_and_reused_primitive_order() {
    let mut doc: serde_json::Value = serde_json::from_slice(JSON).unwrap();
    let mut bin = BIN.to_vec();
    for joint in [1, 0, 1] {
        bin.extend([joint, 1, 0, 0, 127, 128, 0, 0]);
    }
    doc["buffers"][0]["byteLength"] = bin.len().into();
    doc["bufferViews"][5] = serde_json::json!({
        "buffer":0, "byteOffset":BIN.len(), "byteStride":8, "byteLength":24
    });
    doc["accessors"][5]["componentType"] = 5121.into();
    doc["accessors"][6] = serde_json::json!({
        "bufferView":5, "byteOffset":4, "componentType":5121,
        "normalized":true, "count":3, "type":"VEC4"
    });
    let primitives = doc["meshes"][0]["primitives"].as_array_mut().unwrap();
    primitives.push(primitives[0].clone());
    let decode =
        |d: &serde_json::Value| decode_skin_geometry(&serde_json::to_vec(d).unwrap(), &[&bin], 0);
    let data = decode(&doc).unwrap();
    assert_eq!(data.mesh.indices, [0, 1, 2, 3, 4, 5]);
    assert_eq!(data.influences[4].joints, [0, 1, 0, 0]);
    assert_eq!(
        data.influences[4].weights,
        [127. / 255., 128. / 255., 0., 0.]
    );
    doc["accessors"][6]["normalized"] = false.into();
    assert!(decode(&doc).is_err());
    doc["accessors"][6]["normalized"] = true.into();
    doc["bufferViews"][5]["byteLength"] = 23.into();
    assert!(decode(&doc).is_err());
}

#[test]
fn indexed_mesh_preserves_u16_weights_and_vertex_order() {
    let mut doc: serde_json::Value = serde_json::from_slice(JSON).unwrap();
    let mut bin = BIN.to_vec();
    for _ in 0..3 {
        bin.extend(
            [32767u16, 32768, 0, 0]
                .into_iter()
                .flat_map(u16::to_le_bytes),
        );
    }
    let index_offset = bin.len();
    bin.extend([2u32, 0, 1].into_iter().flat_map(u32::to_le_bytes));
    doc["buffers"][0]["byteLength"] = bin.len().into();
    doc["bufferViews"][6] = serde_json::json!({
        "buffer":0, "byteOffset":BIN.len(), "byteLength":24
    });
    doc["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "buffer":0, "byteOffset":index_offset, "byteLength":12
        }));
    doc["accessors"][6]["normalized"] = true.into();
    doc["accessors"][6]["componentType"] = 5123.into();
    doc["accessors"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "bufferView":7, "componentType":5125, "count":3, "type":"SCALAR"
        }));
    doc["meshes"][0]["primitives"][0]["indices"] = 7.into();
    let data = decode_skin_geometry(&serde_json::to_vec(&doc).unwrap(), &[&bin], 0).unwrap();
    assert_eq!(data.mesh.indices, [2, 0, 1]);
    assert_eq!(data.mesh.vertices[2].position, [0., 2., 0.]);
    assert_eq!(
        data.influences[0].weights,
        [32767. / 65535., 32768. / 65535., 0., 0.]
    );
    assert_eq!(data.influences[2].joints[0], 0);
}

#[test]
fn rejects_truncation_sparse_extra_weights_and_bad_counts() {
    assert!(decode_skin_geometry(JSON, &[&BIN[..299]], 0).is_err());
    assert!(decode_skin_geometry(JSON, &[BIN], 1).is_err());
    for (path, value) in [
        ("/accessors/6/count", serde_json::json!(2)),
        ("/accessors/6/byteOffset", serde_json::json!(usize::MAX - 3)),
        ("/accessors/6/sparse", serde_json::json!({})),
        (
            "/meshes/0/primitives/0/attributes/JOINTS_1",
            serde_json::json!(5),
        ),
    ] {
        let mut doc: serde_json::Value = serde_json::from_slice(JSON).unwrap();
        let (parent, key) = path.rsplit_once('/').unwrap();
        doc.pointer_mut(parent).unwrap()[key] = value;
        assert!(decode_skin_geometry(&serde_json::to_vec(&doc).unwrap(), &[BIN], 0).is_err());
    }
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn headless_skin_matches_lbs_across_poses_and_workgroups() {
    let gpu = crate::context::HeadlessGpu::new().unwrap();
    let device = &gpu.device;
    let pipeline = SkinPipeline::new(device).unwrap();
    let mut data = decode_skin_geometry(JSON, &[BIN], 0).unwrap();
    let (rig, clip) = decode_gltf_skin(JSON, &[BIN], data.skin_id, 0, Some(0)).unwrap();
    let mut sampler = rig.bind_clip(&clip).unwrap();
    let sample = GpuVertex {
        position: [2., 1., 3.],
        normal: Vec3::new(1., 1., 0.).normalize().to_array(),
        uv: [0.125, 0.75],
        tangent: [0., 0., 1., -1.],
    };
    let mixed = Influence {
        joints: [1, 0, u32::MAX, 0],
        weights: [0.25, 0.5, 0., 0.],
    };
    data.mesh.vertices.resize(65, sample);
    data.influences.resize(65, mixed);
    data.influences[3].weights = [0.; 4];
    data.influences[4].weights = [0., 1., 0., 0.];
    data.influences[64] = Influence {
        joints: [1, 0, 1, 0],
        weights: [0.125, 0.125, 0.5, 0.25],
    };
    let mesh = pipeline
        .upload(&rig, &data.mesh.vertices, &data.influences)
        .unwrap();
    let mut a = mesh.instantiate();
    let mut b = mesh.instantiate();
    let size = mesh.layout.stream_bytes;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size * 4,
        usage: Usage::COPY_DST | Usage::MAP_READ,
        mapped_at_creation: false,
    });
    // Both poses use the same rest buffer in one submission. Reuse the first
    // instance in the second submission to detect cumulative deformation.
    for time in [clip.duration, 0.] {
        let poses = [
            BonePalette {
                matrices: sampler.sample_at(time).unwrap().to_vec(),
            },
            BonePalette {
                matrices: vec![
                    Mat4::from_scale(Vec3::new(-2., 4., 1.)),
                    Mat4::from_scale(Vec3::new(1., 0., 2.)),
                ],
            },
        ];
        let mut encoder = device.create_command_encoder(&Default::default());
        for (i, instance) in [&mut a, &mut b].into_iter().enumerate() {
            let output = instance
                .encode(&gpu.queue, &mut encoder, poses[i].as_slice())
                .unwrap();
            let offset = 2 * i as u64 * size;
            encoder.copy_buffer_to_buffer(&output.vertices, 0, &staging, offset, size);
            encoder.copy_buffer_to_buffer(&output.uv, 0, &staging, offset + size, size);
        }
        gpu.queue.submit(Some(encoder.finish()));
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let bytes = slice.get_mapped_range().unwrap();
        let rows: &[[f32; 6]] = bytemuck::cast_slice(&bytes);
        for (i, pose) in poses.iter().enumerate() {
            let streams = &rows[2 * i * 65..];
            for (j, (src, inf)) in data.mesh.vertices.iter().zip(&data.influences).enumerate() {
                let (p, n) = skin_vertex_lbs(
                    src.position.into(),
                    src.normal.into(),
                    inf.joints,
                    inf.weights,
                    pose,
                )
                .unwrap();
                let [x, y, z, nx, ny, nz] = streams[j];
                assert!(p.distance(Vec3::new(x, y, z)) < 2e-5, "position {i}/{j}");
                assert!(n.distance(Vec3::new(nx, ny, nz)) < 2e-5, "normal {i}/{j}");
                assert_eq!(streams[65 + j][..2], src.uv);
            }
        }
        let [tx, ty, tz, _] = data.mesh.vertices[0].tangent;
        let rotated = poses[0].matrices[1].transform_vector3(Vec3::new(tx, ty, tz));
        let [_, _, x, y, z, _] = rows[65];
        assert!(rotated.distance(Vec3::new(x, y, z)) < 2e-5);
        assert_eq!(rows[3 * 65 + 4][2..], [0., 0., 1., 1.]);
        drop(bytes);
        staging.unmap();
    }
}
