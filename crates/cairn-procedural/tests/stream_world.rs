use cairn_procedural::{
    voxel_chunk::{AIR_ID, VoxelId},
    voxel_terrain::{GRASS, SOIL, STONE, base_voxel, surface_height},
    voxel_world::{ChunkPos, VoxelEdit, VoxelWorld, WorldError, split_cell},
};

fn settle(w: &mut VoxelWorld, p: ChunkPos, h: u8, v: u8, budget: usize) {
    loop {
        let step = w.stream_to(p, h, v, budget).unwrap();
        assert!(step.loaded.len() + step.unloaded.len() <= budget);
        if step.remaining == 0 {
            break;
        }
    }
}

#[test]
fn revision_one_has_fixed_golden_samples_and_layering() {
    for (seed, x, z, h) in [
        (0, 0, 0, -5),
        (1, 0, 0, 4),
        (10, -1, 16, 4),
        (42, 1234567, -7676767, 34),
        (12345, i32::MIN, i32::MAX, 9),
    ] {
        assert_eq!(surface_height(seed, x, z), h);
        assert_eq!(
            [h + 1, h, h - 1, h - 3, h - 4].map(|y| base_voxel(seed, [x, y, z])),
            [AIR_ID, GRASS, SOIL, SOIL, STONE]
        );
    }
    assert_eq!(split_cell([-1, -16, -17]), ([-1, -1, -2], [15, 0, 15]));
}

#[test]
fn loaded_chunks_agree_with_unloaded_world_on_every_voxel_across_shared_edges() {
    let mut w = VoxelWorld::new(42);
    settle(&mut w, [0, 1, 0], 1, 1, 2);
    for cy in 0..=2 {
        for cz in -1..=1 {
            for cx in -1..=1 {
                let c = w.chunk([cx, cy, cz]).unwrap();
                for y in 0..16 {
                    for z in 0..16 {
                        for x in 0..16 {
                            let world = [cx * 16 + x, cy * 16 + y, cz * 16 + z];
                            assert_eq!(
                                c.get(x as usize, y as usize, z as usize),
                                Some(base_voxel(w.seed(), world))
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn rebudgeting_and_teleports_do_not_regenerate_resident_chunks_or_finish_old_requests() {
    let mut w = VoxelWorld::new(9);
    let mut direct = VoxelWorld::new(9);
    assert_eq!(w.stream_to([0, 1, 0], 1, 0, 0).unwrap().remaining, 9);
    assert_eq!(
        w.stream_to([0, 1, 0], 1, 0, 2).unwrap().loaded,
        vec![[0, 1, 0], [-1, 1, 0]]
    );
    settle(&mut w, [0, 1, 0], 1, 0, 2);
    assert_eq!(w.stream_to([0, 1, 0], 1, 0, 2).unwrap(), Default::default());
    let partial = w.stream_to([200, 1, 200], 1, 0, 3).unwrap();
    assert_eq!(partial.loaded.len() + partial.unloaded.len(), 3);
    loop {
        let s = w.stream_to([-100, 0, 80], 1, 0, 1).unwrap();
        assert!(w.resident_len() <= 9);
        if s.remaining == 0 {
            break;
        }
    }
    settle(&mut direct, [-100, 0, 80], 1, 0, 19);
    for x in -101..=-99 {
        for z in 79..=81 {
            assert_eq!(w.chunk([x, 0, z]), direct.chunk([x, 0, z]));
        }
    }
    assert!(w.chunk([0, 1, 0]).is_none());
    assert!(w.chunk([200, 1, 200]).is_none());
    assert_eq!(
        w.stream_to([i32::MAX, 0, 0], 0, 0, 1),
        Err(WorldError::InvalidFocus)
    );
    assert_eq!(
        w.stream_to([0, 0, 0], 9, 0, 1),
        Err(WorldError::InvalidRadius)
    );
    assert_eq!(w.resident_len(), 9);
}

#[test]
fn digging_on_a_shared_face_remeshes_exactly_two_chunks() {
    let mut w = VoxelWorld::new(7);
    let c = [0, -10, 0];
    let east = [1, -10, 0];
    settle(&mut w, c, 1, 0, 20);
    assert_eq!(w.take_dirty(usize::MAX).len(), 9);
    let initial = w.mesh(c).unwrap().len();
    let other = w.mesh(east).unwrap().len();
    assert_eq!(initial, 512);
    assert!(w.set_voxel([15, -153, 6], AIR_ID));
    assert!(!w.set_voxel([15, -153, 6], AIR_ID));
    assert_eq!(w.take_dirty(1), vec![c]);
    assert_eq!(w.take_dirty(8), vec![east]);
    assert_eq!(w.mesh(c).unwrap().len(), initial + 5);
    assert_eq!(w.mesh(east).unwrap().len(), other + 1);
    assert!(w.set_voxel([15, -153, 6], STONE));
    w.take_dirty(usize::MAX);
    assert!(w.set_voxel([15, -153, 6], 777)); // solid-to-solid does not open a neighbour's face
    assert_eq!(w.take_dirty(8), vec![c]);
    let step = w.stream_to(c, 0, 0, 999).unwrap();
    assert_eq!(step.unloaded.len(), 8);
    assert_eq!(w.take_dirty(9), vec![c]);
    assert_eq!(w.mesh(c).unwrap().len(), 6 * 16 * 16);
}

#[test]
fn far_edits_round_trip_save_independent_of_order_and_residency() {
    let mut w = VoxelWorld::new(31);
    let mut w2 = VoxelWorld::new(31);
    let edits: [([i32; 3], VoxelId); 3] = [
        ([-1, -15, 16], AIR_ID),
        ([4521, 95, -94], 91),
        ([16, -99, 32], 99),
    ];
    for &(p, m) in &edits {
        assert!(w.set_voxel(p, m));
    }
    for &(p, m) in edits.iter().rev() {
        assert!(w2.set_voxel(p, m));
    }
    let saved = w.snapshot();
    assert_eq!(saved, w2.snapshot());
    let json = serde_json::to_string(&saved).unwrap();
    let mut restored = VoxelWorld::from_snapshot(serde_json::from_str(&json).unwrap()).unwrap();
    assert_eq!(restored.resident_len(), 0);
    assert_eq!(serde_json::to_string(&restored.snapshot()).unwrap(), json);
    for &(p, m) in &edits {
        let (c, l) = split_cell(p);
        settle(&mut restored, c, 0, 0, 1);
        let [x, y, z] = l.map(usize::from);
        assert_eq!(restored.chunk(c).unwrap().get(x, y, z), Some(m));
        assert_eq!(restored.voxel(p), m);
    }
    for &(p, _) in &edits {
        assert!(restored.set_voxel(p, base_voxel(restored.seed(), p)));
    }
    assert!(restored.snapshot().edits.is_empty());
    let mut invalid = saved.clone();
    invalid.generator_version += 1;
    assert!(matches!(
        VoxelWorld::from_snapshot(invalid),
        Err(WorldError::UnsupportedGenerator(_))
    ));
    let mut duplicate = saved;
    duplicate.edits.push(VoxelEdit {
        position: edits[0].0,
        value: 911,
    });
    assert!(
        matches!(VoxelWorld::from_snapshot(duplicate),Err(WorldError::DuplicateEdit(p)) if p==edits[0].0)
    );
}

#[test]
fn clipped_windows_at_numeric_limits_cover_valid_cells_without_wrapping() {
    let mut w = VoxelWorld::new(1);
    let p = [i32::MAX, i32::MIN, i32::MIN];
    let (c, l) = split_cell(p);
    w.set_voxel(p, 123);
    settle(&mut w, c, 1, 1, 4);
    assert_eq!(w.resident_len(), 8);
    let [x, y, z] = l.map(usize::from);
    assert_eq!(w.chunk(c).unwrap().get(x, y, z), Some(123));
    assert_eq!(w.snapshot().edits[0].position, p);
}
