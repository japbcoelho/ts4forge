use std::{collections::BTreeMap, fs};
use ts4_cas::{Catalog, CatalogItem, ItemKind};
use ts4_sim::{Outfit, PartRef, SimSpec};
use ts4_types::{AgeGender, BodyType, Gender, OutfitCategory, ResourceKey, Species, rtype};

fn part(id: u64, bt: BodyType, name: &str, source: &str) -> CatalogItem {
    CatalogItem {
        kind: ItemKind::Part,
        key: ResourceKey::new(rtype::CASP, 0, id),
        name: name.into(),
        display_name: None,
        body_type: Some(bt),
        age_gender: AgeGender::YOUNG_ADULT | AgeGender::FEMALE,
        species: 1,
        swatch_colors: vec![],
        source: source.into(),
        tags: vec![],
        thumbnail: None,
        show_in_ui: true,
        allow_random: true,
    }
}
fn wardrobe() -> (SimSpec, Catalog) {
    let mut catalog = Catalog::default();
    let mut parts = BTreeMap::new();
    for (i, (slot, name)) in [
        (BodyType::HEAD, "Head"),
        (BodyType::HAIR, "Hair"),
        (BodyType::TOP, "Top"),
        (BodyType::BOTTOM, "Bottom"),
        (BodyType::SHOES, "Shoes"),
    ]
    .into_iter()
    .enumerate()
    {
        let part_name = format!("Lady{name}");
        parts.insert(name.to_owned(), part_name.clone());
        catalog
            .items
            .push(part(i as u64 + 10, slot, &part_name, "base"));
    }
    (
        SimSpec {
            parts,
            ..Default::default()
        },
        catalog,
    )
}

#[test]
fn reads_toml_json_and_rejects_unknown_fields() {
    let dir = tempfile::tempdir().unwrap();
    let t = dir.path().join("mira.TOML");
    let j = dir.path().join("mira.json");
    fs::write(&t, include_str!("../examples/spec.toml")).unwrap();
    let spec = SimSpec::from_path(&t).unwrap();
    fs::write(&j, serde_json::to_vec(&spec).unwrap()).unwrap();
    let json = SimSpec::from_path(&j).unwrap();
    assert_eq!(spec.parts, json.parts);
    assert_eq!(json.face_modifiers.len(), 3);
    assert_eq!(json.body_modifiers.len(), 1);
    fs::write(&j, r#"{"first_nam":"typo"}"#).unwrap();
    fs::write(&t, "[details]\nunknwon = 7").unwrap();
    assert!(SimSpec::from_path(&j).is_err());
    assert!(SimSpec::from_path(&t).is_err());
    assert!(SimSpec::from_path(&dir.path().join("unknown.ini")).is_err());
}

#[test]
fn seeded_random_enforces_slot_sources_random_flag_and_fit() {
    let (mut spec, mut catalog) = wardrobe();
    spec.seed = Some(71);
    spec.random_sources = vec!["mods".into()];
    spec.parts.insert("Hair".into(), "random@0x1234".into());
    for i in 0..7 {
        let mut row = part(
            100 + i,
            BodyType::HAIR,
            &format!("CustomHair{i}"),
            "mod:hair.package",
        );
        match i {
            2 => row.age_gender = AgeGender::CHILD | AgeGender::FEMALE,
            3 => row.age_gender = AgeGender::YOUNG_ADULT | AgeGender::MALE,
            4 => row.species = Species::Cat as u32,
            5 => row.allow_random = false,
            6 => row.source = "EP01".into(),
            _ => {}
        }
        catalog.items.push(row);
    }
    let a = spec.resolve(&catalog).unwrap();
    catalog.items.reverse();
    assert_eq!(a, spec.resolve(&catalog).unwrap());
    let hair = a.outfits[0]
        .parts
        .iter()
        .find(|p| p.body_type == BodyType::HAIR)
        .unwrap();
    assert!(matches!(hair.instance, 100 | 101));
    assert_eq!(hair.color_shift, 0x1234);
    assert_eq!(a.physique, [0.; 9]);
    spec.random_sources = vec!["UnknownPack".into()];
    assert!(spec.resolve(&catalog).is_err());
    spec.parts.insert("Hair".into(), "LadyTop".into());
    assert!(spec.resolve(&catalog).is_err());
    spec.parts.insert("Hair".into(), "CustomHair3".into());
    assert!(spec.resolve(&catalog).is_err());
}

#[test]
fn standalone_round_trip_preserves_high_ids_order_and_all_outfits() {
    let (spec, catalog) = wardrobe();
    let mut sim = spec.resolve(&catalog).unwrap();
    sim.sim_id = u64::MAX;
    sim.frame = Gender::Male;
    sim.occult = 32;
    sim.household = Some("Neighbors".into());
    sim.source = Some("/inaccessible/archive.save#39".into());
    sim.skin_tone = u64::MAX - 2;
    sim.skin_tone_shift = 0.155;
    sim.face_modifiers = vec![(7, 0.2), (2, -0.1), (7, 0.5)];
    sim.body_modifiers = vec![(u64::MAX, -0.25)];
    sim.sculpts = vec![u64::MAX, 4, 4];
    sim.pelt_layers = vec![(u64::MAX, 0xff00ff00)];
    let extra = PartRef {
        instance: u64::MAX,
        body_type: BodyType(501),
        color_shift: u64::MAX - 1,
    };
    sim.outfits.push(Outfit {
        category: OutfitCategory::Formal,
        index: 2,
        parts: vec![extra.clone(), extra],
    });
    sim.current_outfit = 1;
    let dump = sim.to_spec(Some(&catalog));
    let toml = toml::to_string_pretty(&dump).unwrap();
    let json = serde_json::to_string_pretty(&dump).unwrap();
    for restored in [
        toml::from_str::<SimSpec>(&toml).unwrap(),
        serde_json::from_str(&json).unwrap(),
    ] {
        assert_eq!(restored.resolve(&Catalog::default()).unwrap(), sim);
    }
}

#[test]
fn names_and_instances_resolve_tones_modifiers_and_sculpts() {
    let (mut spec, mut catalog) = wardrobe();
    for (id, kind, ty, name) in [
        (101, ItemKind::Modifier, rtype::SIM_MODIFIER, "Cheeks"),
        (102, ItemKind::Sculpt, rtype::SCULPT, "Nose"),
        (103, ItemKind::SkinTone, rtype::TONE, "Warm"),
    ] {
        let mut row = part(id, BodyType::HEAD, name, "base");
        row.kind = kind;
        row.body_type = None;
        row.key.rtype = ty;
        catalog.items.push(row);
    }
    spec.skin_tone = Some("Warm".into());
    spec.face_modifiers.insert("Cheeks".into(), -0.24);
    spec.body_modifiers.insert("0x65".into(), 0.6);
    spec.sculpts = vec!["Nose".into()];
    let sim = spec.resolve(&catalog).unwrap();
    assert_eq!(sim.skin_tone, 103);
    assert_eq!(sim.face_modifiers, [(101, -0.24)]);
    assert_eq!(sim.body_modifiers, [(101, 0.6)]);
    assert_eq!(sim.sculpts, [102]);
}

#[test]
fn full_body_replaces_separates_and_covers_their_defaults() {
    let (mut spec, mut catalog) = wardrobe();
    catalog
        .items
        .push(part(29, BodyType::BODY, "Dress", "base"));
    spec.parts.insert("Body".into(), "Dress".into());
    assert!(spec.resolve(&catalog).is_err());
    spec.parts.remove("Top");
    spec.parts.remove("Bottom");
    let sim = spec.resolve(&catalog).unwrap();
    assert_eq!(sim.outfits[0].parts.len(), 4);
    assert!(
        sim.outfits[0]
            .parts
            .iter()
            .any(|p| p.body_type == BodyType::BODY)
    );
    let mut dump = sim.to_spec(None);
    dump.parts.insert("Top".into(), "LadyTop".into());
    dump.parts.insert("Bottom".into(), "LadyBottom".into());
    let changed = dump.resolve(&catalog).unwrap();
    assert_eq!(changed.outfits[0].parts.len(), 5);
    assert!(
        !changed.outfits[0]
            .parts
            .iter()
            .any(|p| p.body_type == BodyType::BODY)
    );
}
