# C# and Rust behaviours
New projects default to C# source authoring. Projects saved before the language field existed still default to Rust. The Hub creation form and the Code workspace let you choose the language for new sources; switching does not convert, delete or rebind existing scripts. Both run in the same scene. Trust remains an explicit per-session opt-in separate from authoring.

In Code, choose **New C# Script**, use **Build C#**, then drag its source onto a scene entity. The generated independent .NET project compiles through the local SDK in temporary storage; a failed build retains the previous DLL. The console reports the actual compiler output. Prefer the File > Build Profiles desktop export for playable artifacts.

The CLI also supports `cairn script language <project> [csharp|rust]`, `cairn script new <project> <Name>` and `cairn script build <project> scripts/Name.cs`. Rust retains its existing SDK builder in Code.

## Requirements

A Windows x64 development machine with .NET 8 runtime and SDK. The engine starts the official installed hostfxr; no Unity/Unreal code, external packages, NativeAOT build or embedded interpreter is used. Linux hostfxr loading is implemented but not yet certified. This first host loads trusted scripts with process privileges. Never run unknown project binaries.

From the engine checkout:

```powershell
dotnet build managed/Cairn.Managed.Host -c Release --configfile managed/NuGet.Config
```

The editor discovers this engine-owned assembly and its adjacent runtimeconfig. An installed SDK can set `CAIRN_MANAGED_HOST` to an absolute path to the engine's `Cairn.Managed.Host.dll` with its runtimeconfig and deps files. Do not copy a host from a random project.

## Use a C# behaviour

For manual authoring outside Cairn, create a .NET class library named **SpinCube.cs** targeting `net8.0`, reference the managed host assembly, and output it to the open game's `scripts/out/SpinCube.cs.dll`.

```xml
<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net8.0</TargetFramework>
    <AssemblyName>SpinCube.cs</AssemblyName>
  </PropertyGroup>
  <ItemGroup>
    <Reference Include="Cairn.Managed.Host"><HintPath>PATH/TO/Cairn.Managed.Host.dll</HintPath></Reference>
  </ItemGroup>
</Project>
```

```csharp
using Cairn.Managed;
public sealed class SpinCube : Behaviour
{
    public override void Start(in Frame frame) { }
    public override TransformDelta Update(in Frame frame)
    {
        var result = TransformDelta.Identity;
        result.RotationOffsetDegrees.Y = 40 * frame.DeltaTime;
        if ((frame.Input & Input.Right) != 0)
            result.PositionOffset.X = frame.DeltaTime;
        return result;
    }
    public override void Destroy() { }
}
```

Build with `dotnet build SpinCube.csproj -c Release -o PATH/TO/GAME/scripts/out`. In the Windows editor add/enable the existing Script component on an entity; set its name to **cs:SpinCube**. In the Code workspace explicitly trust the project scripts for this session, then Play. Native Rust names remain unprefixed.

The C# ABI v1 receives own entity ID, frame time, elapsed time, world/local transform fields matching the existing entity representation, and W/A/S/D/Space input bits. The returned transform delta is checked for non-finite results before application. Every script instance has its own managed fields. Rebuilding during Play (explicit successful editor build or enabled hot-reload polling) stages the exact DLL bytes in fresh collectible assembly contexts, runs Start and the first Update for all attached entities, then commits the whole generation or retains the previous generation on detected error. The .NET runtime itself stays resident; collectible context release is requested, not guaranteed if scripts retain references or spawn background work. Private managed fields reset after successful reload; transforms remain. The same host is used by the local standalone Player. Run a trusted source project with `cairn run <project> --trust-project-scripts`; `--simulate 60` provides a headless report including managed generations and entity positions. A desktop build automatically includes enabled C# component DLL dependencies and the engine's managed bridge, and its own launcher explicitly enables these scripts. Opening another loose project never silently executes C# code. The target machine requires the .NET 8 runtime. User-managed dependencies, custom inspectors/events/physics API and dedicated-server C# gameplay are not yet implemented. There is no promise that an arbitrary script can be safely canceled or roll back filesystem/network effects.
