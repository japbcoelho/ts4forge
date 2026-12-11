use crate::{TextureFormat, decode, decode_rles_planes, detect};

/// One transparent, one explicit-alpha, one final implicit (RLE2) or
/// explicit (RLES) alpha block. With two mips the fourth command belongs
/// to mip one and must never contribute to the decoded image.
fn rle(mask: bool, two_mips: bool) -> Vec<u8> {
    let mut streams = vec![
        vec![4, 0, 5, 0, 6, 0],
        vec![0, 248, 0, 0, 31, 0, 0, 0],
        vec![0; 8],
        vec![37, 0],
        vec![0; 6],
    ];
    if mask {
        streams[3].extend([81, 0]);
        streams[4].extend([0; 6]);
        streams.push((0..16).collect());
    }
    let mips = if two_mips { 2usize } else { 1 };
    let mut v = b"DXT5".to_vec();
    v.extend_from_slice(if mask { b"RLES" } else { b"RLE2" });
    v.extend([12, 0, 4, 0, mips as u8, 0, 0, 0]);
    let mut offset = 16 + mips * streams.len() * 4;
    let mut next = Vec::new();
    for (i, s) in streams.iter_mut().enumerate() {
        v.extend((offset as u32).to_le_bytes());
        next.extend(((offset + s.len()) as u32).to_le_bytes());
        if i == 0 && two_mips {
            s.extend([8, 0]);
        }
        offset += s.len();
    }
    if two_mips {
        v.extend(next);
    }
    for s in streams {
        v.extend(s);
    }
    v
}

#[test]
fn rle2_and_rles_commands_and_planes() {
    for masked in [false, true] {
        for mips in [false, true] {
            let bytes = rle(masked, mips);
            assert_eq!(
                detect(&bytes),
                Some(if masked {
                    TextureFormat::Rles
                } else {
                    TextureFormat::Rle2
                })
            );
            let (main, mask) = decode_rles_planes(&bytes).unwrap();
            assert_eq!(decode(&bytes).unwrap(), main);
            assert_eq!(main.pixel(0, 0), [0; 4]);
            assert_eq!(main.pixel(4, 1), [255, 0, 0, 37]);
            assert_eq!(
                main.pixel(11, 3),
                [0, 0, 255, if masked { 81 } else { 255 }]
            );
            if let Some(mask) = mask {
                assert!(masked);
                assert_eq!(mask.pixel(0, 1), [0, 0, 0, 255]);
                assert_eq!(mask.pixel(6, 3), [14, 14, 14, 255]);
                assert_eq!(mask.pixel(8, 2), [255; 4]);
            } else {
                assert!(!masked);
            }
        }
    }
}

#[test]
fn rejects_invalid_rle_offsets_counts_and_opcode() {
    for (offset, value) in [(16, 0), (36, 3), (36, 40), (36, 0)] {
        let mut v = rle(false, false);
        v[offset] = value;
        assert!(decode(&v).is_err());
    }
    let mut v = rle(true, false);
    v.pop();
    assert!(decode(&v).is_err());
}

fn lrle(w: u16, h: u16, palette: Option<&[[u8; 4]]>, ops: &[u8]) -> Vec<u8> {
    let mut v = b"LRLE".to_vec();
    v.extend_from_slice(if palette.is_some() {
        b"V002"
    } else {
        b"\0\0\0\0"
    });
    v.extend(w.to_le_bytes());
    v.extend(h.to_le_bytes());
    v.extend(1u32.to_le_bytes());
    v.extend([0; 4]);
    if let Some(p) = palette {
        v.extend((p.len() as u32).to_le_bytes());
        for c in p {
            v.extend(c);
        }
    }
    v.extend(ops);
    v
}

#[test]
fn legacy_lrle_all_runs_and_tile_order() {
    let mut ops = vec![1 << 2 | 1, 1, 2, 3, 4, 2 << 2 | 2, 7, 8, 9, 10, 11 << 2];
    // 2 planar pixels: literal B bytes, repeated green, zero red, literal alpha.
    ops.extend([2 << 2 | 3, 5, 11, 12, 10, 13, 8, 5, 14, 15]);
    ops.extend([16 << 2 | 2, 21, 22, 23, 24]);
    let img = decode(&lrle(8, 4, None, &ops)).unwrap();
    assert_eq!(img.pixel(0, 0), [3, 2, 1, 4]);
    assert_eq!(img.pixel(2, 0), [9, 8, 7, 10]);
    assert_eq!(img.pixel(3, 0), [0; 4]);
    assert_eq!(img.pixel(2, 3), [0, 13, 11, 14]);
    assert_eq!(img.pixel(3, 3), [0, 13, 12, 15]);
    assert_eq!(img.pixel(4, 0), [23, 22, 21, 24]);
}

#[test]
fn legacy_lrle_extended_runs() {
    // 63 planar pixels. Extended literal count 65, extended repeat count 99,
    // extended zero count 88. Then a 33-pixel main-stream zero run.
    let mut ops = vec![255, 0x83, 1];
    ops.extend([17; 65]);
    ops.extend([0x8e, 3, 33, 0xe0, 2, 0x84, 1]);
    let img = decode(&lrle(12, 8, None, &ops)).unwrap();
    assert_eq!(img.pixel(0, 0), [33, 17, 17, 0]);
    assert_eq!(img.pixel(11, 7), [0; 4]);
}

#[test]
fn palette_lrle_all_runs_and_long_indices() {
    let mut pal = vec![[3, 2, 1, 4]; 257];
    pal[256] = [13, 12, 11, 14];
    let mut ops = vec![
        7, 53, 52, 51, 54, // literal one pixel
        14, 33, 32, 31, 34, // repeat one embedded color
        9, 0, 0x80, 2, // two variable-length indices, 0 and 256
        10, 0, // repeat one 8-bit index
        0xdc, 1, 0, 1,
    ]; // repeat 27 of 16-bit index 256
    let img = decode(&lrle(8, 4, Some(&pal), &ops)).unwrap();
    assert_eq!(img.pixel(0, 0), [51, 52, 53, 54]);
    assert_eq!(img.pixel(1, 0), [31, 32, 33, 34]);
    assert_eq!(img.pixel(2, 0), [1, 2, 3, 4]);
    assert_eq!(img.pixel(3, 0), [11, 12, 13, 14]);
    assert_eq!(img.pixel(0, 1), [1, 2, 3, 4]);
    assert_eq!(img.pixel(7, 3), [11, 12, 13, 14]);
    ops = vec![0x81, 1];
    ops.extend([0; 32]);
    assert_eq!(
        decode(&lrle(8, 4, Some(&pal), &ops)).unwrap().data,
        [1, 2, 3, 4].repeat(32)
    );
}

#[test]
fn lrle_mip_bounds_and_malformed_runs() {
    let mut v = lrle(1, 1, Some(&[]), &[7, 1, 2, 3, 4]);
    v[12] = 2;
    v.splice(20..20, 5u32.to_le_bytes());
    v.extend([0xab, 0xcd]);
    assert_eq!(decode(&v).unwrap().pixel(0, 0), [3, 2, 1, 4]);
    v[20] = 99;
    assert!(decode(&v).is_err());
    for ops in [
        &[0][..],
        &[10, 0],
        &[0xfb, 0xff, 0xff, 0xff, 0xff, 0xff, 0],
        &[7, 2],
        &[22, 1, 2, 3, 4],
    ] {
        assert!(decode(&lrle(1, 1, Some(&[]), ops)).is_err());
    }
    assert!(decode(&lrle(4, 4, None, &[7, 0xf9])).is_err());
    assert!(decode(&lrle(4, 4, None, &[4])).is_err());
    assert_eq!(detect(b"LRLEV999"), None);
}
