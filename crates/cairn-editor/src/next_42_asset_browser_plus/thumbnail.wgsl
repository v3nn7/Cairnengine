// The card is always 16:9. Preserve aspect ratio and make transparent texels legible.
@group(0) @binding(0) var source_image: texture_2d<f32>;
@group(0) @binding(1) var card_image: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn compose(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(card_image);
    if (any(id.xy >= size)) {
        return;
    }
    let extent = textureDimensions(source_image);
    let origin = (size - min(extent, size)) / 2u;
    var color = vec4<f32>(0.0);
    if (all(id.xy >= origin) && all(id.xy < origin + extent)) {
        let p = id.xy - origin;
        let texel = textureLoad(source_image, vec2<i32>(p), 0);
        let odd = ((p.x / 6u + p.y / 6u) % 2u) == 1u;
        let bg = select(vec3<f32>(0.21, 0.25, 0.29), vec3<f32>(0.36, 0.40, 0.44), odd);
        color = vec4<f32>(mix(bg, texel.rgb, texel.a), 1.0);
    }
    textureStore(card_image, vec2<i32>(id.xy), color);
}
