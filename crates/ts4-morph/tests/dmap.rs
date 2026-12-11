//! Independent little-endian resource fixtures, including size-prefixed rows.
use ts4_morph::{Dmap, RobeChannel, ShapeOrNormals};

fn row(body: &[u8]) -> Vec<u8> {
    let mut bytes = ((body.len() + 2) as u16).to_le_bytes().to_vec();
    bytes.extend(body);
    bytes
}

// Each fixture has two columns cropped from an 8x8 half-map.
fn resource(version: u32, kind: u8, robe: u8, format: u8, rows: &[Vec<u8>]) -> Vec<u8> {
    let mut b = Vec::new();
    for n in [version, 16, 8, 0x2078] {
        b.extend(n.to_le_bytes());
    }
    if version > 5 {
        b.extend(3u32.to_le_bytes());
    }
    b.extend([9, kind]);
    if version >= 9 {
        b.extend([format, 0, 2]);
    }
    for n in [2u32, 3, 4, 4 + rows.len().saturating_sub(1) as u32] {
        b.extend(n.to_le_bytes());
    }
    b.push(robe);
    if version >= 7 {
        b.extend((-1f32).to_le_bytes());
        b.extend(2f32.to_le_bytes());
        if robe == 0 {
            b.extend((-2f32).to_le_bytes());
            b.extend(4f32.to_le_bytes());
        }
    }
    let data = rows.concat();
    b.extend((data.len() as u32).to_le_bytes());
    b.extend(data);
    b
}

#[test]
fn version_headers_and_fixed_ranges() {
    for version in 5..=10 {
        for kind in [0, 1] {
            let bytes = resource(
                version,
                kind,
                1,
                3,
                &[row(&[0, 1, 0, 128, 255, 255, 128, 0])],
            );
            let d = Dmap::parse(&bytes).unwrap();
            assert_eq!(d.version, version);
            assert_eq!(
                (d.width, d.height, d.age_gender, d.physique),
                (8, 8, 0x2078, 9)
            );
            assert_eq!(d.species, if version == 5 { 0 } else { 3 });
            assert_eq!(
                d.kind,
                if kind == 0 {
                    ShapeOrNormals::Shape
                } else {
                    ShapeOrNormals::Normals
                }
            );
            assert_eq!(d.robe, RobeChannel::Dropped);
            let max = if version >= 7 {
                1.
            } else if kind == 0 {
                0.2
            } else {
                0.75
            };
            let m = d.to_morph_map().unwrap();
            assert_eq!(m.skin, vec![[-max, 0., max], [max, 0., -max]]);
            assert_eq!(m.robe, vec![[0.; 3]; 2]);
        }
    }
}

#[test]
fn raw_rle_and_empty_rows_with_robe_modes() {
    let present = [0, 128, 255, 255, 128, 0];
    let single = [255, 0, 128];
    let mut rows = Vec::new();
    for rle in [false, true] {
        for robe in 0..3 {
            let tuple = if robe == 0 { &present[..] } else { &single[..] };
            let mut line = vec![u8::from(rle), robe];
            if rle {
                line.extend([2, 0, 0, 0, 0, 0, 0, 0, 0, 2]); // Two checkpoints and a single run of two pixels.
                line.extend(tuple);
            } else {
                line.extend(tuple);
                line.extend(tuple);
            }
            rows.push(row(&line));
        }
    }
    // Use 8 rows of height and crop from row 4; extend the fixture's height to fit.
    rows.push(row(&[2]));
    let mut bytes = resource(7, 0, 0, 3, &rows);
    bytes[8..12].copy_from_slice(&16u32.to_le_bytes());
    let d = Dmap::parse(&bytes).unwrap();
    assert_eq!(
        d.scan_line_compressions().collect::<Vec<_>>(),
        [0, 0, 0, 1, 1, 1, 2]
    );
    let m = d.to_morph_map().unwrap();
    assert_eq!(m.robe_rows, [true, false, false, true, false, false, false]);
    for start in [0, 6] {
        assert_eq!(
            &m.skin[start..start + 6],
            &[
                [-1., 0., 1.],
                [-1., 0., 1.],
                [1., -1., 0.],
                [1., -1., 0.],
                [1., -1., 0.],
                [1., -1., 0.]
            ]
        );
        assert_eq!(
            &m.robe[start..start + 6],
            &[
                [2., 0., -2.],
                [2., 0., -2.],
                [0.; 3],
                [0.; 3],
                [2., -2., 0.],
                [2., -2., 0.]
            ]
        );
    }
    assert_eq!(m.skin[12..], [[0.; 3]; 2]);
    assert_eq!(m.robe[12..], [[0.; 3]; 2]);
}

#[test]
fn packed_v9_raw_and_rle_use_full_precision() {
    let zero = [0x00, 0x04, 0x20, 0x80];
    let pixel = (1u32 | (2046 << 11) | (1023 << 22)).to_le_bytes();
    let mut raw = vec![0, 0];
    for _ in 0..2 {
        raw.extend(pixel);
        raw.extend(zero);
    }
    let mut run = vec![1, 2, 1, 0, 0, 0, 0, 2];
    run.extend(pixel);
    let mut paired = vec![1, 0, 2, 0, 0, 1, 0, 0, 0, 1, 0];
    for (skin, robe) in [(zero, pixel), (pixel, zero)] {
        paired.push(1);
        paired.extend(skin);
        paired.extend(robe);
    }
    let d = Dmap::parse(&resource(
        9,
        0,
        0,
        4,
        &[row(&raw), row(&run), row(&[2]), row(&paired)],
    ))
    .unwrap();
    let m = d.to_morph_map().unwrap();
    let value = [-1. + 2. / 2047., -1. + 4092. / 2047., 1.];
    for p in &m.skin[..4] {
        for k in 0..3 {
            assert!((p[k] - value[k]).abs() < 1e-6);
        }
    }
    assert_eq!(m.robe[0], [0.; 3]);
    for k in 0..3 {
        assert!((m.robe[2][k] - 2. * value[k]).abs() < 1e-6);
    }
    assert_eq!(m.skin[4], [0.; 3]);
    assert_eq!(m.skin[6], [0.; 3]);
    assert_eq!(m.robe[6], m.robe[2]);
    assert_eq!(m.skin[7], m.skin[0]);
    assert_eq!(m.robe[7], [0.; 3]);
}

#[test]
fn empty_resource_accepts_inverted_sentinel_bounds() {
    let mut b = resource(7, 1, 2, 3, &[]);
    b[26..30].copy_from_slice(&0u32.to_le_bytes());
    let d = Dmap::parse(&b).unwrap();
    assert!(d.is_empty());
    assert!(d.to_morph_map().unwrap().skin.is_empty());
}

#[test]
fn rejects_truncation_unknown_modes_and_inconsistent_sizes() {
    let b = resource(
        9,
        0,
        1,
        3,
        &[row(&[0, 1, 255, 128, 0, 0, 128, 255]), row(&[2])],
    );
    for end in 0..b.len() {
        assert!(Dmap::parse(&b[..end]).is_err());
    }
    for (offset, byte) in [(0, 4), (21, 3), (22, 5), (41, 5), (54, 2), (54, 11)] {
        let mut bad = b.clone();
        bad[offset] = byte;
        assert!(Dmap::parse(&bad).is_err(), "offset {offset}, value {byte}");
    }
    for body in [
        &[3, 1][..],
        &[0, 3],
        &[0, 2, 0],
        &[1, 1, 2, 0],
        &[1, 1, 0, 1, 0],
        &[1, 1, 0, 0, 0, 128, 255],
        &[1, 1, 0, 3, 0, 128, 255],
        &[2, 0],
    ] {
        assert!(Dmap::parse(&resource(9, 0, 1, 3, &[row(body)])).is_err());
    }
    let mut trailing = b.clone();
    trailing.push(0);
    assert!(Dmap::parse(&trailing).is_err());
    // Even if totalBytes includes the extra byte, the row slices must consume it.
    let n = u32::from_le_bytes(trailing[50..54].try_into().unwrap()) + 1;
    trailing[50..54].copy_from_slice(&n.to_le_bytes());
    assert!(Dmap::parse(&trailing).is_err());
}
