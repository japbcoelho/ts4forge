#![cfg(game_fixtures)]
//! Golden byte fixtures extracted from the base game and installed packs.
use ts4_cas::{Casp, Sculpt, Smod, Tone, parse_stbl};
use ts4_types::{AgeGender, BodyType, ResourceKey, rtype};

const SHOES: &[u8] = include_bytes!("data/034AEECB_0000000000000CEC.bin");
const MODIFIER: &[u8] = include_bytes!("data/C5F6763E_0206E15BFCACADE3.bin");
const SCULPT: &[u8] = include_bytes!("data/9D1AB874_0B85713B33CCB964.bin");
const TONE: &[u8] = include_bytes!("data/0354796A_0000000000002F5A.bin");
const TABLE: &[u8] = include_bytes!("data/220557DA_009EF26CBFF8A9FB.bin");

#[test]
fn shipped_part_layouts_and_resolved_textures() {
    for (data, version, name, slot, lods) in [
        (
            include_bytes!("data/034AEECB_00000000000173BE.bin").as_slice(),
            37,
            "cuBody_EP02ZipUpOnesie_CatPink",
            BodyType::BODY,
            4,
        ),
        (
            include_bytes!("data/034AEECB_000000000001E941.bin").as_slice(),
            42,
            "adBody_Nude",
            BodyType::BODY,
            4,
        ),
        (
            include_bytes!("data/034AEECB_000000000003CF51.bin").as_slice(),
            43,
            "yfHair_EP10BunBangs_Black",
            BodyType::HAIR,
            4,
        ),
        (
            include_bytes!("data/034AEECB_000000000004BF81.bin").as_slice(),
            46,
            "yfAcc_NecklaceEP12HeartBeads_BeDesign",
            BodyType::NECKLACE,
            4,
        ),
        (
            include_bytes!("data/034AEECB_000000000006A853.bin").as_slice(),
            50,
            "yuTattoo_TorsoBackLowerEP18CelticKnot_White_colored",
            BodyType::TATTOO_TORSO_BACK_LOWER,
            0,
        ),
        (
            include_bytes!("data/034AEECB_000000000006AB99.bin").as_slice(),
            49,
            "yfBottom_EP16UnderwearBelt_SolidBeige",
            BodyType::BOTTOM,
            4,
        ),
        (SHOES, 52, "ymShoes_AnkleWork_Brown", BodyType::SHOES, 4),
        (
            include_bytes!("data/034AEECB_00000000000020A7.bin").as_slice(),
            26,
            "cmShoes_SneakersSlipon",
            BodyType::SHOES,
            3,
        ),
        (
            include_bytes!("data/034AEECB_0000000000010A82.bin").as_slice(),
            30,
            "yuHat_EP01FoilHat_Science",
            BodyType::HAT,
            4,
        ),
        (
            include_bytes!("data/034AEECB_00000000000798C8.bin").as_slice(),
            51,
            "ymShoes_EP20WaterKnit_SolidBlack",
            BodyType::SHOES,
            4,
        ),
    ] {
        let p = Casp::parse(data).unwrap();
        assert_eq!(
            (p.version, p.name.as_str(), p.body_type, p.lods.len()),
            (version, name, slot, lods)
        );
        assert!(p.unknown_before_refs.is_empty() && p.trailing_bytes.is_empty());
        assert!(
            p.lods
                .iter()
                .all(|l| l.geoms.iter().all(|k| k.rtype == rtype::GEOM))
        );
    }
    let p = Casp::parse(SHOES).unwrap();
    assert_eq!(
        p.diffuse,
        Some(ResourceKey::new(rtype::RLE2, 0, 0xa94cde01cc27cd17))
    );
    assert_eq!(p.refs.len(), 10);
    assert!(p.fits(AgeGender::YOUNG_ADULT | AgeGender::MALE));
    assert!(!p.fits(AgeGender::CHILD | AgeGender::MALE));
    assert!(!p.fits(AgeGender::YOUNG_ADULT | AgeGender::FEMALE));
}

#[test]
fn shipped_tones_legacy_and_modern() {
    let legacy = Tone::parse(include_bytes!("data/0354796A_00000000000148D1.bin")).unwrap();
    assert_eq!(legacy.version, 6);
    assert_eq!(legacy.skin_sets[0].texture, 0xf8c37873e10354a8);
    assert_eq!(
        legacy.skin_sets[1].makeup_opacity,
        legacy.skin_sets[0].makeup_opacity
    );
    assert_eq!(legacy.skin_sets[2].texture, 0);
    assert_eq!(legacy.swatch_colors, [0xffb172da]);
    let t = Tone::parse(TONE).unwrap();
    assert_eq!(t.version, 12);
    assert_eq!(t.skin_sets[0].texture, 0xf4350416521a932f);
    assert_eq!(t.overlays.len(), 2);
    assert_eq!(t.tags.len(), 11);
    assert_eq!(t.tuning_instance, 0x260a5);
    assert_eq!(t.version12_parameters, Some([-11.0, 1.7, 1.0]));
    assert!(t.trailing_bytes.is_empty());
}

#[test]
fn shipped_shapes_itg_keys_and_null_instances() {
    let m = Smod::parse(MODIFIER).unwrap();
    assert_eq!(m.version, 144);
    assert_eq!(m.age_gender, AgeGender(0x307c));
    assert!(m.bone_pose.is_none());
    assert_eq!(
        m.bgeo,
        [ResourceKey::new(
            rtype::BLEND_GEOMETRY,
            0,
            0x0206e15bfcacade3
        )]
    );
    let s = Sculpt::parse(SCULPT).unwrap();
    assert_eq!(s.version, 176);
    assert_eq!(s.age_gender, AgeGender(0x1078));
    assert_eq!(
        s.texture,
        Some(ResourceKey::new(rtype::RLE2, 0, 0x40fb12a7617bc36d))
    );
    assert!(s.specular.is_none());
}

#[test]
fn shipped_stbl_and_malformed_headers() {
    let rows = parse_stbl(TABLE).unwrap();
    assert_eq!(rows.len(), 176);
    assert_eq!(rows[0].0, 0x9f1d923d);
    assert!(rows[0].1.starts_with("Have a Sim bowl a perfect game"));
    for (offset, value) in [(0, 0), (4, 4), (6, 1), (14, 255)] {
        let mut invalid = TABLE.to_vec();
        invalid[offset] = value;
        assert!(parse_stbl(&invalid).is_err());
    }
    assert!(parse_stbl(&TABLE[..TABLE.len() - 1]).is_err());
}

#[test]
fn rejected_corrupt_lengths_and_offsets() {
    let mut bytes = SHOES.to_vec();
    bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Casp::parse(&bytes).is_err());
    let mut bytes = SHOES.to_vec();
    bytes[12..17].fill(255);
    assert!(Casp::parse(&bytes).is_err());
    assert!(Casp::parse(&SHOES[..SHOES.len() - 1]).is_err());
    assert!(Tone::parse(&TONE[..30]).is_err());
    assert!(Tone::parse(&TONE[..TONE.len() - 1]).is_err());
    let mut bytes = SCULPT.to_vec();
    bytes[52..56].copy_from_slice(&0u32.to_le_bytes());
    assert!(Sculpt::parse(&bytes).is_err());
    assert!(Smod::parse(&MODIFIER[..MODIFIER.len() - 1]).is_err());
}

// Mark each variable-width section so an omitted version gate changes later assertions.
fn synthetic_part(v: u32) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(v.to_le_bytes());
    b.extend([0; 8]);
    // Two-byte length prefix; 64 UTF-16BE code units.
    b.extend([0x80, 1]);
    for _ in 0..64 {
        b.extend([0, b'x']);
    }
    b.extend([0; 14]);
    b.push(12);
    if v >= 39 {
        b.push(1);
    }
    if v >= 50 {
        b.extend([0; 2]);
    }
    if v >= 51 {
        b.extend(3u32.to_le_bytes());
    }
    for flag in 1..=if v >= 51 {
        3u64
    } else if v >= 41 {
        2
    } else {
        1
    } {
        b.extend(flag.to_le_bytes());
    }
    b.extend(vec![0; if v >= 37 { 8 } else { 4 }]);
    b.extend(1u32.to_le_bytes());
    b.extend(3u16.to_le_bytes());
    if v >= 37 {
        b.extend(9u32.to_le_bytes());
    } else {
        b.extend(9u16.to_le_bytes());
    }
    b.extend([0; 4]);
    b.extend(123u32.to_le_bytes());
    b.extend([0; 4]);
    if v >= 43 {
        b.extend([0; 4]);
    }
    b.push(1);
    b.extend(2u32.to_le_bytes());
    b.extend([0; 4]);
    b.extend(0x3010u32.to_le_bytes());
    if v >= 32 {
        b.extend(3u32.to_le_bytes());
    }
    if v >= 34 {
        b.extend(42u16.to_le_bytes());
        b.extend([0; 10]);
    } else {
        b.extend([1, 42]);
    }
    b.push(1);
    b.extend(0xff727272u32.to_le_bytes());
    b.extend([0; 2]);
    if v >= 28 {
        b.extend([0; 8]);
    }
    if v >= 30 {
        b.push(2);
        b.extend([0; 12]);
    }
    if v >= 31 {
        b.extend(77u32.to_le_bytes());
    }
    if v >= 46 {
        b.extend([0; 8]);
    }
    if v >= 38 {
        b.extend(55u64.to_le_bytes());
    }
    if v >= 39 {
        b.extend(56u64.to_le_bytes());
    }
    if v >= 44 {
        b.extend([0; 44]);
    }
    if v >= 46 {
        b.extend([2, 0xaa, 0xbb]);
    }
    b.extend([255, 33]);
    b.extend((-5i32).to_le_bytes());
    b.push(1);
    b.push(2);
    b.extend([0; 4]);
    b.push(1);
    b.extend([0; 12]);
    b.extend([3, 0, 255, 18]);
    b.extend([2, 0, 255]);
    b.extend([0, 255, 9, 4]);
    b.push(1);
    b.push(3);
    b.extend(0.5f32.to_le_bytes());
    b.extend([0, 0]);
    if v >= 27 {
        b.extend(66u32.to_le_bytes());
    }
    if v >= 29 {
        b.push(0);
    }
    for since in [42, 49, 52] {
        if v >= since {
            b.push(1);
        }
    }
    b.push(0xaa);
    let offset = (b.len() - 8) as u32;
    b[4..8].copy_from_slice(&offset.to_le_bytes());
    b.push(1);
    b.extend(12345u64.to_le_bytes());
    b.extend(23u32.to_le_bytes());
    b.extend(rtype::GEOM.to_le_bytes());
    b.push(0xbb);
    b
}

#[test]
fn part_version_gates_reference_sentinels_and_extensions() {
    for v in 26..=53 {
        let p = Casp::parse(&synthetic_part(v)).unwrap();
        assert_eq!(p.version, v);
        assert_eq!(p.name, "x".repeat(64));
        assert_eq!(p.title_key, 123);
        assert_eq!(p.tags, [(3, 9)]);
        assert_eq!(p.species, if v >= 32 { 3 } else { 1 });
        assert_eq!(p.pack_id, if v >= 34 { 42 } else { 0 });
        assert_eq!(p.exclude_part_flags2, if v >= 41 { 2 } else { 0 });
        assert_eq!(p.sort_layer, -5);
        let key = ResourceKey::new(rtype::GEOM, 23, 12345);
        assert_eq!(p.lods[0].geoms, [key]);
        assert_eq!(p.slot_keys, [key]);
        assert_eq!(p.diffuse, Some(key));
        assert!(
            p.shadow.is_none()
                && p.naked_key.is_none()
                && p.parent_key.is_none()
                && p.region_map.is_none()
        );
        assert_eq!(p.overrides, [(3, 0.5)]);
        assert_eq!(p.emission, (v >= 29).then_some(key));
        assert_eq!(p.swatch_colors, [0xff727272]);
        assert_eq!(p.unknown_before_refs, [0xaa]);
        assert_eq!(p.trailing_bytes, [0xbb]);
    }
}

#[test]
fn tone_version_gates_and_short_set_lists() {
    for v in 6..=12u32 {
        let mut b = v.to_le_bytes().to_vec();
        if v < 10 {
            b.extend(77u64.to_le_bytes());
        } else {
            b.push(1);
            b.extend(77u64.to_le_bytes());
            b.extend([0; 20]);
        }
        b.extend([0; 12]);
        b.extend(1u32.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        if v >= 7 {
            b.extend(3u32.to_le_bytes());
        } else {
            b.extend(3u16.to_le_bytes());
        }
        if v < 10 {
            b.extend(0.3f32.to_le_bytes());
        }
        b.push(0);
        b.extend(9f32.to_le_bytes());
        if v < 10 {
            b.extend(0.7f32.to_le_bytes());
        }
        if v >= 8 {
            b.extend(8u64.to_le_bytes());
        }
        if v > 10 {
            b.extend(6u16.to_le_bytes());
            for s in [-1f32, 1., 0.1] {
                b.extend(s.to_le_bytes());
            }
        }
        if v >= 12 {
            b.extend([0; 12]);
        }
        let t = Tone::parse(&b).unwrap();
        assert_eq!(t.skin_sets.len(), 3);
        assert_eq!(t.skin_sets[0].texture, 77);
        assert_eq!(t.tags, [(2, 3)]);
        assert_eq!(t.tuning_instance, if v >= 8 { 8 } else { 0 });
        assert_eq!(t.skin_panel, if v > 10 { 6 } else { 0 });
        assert_eq!(t.sort_order, 9.);
    }
}

#[test]
fn shape_version_gates_and_bone_weights() {
    for v in [0x80u32, 0x90] {
        let mut b = vec![0; 20];
        b.extend(v.to_le_bytes());
        b.extend([0; 8]);
        if v >= 144 {
            b.extend(4u32.to_le_bytes());
        }
        b.extend(12u32.to_le_bytes());
        b.extend([0; 48]);
        b.extend(1u32.to_le_bytes());
        b.extend(42u32.to_le_bytes());
        b.extend(0.5f32.to_le_bytes());
        let m = Smod::parse(&b).unwrap();
        assert_eq!(m.bone_entries, [(42, 0.5)]);
        assert_eq!(m.link_tag, 12);
    }
    for v in [0x60u32, 0x61] {
        let mut b = vec![0; 20];
        b.extend(v.to_le_bytes());
        b.extend([0; 8]);
        if v > 0x60 {
            b.extend(7u32.to_le_bytes());
        }
        b.extend(3u32.to_le_bytes());
        b.extend([0; 16]);
        if v > 0x60 {
            b.extend([0; 32]);
        }
        b.push(7);
        b.extend([0; 32]);
        if v > 0x60 {
            b.extend([0; 20]);
        }
        let s = Sculpt::parse(&b).unwrap();
        assert_eq!(s.link_tag, 3);
        assert_eq!(s.sub_region, if v > 0x60 { 7 } else { 0 });
    }
}
