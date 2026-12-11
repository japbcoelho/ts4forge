//! Independent single-pixel CPU oracles. Each result is read back from the RTX.
use super::device::{Op, Painter, Params};

fn close(actual: [u8; 4], expected: [u8; 4]) {
    for (a, e) in actual.into_iter().zip(expected) {
        assert!(
            a.abs_diff(e) <= 1,
            "actual {actual:?}, expected {expected:?}"
        );
    }
}

fn rgba(pixel: [u8; 4]) -> [f64; 4] {
    pixel.map(|v| f64::from(v) / 255.)
}
fn bytes(pixel: [f64; 4]) -> [u8; 4] {
    pixel.map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
}

fn over(bottom: [u8; 4], top: [u8; 4], opacity: f64) -> [u8; 4] {
    let (b, t) = (rgba(bottom), rgba(top));
    let a = t[3] * opacity;
    let out = a + b[3] * (1. - a);
    if out == 0. {
        return [0; 4];
    }
    let mut result = [out; 4];
    for c in 0..3 {
        result[c] = (t[c] * a + b[c] * b[3] * (1. - a)) / out;
    }
    bytes(result)
}

fn pixel(painter: &Painter, dst: [u8; 4], src: [u8; 4], mask: u8, p: Params) -> [u8; 4] {
    let tex = |data: [u8; 4]| painter.gpu.upload_rgba("fixture", 1, 1, &data);
    let mut canvas = painter.canvas((1, 1));
    painter.draw(&mut canvas, &tex(dst), None, Params::new(Op::Over));
    painter.draw(&mut canvas, &tex(src), Some(&tex([0, 0, 0, mask])), p);
    painter.read(&canvas).unwrap().pixel(0, 0)
}

#[test]
fn rtx_layer_kernels_match_byte_oracles() -> super::Result<()> {
    let painter = Painter::new(&ts4_gpu::Gpu::new()?);
    let base = [35, 99, 183, 195];
    let source = [208, 94, 151, 85];
    let sample = |p| pixel(&painter, base, source, 255, p);
    close(sample(Params::layer(0, 0.6)), over(base, source, 0.6));
    close(sample(Params::layer(0, 1.)), over(base, source, 1.));
    // Red rotated by half a turn, desaturated by 1/4 and dimmed by 1/4.
    // The high word halves opacity.
    let shifted = Params::layer(0x2000_2000_F000_F000, 1.);
    close(
        pixel(&painter, base, [255, 0, 0, 200], 255, shifted),
        over(base, [47, 191, 191, 200], 0.5),
    );
    let light = (((208. + 151.) * 0.5 - 150.) * 3.5_f64)
        .trunc()
        .clamp(0., 255.);
    close(
        sample(Params::new(Op::Shadow)),
        over(base, [0, 0, 0, ((255. - light) / 2.) as u8], 1.),
    );
    close(
        pixel(&painter, base, [0; 4], 255, Params::new(Op::Shadow)),
        base,
    );
    for (op, decoded) in [
        (Op::Normal, [85, 94, 255, 255]),
        (Op::Specular, [255, 255, 255, 85]),
        (Op::Emission, source),
    ] {
        let unmasked = if matches!(op, Op::Normal) {
            let packed = over([0, base[1], 0, base[0]], source, 1.);
            [packed[3], packed[1], 255, 255]
        } else {
            over(base, decoded, 1.)
        };
        close(sample(Params::new(op)), unmasked);
        for (kind, mask, covered) in [(1, 254, false), (1, 255, true), (2, 5, false), (2, 6, true)]
        {
            let mut p = Params::new(op);
            p.mask_kind = kind;
            close(
                pixel(&painter, base, source, mask, p),
                if covered { decoded } else { base },
            );
        }
    }

    let mut skin = Params::new(Op::Skin);
    skin.factors = [1., 0.125, 0.6, 1.];
    skin.color = [0.2, 0.4, 0.8, 1.];
    let mut expected = [source[3]; 4];
    let max = 208. / 255.;
    for c in 0..3 {
        let d = f64::from(base[c]) / 255.;
        let b = ((f64::from(source[c]) / 255.) * (max + 0.125) / max * 255.).floor() / 255.;
        let lit = (1.2 * ((1. - 2. * d) * b * b + 2. * d * b)).min(1.);
        let top = if lit * 255. > 128. {
            1. - (511. - 510. * d) * (1. - lit) / 256.
        } else {
            510. * d * lit / 256.
        };
        let lit = lit * 0.4 + top * 0.6;
        let hue = f64::from(skin.color[c]);
        let tint = lit * (lit + 2. * hue * (1. - lit));
        expected[c] = (((tint - 0.75) * 1.1 + 0.75).clamp(0., 1.) * 255.).floor() as u8;
    }
    close(sample(skin), expected);

    let mut tint = Params::new(Op::Tint);
    tint.color = [1., 0., 1., 1.];
    let mask = ((208 + 94 + 151) / 3) as u8;
    close(sample(tint), over(base, [255, 0, 255, mask], 1.));
    let v: f64 = 183. / 255. * 0.9;
    // PeltBlender.cs: the HSVColor.Value setter clamps to [0, 1].
    let final_v = (v + (208_f64 / 255. - 0.5) * 1.1 * (1. + 0.25 * v)).clamp(0., 1.);
    let mut expected = [source[3]; 4];
    for c in 0..3 {
        expected[c] = (f64::from(base[c]) / 183. * final_v * 255.).floor() as u8;
    }
    close(sample(Params::new(Op::Fur)), expected);
    // Black has zero HSV saturation and brightens to gray.
    close(
        pixel(
            &painter,
            [0, 0, 0, 255],
            [255; 4],
            255,
            Params::new(Op::Fur),
        ),
        [140, 140, 140, 255],
    );
    Ok(())
}

#[test]
fn rtx_placement_resampling_and_skin_cutoff() -> super::Result<()> {
    let painter = Painter::new(&ts4_gpu::Gpu::new()?);
    let mut edge = painter.canvas((3, 1));
    let fringe = painter
        .gpu
        .upload_rgba("alpha edge", 2, 1, &[255, 0, 0, 0, 0, 255, 0, 255]);
    painter.draw(&mut edge, &fringe, None, Params::new(Op::Over));
    close(painter.read(&edge)?.pixel(1, 0), [0, 255, 0, 128]);
    let mut canvas = painter.canvas((3, 4));
    let t = painter
        .gpu
        .upload_rgba("gradient", 2, 1, &[0, 0, 0, 255, 200, 100, 40, 255]);
    painter.draw(&mut canvas, &t, None, Params::new(Op::CropSkin));
    let actual = painter.read(&canvas)?;
    for y in 0..4 {
        for x in 0..3 {
            let expected = if y == 0 {
                [0; 4]
            } else {
                [[0, 0, 0, 255], [100, 50, 20, 255], [200, 100, 40, 255]][x]
            };
            close(actual.pixel(x as u32, y), expected);
        }
    }
    let mut p = Params::new(Op::Emission);
    p.rect = [0., 0.5, 1., 0.5];
    painter.draw(
        &mut canvas,
        &painter.gpu.upload_rgba("light", 1, 1, &[255; 4]),
        None,
        p,
    );
    let placed = painter.read(&canvas)?;
    for y in 0..4 {
        for x in 0..3 {
            close(
                placed.pixel(x, y),
                if y < 2 { actual.pixel(x, y) } else { [255; 4] },
            );
        }
    }
    Ok(())
}
