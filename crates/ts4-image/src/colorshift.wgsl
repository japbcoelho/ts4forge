// PreviewControl stores signed 2.14 fixed-point fields, little endian.
// shift.x is the low u32 (value, saturation), shift.y the high u32 (hue, opacity).
fn ts4_shift_field(word: u32) -> f32 {
    return f32(bitcast<i32>(word << 16u) >> 16u) / 16384.0;
}

fn ts4_color_shift(src: vec4<f32>, shift: vec2<u32>) -> vec4<f32> {
    let hi = max(max(src.r, src.g), src.b);
    let diff = hi - min(min(src.r, src.g), src.b);
    var hue = 0.0;
    if diff > 0.0 {
        if hi == src.r { hue = (src.g - src.b) / diff; }
        else if hi == src.g { hue = 2.0 + (src.b - src.r) / diff; }
        else { hue = 4.0 + (src.r - src.g) / diff; }
    }
    let sector = fract(hue / 6.0 + ts4_shift_field(shift.y)) * 6.0;
    var sat = 0.0;
    if hi > 0.0 { sat = diff / hi; }
    let s = clamp(sat + ts4_shift_field(shift.x >> 16u), 0.0, 1.0);
    let v = clamp(hi + ts4_shift_field(shift.x), 0.0, 1.0);
    let f = fract(sector);
    let low = v * (1.0 - s);
    let down = v * (1.0 - s * f);
    let up = v * (1.0 - s * (1.0 - f));
    var rgb: vec3<f32>;
    switch u32(sector) {
        case 0u: { rgb = vec3<f32>(v, up, low); }
        case 1u: { rgb = vec3<f32>(down, v, low); }
        case 2u: { rgb = vec3<f32>(low, v, up); }
        case 3u: { rgb = vec3<f32>(low, down, v); }
        case 4u: { rgb = vec3<f32>(up, low, v); }
        default: { rgb = vec3<f32>(v, low, down); }
    }
    return vec4<f32>(floor(rgb * 255.0) / 255.0, src.a);
}
