# Cairn local multiplayer runtime

## Playable local client

The standalone runtime has a gameplay display client in addition to the headless observer and editor collaboration. Start three terminals using the same installed Cairn version:

```text
cairn multiplayer host --port 43170 --session local
cairn multiplayer join --port 43170 --session local
cairn multiplayer join --port 43170 --session local
```

Connects to 127.0.0.1 only; no port forwarding, discovery or Internet authentication.
The new clients run a small flat network playground (or pass the same `--project <directory>` or `--scene <file>` to each).
Arrow keys move a server-owned teal proxy, while WASD and right-mouse look control the independent fly camera. Other players are amber and remote generic NPC proxies grey. The window title shows the room, own stable network ID, visible player count and server tick. Escape disconnects. The client clears movement on focus loss and closes the socket on exit. On server loss it clears proxies and reports disconnection; restart join to reconnect.

The server applies validated input requests on fixed ticks and assigns separate initial spawn positions. The client uses its own disposable ID-to-scene-entity mapping and interpolates existing snapshots; it never sends transforms or saves replicated proxies to the authored scene. The domain is intentionally kinematic movement demonstration, not shared physics, project asset streaming, matchmaking, Internet security or a complete gameplay session. Existing room labels are not credentials. The extended inventory/terrain observer remains separate.

The equivalent commands directly in the runtime are `cairn-app --serve ...` and `cairn-app --join ...`. To test the real clients without GPU windows, the same join path accepts bounded probes:
```text
cairn multiplayer host --port 43170 --session local --ticks 900
cairn multiplayer join --port 43170 --session local --ticks 120 --move east
cairn multiplayer join --port 43170 --session local --ticks 120 --move north
```
A probe prints its actual ID, final server tick/visible actor count and authoritative position. Both clients should be started concurrently. No installation or global networking changes are necessary.


Start a dedicated headless server (no camera, renderer or display):

```
cargo run --locked -p cairn-app -- --serve --port 43170 --session forest --seed 42
```

Optional: `--scene path/to/level.cairn` loads an existing scene (also accepts legacy saves). Every entity tagged `npc` is initialized from its world transform and participates in the distance-budgeted behavior tree. The default behavior approaches nearby players; it is not a navigation or line-of-sight system. `--ticks 120` bounds the server's lifetime. Without it, use Ctrl+C in its terminal.

In another terminal, connect a typed observer:

```
cargo run --locked -p cairn-app -- --serve --observe --port 43170 --session forest
```

It waits for its own authoritative actor, a private inventory baseline and the actual procedural chunk, then reports the tick, visible actor count, private container count, seed and chunk revision before leaving. It does not edit the world. A client can explicitly opt in to v2 with `MultiplayerClient::connect_extended_local`. Existing v1 clients retain their original protocol. The dedicated endpoint binds only to loopback; a session label is not remote authentication.

* **Snapshots:** client presentation uses `render_sample()`; authoritative simulation continues to use the original tick state. For the host's default 60 Hz the interpolation defaults match. When changing the server tick rate, set playback config before the first baseline.
* **Visibility:** the dedicated host publishes only the hysteresis-filtered set near each actor (64 units to enter, 80 to leave); each connected actor also sees itself.
* **Terrain:** the client subscribes to its current chunk, installs the generated baseline and applies per-revision overrides and reversions. Lost baselines request resynchronization. Voxel edits must be within four world units in the actor's current chunk. Only loaded clients in that chunk receive the results; this is not whole-world replication.
* **Inventory:** each extended peer gets a private starter pocket and bag. Transfers run through the real item registry, check permissions and use replayable ordered receipts. Other players do not receive their container contents.
* **Lifetime:** inventory and terrain edits on this standalone server live in memory. Scene-file version/checksum support does not imply persistence for an entire multiplayer session.

## Reconnecting safely

An editor or game owning both sides can use `multiplayer::embedded::EmbeddedRoom`: `join`, `advance`, `park`, `resume`, and `leave`. After a network drop the same room restores the player ID and last committed entity transform/velocity, resets the input sequence and sends a new baseline. Grants travel in typed in-process handles, never through the unprotected TCP channel. Reconnect attempts expire after the caller's grace period.

```
cargo run --locked -p cairn-app -- --serve --resume-check
```

This command opens real OS loopback sockets, drops one, restores the player through a new socket and exits. A separate process connecting to the ordinary TCP server gets a **fresh identity**, not an authenticated remote reconnect. The embedded adapter does not restore separate inventory or arbitrary game-owned components by itself.

