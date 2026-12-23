# Terrain edit replication

1. Register `pub mod next_34_chunk_replication;` in `cairn-collab/src/lib.rs` during central integration. Use a negotiated message type or separate channel. Current multiplayer v1 has no chunk frames. Keep `cairn-procedural` calls in the runtime crate.
2. Pin `ChunkKey { epoch, seed, generator_version: GENERATOR_VERSION, coord }` to a subscribed world with the same palette. Group `TerrainRuntime::snapshot().edits` once by `split_cell(edit.position).0`. Pass each group's absolute `(position, value)` pairs to `ChunkPublisher::new(key, revision, edits)` on the authority and `ChunkReplica::new(key, local_edits)` on the client. A fresh client passes `[]`. Keep revisions and replicas through mesh unloads. Change epoch and discard prior subscriptions when resetting counters.
3. After each successful authoritative edit batch or journal commit, group final values by chunk and call `publish` once per changed chunk. Map each write to `(pos, (value != base_voxel(seed, pos)).then_some(value))`. A restore removes the override. `Some(0)` explicitly sets air. The per-chunk counter advances once per net change, independently of journal and mesh versions.
4. Send `publisher.for_peer(installed)` when it returns `Some`. Start with `None` on join. Track confirmed revisions per peer and key. Retry unconfirmed deliveries on lossy links. Bound JSON **before** deserialization to `UPDATE_LIMIT` (64 KiB) for server-to-client `ChunkUpdate` and `REQUEST_LIMIT` (512 B) for client-to-server `ResyncRequest`, excluding outer framing. Check subscriptions and rate-limit replies. The checksum detects accidental corruption.
5. Route by `packet.key()`. Before the next client terrain tick, apply validated writes through the normal runtime edit path. Keep the replica as sole writer of authoritative terrain on the client.

```rust
let seed = terrain.world().seed();
let delivery = replica.receive(packet, |pos, value| {
    terrain.set_voxel(pos, value.unwrap_or_else(|| base_voxel(seed, pos)));
})?;
```

6. Acknowledge the installed `replica.revision()` after delivery, including duplicates. Up to four future deltas can wait for a missing predecessor. Poll `replica.poll_resync(now, retry_interval)` after incoming packets and on idle ticks, including after validation errors. Send each returned request. The authority replies with `publisher.resync(&request)?`. For a known dropped or undecodable final frame call `replica.request_resync()`. Reject foreign keys and protocol versions.

Run the module tests in the central collab test pass. `runtime_test.rs` is a separate `rustc --test` entry point linking cached serde, serde_json and cairn_procedural libraries. Its replication test also compares recooked surfaces and colliders.
