use crate::{
    Rgba8Image, TextureFormat, decode, detect,
    ops::{self, Blend},
    read_png, write_png,
};

#[test]
fn png_file_roundtrip_preserves_rows_and_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("image.png");
    let mut img = Rgba8Image::new(3, 2, [0, 0, 0, 255]);
    img.put(2, 0, [13, 67, 131, 201]);
    img.put(0, 1, [55, 66, 77, 0]);
    write_png(&img, &path).unwrap();
    assert_eq!(read_png(&path).unwrap(), img);
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(detect(&bytes), Some(TextureFormat::Png));
    assert_eq!(decode(&bytes).unwrap(), img);
}

#[test]
fn png_expands_rgb_gray_alpha_palette_and_sixteen_bit() {
    use png::{BitDepth::*, ColorType::*};
    for (color, depth, data, expected) in [
        (Rgb, Eight, &[17, 2, 3][..], [17, 2, 3, 255]),
        (Grayscale, One, &[128], [255; 4]),
        (GrayscaleAlpha, Sixteen, &[55, 99, 73, 11], [55, 55, 55, 73]),
        (Indexed, One, &[128], [7, 8, 9, 31]),
    ] {
        let mut bytes = Vec::new();
        let mut enc = png::Encoder::new(&mut bytes, 1, 1);
        enc.set_color(color);
        enc.set_depth(depth);
        if color == Indexed {
            enc.set_palette(vec![0, 0, 0, 7, 8, 9]);
            enc.set_trns(vec![255, 31]);
        }
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        writer.finish().unwrap();
        assert_eq!(decode(&bytes).unwrap().pixel(0, 0), expected);
    }
}

#[test]
fn signed_color_shift_and_separate_opacity() {
    for (rgb, shift, expected) in [
        ([255, 0, 0], 0x0000_2000_0000_0000, [0, 255, 255]), // half turn
        ([255, 0, 0], 0x4000_f000_0000_0000, [127, 0, 255]), // minus quarter turn
        ([255, 0, 0], 0x4000_0000_e000_0000, [255, 127, 127]), // saturation -0.5
        ([0, 255, 0], 0x4000_0000_0000_e000, [0, 127, 0]),   // value -0.5
        ([0, 0, 0], 0xffff_0000_0000_2000, [127; 3]),
        ([0, 0, 255], 0x0000_0000_4000_c000, [0; 3]),
        ([255, 255, 0], 0x0000_0000_0000_0000, [255, 255, 0]),
    ] {
        let mut img = Rgba8Image::new(1, 1, [rgb[0], rgb[1], rgb[2], 77]);
        ops::color_shift(&mut img, shift);
        assert_eq!(img.pixel(0, 0), [expected[0], expected[1], expected[2], 77]);
    }
}

#[test]
fn all_blends_and_partial_alpha_clipping() {
    // Opaque backdrop 64, source 192. Overlay selects the low branch,
    // hard light swaps the arguments and selects the high branch.
    for (mode, expected) in [
        (Blend::Normal, 192),
        (Blend::Multiply, 48),
        (Blend::Overlay, 96),
        (Blend::SoftLight, 88),
        (Blend::HardLight, 161),
        (Blend::Screen, 208),
    ] {
        let mut img = Rgba8Image::new(1, 1, [64, 64, 64, 255]);
        ops::composite(
            &mut img,
            &Rgba8Image::new(1, 1, [192, 192, 192, 255]),
            0,
            0,
            mode,
            1.0,
        );
        assert_eq!(
            img.pixel(0, 0),
            [expected, expected, expected, 255],
            "{mode:?}"
        );
    }
    let mut img = Rgba8Image::new(2, 2, [0, 0, 255, 128]);
    let top = Rgba8Image::new(2, 2, [255, 0, 0, 255]);
    ops::composite(&mut img, &top, -1, 1, Blend::Normal, 0.5);
    assert_eq!(img.pixel(0, 1), [170, 0, 85, 192]);
    assert_eq!(img.pixel(1, 1), [0, 0, 255, 128]);
    let clone = img.clone();
    ops::composite(&mut img, &top, i32::MIN, i32::MAX, Blend::Normal, 1.0);
    assert_eq!(img, clone);
}

#[test]
fn bilinear_centers_tint_and_transparent_edges() {
    let mut img = Rgba8Image::new(2, 1, [255, 0, 0, 255]);
    img.put(1, 0, [0, 255, 0, 0]);
    let out = ops::resize(&img, 3, 1);
    assert_eq!(out.pixel(0, 0), [255, 0, 0, 255]);
    assert_eq!(out.pixel(1, 0), [255, 0, 0, 128]);
    assert_eq!(out.pixel(2, 0), [0; 4]);
    let mut mask = Rgba8Image::new(1, 1, [128; 4]);
    ops::tint(&mut mask, [255, 128, 0, 127]);
    assert_eq!(mask.pixel(0, 0), [128, 64, 0, 64]);
}
