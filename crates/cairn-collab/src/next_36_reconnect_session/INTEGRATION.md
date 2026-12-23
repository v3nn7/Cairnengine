# Local multiplayer reconnect

Add `pub mod next_36_reconnect_session;` to `cairn-collab/src/lib.rs` at central integration. No new crate dependency. Keep v1 `Join` and `Welcome` unchanged. Negotiate resumable joins separately. The existing plain TCP channel does not authenticate peers or protect tickets. Enable this only on a trusted private local channel with a verified host. Never send tickets to a discovered replacement endpoint, write them to logs or replicate them.

## Host

1. Own one `ReconnectSessions<S>` per `MultiplayerHost` and room. Pick a finite grace period and communicate it to clients. Use the host's monotonic `Instant` each poll and run `expire(now)` even when idle. Live and reserved slots together count against `DEFAULT_MAX_PEERS`.
2. Keep `peers` keyed by fresh nonzero `last_id` socket IDs. Check version, room, authorization, frame limits and handshake timeout before admitting peers. On a fresh resumable join call `join(socket, server_state, now)`. Send its private `SessionGrant` to this client only. Encode each ticket as exactly `[u8; 32]` using `for_wire` and `from_wire`.
3. Before dropping a lost peer, save its last committed game state via `state_mut(socket)`, then call `disconnect(socket, now)`. For intentional leave, kick or live protocol violation call `revoke(stable_id)`. Drop unconfirmed offers on failure. Never revoke a player based on an incoming claim.
4. On a resume request call `prepare_resume(socket, ticket, now)`. Keep its `PendingResume` on this peer, send only `grant()`, then pass the echoed replacement ticket to `confirm_resume` on the same socket. Reject failures uniformly. Only success permits a final welcome and player input.
5. Expose `client_id(socket)` through `players()`. Restore `live_state(stable_id)` when the simulation admits the player. Reset input and sequence on both ends, clear the replica and set `sent_tick = None` for a full baseline via existing replication.

## Client

Keep the grant outside the socket. After transport loss start `Reconnect::new(grant, grace, lost_at)`. On `poll(now)` returning `Some`, send that ticket on one new verified connection. Echo `acknowledge`'s result and save the grant returned by `finish` after the final welcome. Use `disconnected` for transport loss and `rejected` for explicit refusal. Stop on any recovery error. Wait for the baseline before sending input. Host restart or expired grace requires a fresh join.
