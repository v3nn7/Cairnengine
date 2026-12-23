# Interest routing for MultiplayerHost

1. Register `pub mod next_35_interest_grid;` in `cairn-collab/src/lib.rs` in the
   central integration. Keep the existing full-world mode for callers that
   expect every tick. Create one `InterestGrid::new(32.0)` per opted-in session.
   The argument is the cell edge in world units. No new dependencies.
2. Seed with `upsert_entity(net_id, &state)` from the validated host world.
   After a successful publication, apply removals first via `remove_entity`,
   then upsert only new or dirty entities, including position-only changes.
   Use stable network IDs and the host's default quantization ranges. Handle
   errors before dispatch. The grid supports 4096 live entities and 32 peers.
3. After a valid join call `set_client_interest(connection_id, center, enter, exit)`
   and update the center when the authoritative observer moves. For a 32-unit
   cell try 64 and 80 units. A view covering over 4096 enter cells is rejected
   without changing the old view. Use `subscribe` and `unsubscribe` for approved
   exceptions such as a player's own actor. Pins are additive and expire on
   deletion. Previously sent objects use the exit radius after unpinning.
   Interest is separate from authorization. Call `remove_client` on disconnect
   and start a fresh baseline on each new connection, including resumed players.
4. In the opted-in host path keep handshake, input, validation and channel flush.
   Replace the global `state.frame(peer.sent_tick)` send with one
   `grid.pump(world.tick, budget, |id, delta| ...)` across joined peers. Call
   after I/O polling and each advancing publication, including idle simulation
   steps while draining a backlog. In the callback, return false for a busy
   channel. Encode via `transport::encode(delta, SERVER_LIMIT)` and return true
   only when `channel.send(frame)` returns `Ok(())`, including a queued partial
   write. On terminal errors return false and remove that connection after
   the pump. Keep flushing in subsequent polls. Do not also send a global frame.
5. Keep `replication::reconstruct` unchanged. Each connection gets an initial
   baseline, possibly empty, then at most one delta per increasing target tick.
   A frame describes the recipient's partial replica at that tick. A backlog
   needs later ticks. Unchanged replicas may skip ticks. The next delta is based
   on the last accepted frame, including after stalls or missed publications.

`Budget` bounds routing steps, exact checks, changes, frames and bytes per pump.
Use at least 384 bytes and positive limits for progress. Reservations cover a
128-byte header with newline and 256 bytes per compact JSON change. Rejected
attempts also count. `Report` exposes reservations, blocked frames and remaining
work. Movement registration touches bounded cell ranges. Dirty entity writes
merge recipient bits without a peer scan. Deletion checks at most 32 peers.
Dense scans and fan-out resume in later pumps.

For optional local diagnostics, bind the live slice of `Candidate` values from
`grid.candidate` as two float4s each (32 bytes) at group 0 binding 0, and a
writable u32 per item at binding 1. Dispatch `CLASSIFY_WGSL` entry `classify` in
`ceil(count/64)` workgroups along X. CPU visibility drives delivery.

Run `next_35_interest_grid` tests in the central collab suite. The scheduler
tests also run standalone via `rustc --edition 2024 --test routing.rs`.
