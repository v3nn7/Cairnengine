use super::*;

fn point() -> Light {
    Light::new(3, Vec3::new(-1.0, 3.0, 0.5), 12.0, Shape::Point)
}

fn spot() -> Light {
    Light::new(
        4,
        Vec3::new(-1.0, 3.0, 0.5),
        12.0,
        Shape::Spot {
            direction: Vec3::new(1.0, -2.0, 0.0),
            inner_radians: 0.4,
            outer_radians: 0.65,
        },
    )
}

fn draw(cache: &mut Cache, lights: &[Light], budget: Budget) -> Plan {
    let plan = cache.plan(lights, budget);
    cache.recorded(&plan);
    plan
}

#[test]
fn uniform_stride_and_projection_match_raster_depth_and_texture_y() {
    assert_eq!(size_of::<Table>(), 4 * 416);
    for light in [point(), spot()] {
        let mut cache = Cache::new(atlas_config()).unwrap();
        let plan = draw(&mut cache, &[light], Budget::default());
        let entry = plan.table[0];
        let [near, far, _, _] = entry[0];
        assert_eq!(plan.jobs.len(), light.faces());
        for (face, job) in plan.jobs.iter().enumerate() {
            let rows = &entry[(2 + 4 * face)..];
            let axis = Vec3::from_slice(&rows[2]);
            let u = Vec3::from_slice(&rows[0]);
            let v = Vec3::from_slice(&rows[1]);
            let delta = axis * 3.0 + u.normalize() * 0.56 - v.normalize() * 0.22;
            let ndc = Mat4::from_cols_array_2d(&job.clip).project_point3(light.position + delta);
            let z = axis.dot(delta);
            assert!((ndc.x - delta.dot(u) / z).abs() < 1e-5);
            assert!((ndc.y + delta.dot(v) / z).abs() < 1e-5);
            let linear = near * far / (far - ndc.z * (far - near));
            assert!((linear - z).abs() < 0.001);
            assert_eq!(rows[3][0] * 2048.0, job.rect.x as f32);
            assert_eq!(rows[3][1] * 2048.0, job.rect.y as f32);
            assert_eq!(rows[3][2] * 2048.0, job.rect.size as f32);
            assert!(
                plan.jobs[..face]
                    .iter()
                    .all(|other| !other.rect.intersects(job.rect))
            );
        }
    }
}

#[test]
fn cache_tracks_depth_inputs_but_ignores_filter_edits() {
    let mut cache = Cache::new(atlas_config()).unwrap();
    let mut p = point();
    let b = Budget::default();
    let first = draw(&mut cache, &[p], b);
    assert_eq!(first.report.rendered_tiles, 6);
    assert_eq!(first.report.rendered_texels, 6 * 254 * 254);
    p.radius *= 2.0;
    p.priority += 4.0;
    p.filter = Filter::High;
    let warm = draw(&mut cache, &[p], b);
    assert!(warm.jobs.is_empty());
    assert_eq!(warm.report.reused_tiles, 6);
    assert_eq!(warm.table[0][1][2], 16.0);
    p.caster_revisions[3] += 1;
    let one = draw(&mut cache, &[p], b);
    assert_eq!(one.jobs.len(), 1);
    assert_eq!(one.jobs[0].key, ShadowTileKey::point_face(3, 3));
    assert_eq!(one.report.ready_mask, 1);
    p.position.x += 0.1;
    assert_eq!(draw(&mut cache, &[p], b).jobs.len(), 6);
    p.range *= 0.5;
    assert_eq!(draw(&mut cache, &[p], b).jobs.len(), 6);
    cache.invalidate();
    assert_eq!(draw(&mut cache, &[p], b).jobs.len(), 6);
}

#[test]
fn partial_cube_never_samples_stale_or_missing_faces() {
    let mut cache = Cache::new(atlas_config()).unwrap();
    let b = Budget {
        max_tiles: 2,
        max_texels: u64::MAX,
    };
    let mut p = point();
    for remaining in [4, 2, 0] {
        let frame = draw(&mut cache, &[p], b);
        assert_eq!(frame.jobs.len(), 2);
        assert_eq!(frame.report.deferred_tiles, remaining);
        assert_eq!(frame.report.ready_mask, u8::from(remaining == 0));
        assert_eq!(frame.table[0][1][2] >= 0.0, remaining == 0);
    }
    p.caster_revisions[4] += 1;
    let hold = draw(
        &mut cache,
        &[p],
        Budget {
            max_tiles: 6,
            max_texels: 254 * 254 - 1,
        },
    );
    assert_eq!(hold.report.ready_mask, 0);
    assert!(hold.jobs.is_empty());
    let resumed = draw(&mut cache, &[p], b);
    assert_eq!(resumed.report.ready_mask, 1);
    assert_eq!(resumed.jobs.len(), 1);
}

#[test]
fn spot_cone_survives_budget_pressure_and_follows_projection_changes() {
    let mut cache = Cache::new(atlas_config()).unwrap();
    let mut s = spot();
    s.priority = 10.0;
    let b = Budget {
        max_tiles: 1,
        max_texels: 510 * 510,
    };
    let top = draw(&mut cache, &[point(), s], b);
    assert_eq!(top.report.ready_mask, 2);
    assert_eq!(top.jobs[0].key, ShadowTileKey::spot(4));
    assert!(top.table[1][1][0] < top.table[1][1][1]);
    if let Shape::Spot { inner_radians, .. } = &mut s.shape {
        *inner_radians += 0.1;
    }
    assert_eq!(draw(&mut cache, &[s], b).report.reused_tiles, 1);
    if let Shape::Spot { outer_radians, .. } = &mut s.shape {
        *outer_radians += 0.1;
    }
    assert_eq!(draw(&mut cache, &[s], b).jobs.len(), 1);
    if let Shape::Spot { direction, .. } = &mut s.shape {
        *direction = Vec3::NEG_Y;
    }
    assert_eq!(draw(&mut cache, &[s], b).jobs.len(), 1);
    s.resolution = 0;
    let no_shadow = draw(&mut cache, &[s], b);
    assert_eq!(no_shadow.table[0][4], [0.0, -1.0, 0.0, 0.0]);
    assert!(no_shadow.table[0][1][2] < 0.0);
    assert!(no_shadow.jobs.is_empty());
}

#[test]
fn tight_atlas_keeps_existing_map_when_cube_reservation_fails() {
    let mut cache = Cache::new(ShadowAtlasConfig {
        atlas_size: 512,
        min_tile_size: 256,
        max_tile_size: 512,
        ..atlas_config()
    })
    .unwrap();
    let b = Budget::default();
    let mut p = point();
    p.priority = 100.0;
    let before = draw(&mut cache, &[spot()], b);
    let after = draw(&mut cache, &[spot(), p], b);
    assert_eq!(after.report.allocation_failures, 1);
    assert_eq!(after.report.ready_mask, 1);
    assert!(after.jobs.is_empty());
    assert_eq!(before.table[0], after.table[0]);
}

#[test]
fn dropped_plan_repacking_and_stale_eviction_force_new_writes() {
    let mut cache = Cache::new(ShadowAtlasConfig {
        stale_frame_limit: 1,
        ..atlas_config()
    })
    .unwrap();
    let b = Budget::default();
    drop(cache.plan(&[point()], b));
    assert_eq!(draw(&mut cache, &[point()], b).jobs.len(), 6);
    cache.atlas.repack();
    assert_eq!(draw(&mut cache, &[point()], b).jobs.len(), 6);
    draw(&mut cache, &[], b);
    assert_eq!(draw(&mut cache, &[point()], b).jobs.len(), 6);
}

#[test]
fn malformed_or_duplicate_input_preserves_other_camera_indices() {
    let mut cache = Cache::new(atlas_config()).unwrap();
    let mut bad = spot();
    bad.position.x = f32::NAN;
    let mut empty = spot();
    empty.id = 6;
    if let Shape::Spot { direction, .. } = &mut empty.shape {
        *direction = Vec3::ZERO;
    }
    let frame = draw(
        &mut cache,
        &[bad, point(), point(), empty, spot()],
        Budget::default(),
    );
    assert_eq!(frame.report.ready_mask, 2);
    assert_eq!(frame.jobs.len(), 6);
    assert!(
        frame
            .table
            .as_flattened()
            .as_flattened()
            .iter()
            .all(|x| x.is_finite())
    );
}
