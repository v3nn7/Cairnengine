# Script debugger · task 58

This directory contains an opt-in module for `cairn-script-core`. It is currently outside the crate's module tree. The workspace has no `cairn-script` crate. `cairn-scripting` handles manifests and compilation. The runtime contracts used here live in `cairn-script-core/src`.

## Connecting the module later

1. Expose `pub mod next_58_script_debugger;` from `cairn-script-core/src/lib.rs` in a separate integration change. The module uses the standard library and the existing sibling modules. Leave `isolated.rs` out of the module tree.
2. Keep one `Debugger` per script. For the dispatch table its name must equal the registered module ID. When the graph or DLL changes, drop the old session and rebuild mappings and breakpoints against the new version.
3. Create one session per invocation and retain it across pauses. Resume only when the host has a command. Route `Progress::Paused(reason, snapshot)` to the debugger view, display `Failure` on error and apply the output of `Progress::Complete` once. Further calls return `Progress::Ended`. Starting the same script separately while paused would duplicate work.
4. Keep the session's borrowed data alive. A visual session borrows its graph, a dispatch session exclusively borrows the table, and an editor callback may borrow the loaded instance. Drop the session before editing, unloading or replacing that data. Cancellation discards pending graph output. Native calls already made can have side effects.

### Visual scripts

The following helper runs up to the first breakpoint and returns the live session with its first event.

```rust
use cairn_script_core::{
    next_58_script_debugger::{Command, Debugger, Failure, Progress, Session, Site},
    visual_script::{VisualScript, VisualScriptOutput},
};

fn begin<'a>(
    debugger: &'a mut Debugger,
    graph: &'a VisualScript,
) -> Result<(Session<'a, VisualScriptOutput>, Progress<VisualScriptOutput>), Failure> {
    debugger.set_breakpoint(Site::Entry, true);
    let mut session = debugger.visual(graph)?;
    let event = session.resume(Command::Continue)?;
    Ok((session, event))
}
```

`VisualScript::execute` keeps its interpreter frames private. The debugger implements a resumable evaluator for the six current `ScriptNode` variants. It uses `validate`, `ScriptNode::ports`, `entry` and `get_node` from the working tree. The validator examines disconnected drafts as well. The debugger filters diagnostics to the entry's reachable sockets, including both arms of each branch. A validation failure shows a dependency path to the faulty socket. An execution failure shows the active stack.

Pure values are cached once per invocation. A dependency pushes a frame. A flow edge replaces its completed frame. Only the selected branch executes. The private engine budget of 4,096 newly executed nodes is mirrored locally and checked against `execute` in the tests. Review the evaluator and parity tests if node semantics, validation or the budget change.

### Native updates

- For `script_host::ScriptDispatchTable`, call `debugger.dispatch(&mut table, ctx)` with a `ScriptHostContext`. The session checks `has_started`, dispatches start only when needed and runs `dispatch_update` once. A successful invocation returns `ScriptHostDelta`. Host failures preserve the original `ScriptHostError`, including callback status.
- Play Mode in `cairn-editor/src/main.rs` uses `LoadedScriptInstance::call_update` from `script_runtime.rs`. Wrap this call as `debugger.tick(ctx, |ctx| script.call_update(ctx))` with a `scripting::ScriptTickContext`. Apply `ScriptTransformDelta` only on completion. This path covers the update boundary. The editor's start and destroy calls remain with the loader.
- Both adapters check the context ABI before the call and reject non-finite transform components before returning a delta. The native stack contains the host boundary. Neither ABI supplies internal Rust frames, local variables or instruction positions. A panic reported through `ScriptHostStatus::PanicTrapped` can be displayed. The debugger cannot catch a process abort or interrupt a running DLL.

## Commands and inspection

| Command | Behavior after a pause |
| --- | --- |
| `Continue` | Run to the next breakpoint, failure or completion. |
| `StepInto` | Stop at the next entry or return to a waiting input. |
| `StepOver` | Finish the current operation and stop at the next peer or caller. |
| `StepOut` | Stop when control returns to a shallower frame. At the root, run to completion or a breakpoint. |

On a fresh session, a step stops before the first operation. Breakpoints take priority over stepping filters. They fire on entry, so returning to an input cannot immediately retrigger the parent. Use `set_breakpoint(site, enabled)` on the debugger or a paused session. Sites are `Entry`, `Node(id)`, `OnStart` and `OnUpdate`.

`map_source(site, file, line, column)` accepts one-based `NonZeroU32` positions provided by the host. `set_line_breakpoint(file, line, enabled)` resolves all currently mapped sites with that exact file and line. It returns the number of matches. Without a source map, locations use the graph node and port or the native hook.

A snapshot keeps the 32 innermost frames plus an omitted count, up to 12 typed locals for the active frame, and at most 96 UTF-8 bytes per displayed string. Control characters are escaped. `Pending` leaves an unevaluated dependency untouched. Log messages are redacted unless `preview_log_text` is enabled explicitly. The inspector accepts no expressions, raw pointers, getters or plugin formatters. Render its strings as plain text. These limits apply to previews. Full graph validation and normal script output retain their engine semantics.

## Isolated verification

From this directory on Windows, use an existing compatible Rust dependency cache. The profile used for this check contains one cached rlib each for `glam`, `serde` and `serde_json` plus their dependencies.

```powershell
.\test.ps1 -Dependencies '..\..\..\..\target\cairn-base-profile\debug\build'
rustfmt --check --edition 2024 --config skip_children=true mod.rs native.rs visual.rs tests.rs isolated.rs
```

The runner also accepts a flat dependency directory with unambiguous versions. `rustc --test` reads the three sibling source modules directly, treats warnings as errors and runs only the debugger's tests. The executable, symbols and temporary directory stay under this directory and are removed after a successful run. No Cargo invocation, workspace build, DLL load or editor launch is involved.

All 13 tests passed with rustc 1.100.1. They cover 32 distinct nested graph outputs, both sides of the execution budget, hidden and truncated text, stepping, socket errors, source mapping, ABI failures, generation changes and single delivery of native updates. The [trace image](CairnEngine-58-ScriptDebugger.png) renders the seven stops from `step_through_height` and a separate missing-node test. `height.graph:18:7` is a test-provided mapping. The editor remains unchanged.
