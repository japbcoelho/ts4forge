// Straight RGBA source-over. Mode numbers follow ops::Blend.
fn ts4_overlay(dst: f32, src: f32) -> f32 {
    if dst * 255.0 > 128.0 {
        return 1.0 - (511.0 - 510.0 * src) * (1.0 - dst) / 256.0;
    }
    return 510.0 * src * dst / 256.0;
}

fn ts4_blend_channel(dst: f32, src: f32, mode: u32) -> f32 {
    switch mode {
        case 1u: { return dst * src; }
        case 2u: { return ts4_overlay(dst, src); }
        case 3u: { return (1.0 - 2.0 * src) * dst * dst + 2.0 * src * dst; }
        case 4u: { return ts4_overlay(src, dst); }
        case 5u: { return 1.0 - (1.0 - src) * (1.0 - dst); }
        default: { return src; }
    }
}

fn ts4_composite(dst: vec4<f32>, src: vec4<f32>, mode: u32, opacity: f32) -> vec4<f32> {
    let sa = src.a * clamp(opacity, 0.0, 1.0);
    if sa == 0.0 { return dst; }
    let a = sa + dst.a * (1.0 - sa);
    let blended = vec3<f32>(ts4_blend_channel(dst.r, src.r, mode),
        ts4_blend_channel(dst.g, src.g, mode), ts4_blend_channel(dst.b, src.b, mode));
    let rgb = (sa * mix(src.rgb, blended, dst.a) + dst.a * (1.0 - sa) * dst.rgb) / a;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), a);
}
