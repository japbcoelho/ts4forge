//! Exercise the public catalog and tuning API with small, uncompressed DBPF v2.1 packages.
use anyhow::Result;
use std::{fs, path::Path};
use ts4_cas::{Catalog, CatalogQuery, ItemKind, ModifierTuning};
use ts4_dbpf::{ContentConfig, ContentIndex};
use ts4_types::{AgeGender, BodyType, ResourceKey, fnv::fnv64, rtype};

fn package(path: &Path, entries: &[(ResourceKey, &[u8])]) -> Result<()> {
    let mut b = vec![0u8; 96];
    b[..4].copy_from_slice(b"DBPF");
    b[4..8].copy_from_slice(&2u32.to_le_bytes());
    b[8..12].copy_from_slice(&1u32.to_le_bytes());
    b[0x24..0x28].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    b[0x3c..0x40].copy_from_slice(&3u32.to_le_bytes());
    let mut index = vec![0u8; 4]; // no shared fields
    for (k, resource) in entries {
        let size = resource.len() as u32;
        for word in [
            k.rtype,
            k.group,
            (k.instance >> 32) as u32,
            k.instance as u32,
            b.len() as u32,
            size | 0x80000000,
            size,
            0x00010000,
        ] {
            index.extend(word.to_le_bytes());
        }
        b.extend_from_slice(resource);
    }
    let offset = b.len() as u64;
    b[0x40..0x48].copy_from_slice(&offset.to_le_bytes());
    b[0x2c..0x30].copy_from_slice(&(index.len() as u32).to_le_bytes());
    b.extend(index);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(path, b)?;
    Ok(())
}
fn key(ty: u32, id: u64) -> ResourceKey {
    ResourceKey::new(ty, 0, id)
}
fn stbl(hash: u32, text: &str) -> Vec<u8> {
    let mut b = b"STBL\x05\0\0".to_vec();
    b.extend(1u64.to_le_bytes());
    b.extend([0; 2]);
    b.extend(((text.len() + 1) as u32).to_le_bytes());
    b.extend(hash.to_le_bytes());
    b.push(0);
    b.extend((text.len() as u16).to_le_bytes());
    b.extend(text.as_bytes());
    b
}
fn xml(scale: &str) -> String {
    format!(
        r#"<I c="Client_CASModifierTuning"><L n="Modifiers"><U>
      <T n="ModifierName">A3Jaw</T><T n="Scale">{scale}</T></U></L>
      <L n="Ages"><E>YOUNGADULT</E></L><L n="Genders"><E>FEMALE</E></L></I>"#
    )
}

#[cfg(game_fixtures)]
#[test]
fn catalog_joins_language_names_sources_and_thumbnail() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let game = dir.path().join("game");
    let mods = dir.path().join("mods");
    let mut part = include_bytes!("data/034AEECB_0000000000000CEC.bin").to_vec();
    let title = 0xabc123u32;
    part[373..377].copy_from_slice(&title.to_le_bytes()); // The fixture originally has no title.
    assert_eq!(ts4_cas::Casp::parse(&part)?.title_key, title);
    let aliases = include_bytes!("data/0166038C_138200913D5B05A0.bin");
    let id = 0x9d46feaf067858b1;
    let smod = include_bytes!("data/C5F6763E_0206E15BFCACADE3.bin");
    package(
        &game.join("Data/Client/ClientFullBuild0.package"),
        &[
            (key(rtype::CASP, 0x20), &part),
            (key(rtype::STBL, 1), &stbl(title, "English shoe")),
            (
                key(rtype::STBL, 0x0a00_0000_0000_0001),
                &stbl(title, "Sapato"),
            ),
            (key(rtype::NAME_MAP, 1), aliases),
            (key(rtype::SIM_MODIFIER, id), smod),
            (key(rtype::THUMBNAIL, 0x20), &[]),
            (key(rtype::TUNING1, 21), xml("0.25").as_bytes()),
        ],
    )?;
    package(
        &mods.join("accessories.package"),
        &[
            (key(rtype::CASP, 0x20), &part),
            (key(rtype::CASP, 0x21), &part),
            (key(rtype::CASP, 0x22), b"bad"),
            (key(rtype::CAS_THUMBNAIL, 0x20), &[]),
            (key(rtype::TUNING2, 21), xml("0.75").as_bytes()),
        ],
    )?;
    let index = ContentIndex::build(&ContentConfig {
        game_dir: game,
        mods_dirs: vec![mods],
        ..Default::default()
    })?;
    let t = ModifierTuning::load(&index)?;
    assert_eq!(
        t.scale(
            fnv64("A3Jaw"),
            AgeGender::YOUNG_ADULT | AgeGender::FEMALE,
            1
        ),
        0.75
    );
    assert_eq!(
        t.scale(fnv64("A3Jaw"), AgeGender::YOUNG_ADULT | AgeGender::MALE, 1),
        1.
    );
    assert_eq!(
        t.scale(
            fnv64("A3Jaw"),
            AgeGender::YOUNG_ADULT | AgeGender::FEMALE,
            3
        ),
        1.
    );
    assert!(
        t.scales.len() > 1,
        "bundled tuning should supply other instances"
    );
    let catalog = Catalog::build(&index, 0x0a)?;
    assert_eq!(catalog.failures.len(), 1);
    assert_eq!(catalog.failures[0].0, key(rtype::CASP, 0x22));
    let p = catalog.resolve(ItemKind::Part, "0x20")?;
    assert_eq!(p.source, "mod:accessories.package");
    assert_eq!(p.display_name.as_deref(), Some("Sapato"));
    assert_eq!(p.thumbnail, Some(key(rtype::CAS_THUMBNAIL, 0x20)));
    assert!(p.show_in_ui && p.allow_random);
    assert_eq!(
        catalog
            .resolve(ItemKind::Modifier, "PICKLE_CACHE")?
            .key
            .instance,
        id
    );
    let q = CatalogQuery {
        kind: Some(ItemKind::Part),
        body_type: Some(BodyType::SHOES),
        age_gender: Some(AgeGender::YOUNG_ADULT | AgeGender::MALE),
        species: Some(1),
        text: Some("SAP".into()),
        source: Some("mods".into()),
        only_mods: true,
        only_ui: true,
    };
    assert_eq!(catalog.query(&q).len(), 2);
    assert!(
        catalog
            .query(&CatalogQuery {
                age_gender: Some(AgeGender::FEMALE),
                ..q.clone()
            })
            .is_empty()
    );
    assert!(
        catalog
            .query(&CatalogQuery {
                source: Some("base".into()),
                ..q
            })
            .is_empty()
    );
    assert_eq!(catalog.resolve(ItemKind::Part, "32")?.key.instance, 32);
    assert_eq!(catalog.resolve(ItemKind::Part, "20")?.key.instance, 32);
    let err = catalog
        .resolve(ItemKind::Part, "SAPATO")
        .unwrap_err()
        .to_string();
    assert!(err.contains("ambiguous") && err.contains("0020") && err.contains("0021"));
    let cache = dir.path().join("catalog.json");
    catalog.save(&cache)?;
    let restored = Catalog::load(&cache)?;
    assert_eq!(restored.items.len(), catalog.items.len());
    assert_eq!(restored.failures, catalog.failures);
    let old = fs::read_to_string(&cache)?.replacen("\"version\":1", "\"version\":0", 1);
    fs::write(&cache, old)?;
    assert!(Catalog::load(&cache).is_err());
    Ok(())
}

#[test]
fn resolver_ranks_exact_names_and_caps_ambiguities() -> Result<()> {
    use ts4_cas::CatalogItem;
    let mut c = Catalog::default();
    for (id, name) in ["Round", "Rounder", "ROUND hat", "Hex item"]
        .into_iter()
        .enumerate()
    {
        c.items.push(CatalogItem {
            kind: ItemKind::Part,
            key: key(rtype::CASP, if id == 3 { 0xABCD } else { id as u64 }),
            name: name.to_owned(),
            display_name: None,
            body_type: None,
            age_gender: AgeGender::NONE,
            species: 0,
            swatch_colors: vec![],
            source: "base".to_owned(),
            tags: vec![],
            thumbnail: None,
            show_in_ui: true,
            allow_random: true,
        });
    }
    assert_eq!(c.resolve(ItemKind::Part, "rOuNd")?.name, "Round");
    assert_eq!(c.resolve(ItemKind::Part, "HAT")?.name, "ROUND hat");
    assert_eq!(c.resolve(ItemKind::Part, "abcd")?.name, "Hex item");
    assert!(c.resolve(ItemKind::Sculpt, "Round").is_err());
    assert!(c.resolve(ItemKind::Part, "   ").is_err());
    for id in 0..12 {
        let mut row = c.items[0].clone();
        row.name = format!("duplicate {id}");
        row.key.instance = 40 + id;
        c.items.push(row);
    }
    let err = c
        .resolve(ItemKind::Part, "duplicate")
        .unwrap_err()
        .to_string();
    assert_eq!(err.matches("034AEECB:").count(), 10);
    Ok(())
}
