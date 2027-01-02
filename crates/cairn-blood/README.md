# cairn-blood

Optional compute kernels for the engine's heaviest CPU loops, written in
[Blood](https://blood-lang.org). The engine builds, tests and runs without them.

| Kernel | Source | Used by | Result |
| :--- | :--- | :--- | :--- |
| Voxel terrain heights | `blood/terrain.blood` | `cairn-procedural`, when a chunk is generated | bit-identical to Rust |
| RGBA8 mipmaps, linear and sRGB | `blood/mips.blood` | `cairn-render`, when glTF textures are uploaded | bit-identical to Rust |
| Normal maps from height maps | `blood/normals.blood` | `cairn-render`, `normal_map_gen` | bit-identical to Rust |
| SPH fluid density and forces | `blood/fluid.blood` | `cairn-dynamics`, `SphSimulation::step` | equal to rounding error |

## Build

Install Blood 0.0.28 and Clang, close running engine programs, then run one of:

```powershell
scripts\build-blood.ps1
```

```bash
scripts/build-blood.sh
```

This puts `cairn_blood.dll` (`libcairn_blood.so`, `libcairn_blood.dylib`) in
`target/debug` and `target/release`. No Cargo feature or rebuild is needed: the
engine looks for the library beside its own executable on first use. Delete the
library, or set `CAIRN_BLOOD=off`, to go back to Rust.

A project export copies the library when it is beside the runtime. The Windows
release package and installer do not include it.

## When Rust runs instead

Each caller keeps its Rust implementation and uses it when:

- the library is missing, or its ABI version differs;
- the CPU lacks AVX2 and the rest of x86-64-v3, which Blood targets by default;
- the kernel refuses the input, such as an odd-sided image or a NaN particle;
- the kernel traps. Blood then returns 0 instead of unwinding.

Fluid sums run in a different order than in Rust, so peers that must stay in
lockstep should all have the library or all lack it.

## Change a kernel

Exports take slices and scalars, return 1 on success, and allocate nothing, so any
engine thread can call them. If a signature or the meaning of a parameter changes,
raise the version in both `blood/abi.blood` and `src/lib.rs`.

The parity tests live beside the Rust versions. They skip themselves without the
library, so build it first and set `CAIRN_BLOOD=require`:

```powershell
$env:CAIRN_BLOOD = 'require'
cargo test --release -p cairn-procedural -p cairn-render -p cairn-dynamics --lib blood_
cargo test --release -p cairn-procedural -p cairn-render -p cairn-dynamics --lib time_ -- --ignored --nocapture --test-threads 1
```
