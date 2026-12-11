//! Acceptance against the same household ordering as the golden Blender exports.
use std::{env, fs, path::PathBuf};
use ts4_sim::{read_save, read_tray};
use ts4_types::{Age, BodyType, Gender, Species};

fn installed() -> bool {
    env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default()
        .is_dir()
}
fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata")
}

#[test]
fn golden_save_lists_every_sim_with_a_head() {
    if !installed() {
        return;
    }
    let rows = read_save(&fixtures().join("saves-newgame.save")).unwrap();
    assert_eq!(rows.len(), 364);
    assert_eq!(
        rows.iter()
            .filter(|s| s.sim.species == Species::Human)
            .count(),
        351
    );
    for (i, first, last, age) in [
        (1, "Eric", "Lewis", Age::YoungAdult),
        (9, "Mortimer", "Goth", Age::Adult),
    ] {
        let row = &rows[i];
        assert_eq!(row.index, i);
        assert_eq!(
            (
                row.sim.first_name.as_str(),
                row.sim.last_name.as_str(),
                row.sim.age,
                row.sim.gender
            ),
            (first, last, age, Gender::Male)
        );
        assert_eq!(row.world.as_deref(), Some("Willow Creek"));
    }
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(i, row.index);
        assert!(
            row.sim
                .outfits
                .iter()
                .flat_map(|o| &o.parts)
                .any(|p| p.body_type == BodyType::HEAD && p.instance != 0),
            "Sim #{i} lacks a head"
        );
        assert!(
            row.sim.current_outfit < row.sim.outfits.len(),
            "invalid outfit for Sim #{i}"
        );
    }
}
#[test]
#[ignore = "set TS4_TRAY_FILE to an installed household .trayitem or .householdbinary"]
fn real_tray_household() {
    let path = env::var_os("TS4_TRAY_FILE").expect("TS4_TRAY_FILE");
    let rows = read_tray(&PathBuf::from(path)).unwrap();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| !row.sim.outfits.is_empty()));
}
#[test]
#[ignore = "scan all save files in TS4_SAVE_DIR (defaults to testdata)"]
fn corpus_save() {
    if !installed() {
        return;
    }
    let dir = env::var_os("TS4_SAVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(fixtures);
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("save"))
        })
        .collect();
    files.sort();
    let (mut ok, mut failed) = (0, 0);
    for path in files {
        match read_save(&path) {
            Ok(_) => ok += 1,
            Err(e) => {
                failed += 1;
                if failed <= 20 {
                    eprintln!("{} resource 0000000D: {e:#}", path.display());
                }
            }
        }
    }
    println!("CORPUS save: ok={ok} failed={failed}");
    assert_eq!(failed, 0);
    assert!(ok > 0, "no .save packages found");
}

#[test]
fn example_resolves_from_base_game_and_refills_its_missing_head() {
    use ts4_cas::{Casp, Catalog, CatalogItem, ItemKind, Smod};
    use ts4_dbpf::{ContentConfig, ContentIndex};
    use ts4_sim::SimSpec;
    use ts4_types::{AgeGender, rtype};
    if !installed() {
        return;
    }
    let game_dir = env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default();
    let index = ContentIndex::build(&ContentConfig {
        game_dir,
        packs: Some(vec![]),
        extra_game_globs: vec![
            "ClientFullBuild0.package".into(),
            "ClientDeltaBuild0.package".into(),
        ],
        ..Default::default()
    })
    .unwrap();
    let mut catalog = Catalog::default();
    let mut spec: SimSpec = toml::from_str(include_str!("../examples/spec.toml")).unwrap();
    let mut resources: Vec<_> = [0x1b41, 0xdd6, 0xddb, 0xdd4, 0xdd9]
        .into_iter()
        .map(|id| (rtype::CASP, id))
        .collect();
    resources.push((rtype::TONE, 0xafc8));
    resources.extend(
        spec.face_modifiers
            .keys()
            .chain(spec.body_modifiers.keys())
            .map(|s| {
                (
                    rtype::SIM_MODIFIER,
                    u64::from_str_radix(&s[2..], 16).unwrap(),
                )
            }),
    );
    for (ty, id) in resources {
        let key = index.find_instance(ty, id).unwrap();
        let data = index.get(&key).unwrap().unwrap();
        let mut row = CatalogItem {
            kind: ItemKind::SkinTone,
            key,
            name: format!("0x{id:016X}"),
            display_name: None,
            body_type: None,
            age_gender: AgeGender(0),
            species: 1,
            swatch_colors: vec![],
            source: "base".into(),
            tags: vec![],
            thumbnail: None,
            show_in_ui: true,
            allow_random: false,
        };
        if ty == rtype::CASP {
            let part = Casp::parse(&data).unwrap();
            row.kind = ItemKind::Part;
            row.body_type = Some(part.body_type);
            row.age_gender = part.age_gender;
            row.name = part.name;
            row.species = part.species;
        } else if ty == rtype::SIM_MODIFIER {
            row.kind = ItemKind::Modifier;
            row.age_gender = Smod::parse(&data).unwrap().age_gender;
        }
        catalog.items.push(row);
    }
    let sim = spec.resolve_with_index(&catalog, &index).unwrap();
    assert_eq!(sim.skin_tone, 0xafc8);
    assert_eq!(sim.face_modifiers.len(), 3);
    assert_eq!(sim.body_modifiers.len(), 1);
    spec.parts.remove("Head");
    let defaulted = spec.resolve_with_index(&catalog, &index).unwrap();
    assert!(
        defaulted.outfits[0]
            .parts
            .iter()
            .any(|p| p.body_type == BodyType::HEAD && p.instance == 0x1b41)
    );
}
