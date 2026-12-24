# Desktop build profiles and Cairn CLI

**Editor:** Open a saved Cairn project. In **File → Build Profiles** select a Windows/Linux Desktop or Dedicated Server profile (Dev/Release), then **Build selected profile**. Stop Play and save the scene first. The older data-only PAK and encrypted export commands stay separate. A failed build never replaces the previous export.

**CLI:** `cairn.exe` ships in the main Windows installer and portable ZIP. No Hub, admin permission or account is required. The installer *always* installs the executable. Select **Add Cairn CLI to my user PATH** if you want short commands in a new terminal; otherwise run it by full path. The portable ZIP does not register anything.

```text
cairn --help
cairn profiles "C:\Games\My World"
cairn select "C:\Games\My World" windows-dev
cairn build "C:\Games\My World" windows-release
cairn run "C:\Games\My World" --simulate 1
cairn assets check "C:\Games\My World\assets" --json
```

All commands preserve argument boundaries and propagate errors; assets and run invoke sibling binaries directly, not the Hub or a shell. Passing a name to **build** is a one-off override; **select** persists a change.

## Per-project definitions

Reading a legacy project uses defaults without changing it. The editor's **Save profile definitions to project** creates `build-profiles.json` beside `project.cairn`. The selection, definitions, extra asset roots and options may be committed. Use **Duplicate selected profile** to create a named variant in the editor and **Retain asset PAK alongside loose files** to change its packaging. To edit custom target, mode or additional roots, update the JSON and reload profiles. Example:

```json
{
  "version": 1,
  "selected": "nightly",
  "profiles": [
    {"name":"nightly","target":"windows","mode":"dev","keep_pak":true,"extra_assets":["assets/license.txt"]},
    {"name":"linux-distribution","target":"linux","mode":"release","keep_pak":false,"extra_assets":[]}
  ]
}
```

Builds package an existing x86-64 native Cairn player matching the platform and flavor. They do **not** fetch, install a toolchain, compile arbitrary project code, or silently substitute another platform. The distributed Windows installer contains the release player and the independent headless server. Use **windows-release** or **windows-server-release** on an installed copy unless you supply a dev SDK. In the engine workspace build a missing runtime with `cargo build --locked -p cairn-app --target <triple>` (add `--release` for Release). Cross-target builds require matching target libraries and a linker, or supply prebuilt target binaries. For custom SDK layouts use `CAIRN_RUNTIME_X86_64_PC_WINDOWS_MSVC_RELEASE` or `CAIRN_RUNTIME_X86_64_UNKNOWN_LINUX_GNU_DEBUG`, substituting the desired platform/flavor. Each must point to an absolute, trusted SDK directory with the corresponding executable and companions. The profile does not execute this compiler command.

Dedicated Server presets select the distinct `cairn-server` binary (compile with `cargo build --locked -p cairn-app --bin cairn-server --release --target <triple>`). They create `Server.cmd` / `server.sh`, load the project's saved entry scene and invoke the existing headless gameplay loop. No player window or renderer is initialized; the export omits the renderer/GUI DLLs. The default listener is local loopback only; `Server.cmd --port 0 --session test --ticks 120` is a bounded test on an ephemeral port. The corresponding client is `cairn multiplayer join --port PORT --session test`. Linux executable bits need restoring after copying from Windows. Existing profiles without a `kind` field still mean Desktop; `kind: dedicated_server` selects a server, and the missing built-in server presets are supplied in memory without an implicit save.

Outputs are **export/build-PROFILE-ID/**. `Game/` contains the materialized saved project and dependencies; `Play.cmd` or `play.sh` sets the working directory before starting the player. On Linux after copying a folder from Windows, restore executable bits with `chmod +x cairn-app play.sh`. With **keep_pak**, `package/` also retains the indexed archive and its dependency manifest; this intentionally duplicates data. `build-manifest.json` is written last and records the actual target, mode, entry scene, asset count, launcher and shipped file sizes. An incomplete directory has no completion manifest; previous exports remain intact. Platform input checks are not a substitute for actually launching on each target.
