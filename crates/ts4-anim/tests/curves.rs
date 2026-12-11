use ts4_anim::{CLIP_TYPE, ClipCatalog, decode_channels, parse_clip, parse_clip_info};
use ts4_types::{Age, ResourceKey, Species};

fn put(b: &mut [u8], p: usize, v: u32) {
    b[p..p + 4].copy_from_slice(&v.to_le_bytes());
}
fn key() -> ResourceKey {
    ResourceKey::new(CLIP_TYPE, 0, 42)
}
fn fixture(kind: u8, sub: u8, payload: &[u8], flags: u16, bias: f32, scale: f32) -> Vec<u8> {
    let mut block = vec![0; 72];
    block[..8].copy_from_slice(b"_pilC3S_");
    put(&mut block, 8, 2);
    put(&mut block, 16, (1f32 / 30.).to_bits());
    block[20] = 2;
    put(&mut block, 24, 1);
    put(&mut block, 28, 1);
    put(&mut block, 32, 48);
    put(&mut block, 36, 68);
    put(&mut block, 48, 72);
    put(&mut block, 52, 42);
    put(&mut block, 56, bias.to_bits());
    put(&mut block, 60, scale.to_bits());
    let constant = (9..=17).contains(&kind);
    block[64] = u8::from(!constant);
    block[66] = kind;
    block[67] = sub;
    put(&mut block, 68, 0.75f32.to_bits());
    if !constant {
        block.extend(1u16.to_le_bytes());
        block.extend(flags.to_le_bytes());
        block.extend(payload);
    }
    let mut wrapper = vec![0; 56];
    put(&mut wrapper, 0, 14);
    put(&mut wrapper, 8, (1f32 / 30.).to_bits());
    for s in ["a2cd_example_y", "y"] {
        wrapper.extend((s.len() as u32).to_le_bytes());
        wrapper.extend(s.bytes());
    }
    wrapper.extend([0; 12]);
    wrapper.extend((block.len() as u32).to_le_bytes());
    wrapper.extend(block);
    wrapper
}
fn value(k: u8, s: u8, b: &[u8], flags: u16, bias: f32, scale: f32) -> [f32; 4] {
    let (_, c) = decode_channels(key(), &fixture(k, s, b, flags, bias, scale)).unwrap();
    c[0].keys[0].2
}
#[test]
fn palette_normalized_and_constant_channels() {
    assert_eq!(value(1, 14, &[0; 2], 1, 0., 1.)[0], -0.75);
    assert_eq!(value(3, 1, &[0; 6], 2, 0., 1.), [0.75, -0.75, 0.75, 0.]);
    assert_eq!(value(4, 2, &[0; 8], 4, 0., 1.), [0.75, 0.75, -0.75, 0.75]);
    assert_eq!(value(5, 14, &[255, 0], 1, 2., 3.)[0], -1.);
    assert_eq!(value(7, 1, &[255, 0, 255, 0], 0, 0., 1.), [1., 0., 1., 0.]);
    assert_eq!(value(8, 2, &[0, 0, 0, 255], 0, 0., 1.), [0., 0., 0., 1.]);
    for (k, s, w) in [
        (9, 14, 1),
        (11, 1, 3),
        (12, 2, 4),
        (13, 14, 1),
        (15, 3, 3),
        (16, 2, 4),
    ] {
        let v = value(k, s, &[], 0, 0.5, 0.25);
        assert!(
            v[..w]
                .iter()
                .all(|&x| x == if k <= 12 { 0.5 } else { 0.75 })
        );
    }
    assert_eq!(value(17, 2, &[], 0, 0., 1.), [0., 0., 0., 1.]);
}
#[test]
fn packed_vectors_and_quaternions() {
    let packed = (1023u32 | (1023 << 20)).to_le_bytes();
    assert_eq!(value(18, 1, &packed, 4, 2., 3.), [5., 2., -1., 0.]);
    for k in [19, 21] {
        assert_eq!(
            value(k, 2, &0u32.to_le_bytes(), 8, 0., 1.),
            [0., 0., 0., -1.]
        );
    }
    assert_eq!(
        value(20, 2, &[0xff, 15, 0, 0, 0, 0, 0, 0], 1, 0., 1.),
        [-1., 0., 0., 0.]
    );
}
#[test]
fn auxiliary_channels_remain_separate() {
    for sub in 14..=46 {
        let kind = match sub {
            14..=24 => 9,
            s if s % 2 == 1 => 11,
            _ => 17,
        };
        let blob = fixture(kind, sub, &[], 0, 1., 1.);
        assert_eq!(decode_channels(key(), &blob).unwrap().1[0].subtarget, sub);
        assert!(parse_clip(key(), &blob).unwrap().tracks.is_empty());
    }
}
#[test]
fn bad_header_tick_and_unknown_encoding_are_errors() {
    // No defined transform or IK subtarget takes a two-component curve.
    for encoding in [2, 6, 10, 14] {
        assert!(parse_clip_info(key(), &fixture(encoding, 1, &[0; 4], 0, 0., 1.)).is_err());
    }
    let b = fixture(3, 1, &[0; 6], 0, 0., 1.);
    for end in 0..b.len() {
        assert!(parse_clip(key(), &b[..end]).is_err());
    }
    assert!(parse_clip_info(key(), &fixture(255, 2, &[], 0, 0., 1.)).is_err());
    assert!(parse_clip_info(key(), &fixture(17, 250, &[], 0, 0., 1.)).is_err());
    assert!(parse_clip(key(), &fixture(3, 1, &[1; 6], 0, 0., 1.)).is_err());
    let mut late = b;
    let n = late.len();
    late[n - 10] = 2;
    assert!(parse_clip(key(), &late).is_err());
}
#[test]
fn catalog_filters_and_round_trip() {
    let info = parse_clip_info(key(), &fixture(11, 1, &[], 0, 0., 1.)).unwrap();
    let catalog = ClipCatalog {
        clips: vec![info],
        failures: vec![(key(), "example error".into())],
    };
    assert_eq!(catalog.fitting(Species::Dog, Age::Child).len(), 1);
    assert!(catalog.fitting(Species::Human, Age::Child).is_empty());
    assert_eq!(
        catalog
            .search("EXAMPLE", Some((Species::LittleDog, Age::Child)))
            .len(),
        1
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache.json");
    catalog.save(&path).unwrap();
    let read = ClipCatalog::load(&path).unwrap();
    assert_eq!(read.failures, catalog.failures);
    assert_eq!(read.clips[0].key, key());
}
