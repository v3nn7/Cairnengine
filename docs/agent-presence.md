# Agent Presence
The Cairn MCP server has an independent inspection camera, in a separate process from the editor.

1. Open a saved scene in the editor. Choose **View > Agent Presence > Enable local pairing**.
2. Load **the same saved scene** with the local MCP server. Call `agent_presence_connect` with `port`, `token` from the editor panel and an optional `label`. Treat the token as a temporary secret; share only with the trusted local MCP caller.
3. Existing `agent_camera_set`, `agent_camera_move`, `agent_camera_focus_entity` and `agent_camera_render` continue operating on that MCP camera. The paired editor receives the pose and draws a cyan label, camera billboard and frustum in Scene view. Other successful MCP operations refresh presence as well.
4. Choose **Follow** on the agent in the panel. This previews a clone of its camera in the Scene viewport. Picking, viewport drops and transform gizmos are disabled in this preview. **Return to my camera** leaves the user's own camera untouched; entering Play or leaving Scene view also cancels follow.

Presence does not synchronize unsaved scene edits or replace the game camera. MCP can inspect its own loaded snapshot; the editor renders its current scene from the reported pose. The two processes must have the same canonical saved scene path. The packet identifies it by hash rather than transmitting the path.

Pairing is off by default. The editor binds an ephemeral IPv4 loopback-only port when enabled. The 128-bit token exists only in memory and comes from OS randomness (pairing fails if it is unavailable). Frames are versioned, bounded, authenticated by the session token, limited in number, and checked for finite positions, orientation, FOV and aspect. Multiple paired MCP sessions can have separate markers. The bridge does not accept keyboard input, commands, scene data, or asset access. It never writes a presence log, publishes telemetry or opens a non-loopback listener.

Use `agent_presence_disconnect` to remove that agent's marker. **Stop sharing / revoke pairing** closes the listener and removes all markers. Changing saved scene closes pairing as well. If a process disappears without disconnecting, its marker expires after two minutes without an update. Reconnect if the editor is suspended or no longer acknowledges packets.

## Verified developer smoke
Build both sibling debug executables. The following explicit hidden screenshot modes run a short-lived real MCP process from the same directory, send a local pairing and camera update, wait for its acknowledgement, and render the neutral Stone Arch sample without taking the running editor's camera. The pairing secret is sent privately via the proof child's stdin and is not included in the screenshots.

```powershell
cargo build --offline --locked -p cairn-editor -p cairn-mcp
.\target\debug\cairn-editor.exe --project examples/stone-arch --workspace agent-presence-proof --screenshot target/presence-marker-proof.png
.\target\debug\cairn-editor.exe --project examples/stone-arch --workspace agent-presence-follow-proof --screenshot target/presence-follow-proof.png
```

These hidden debug proofs were run successfully on 2026-12-24: the first actual screenshot shows the cyan MCP icon, frustum and label; the second shows the changed camera perspective and read-only Follow bar. The editor harness and protocol tests also passed. This does not synchronize unsaved scene contents between the processes.
