use super::*;
use crate::voxel_terrain::{GRASS, STONE};

const MARKER: PoiRule = PoiRule {
    prefab_id: 7,
    weight: 1,
    ground: GRASS,
    min_y: -64,
    max_y: 64,
    radius: 0,
    max_drop: 0,
    clearance: 3,
    spacing: 0,
};

struct Plain(u64);

impl PoiTerrain for Plain {
    fn world_seed(&self) -> u64 {
        self.0
    }

    fn ground(&self, _: i32, _: i32) -> Option<(i32, VoxelId)> {
        Some((15, GRASS))
    }

    fn clear(&self, _: i32, _: i32, _: i32, _: i32) -> bool {
        true
    }
}

#[test]
fn golden_negative_column_and_top_face_ownership() {
    let placer = PoiPlacer::new(123, vec![MARKER]).unwrap();
    let p = placer.plan_column(&Plain(42), [-3, 2]).unwrap();
    assert_eq!(
        p,
        PoiPlacement {
            prefab_id: 7,
            support: [-33, 15, 35],
            yaw_quarters: 2,
            variant_seed: 0x5a47_25ab_a832_a7c0,
        }
    );
    assert_eq!(p.chunk_transform(), ([-3, 0, 2], [15.5, 16., 3.5, 2.]));
}

#[test]
fn catalog_and_column_order_do_not_matter_but_both_seeds_do() {
    let common = PoiRule {
        prefab_id: 19,
        weight: 3,
        ..MARKER
    };
    let forward = PoiPlacer::new(0, vec![MARKER, common]).unwrap();
    let reverse = PoiPlacer::new(0, vec![common, MARKER]).unwrap();
    let rerolled = PoiPlacer::new(1 << 63, vec![common, MARKER]).unwrap();
    let columns: Vec<_> = (-16..16)
        .flat_map(|z| (-16..16).map(move |x| [x, z]))
        .collect();
    let layout: Vec<_> = columns
        .iter()
        .map(|&c| forward.plan_column(&Plain(0), c).unwrap())
        .collect();
    let common_count = layout.iter().filter(|p| p.prefab_id == 19).count();
    assert!(
        (700..850).contains(&common_count),
        "3:1 weighting gave {common_count}/1024"
    );
    for (&c, &p) in columns.iter().zip(&layout).rev() {
        assert_eq!(reverse.plan_column(&Plain(0), c), Some(p));
    }
    for (plan, world) in [(&rerolled, Plain(0)), (&forward, Plain(1 << 63))] {
        let changed: Vec<_> = columns
            .iter()
            .map(|&c| plan.plan_column(&world, c).unwrap())
            .collect();
        assert!(
            layout
                .iter()
                .zip(&changed)
                .any(|(a, b)| a.support != b.support)
        );
        assert!(
            layout
                .iter()
                .zip(&changed)
                .any(|(a, b)| a.prefab_id != b.prefab_id)
        );
    }
}

#[test]
fn filter_includes_corners_and_ineligible_prefabs_have_no_weight() {
    let large = PoiRule {
        radius: 1,
        weight: u16::MAX,
        ..MARKER
    };
    let small = PoiRule {
        prefab_id: 8,
        ..MARKER
    };
    let wrong_material = PoiRule {
        prefab_id: 9,
        ground: STONE,
        ..large
    };
    let too_high = PoiRule {
        prefab_id: 10,
        min_y: 16,
        ..large
    };
    let placer = PoiPlacer::new(123, vec![wrong_material, too_high, large, small]).unwrap();
    // Only the far corner of the first candidate's 3x3 base is excluded.
    let p = placer
        .plan_column_with(&Plain(42), [-3, 2], |_, cell| cell != [-32, 15, 36])
        .unwrap();
    assert_eq!((p.prefab_id, p.support), (8, [-33, 15, 35]));
    assert_eq!(
        placer.plan_column_with(&Plain(42), [0, 0], |_, _| false),
        None
    );
}

#[test]
fn asymmetric_spacing_and_footprints_hold_across_chunk_seams() {
    let near = PoiRule {
        radius: 2,
        spacing: 9,
        ..MARKER
    };
    let far = PoiRule {
        prefab_id: 8,
        radius: 3,
        spacing: 37,
        ..MARKER
    };
    let placer = PoiPlacer::new(5, vec![near, far]).unwrap();
    assert_eq!(placer.edit_radius(), 4);
    let mut winners = Vec::new();
    for z in -10..=10 {
        for x in -10..=10 {
            if let Some(p) = placer.plan_column(&Plain(42), [x, z]) {
                let [cx, cy, cz] = p.chunk_transform().0;
                assert_eq!([cx, cy, cz], [x, 0, z]);
                winners.push((p.support, if p.prefab_id == 7 { near } else { far }));
            }
        }
    }
    assert!(winners.iter().any(|(_, r)| *r == near));
    assert!(winners.iter().any(|(_, r)| *r == far));
    for (i, &([x, _, z], a)) in winners.iter().enumerate() {
        for &([bx, _, bz], b) in &winners[..i] {
            let spacing = i32::from(a.spacing.max(b.spacing));
            assert!((x - bx).pow(2) + (z - bz).pow(2) >= spacing.pow(2));
            assert!((x - bx).abs().max((z - bz).abs()) > i32::from(a.radius + b.radius));
        }
    }
}

#[test]
fn exact_distance_allowed_but_diagonal_overlap_is_rejected() {
    let a = PoiRule {
        radius: 1,
        spacing: 5,
        ..MARKER
    };
    let b = PoiRule {
        radius: 2,
        ..MARKER
    };
    let at = |x, z| PoiPlacement {
        prefab_id: 7,
        support: [x, 0, z],
        yaw_quarters: 0,
        variant_seed: 0,
    };
    let origin = Candidate {
        rule: &a,
        placement: at(0, 0),
    };
    assert!(!conflicts(
        origin,
        Candidate {
            rule: &b,
            placement: at(3, 4)
        }
    ));
    let no_spacing = PoiRule { spacing: 0, ..a };
    assert!(conflicts(
        Candidate {
            rule: &no_spacing,
            ..origin
        },
        Candidate {
            rule: &b,
            placement: at(3, 3)
        }
    ));
}

#[test]
fn uneven_ground_and_air_checks_cover_the_whole_foundation() {
    struct Step;
    impl PoiTerrain for Step {
        fn world_seed(&self) -> u64 {
            0
        }
        fn ground(&self, x: i32, z: i32) -> Option<(i32, VoxelId)> {
            Some((if (x, z) == (-1, 1) { 14 } else { 15 }, GRASS))
        }
        fn clear(&self, x: i32, z: i32, bottom: i32, top: i32) -> bool {
            (x, z) != (-1, 1) || !(bottom..=top).contains(&18)
        }
    }
    let rule = PoiRule {
        radius: 1,
        max_drop: 1,
        clearance: 2,
        ..MARKER
    };
    let passes = |r: PoiRule| fits(&Step, &r, [0, 15, 0], &|_, _| true);
    assert!(passes(rule));
    assert!(!passes(PoiRule {
        max_drop: 0,
        ..rule
    }));
    assert!(!passes(PoiRule { min_y: 15, ..rule }));
    assert!(!passes(PoiRule {
        clearance: 3,
        ..rule
    }));
}

#[test]
fn edits_in_resident_and_unloaded_chunks_survive_snapshot_and_restore() {
    let mut world = VoxelWorld::new(42);
    let placer = PoiPlacer::new(123, vec![MARKER]).unwrap();
    let plan = |world: &VoxelWorld| placer.plan_column(world, [-3, 2]);
    let p = plan(&world).unwrap();
    let [x, y, z] = p.support;
    assert_eq!(y, surface_height(world.seed(), x, z));
    assert_eq!(world.voxel(p.support), GRASS);
    world.stream_to(p.chunk_transform().0, 0, 0, 1).unwrap();
    assert_eq!(plan(&world), Some(p));
    let obstruction = [x, y + 3, z];
    assert!(world.set_voxel(obstruction, STONE));
    assert_ne!(plan(&world), Some(p));
    let mut restored = VoxelWorld::from_snapshot(world.snapshot()).unwrap();
    assert_eq!(restored.resident_len(), 0);
    assert_eq!(plan(&restored), plan(&world));
    assert!(restored.set_voxel(obstruction, AIR_ID));
    assert_eq!(plan(&restored), Some(p));
    assert!(restored.set_voxel(p.support, AIR_ID));
    assert_ne!(plan(&restored), Some(p));
    assert!(restored.set_voxel(p.support, GRASS));
    assert_eq!(plan(&restored), Some(p));
}

#[test]
fn invalid_rules_disabled_catalog_and_world_edges() {
    assert_eq!(
        PoiPlacer::new(1, vec![MARKER, MARKER]).unwrap_err(),
        RuleError::DuplicatePrefab(7)
    );
    for rule in [
        PoiRule {
            weight: 0,
            ..MARKER
        },
        PoiRule {
            clearance: 0,
            ..MARKER
        },
        PoiRule {
            ground: AIR_ID,
            ..MARKER
        },
        PoiRule {
            min_y: 65,
            ..MARKER
        },
    ] {
        assert_eq!(
            PoiPlacer::new(1, vec![rule]).unwrap_err(),
            RuleError::InvalidRule(7)
        );
    }
    assert_eq!(
        PoiPlacer::new(1, vec![])
            .unwrap()
            .plan_column(&Plain(0), [0, 0]),
        None
    );
    let placer = PoiPlacer::new(0, vec![MARKER]).unwrap();
    let edge = [i32::MIN / EDGE, i32::MAX / EDGE];
    assert_eq!(
        placer
            .plan_column(&Plain(0), edge)
            .unwrap()
            .chunk_transform()
            .0,
        [edge[0], 0, edge[1]]
    );
    assert_eq!(placer.plan_column(&Plain(0), [edge[0] - 1, 0]), None);
    assert_eq!(placer.plan_column(&Plain(0), [0, edge[1] + 1]), None);
    let wide = PoiRule {
        radius: 1,
        ..MARKER
    };
    assert!(!fits(&Plain(0), &wide, [i32::MIN, 15, 0], &|_, _| true));
    assert!(!fits(&Plain(0), &wide, [0, i32::MAX, 0], &|_, _| true));
}

#[test]
fn only_eligible_neighbours_can_suppress_a_point_across_columns() {
    let mut world = VoxelWorld::new(90);
    let columns = [[-1, 3], [1, 3]];
    let free = PoiPlacer::new(22, vec![MARKER]).unwrap();
    let sites = columns.map(|column| free.plan_column(&world, column).unwrap());
    let allowed = |_, cell| sites.iter().any(|site| site.support == cell);
    let spaced = PoiPlacer::new(
        22,
        vec![PoiRule {
            spacing: 64,
            ..MARKER
        }],
    )
    .unwrap();
    let query =
        |world: &VoxelWorld| columns.map(|column| spaced.plan_column_with(world, column, allowed));
    // The two allowed sites are less than 64 cells apart, with another
    // chunk between them. The excluded intermediate column has no vote.
    let before = query(&world);
    assert_eq!(before.iter().flatten().count(), 1);
    let winner = usize::from(before[1].is_some());
    assert_eq!(before[winner], Some(sites[winner]));
    assert!(world.set_voxel(sites[winner].support, AIR_ID));
    let after = query(&world);
    assert_eq!(after[winner], None);
    assert_eq!(after[1 - winner], Some(sites[1 - winner]));
    assert!(world.set_voxel(sites[winner].support, GRASS));
    assert_eq!(query(&world), before);
}
