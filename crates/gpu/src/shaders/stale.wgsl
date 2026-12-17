// A copy as a driver makes it that leaves out the blocks of 4 by 4 texels it would write all zero
// (tests: see stale.rs). The triangle lies over the viewport, the source's size, its corner where
// the source's goes; the scissor keeps to the copy.

@group(0) @binding(0) var source: texture_2d<f32>;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) texel: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: Out;
    out.position = vec4<f32>(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
    out.texel = corner * vec2<f32>(textureDimensions(source));
    return out;
}

@fragment
fn fs(@location(0) texel: vec2<f32>) -> @location(0) vec4<f32> {
    let here = vec2<i32>(floor(texel));
    let block = here / 4 * 4;
    var painted = false;
    for (var i = 0; i < 16; i = i + 1) {
        painted = painted || any(textureLoad(source, block + vec2<i32>(i % 4, i / 4), 0) != vec4<f32>());
    }
    if (!painted) {
        discard;
    }
    return textureLoad(source, here, 0);
}
