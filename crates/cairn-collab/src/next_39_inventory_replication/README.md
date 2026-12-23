# Inventory replication integration

Expose `pub mod next_39_inventory_replication;` in `cairn-collab/src/lib.rs` during central integration. The runtime that owns gameplay supplies `Inventory`, its registry and the existing exact operation. The collab crate needs no gameplay dependency.

1. Keep multiplayer v1 unchanged. Negotiate a separate inventory-capable version with a session in the welcome, ordered client transfer and resync requests, and tagged server world, inventory and receipt frames. Use the existing bounded JSON channel (1 KiB client, 1 MiB server). Queue intents in order, separately from sampled movement.
2. Own one `InventoryHost::<Inventory>::new(epoch)` per host. Supply a fresh nonzero epoch on every restart or restore. After handshake or confirmed resume call `join(connection_id)` and send the returned `SessionId` only to that peer. Use the host's socket ID throughout, deriving permissions from the verified player. Call `disconnect` on loss and discard pending client commands. Replay history lives in memory for one join. Reconcile from a fresh baseline after reconnect.
3. Register validated inventories with `put`. Use `put` for external changes and `remove` before reusing a container ID. Refresh `set_access` from authoritative ownership, reach and locks before servicing requests. All grants include visibility. Revoke with `None`. The limits are 32 visible containers per connection and 30 KiB of JSON per inventory.
4. Process commands once at a successful simulation boundary. Pass the socket ID separately. Only `execution.committed()` permits additional gameplay effects. Send `execution.receipt` privately on both fresh decisions and retries. Treat `ProtocolError` as a connection error. Each decision consumes the next sequence. The last 32 receipts are replayable. Older IDs stay blocked.

```rust
let execution = inventories.execute(
    connection_id, command, &registry, Inventory::transfer_slot_to_exact,
)?;
```

5. Call `inventories.replicate(connection_id, enqueue)` per peer. Encode the borrowed update inside the callback. Return success only when the ordered channel accepts the frame. Retry on `WouldBlock`. Prioritize unsent receipts and bound the request queue. Each delta replaces changed containers together and removes revoked IDs.
6. On welcome create `InventoryReplica::<Inventory>::new(session)`. Decode `InventoryUpdate<Inventory>` and call `apply(update, validate)` with the runtime's inventory validator. Ignore `Stale`, request `resync(connection_id)` on `NeedBaseline`, and disconnect on malformed or wrong-session updates. Use `prepare_transfer(source, destination, slot, quantity)` and retry `pending()` unchanged until `acknowledge(receipt)` succeeds. Wait for the committed revision before issuing a dependent command.

`tests.rs` runs with the integrated module. `gameplay_check.rs` is a standalone `rustc --edition 2024 --test` root using cached `--extern` libraries for `serde`, `serde_json` and `cairn_collab` with their dependency paths. It checks real gameplay and frame encoding in memory. Leave it outside the runtime module tree.
