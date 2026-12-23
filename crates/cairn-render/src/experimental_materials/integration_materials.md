# Wet rock production bridge (opt-in, no new bindings)

This integration uses the existing natural dielectric shader from this directory. Nothing changes for untagged scenes. Builtin mesh entities tagged `wet-rock` opt in; their metallic factor must be zero. Imported assets never opt in via a whole-entity tag because their material alpha mode and sidedness metadata are currently discarded by `gltf_import::MeshPart`. This avoids guessing from material names and altering unrelated parts. Transparent/leaf rendering is not implemented here.

Apply these anchors in the host files (the host's parallel work owns them):

1. `lib.rs`: add `mod natural_route;` and, if not already present, `pub mod experimental_materials;`.
2. `renderer.rs`: construct the scene shader with `format!("{}\n{}\n{}", include_str!("shader.wgsl"), crate::experimental_materials::WGSL, include_str!("natural_route.wgsl")).into()` in the `ShaderSource::Wgsl` call instead of the bare scene source. Ensure the same composition is used in any standalone Naga validation of that scene shader. Do not append natural.wgsl if it has already been appended by another composition path.
3. In `renderer.rs`, the `InstanceRaw { ... pbr: [` construction immediately after `let key = ...`: replace the fourth value `if entity.normal_map { 1.0 } else { 0.0 }` with `crate::natural_route::instance_flags(&entity.tag, entity.normal_map, key.is_some())`. The existing buffer layout and all other fields are unchanged. Existing imported `instance.pbr[0..2]` updates are unchanged.
4. In `shader.wgsl`, `fs_main`, change the albedo and roughness declarations from `let` to `var`; change `let use_normal_map = in.pbr.w > 0.5;` to `let use_normal_map = route_relief_enabled(in.pbr.w);`. After the existing `let v = normalize(camera.camera_pos.xyz - in.world_pos);` and BEFORE computing `ndotl`, `ndotv`, `hemi`, and IBL vectors, insert:

```wgsl
    let wet_route = route_wet_rock(in.pbr.w, metallic);
    if (wet_route) {
        let surface = route_wet_surface(albedo, roughness, geo_n, n, v);
        n = surface.n;
        roughness = surface.roughness;
        albedo = surface.reflected;
    }
```

5. In `fs_main` only, change the architectural `if (!is_ground) {` before the `// Subtle architectural edge bevel` comment to `if (!is_ground && !wet_route) {`. Natural surfaces should not inherit the cube edge brightening. Keep all existing direct and indirect equations: wet rock is dielectric, `surface.transmitted` is zero, so the existing sunlight and punctual `direct_ggx(n,v,l,base_color,metallic,roughness)` already represent `natural_direct` exactly for this route (once per light). The existing diffuse and IBL calculations should use the adjusted base_color, n and roughness, once. Never add a separate `natural_direct`, `natural_ambient`, clearcoat, or IBL term to the existing result.

## Unsupported glTF foliage

The importer currently emits `Alpha modes, double-sided and emissive materials are ignored`; `MeshPart` only stores `GltfPbrMetallicRoughness`. Consequently, foliage cannot be safely opted in without retaining *actual per-material* `alpha_mode`, `double_sided` and explicit semantic metadata (e.g. `extras.cairnNatural`) through each `MeshPart`, splitting draws by sidedness and keeping an opaque non-opted-in route identical. Only actual OPAQUE double-sided dielectric material may use `NaturalParams::leaf`; MASK additionally needs identical alpha-cutoff sampling in the shadow pass and fragment pass, BLEND requires sorting and is unsupported. Do not infer leaf sidedness from a tag or disable global backface culling. Existing assets keep their honest importer warning. When implementing foliage, normal-map tangents are already orientation-corrected by `vs_main`; use `natural_normal` with unmodified in.tangent and sampled texture RGB before `natural_surface` or keep the existing mapped normal and side-flip exactly once. No unrelated cull or transparency changes in this patch.
