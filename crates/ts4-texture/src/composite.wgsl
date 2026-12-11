// TS4SimRipper PreviewControl.cs, SkinBlender.cs and PeltBlender.cs.
// texel centres and rectangle coordinates are in top-left image space.
struct Params {
    mode: u32,
    mask_kind: u32,
    shift: vec2<u32>,
    rect: vec4<f32>,
    factors: vec4<f32>, // opacity, skin shift, second pass opacity, hue overlay factor
    color: vec4<f32>,
}
@group(0) @binding(0) var previous: texture_2d<f32>;
@group(0) @binding(1) var layer: texture_2d<f32>;
@group(0) @binding(2) var coverage: texture_2d<f32>;
@group(0) @binding(3) var linear_filter: sampler;
@group(0) @binding(4) var output_image: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(5) var<uniform> p: Params;

fn value(rgb: vec3<f32>) -> f32 { return max(rgb.r, max(rgb.g, rgb.b)); }

fn with_value(rgb: vec3<f32>, v: f32) -> vec3<f32> {
    let old = value(rgb);
    let new_value = clamp(v, 0.0, 1.0);
    if old <= 0.0 { return vec3<f32>(new_value); }
    return rgb * (new_value / old);
}

fn premultiplied_texel(at: vec2<i32>, last: vec2<i32>) -> vec4<f32> {
    let rgba = textureLoad(layer, clamp(at, vec2<i32>(0), last), 0);
    return vec4<f32>(rgba.rgb * rgba.a, rgba.a);
}

// Interpolate colours by their coverage to keep transparent texels from
// darkening hair and clothing edges. Packed maps keep independent channels.
fn sample_layer(uv: vec2<f32>, drawn_size: vec2<f32>) -> vec4<f32> {
    let size = textureDimensions(layer, 0);
    if all(drawn_size == vec2<f32>(size)) || p.mode != 0u {
        return textureSampleLevel(layer, linear_filter, uv, 0.0);
    }
    let texel = uv * vec2<f32>(size) - vec2<f32>(0.5);
    let corner = vec2<i32>(floor(texel));
    let last = vec2<i32>(size) - vec2<i32>(1);
    let f = fract(texel);
    let a = mix(premultiplied_texel(corner, last),
                premultiplied_texel(corner + vec2<i32>(1,0), last), f.x);
    let b = mix(premultiplied_texel(corner + vec2<i32>(0,1), last),
                premultiplied_texel(corner + vec2<i32>(1,1), last), f.x);
    let rgba = mix(a, b, f.y);
    if rgba.a == 0.0 { return vec4<f32>(0.0); }
    return vec4<f32>(rgba.rgb / rgba.a, rgba.a);
}

fn skin_channel(base: f32, detail: f32, hue_color: f32) -> f32 {
    let first = min(1.2 * ts4_blend_channel(base, detail, 3u), 1.0);
    let lit = mix(first, ts4_overlay(first, detail), p.factors.z);
    let colored = mix(lit, ts4_blend_channel(lit, hue_color, 3u), p.factors.w);
    return floor(clamp((colored - 0.75) * 1.1 + 0.75, 0.0, 1.0) * 255.0) / 255.0;
}

fn compose(base: vec4<f32>, src: vec4<f32>, uv: vec2<f32>, inside: bool) -> vec4<f32> {
    switch p.mode {
        case 0u: { // regular colour and fixed-point HSV shifts
            var top = src;
            if any(p.shift != vec2<u32>(0u)) { top = ts4_color_shift(src, p.shift); }
            return ts4_composite(base, top, 0u, p.factors.x);
        }
        case 1u: { // shadow from red and blue, with nonzero alpha as presence
            if src.a == 0.0 { return base; }
            let light = clamp(trunc(((src.r + src.b) * 127.5 - 150.0) * 3.5), 0.0, 255.0);
            return ts4_composite(base, vec4<f32>(0.0, 0.0, 0.0, floor((255.0-light)*0.5)/255.0), 0u, 1.0);
        }
        case 2u, 3u, 4u: { // tangent normal, white specular and emission
            var top = src;
            if p.mode == 2u { top = vec4<f32>(src.a, src.g, 1.0, 1.0); }
            if p.mode == 3u { top = vec4<f32>(vec3<f32>(select(0.0, 1.0, src.a > 0.0)), src.a); }
            if p.mask_kind == 0u {
                if !inside { return base; }
                if p.mode == 2u {
                    // Unmasked bumps are drawn in packed AG format. Red in the
                    // converted destination stores the original bitmap alpha.
                    let packed = ts4_composite(vec4<f32>(0.0, base.g, 0.0, base.r), src, 0u, 1.0);
                    return vec4<f32>(packed.a, packed.g, 1.0, 1.0);
                }
                return ts4_composite(base, top, 0u, 1.0);
            }
            let mask_byte = round(textureSampleLevel(coverage, linear_filter, uv, 0.0).a * 255.0);
            // PreviewControl's mesh mask uses integer division by 255.
            let painted = select(mask_byte > 5.0, mask_byte == 255.0, p.mask_kind == 1u);
            return select(base, top, painted);
        }
        case 5u: { // regular skin blend. The detail canvas is the destination.
            var rgb = src.rgb;
            if abs(p.factors.y) > 0.001 { rgb = floor(255.0 * with_value(rgb, value(rgb) + p.factors.y))/255.0; }
            return vec4<f32>(skin_channel(rgb.r, base.r, p.color.r),
                             skin_channel(rgb.g, base.g, p.color.g),
                             skin_channel(rgb.b, base.b, p.color.b), src.a);
        }
        case 6u: { // DDSPanel.SetAlphaFromImage replaces alpha with average RGB.
            let alpha = floor(dot(src.rgb, vec3<f32>(85.0)) + 0.0001) / 255.0;
            return ts4_composite(base, vec4<f32>(p.color.rgb, alpha), 0u, 1.0);
        }
        case 7u: { // detail carries final fur coverage and shading
            let v = 0.9 * value(base.rgb);
            let shaded = v + (value(src.rgb) - 0.5) * 1.1 * (1.0 + v * 0.25);
            return vec4<f32>(floor(with_value(base.rgb, shaded)*255.0)/255.0, src.a);
        }
        case 8u: { // suppress skin in the human hair/accessory strip
            return select(src, vec4<f32>(0.0), uv.y < 0.25 || src.a == 0.0);
        }
        default: { return base; }
    }
}

@compute @workgroup_size(8,8)
fn draw(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(output_image);
    if any(id.xy >= size) { return; }
    let xy = vec2<i32>(id.xy);
    let uv = (vec2<f32>(id.xy) + vec2<f32>(0.5)) / vec2<f32>(size);
    let local = (uv - p.rect.xy) / p.rect.zw;
    let inside = all(local >= vec2<f32>(0.0)) && all(local < vec2<f32>(1.0));
    let sampled = sample_layer(local, p.rect.zw * vec2<f32>(size));
    let src = select(vec4<f32>(0.0), sampled, inside);
    let base = textureLoad(previous, xy, 0);
    textureStore(output_image, xy, compose(base, src, uv, inside));
}
