# Cairn scripting quick start

Without code: see [Block scripts](BLOCKS.md).

Cairn uses **C# by default for new projects**. Projects created before the script-language manifest field existed keep Rust as their source preference. Both languages can coexist in one scene.

## C# (new project default)

1. Install the .NET 8 SDK on the development machine. A deployed game with C# scripts requires the .NET 8 runtime.
2. In Cairn Hub, create a project with **Scripts: C#** selected.
3. In the editor, click the **Code** tab, then **New C# Script**. The generated source demonstrates movement and can be edited directly.
4. Click **Build C#**. The engine compiles that file through the local .NET SDK; the console prints compiler errors. A failed build keeps the last successful DLL.
5. In **Project > scripts**, drag the `.cs` source onto an entity. Its Script component must be enabled and named `cs:Script1` (replace `Script1` with the class/file name).
6. Trust scripts from your own project only via the Code workspace checkbox, then press Play. Scripts run with full process privileges.
7. Rebuild during Play to reload the behaviour. A successful reload starts fresh private managed fields; current scene transforms remain. An invalid replacement retains the previous DLL.

For a playable export use **File > Build Profiles** and select a compatible desktop profile. Cairn packs the enabled managed DLLs and engine bridge; its generated launcher enables the project's scripts. Dedicated-server C# gameplay is not implemented.

## Rust

Choose **Scripts: Rust** when creating a project, or switch the new-source preference using **New scripts: C# (switch)** in Code.

Click **New Rust Script**, edit its SDK code, and choose **Build Rust DLL**. The local Rust toolchain is required. Attach the script to an entity using its name without the `cs:` prefix. Existing C# source and compiled files are preserved. In the Windows editor, both kinds of trusted behaviour can execute together.

The source preference never converts or rebinds existing scripts. Build always uses the extension of the open file.

## CLI (no Hub window)

```powershell
cairn script language C:\Games\Example
cairn script language C:\Games\Example csharp
cairn script new C:\Games\Example SpinCube
cairn script build C:\Games\Example scripts/SpinCube.cs
cairn script language C:\Games\Example rust
cairn script new C:\Games\Example NativeSpin
```

The `script new` command refuses to overwrite an existing source. `script build` currently compiles C# only; use the editor for Rust builds. A standalone dry play can verify a trusted source project without opening the game window: `cairn run C:\Games\Example --trust-project-scripts --simulate 60`.

**Verified on Windows:** real Hub project creation, real CLI source generation and C# compilation, failure preserving the existing DLL, C#/Rust switching, managed Play and hot reload, and a packaged Windows desktop run. Linux host loading code exists but native end-to-end testing remains outstanding. For the ABI and engine-host requirements, see [MANAGED-SCRIPTING.md](MANAGED-SCRIPTING.md).
