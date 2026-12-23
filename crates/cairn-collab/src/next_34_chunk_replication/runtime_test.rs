//! Standalone rustc test entry point, deliberately outside the library module tree.
//! Link cached serde, serde_json and cairn_procedural rlibs to exercise the real runtime.

#[path = "../asset_transfer.rs"]
pub mod asset_transfer;
#[path = "mod.rs"]
pub mod next_34_chunk_replication;

use cairn_procedural::{
    voxel_chunk::{AIR_ID, CHUNK_VOLUME, VoxelChunk},
    voxel_runtime::TerrainRuntime,
    voxel_terrain::{GENERATOR_VERSION, base_voxel},
    voxel_world::split_cell,
};
use next_34_chunk_replication::*;

fn edits(runtime: &TerrainRuntime, key: ChunkKey) -> Vec<([i32; 3], u16)> {
    runtime
        .snapshot()
        .edits
        .into_iter()
        .filter(|edit| split_cell(edit.position).0 == key.coord)
        .map(|edit| (edit.position, edit.value))
        .collect()
}

fn deliver(
    client: &mut TerrainRuntime,
    replica: &mut ChunkReplica,
    packet: &ChunkUpdate,
) -> Delivery {
    let data = serde_json::to_vec(packet).unwrap();
    let seed = client.world().seed();
    replica
        .receive(serde_json::from_slice(&data).unwrap(), |cell, id| {
            client.set_voxel(cell, id.unwrap_or_else(|| base_voxel(seed, cell)));
        })
        .unwrap()
}

#[test]
fn terrain_replication_survives_streaming_and_recooks_matching_surface_and_colliders() {
    let key = ChunkKey {
        epoch: 3,
        seed: 99,
        generator_version: GENERATOR_VERSION,
        coord: [-1, -3, 0],
    };
    let mut host = TerrainRuntime::new(key.seed);
    let mut client = TerrainRuntime::new(key.seed);
    let stale = [-10, -35, 1];
    let hole = [-1, -33, 15];
    let paint = [-11, -42, 2];
    client.set_voxel(stale, AIR_ID);
    for x in -16..0 {
        host.set_voxel([x, -48, 0], 22);
    }
    let mut server = ChunkPublisher::new(key, 10, edits(&host, key)).unwrap();
    let mut replica = ChunkReplica::new(key, edits(&client, key)).unwrap();
    assert_eq!(
        deliver(&mut client, &mut replica, server.snapshot()),
        Delivery::Applied(10)
    );
    assert_eq!(client.snapshot(), host.snapshot());
    assert_eq!(client.world().resident_len(), 0);

    // Stream the client in, then replicate an explicit air override while resident.
    client.tick(key.coord, 0, 0, 1, 1).unwrap();
    host.set_voxel(hole, AIR_ID);
    server.publish([(hole, Some(AIR_ID))]).unwrap();
    let delta = server.for_peer(replica.revision()).unwrap();
    assert_eq!(delta.base_revision(), Some(10));
    assert_eq!(
        deliver(&mut client, &mut replica, delta),
        Delivery::Applied(11)
    );
    assert_eq!(client.world().voxel(hole), AIR_ID);
    assert_eq!(client.world().dirty_len(), 1);
    client.tick([2, -3, 0], 0, 0, 2, 1).unwrap();
    assert!(client.world().chunk(key.coord).is_none());

    // Lose a restoration, then recover it with a full response while unloaded.
    host.set_voxel(hole, base_voxel(key.seed, hole));
    server.publish([(hole, None)]).unwrap();
    host.set_voxel(paint, u16::MAX);
    server.publish([(paint, Some(u16::MAX))]).unwrap();
    let later = server.for_peer(Some(12)).unwrap();
    assert_eq!(deliver(&mut client, &mut replica, later), Delivery::Waiting);
    let request = replica
        .poll_resync(std::time::Instant::now(), std::time::Duration::ZERO)
        .unwrap();
    assert_eq!(
        deliver(&mut client, &mut replica, server.resync(&request).unwrap()),
        Delivery::Applied(13)
    );
    assert_eq!(client.snapshot(), host.snapshot());
    assert!(!replica.needs_resync());
    host.tick(key.coord, 0, 0, 1, 1).unwrap();
    client.tick(key.coord, 0, 0, 2, 1).unwrap();
    let dense = client.world().chunk(key.coord).unwrap().as_slice();
    assert_eq!(dense.len(), CHUNK_VOLUME);
    assert_eq!(dense[VoxelChunk::index(5, 6, 2).unwrap()], u16::MAX);
    assert_eq!(dense, host.world().chunk(key.coord).unwrap().as_slice());
    let a = host.chunk(key.coord).unwrap();
    let b = client.chunk(key.coord).unwrap();
    assert_eq!(a.surface, b.surface);
    assert_eq!(a.colliders, b.colliders);
}
