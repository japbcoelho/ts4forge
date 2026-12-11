use crate::{TextureFormat, decode, detect};

fn set(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn header(w: u32, h: u32, code: &[u8; 4]) -> Vec<u8> {
    let mut v = vec![0; 128];
    v[..4].copy_from_slice(b"DDS ");
    for (off, value) in [
        (4, 124),
        (8, 0x1007),
        (12, h),
        (16, w),
        (76, 32),
        (80, 4),
        (108, 0x1000),
    ] {
        set(&mut v, off, value);
    }
    v[84..88].copy_from_slice(code);
    v
}

fn check_block(code: &[u8; 4], block: &[u8], pixel: [u8; 4]) {
    let mut v = header(4, 4, code);
    v.extend_from_slice(block);
    assert_eq!(detect(&v), Some(TextureFormat::Dds));
    assert_eq!(decode(&v).unwrap().data, pixel.repeat(16));
}

#[test]
fn bc1_opaque_and_punchthrough() {
    check_block(b"DXT1", &[0, 248, 0, 0, 0, 0, 0, 0], [255, 0, 0, 255]);
    check_block(b"DXT1", &[0, 0, 0, 248, 255, 255, 255, 255], [0; 4]);
}

#[test]
fn bc2_bc3_four_color_interpolation_and_alpha() {
    // Ascending endpoints (blue then red), selector 3, always four colors.
    let mut block = [0x55; 16];
    block[8..].copy_from_slice(&[31, 0, 0, 248, 255, 255, 255, 255]);
    check_block(b"DXT3", &block, [170, 0, 85, 85]);
    block[..8].copy_from_slice(&[217, 0, 0, 0, 0, 0, 0, 0]);
    check_block(b"DXT5", &block, [170, 0, 85, 217]);
    block[8..12].copy_from_slice(&[31, 0, 31, 0]);
    check_block(b"DXT5", &block, [0, 0, 255, 217]);
}

#[test]
fn bc4_bc5_opaque_channels() {
    let mut block = [0; 16];
    block[0] = 193;
    block[8] = 37;
    for code in [b"ATI1", b"BC4U"] {
        check_block(code, &block[..8], [193, 0, 0, 255]);
    }
    for code in [b"ATI2", b"BC5U"] {
        check_block(code, &block, [193, 37, 0, 255]);
    }
}

#[test]
fn dx10_bc7_mode_six() {
    // Mode 6: two RGBA endpoints with seven bits per component plus a P-bit.
    // All indices zero. Both endpoints encode (254, 0, 0, 254).
    let mut bits = 1u128 << 6;
    for offset in [7, 14, 49, 56] {
        bits |= 127u128 << offset;
    }
    for fmt in [97, 98, 99] {
        let mut v = header(4, 4, b"DX10");
        v.resize(148, 0);
        set(&mut v, 128, fmt);
        set(&mut v, 132, 3);
        set(&mut v, 140, 1);
        v.extend(bits.to_le_bytes());
        assert_eq!(decode(&v).unwrap().data, [254, 0, 0, 254].repeat(16));
    }
}

#[test]
fn rgb_masks_pitch_and_luminance() {
    let mut v = header(1, 2, &[0; 4]);
    set(&mut v, 8, 0x100f);
    set(&mut v, 20, 4);
    set(&mut v, 80, 0x40);
    set(&mut v, 88, 24);
    for (off, val) in [(92, 0xff0000), (96, 0xff00), (100, 0xff)] {
        set(&mut v, off, val);
    }
    v.extend([1, 2, 3, 67, 4, 5, 6, 84]);
    assert_eq!(decode(&v).unwrap().data, [3, 2, 1, 255, 6, 5, 4, 255]);
    set(&mut v, 80, 0x41);
    set(&mut v, 88, 32);
    set(&mut v, 104, 0xff000000);
    assert_eq!(decode(&v).unwrap().data, [3, 2, 1, 67, 6, 5, 4, 84]);
    set(&mut v, 80, 0x20000);
    set(&mut v, 88, 8);
    set(&mut v, 92, 255);
    assert_eq!(decode(&v).unwrap().data, [1, 1, 1, 255, 4, 4, 4, 255]);
}

#[test]
fn dst_shuffle_roundtrip_across_mips() {
    for (code, canonical, parts) in [
        (b"DST1", b"DXT1", &[(0, 4), (4, 8)][..]),
        (b"DST5", b"DXT5", &[(0, 2), (8, 12), (2, 8), (12, 16)][..]),
    ] {
        let mut plain = header(7, 5, canonical);
        let mut dst = header(7, 5, code);
        set(&mut plain, 28, 2);
        set(&mut dst, 28, 2);
        let mut blocks = Vec::new();
        for i in 0..5u8 {
            // four mip-zero blocks and one mip-one block
            let mut b = Vec::new();
            if code == b"DST5" {
                b.extend([37 * i + 20, 0, i, i, i, i, i, i]);
            }
            b.extend([31 - i, 248, 10 * i, 4, i * 25, i * 29, i * 31, i * 33]);
            plain.extend_from_slice(&b);
            blocks.push(b);
        }
        for &(a, b) in parts {
            for block in &blocks {
                dst.extend_from_slice(&block[a..b]);
            }
        }
        assert_eq!(detect(&dst), Some(TextureFormat::Dst));
        assert_eq!(decode(&dst).unwrap(), decode(&plain).unwrap());
    }
}

#[test]
fn rejects_truncation_bad_masks_and_unknown_fourcc() {
    assert!(decode(&header(4, 4, b"DXT1")).is_err());
    assert!(decode(&header(4, 4, b"DX10")).is_err());
    assert!(decode(&header(4, 4, b"XXXX")).is_err());
    let mut dst = header(4, 4, b"DST1");
    dst.extend([0; 9]);
    assert!(decode(&dst).is_err());
    let mut raw = header(1, 1, &[0; 4]);
    raw.extend([0; 4]);
    set(&mut raw, 80, 0x40);
    set(&mut raw, 88, 32);
    for off in [92, 96, 100] {
        set(&mut raw, off, 255);
    }
    assert!(decode(&raw).is_err());
}

#[test]
fn dx10_unorm_aliases_match_legacy_blocks() {
    let block = [127, 81, 0, 0, 0, 0, 0, 0, 31, 0, 0, 248, 255, 255, 255, 255];
    for (format, code, len) in [
        (71, b"DXT1", 8),
        (72, b"DXT1", 8),
        (74, b"DXT3", 16),
        (75, b"DXT3", 16),
        (77, b"DXT5", 16),
        (78, b"DXT5", 16),
        (80, b"ATI1", 8),
        (83, b"ATI2", 16),
    ] {
        let mut legacy = header(4, 4, code);
        legacy.extend_from_slice(&block[..len]);
        let mut modern = header(4, 4, b"DX10");
        modern.resize(148, 0);
        set(&mut modern, 128, format);
        set(&mut modern, 132, 3);
        set(&mut modern, 140, 1);
        modern.extend_from_slice(&block[..len]);
        assert_eq!(
            decode(&modern).unwrap(),
            decode(&legacy).unwrap(),
            "{format}"
        );
    }
}
