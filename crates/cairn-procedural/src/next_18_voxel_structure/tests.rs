use super::*;
use crate::voxel_chunk::FaceDir;
use std::f64::consts::FRAC_PI_2;

fn piece(anchor: Cell, cells: &[(Cell, VoxelId)]) -> Structure {
    let mut s = Structure::new(Pose {
        anchor,
        yaw: Yaw::Y0,
    });
    for &(cell, id) in cells {
        s.set(cell, id);
    }
    s
}

#[test]
fn signed_snap_face_hit_and_quarter_turns_are_exact() {
    let pose = Pose::snap([-0.01, 80.99, -16.0], FRAC_PI_2 * 0.97).unwrap();
    for turns in [-3.5, 0.5, 4.5] {
        assert_eq!(
            Pose::snap([0.; 3], turns * FRAC_PI_2).unwrap().yaw,
            Yaw::Y90
        );
    }
    assert_eq!(
        pose,
        Pose::on_face([0, 80, -16], FaceDir::NegX, Yaw::Y90).unwrap()
    );
    assert_eq!(pose.world([2, 1, 3]).unwrap(), [2, 81, -18]);
    for turns in -8..8 {
        let p = Pose {
            yaw: Yaw::from_quarters(turns),
            ..pose
        };
        let offset = [5, -1, -19];
        assert_eq!(p.local(p.world(offset).unwrap()).unwrap(), offset);
        assert_eq!(p.yaw, Yaw::from_quarters(turns + 4));
    }
    assert_eq!(Pose::snap([0.0; 3], -FRAC_PI_2).unwrap().yaw, Yaw::Y270);
    assert_eq!(
        Pose::snap([f64::NAN; 3], 0.0),
        Err(StructureError::NonFinite)
    );
    assert_eq!(
        Pose::snap([0.0; 3], f64::INFINITY),
        Err(StructureError::NonFinite)
    );
    assert_eq!(
        Pose::snap([2147483648.0; 3], 0.0),
        Err(StructureError::OutOfRange)
    );
    assert_eq!(
        Pose::on_face([i32::MIN; 3], FaceDir::NegY, Yaw::Y0),
        Err(StructureError::OutOfRange)
    );
    // -MIN does not fit i32 until after translation.
    let wide = Pose {
        anchor: [-1, 0, 0],
        yaw: Yaw::Y180,
    };
    assert_eq!(wide.world([i32::MIN, 0, 0]).unwrap(), [i32::MAX, 0, 0]);
    assert_eq!(wide.local([i32::MAX, 0, 0]).unwrap(), [i32::MIN, 0, 0]);
}

#[test]
fn arch_hole_is_not_claimed_and_feet_are_checked_after_rotation() {
    let mut rt = TerrainRuntime::new(17);
    let mut arch = piece(
        [-1, 81, 0],
        &[
            ([0, 0, 0], 4),
            ([0, 1, 0], 4),
            ([1, 1, 0], 6),
            ([2, 1, 0], 4),
            ([2, 0, 0], 4),
        ],
    );
    arch.pose.yaw = Yaw::Y90;
    rt.set_voxel([-1, 80, 0], 1);
    let original = rt.snapshot();
    let ghost = preview(rt.world(), None, Some(&arch), Footing::Base).unwrap();
    assert_eq!(
        ghost.footprint().columns,
        BTreeMap::from([([-1, -2], 81), ([-1, -1], 82), ([-1, 0], 81),])
    );
    assert_eq!(
        ghost.footprint().chunks,
        BTreeSet::from([[-1, 5, -1], [-1, 5, 0]])
    );
    assert_eq!(ghost.unsupported(), &BTreeSet::from([[-1, 81, -2]]));
    assert!(
        ghost
            .instances([-1, 81, 0])
            .unwrap()
            .contains(&[0, 0, -2, 2])
    );
    assert_eq!(
        apply(&mut rt, None, Some(&arch), Footing::Base),
        Err(StructureError::MissingFooting([-1, 81, -2]))
    );
    assert_eq!(rt.snapshot(), original);
    rt.set_voxel([-1, 80, -2], 1);
    assert_eq!(
        preview(rt.world(), None, Some(&arch), Footing::EveryColumn)
            .unwrap()
            .unsupported(),
        &BTreeSet::from([[-1, 82, -1]])
    );
    rt.set_voxel([-1, 81, -1], 52);
    let changes = apply(&mut rt, None, Some(&arch), Footing::Base).unwrap();
    assert_eq!(changes.after.len(), 5);
    assert_eq!(rt.world().voxel([-1, 81, -1]), 52);
    apply(&mut rt, Some(&arch), None, Footing::Free).unwrap();
    assert_eq!(rt.world().voxel([-1, 81, -1]), 52);
}

#[test]
fn overlapping_move_and_repaint_only_emit_real_changes_in_xyz_order() {
    let mut rt = TerrainRuntime::new(1);
    let old = piece(
        [-1, 82, 4],
        &[([0, 0, 0], 7), ([1, 0, 0], 8), ([2, 0, 0], 9)],
    );
    apply(&mut rt, None, Some(&old), Footing::Free).unwrap();
    let idle = apply(&mut rt, Some(&old), Some(&old), Footing::Free).unwrap();
    assert_eq!(idle, Changes::default());
    let mut next = old.clone();
    next.pose.anchor[0] += 1;
    // x=0 stays 8. x=1 changes 9->8. x=-1 disappears. x=2 appears.
    assert_eq!(next.set([0, 0, 0], 8), 7);
    let planned = preview(rt.world(), Some(&old), Some(&next), Footing::Free)
        .unwrap()
        .into_changes()
        .unwrap();
    assert_eq!(
        planned
            .after
            .iter()
            .map(|e| (e.position[0], e.value))
            .collect::<Vec<_>>(),
        [(-1, AIR_ID), (1, 8), (2, 9)]
    );
    assert_eq!(planned.chunks, BTreeSet::from([[-1, 5, 0], [0, 5, 0]]));
    let changes = apply(&mut rt, Some(&old), Some(&next), Footing::Free).unwrap();
    assert_eq!(changes, planned);
    let reverse = apply(&mut rt, Some(&next), Some(&old), Footing::Free).unwrap();
    assert_eq!(reverse.after, changes.before);
    assert_eq!(reverse.before, changes.after);
    let mut up = old.clone();
    up.pose.anchor[1] += 1;
    assert!(matches!(
        apply(&mut rt, Some(&old), Some(&up), Footing::Base),
        Err(StructureError::MissingFooting(_))
    ));
    let mut rotated = old.clone();
    rotated.pose.yaw = Yaw::Y90;
    let local_hit = rotated.pose.local([-1, 82, 3]).unwrap();
    assert_eq!(rotated.get(local_hit), 8);
    assert_eq!(rotated.set(local_hit, AIR_ID), 8);
    apply(&mut rt, Some(&old), Some(&rotated), Footing::Free).unwrap();
    assert_eq!(rt.world().voxel([-1, 82, 2]), 9);
    assert_eq!(rt.world().voxel([-1, 82, 3]), AIR_ID);
    assert_eq!(rt.world().voxel([0, 82, 4]), AIR_ID);
}

#[test]
fn conflicts_stale_edits_and_overflows_do_not_partially_write_or_dirty() {
    let mut rt = TerrainRuntime::new(7);
    let focus = [0, 5, 0];
    let old = piece([13, 81, 2], &[([0, 0, 0], 4), ([1, 0, 0], 5)]);
    apply(&mut rt, None, Some(&old), Footing::Free).unwrap();
    let mut next = old.clone();
    next.pose.anchor[0] = 15;
    rt.tick(focus, 0, 0, 1, 1).unwrap();
    let free = preview(rt.world(), Some(&old), Some(&next), Footing::Free).unwrap();
    assert_eq!(free.validate(), Ok(()));
    // A same-material foreign block appears across the unloaded boundary.
    rt.set_voxel([16, 81, 2], 5);
    let before = rt.snapshot();
    let ghost = preview(rt.world(), Some(&old), Some(&next), Footing::Free).unwrap();
    assert_eq!(ghost.occupied().get(&[16, 81, 2]), Some(&5));
    assert_eq!(
        ghost.instances([15, 81, 2]).unwrap(),
        [[0, 0, 0, 0], [1, 0, 0, 1]]
    );
    assert_eq!(
        ghost.instances([i32::MIN, 0, 0]),
        Err(StructureError::OutOfRange)
    );
    assert_eq!(
        apply(&mut rt, Some(&old), Some(&next), Footing::Free),
        Err(StructureError::Occupied {
            cell: [16, 81, 2],
            found: 5
        })
    );
    next.pose.anchor[0] = i32::MAX;
    assert_eq!(
        apply(&mut rt, Some(&old), Some(&next), Footing::Free),
        Err(StructureError::OutOfRange)
    );
    assert_eq!(
        apply(
            &mut rt,
            Some(&old),
            Some(&Structure::default()),
            Footing::Free
        ),
        Err(StructureError::Empty)
    );
    assert_eq!(rt.snapshot(), before);
    assert_eq!(rt.world().dirty_len(), 0);
    rt.set_voxel([14, 81, 2], 33);
    let stale = rt.snapshot();
    assert_eq!(
        apply(&mut rt, Some(&old), None, Footing::Free),
        Err(StructureError::Stale {
            cell: [14, 81, 2],
            expected: 5,
            found: 33
        })
    );
    assert_eq!(rt.snapshot(), stale);
}

#[test]
fn eight_chunk_corner_culls_shared_faces_and_refreshes_only_face_neighbours() {
    let mut rt = TerrainRuntime::new(9);
    let focus = [0, 5, 0];
    rt.tick(focus, 1, 1, 27, 27).unwrap();
    let mut cube = Structure::new(Pose {
        anchor: [-1, 79, -1],
        yaw: Yaw::Y0,
    });
    for x in 0..2 {
        for y in 0..2 {
            for z in 0..2 {
                cube.set([x, y, z], 4);
            }
        }
    }
    let changes = apply(&mut rt, None, Some(&cube), Footing::Free).unwrap();
    assert_eq!(changes.chunks.len(), 8);
    assert_eq!(rt.tick(focus, 1, 1, 0, 0).unwrap().cook_remaining, 8);
    let batch = rt.tick(focus, 1, 1, 0, 8).unwrap();
    assert_eq!(batch.replaced.len(), 8);
    for payload in batch.replaced {
        assert_eq!(payload.surface.indices.len(), 3 * 6);
        assert_eq!(payload.colliders.len(), 1);
        assert_eq!(payload.colliders[0].size(), [1.0; 3]);
    }
    let mut painted = cube.clone();
    painted.set([1, 1, 1], 91);
    apply(&mut rt, Some(&cube), Some(&painted), Footing::Free).unwrap();
    let batch = rt.tick(focus, 1, 1, 0, 8).unwrap();
    assert_eq!(batch.replaced.len(), 1);
    assert_eq!(batch.replaced[0].surface.draws[0].material, 91);
    let mut cut = painted.clone();
    cut.set([1, 1, 1], AIR_ID);
    let edits = apply(&mut rt, Some(&painted), Some(&cut), Footing::Free).unwrap();
    assert_eq!(edits.chunks, BTreeSet::from([focus]));
    let mut cooked = BTreeSet::new();
    for remaining in (0..4).rev() {
        let batch = rt.tick(focus, 1, 1, 0, 1).unwrap();
        assert_eq!(batch.cook_remaining, remaining);
        let p = &batch.replaced[0];
        cooked.insert(p.coord);
        if p.coord == focus {
            assert!(p.surface.indices.is_empty() && p.colliders.is_empty());
        } else {
            assert_eq!(p.surface.indices.len(), 4 * 6);
        }
    }
    assert_eq!(
        cooked,
        BTreeSet::from([focus, [-1, 5, 0], [0, 4, 0], [0, 5, -1]])
    );
}

#[test]
fn sparse_save_reload_and_late_chunk_arrival_restore_the_seam() {
    let mut rt = TerrainRuntime::new(9);
    let span = piece([-1, 83, 1], &[([0, 0, 0], 12), ([1, 0, 0], u16::MAX)]);
    apply(&mut rt, None, Some(&span), Footing::Free).unwrap();
    assert_eq!(rt.world().resident_len(), 0);
    let saved = serde_json::to_string(&(rt.snapshot(), &span)).unwrap();
    let (state, piece): (_, Structure) = serde_json::from_str(&saved).unwrap();
    let mut rt = TerrainRuntime::from_snapshot(state).unwrap();
    assert_eq!(span, piece);
    let focus = [0, 5, 0];
    rt.tick(focus, 0, 0, 1, 1).unwrap();
    assert_eq!(rt.chunk(focus).unwrap().surface.indices.len(), 6 * 6);
    rt.tick(focus, 1, 0, 8, 9).unwrap();
    for p in [focus, [-1, 5, 0]] {
        assert_eq!(rt.chunk(p).unwrap().surface.indices.len(), 5 * 6);
    }
    rt.tick(focus, 0, 0, 8, 1).unwrap();
    assert_eq!(rt.chunk(focus).unwrap().surface.indices.len(), 6 * 6);
    apply(&mut rt, Some(&piece), None, Footing::Free).unwrap();
    assert!(rt.snapshot().edits.is_empty());
}

#[test]
fn malformed_structure_saves_and_ghost_layout() {
    let s = piece([0; 3], &[([0; 3], 42)]);
    let mut json = serde_json::to_value(s).unwrap();
    let entry = json["cells"][0].clone();
    json["cells"].as_array_mut().unwrap().push(entry);
    assert!(serde_json::from_value::<Structure>(json.clone()).is_err());
    json["cells"].as_array_mut().unwrap().pop();
    json["cells"][0]["value"] = 0.into();
    assert!(serde_json::from_value::<Structure>(json).is_err());
    let cube = preview_cube();
    assert_eq!(std::mem::size_of_val(&cube[0]), 20);
    for (face, verts) in FaceDir::ALL.into_iter().zip(cube.as_chunks::<6>().0) {
        let [x, y, z] = face.corners()[0];
        assert_eq!(verts[0], [x, y, z, 0., 0.]);
        assert_eq!(verts[0], verts[3]);
        assert_eq!(verts[2], verts[4]);
    }
}
