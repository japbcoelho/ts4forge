//! CPU references for small image operations. Soft light and overlay follow
//! SkinBlender.cs. HSV conversion follows ColorShift.cs and the field layout
//! in PreviewControl.cs (ImageStack).
use crate::Rgba8Image;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Blend {
    Normal,
    Multiply,
    Overlay,
    SoftLight,
    HardLight,
    Screen,
}

fn overlay(d: f32, s: f32) -> f32 {
    if d * 255.0 > 128.0 {
        1.0 - (511.0 - 510.0 * s) * (1.0 - d) / 256.0
    } else {
        510.0 * s * d / 256.0
    }
}

fn blended(d: f32, s: f32, blend: Blend) -> f32 {
    match blend {
        Blend::Normal => s,
        Blend::Multiply => d * s,
        Blend::Overlay => overlay(d, s),
        Blend::SoftLight => (1.0 - 2.0 * s) * d * d + 2.0 * s * d,
        Blend::HardLight => overlay(s, d),
        Blend::Screen => 1.0 - (1.0 - s) * (1.0 - d),
    }
}

pub fn composite(
    base: &mut Rgba8Image,
    top: &Rgba8Image,
    x: i32,
    y: i32,
    blend: Blend,
    opacity: f32,
) {
    let (x, y) = (i64::from(x), i64::from(y));
    let opacity = opacity.clamp(0.0, 1.0);
    for dy in y.max(0)..(y + i64::from(top.height)).min(i64::from(base.height)) {
        for dx in x.max(0)..(x + i64::from(top.width)).min(i64::from(base.width)) {
            let src = top.pixel((dx - x) as u32, (dy - y) as u32);
            let sa = f32::from(src[3]) / 255.0 * opacity;
            if sa == 0.0 {
                continue;
            }
            let dst = base.pixel(dx as u32, dy as u32);
            let da = f32::from(dst[3]) / 255.0;
            let a = sa + da * (1.0 - sa);
            let mut p = [0; 4];
            for c in 0..3 {
                let s = f32::from(src[c]) / 255.0;
                let d = f32::from(dst[c]) / 255.0;
                let mixed = (1.0 - da) * s + da * blended(d, s, blend);
                p[c] = ((sa * mixed + da * (1.0 - sa) * d) / a * 255.0).round() as u8;
            }
            p[3] = (a * 255.0).round() as u8;
            base.put(dx as u32, dy as u32, p);
        }
    }
}

/// Bilinear sampling at pixel centers, clamped at the edges. Interpolate
/// premultiplied colors so transparent neighbors cannot leak their RGB.
pub fn resize(img: &Rgba8Image, w: u32, h: u32) -> Rgba8Image {
    if (w, h) == (img.width, img.height) {
        return img.clone();
    }
    let mut out = Rgba8Image::new(w, h, [0; 4]);
    if img.width == 0 || img.height == 0 {
        return out;
    }
    fn axis(i: u32, from: u32, to: u32) -> (u32, u32, f64) {
        let t = ((f64::from(i) + 0.5) * f64::from(from) / f64::from(to) - 0.5)
            .clamp(0.0, f64::from(from - 1));
        let lo = t as u32;
        (lo, (lo + 1).min(from - 1), t - f64::from(lo))
    }
    for y in 0..h {
        let (y0, y1, ty) = axis(y, img.height, h);
        for x in 0..w {
            let (x0, x1, tx) = axis(x, img.width, w);
            let mut sum = [0.0; 4];
            for (yy, wy) in [(y0, 1.0 - ty), (y1, ty)] {
                for (xx, wx) in [(x0, 1.0 - tx), (x1, tx)] {
                    let p = img.pixel(xx, yy);
                    let a = wx * wy * f64::from(p[3]);
                    for c in 0..3 {
                        sum[c] += a * f64::from(p[c]);
                    }
                    sum[3] += a;
                }
            }
            if sum[3] > 0.0 {
                let p = [
                    (sum[0] / sum[3]).round() as u8,
                    (sum[1] / sum[3]).round() as u8,
                    (sum[2] / sum[3]).round() as u8,
                    sum[3].round() as u8,
                ];
                out.put(x, y, p);
            }
        }
    }
    out
}

fn hsv_shift(rgb: &[u8], delta: [f32; 3]) -> [u8; 3] {
    let [r, g, b] = [rgb[0], rgb[1], rgb[2]].map(|v| f64::from(v) / 255.0);
    let max = r.max(g).max(b);
    let diff = max - r.min(g).min(b);
    let hue = if diff == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / diff) + if g < b { 360.0 } else { 0.0 }
    } else if max == g {
        60.0 * ((b - r) / diff) + 120.0
    } else {
        60.0 * ((r - g) / diff) + 240.0
    };
    let mut h = hue as f32 / 360.0 + delta[0];
    while h < 0.0 {
        h += 1.0;
    }
    while h > 1.0 {
        h -= 1.0;
    }
    let s = f64::from(
        ((if max == 0.0 { 0.0 } else { (diff / max) as f32 }) + delta[1]).clamp(0.0, 1.0),
    );
    let v = f64::from((max as f32 + delta[2]).clamp(0.0, 1.0));
    let sector = f64::from(h * 360.0).rem_euclid(360.0) / 60.0;
    let f = sector.fract();
    let low = v * (1.0 - s);
    let down = v * (1.0 - s * f);
    let up = v * (1.0 - s * (1.0 - f));
    let channels = match sector as u32 {
        0 => [v, up, low],
        1 => [down, v, low],
        2 => [low, v, up],
        3 => [low, down, v],
        4 => [up, low, v],
        _ => [v, low, down],
    };
    channels.map(|c| (c * 255.0) as u8)
}

/// Shift hue, saturation and value. The high 16 bits hold draw opacity,
/// which PreviewControl applies later when compositing the shifted image.
pub fn color_shift(img: &mut Rgba8Image, shift: u64) {
    let delta = [32, 16, 0].map(|bits| f32::from((shift >> bits) as i16) / 16384.0);
    for p in img.data.chunks_exact_mut(4) {
        let rgb = hsv_shift(p, delta);
        p[..3].copy_from_slice(&rgb);
    }
}

pub fn tint(img: &mut Rgba8Image, color: [u8; 4]) {
    for p in img.data.chunks_exact_mut(4) {
        for (v, c) in p.iter_mut().zip(color) {
            *v = ((u16::from(*v) * u16::from(c) + 127) / 255) as u8;
        }
    }
}
