# Remote snapshot playback

1. Expose `pub mod next_33_snapshot_interp;` in `cairn-collab/src/lib.rs`. Create one
   `SnapshotBuffer::new(config)` per client session. Set `SnapshotConfig::tick_hz`
   to the host simulation rate. Defaults are 60 Hz, 32 snapshots, 100 ms delay
   and 50 ms maximum extrapolation. Recreate the buffer and clock on reconnect
   or tick reset. Keep entity IDs stable across the retained history.
2. When `MultiplayerClient::poll()?` returns `true`, call
   `buffer.push(client.snapshot().unwrap().clone())` once. Handle `Err(id)` by
   reporting the invalid entity and retaining the previous history. A poll can
   skip ticks. Use complete reconstructed worlds in server tick order or insert
   late worlds directly. A correction replaces the same tick.
3. Each render frame call `buffer.sample(server_tick, elapsed)`, even without a
   packet. Pass a monotonically advancing server time estimate as a whole tick
   plus a duration since that tick. For a short fixed-rate session, anchor to
   the first snapshot tick and use the elapsed time from its local `Instant`.
   The runtime owns clock synchronization and drift correction. The buffer
   subtracts the delay once.
4. For `Some(sample)`, use `sample.entity(id)` or `sample.entities()` to update
   remote render transforms only. Skip locally predicted IDs and remove absent
   proxies. Leave physics, inputs, authoritative state and delta baselines alone.
   Empty history returns `None`. Warmup holds the oldest snapshot. Membership
   and flags step at the later tick. Beyond the last tick only position advances
   using replicated velocity in metres per second, then freezes at the cap.
   A zero cap disables prediction. No protocol, shader or dependency changes.

After registration, run the `next_33_snapshot_interp::tests` filter in the
central `cairn-collab` test pass.
