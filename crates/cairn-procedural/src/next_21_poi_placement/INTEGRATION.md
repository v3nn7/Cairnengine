# POI placement, revision 1

1. Add `pub mod next_21_poi_placement;` to `cairn-procedural/src/lib.rs` during central integration. Build one `PoiPlacer::new(placement_seed, rules)?` per world from unique `cairn_scene::prefab_instance::PrefabAsset.id` values. Keep the seed, catalog revision, terrain version, filter revision and `PLACEMENT_VERSION` with the world settings. No dependency changes.
2. Query once per active horizontal chunk column after `TerrainRuntime::tick`. Use `placer.plan_column(runtime.world(), [cx, cz])` or the filter below. The filter must see the same data outside the streaming window. Four attempts yield at most one winner per column. Both prefabs must respect the larger XZ spacing, and square footprints cannot overlap.
3. Key live instances by world and column. For `Some(p)`, let `(owner, [x, y, z, turns]) = p.chunk_transform()`. Spawn once when `runtime.chunk(owner)` exists. Pass the resolved asset, owner parent and local offset `Vec3::new(x, y, z)` to `InstanceSpawner::spawn`. Use base-centred, identity-root prefabs. Set root `transform.rotation_deg.y = turns * 90.0` and call `refresh_overrides`. Reuse unchanged results. Despawn on owner removal, replacement of the plan or `None`. Keep generated instances separate from voxel edits.
4. Replan after successful edits within `placer.edit_radius()` chunks in XZ of the edited column, including other Y layers. Invalidate changed mask regions the same way. The default adapter checks original `surface_height` against current `VoxelWorld::voxel` support and clearance. Supply `PoiTerrain` to anchor on a regraded surface. Set `max_drop = 0` for flat bases. Larger drops require a matching foundation.
5. Optional mesh instancing uses `POI_WGSL` with no bindings. Send the local four floats as one instance attribute. Use `poi_vertex_position(local, instance, chunk_origin)` and `poi_rotate_y(normal, instance.w)`. Compute the chunk origin relative to the floating origin before converting to floats. Apply placement only once.

```rust
// With next_13_biome_world enabled, exclude wetlands under every support cell.
let plan = placer.plan_column_with(runtime.world(), [cx, cz], |_, [x, _, z]| {
    next_13_biome_world::sample(runtime.world().seed(), x, z).dominant()
        != next_13_biome_world::Biome::Wetland
});
```

## Reproduce the placement map

Use unedited world seed 42, POI seeds 37 and 91, both chunk axes `-10..10` and the filter above. Both example IDs use `GRASS` and radius 1. ID 101 uses weight 3, Y 1–22, drop 0, clearance 3 and spacing 28. ID 202 uses weight 1, Y 18–47, drop 1, clearance 6 and spacing 42. Expected counts by ID are (6, 13) and (7, 9). These IDs are test inputs. Resolve game assets from the runtime catalog.
