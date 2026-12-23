# Headless host integration

Expose `pub mod next_37_headless_runtime;` in `crates/cairn-collab/src/lib.rs` during
central integration. No manifest changes are needed. The application owns the
clock and calls the following code on its simulation thread.

```rust
use cairn_collab::multiplayer::MultiplayerHost;
use cairn_collab::next_37_headless_runtime::{HeadlessRuntime, Tick, TickBudget};
use std::{io, net::Ipv4Addr, time::Duration};

fn start() -> io::Result<HeadlessRuntime> {
    let host = MultiplayerHost::bind((Ipv4Addr::LOCALHOST, 0).into(), "local")?;
    HeadlessRuntime::new(host, TickBudget::default())
}

fn update(runtime: &mut HeadlessRuntime, elapsed: Duration) -> io::Result<()> {
    let report = runtime.advance(elapsed, |step: Tick<'_>| {
        for (&id, input) in step.players {
            let player = step.entities.get_mut(&id).expect("active player");
            let velocity = input.direction * 2.0;
            player.position = (player.position_vec3() + velocity * step.dt_seconds).to_array();
            player.velocity = velocity.to_array();
        }
        Ok(())
    })?;
    if report.dropped_steps > 0 {
        eprintln!("host dropped {} steps", report.dropped_steps);
    }
    Ok(())
}
```

- Pass the elapsed monotonic duration since the previous call. One call polls
  TCP once, samples the latest input and runs up to eight steps at 60 Hz by
  default. Excess whole steps are dropped. The fractional remainder carries over.
  The next poll sends the last published world. Use `Duration::ZERO` for I/O only.
- Wrap the host before spawning players. Reserve client IDs for player entities.
  At the first step of a batch the runtime removes departed players and creates
  default entities for arrivals. Keep other entity IDs disjoint. Existing players
  keep their slots. Extra peers receive snapshots and enter in ascending ID order
  as slots open. With the current v1 protocol reconnecting creates a fresh
  identity. A session adapter should expose stable player IDs through
  `MultiplayerHost::players()` if it supports resumption.
- Replace the sample movement with the game's fixed update. On error the world,
  roster and clock remain at the previous successful call. Commit external effects
  only after success. Transport I/O cannot be rolled back.
- Inspect `runtime.host().local_addr()?` and `runtime.host().snapshot()`. Drop
  the runtime to close the session. Use only trusted local peers. The session
  name provides no authentication.
