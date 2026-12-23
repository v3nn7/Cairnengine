# Screen-space reflections

## Runtime contract

1. Register `pub mod next_07_screen_reflect;` in cairn-render. Keep the original pipelines for all debug modes and for fallback. Only use SSR in `ShadingMode::Shaded`.
2. When `ScreenReflectPass::supported(device)` is true, create one `ScreenReflectPass::new(device)` per viewport. Build two extra opaque-pass pipelines using the original layouts, entry points and depth state. Use the original sky source with `color_targets(true)`. Use `opaque_variant(&forward_source::source(probes))?` with `color_targets(false)` for meshes. The latter also accepts the raw `shader.wgsl` template. If composition fails, log the error and use the original pipelines.
3. After `PostFx::prepare`, call `ssr.prepare(device, &self.camera_buffer, depth_view, scene_view, &ssr_settings)` with `crate::ssr::SsrSettings`. On `None`, draw normally straight to `scene_view`. On `Some(frame)`, draw sky and meshes with the variants into `&frame.color_attachments(clear_color)`. Keep the original depth attachment, clear to 1, compare Less for geometry and store. End this pass, then call `frame.encode(encoder)`. Water, post-FX, grid and UI follow as before. No extra queue submission.
4. Use the current CameraUniform, full-size single-sample 2D views, standard Cairn perspective or orthographic projection, sampleable Depth32Float and linear Rgba16Float output. The four cached attachments cost 32 bytes/pixel. Drop the pass to release them when switching SSR off for a long period.

## Fallback

The four outputs are opaque HDR **including** existing specular, signed world normal with roughness, original environment/box radiance, and RGB specular response including Fresnel, AO and atmospheric transmission. The resolve adds `confidence * response * (hit_radiance - fallback_radiance)` to opaque RGB. Alpha stays unchanged. Sky, misses, backfaces, invalid geometry and rays outside the viewport retain the original lighting. Redistribute only the environment term if the forward model changes.

Only front-to-back crossings can pass the final test `0 <= ray_view_depth - surface_view_depth < thickness` in scene units. Edge confidence uses hit UV on all four sides. The single-frame pass uses stable pixel jitter, up to 128 steps and 10 bisections. There is no temporal history. The HDR hit color uses a deterministic, depth- and normal-aware 12-tap cone filter; unresolved rough lobes and uncertain silhouettes fade to the environment instead of producing sharp ghost images. Fine silhouettes and near contacts may be missed. Off-screen and hidden geometry depend on the existing fallback.

## Checks

After registration, filter the normal library test harness by `next_07_screen_reflect`. Include `--include-ignored --test-threads=1` for the two headless GPU tests. Set `CAIRN_SSR_PREVIEW` to a writable PNG filename to save the floor comparison. Left shows zero SSR response, right shows High quality with 0.52 response. Both use the same prelit test geometry and Cairn filmic resolve.
