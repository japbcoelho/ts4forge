//! Installation tests. Corpus cases include older copies shadowed by patches.
use anyhow::Result;
use std::{path::PathBuf, sync::OnceLock};
use ts4_cas::{Casp, Catalog, CatalogQuery, ItemKind, Sculpt, Smod, Tone, parse_stbl};
use ts4_dbpf::{ContentConfig, ContentIndex, Package};
use ts4_types::{AgeGender, BodyType, rtype};

fn game() -> Option<&'static ContentIndex> {
    static INDEX: OnceLock<Option<ContentIndex>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            let game_dir = std::env::var_os("TS4_GAME_DIR")
                .map(PathBuf::from)
                .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default();
            if !game_dir.is_dir() {
                return None;
            }
            Some(
                ContentIndex::build(&ContentConfig {
                    game_dir,
                    ..Default::default()
                })
                .expect("index installed game"),
            )
        })
        .as_ref()
}

#[test]
fn installed_catalog_hair_tones_and_sliders() -> Result<()> {
    let Some(index) = game() else {
        return Ok(());
    };
    let catalog = Catalog::build(index, 0)?;
    for gender in [AgeGender::FEMALE, AgeGender::MALE] {
        let rows = catalog.query(&CatalogQuery {
            kind: Some(ItemKind::Part),
            body_type: Some(BodyType::HAIR),
            age_gender: Some(AgeGender::YOUNG_ADULT | gender),
            species: Some(1),
            ..Default::default()
        });
        assert!(
            rows.len() >= 2000,
            "found {} Young Adult hair parts for {gender:?}",
            rows.len()
        );
    }
    for (kind, min) in [(ItemKind::SkinTone, 50), (ItemKind::Modifier, 100)] {
        let n = catalog
            .query(&CatalogQuery {
                kind: Some(kind),
                ..Default::default()
            })
            .len();
        assert!(n > min, "found {n} {kind:?} entries");
    }
    Ok(())
}

fn corpus<T>(ty: u32, label: &str, parse: fn(&[u8]) -> Result<T>) -> Result<()> {
    let Some(index) = game() else {
        return Ok(());
    };
    let (mut ok, mut failed) = (0usize, 0usize);
    for source in index.packages() {
        let pkg = Package::open(&source.package)?;
        for entry in pkg
            .entries()
            .iter()
            .filter(|e| !e.is_deleted() && e.key.rtype == ty)
        {
            match pkg.read(entry).and_then(|b| parse(&b)) {
                Ok(_) => ok += 1,
                Err(e) => {
                    failed += 1;
                    if failed <= 20 {
                        eprintln!("{} {}: {e:#}", source.package.display(), entry.key);
                    }
                }
            }
        }
    }
    println!("CORPUS {label}: ok={ok} failed={failed}");
    assert_eq!(failed, 0);
    assert!(ok > 0, "empty corpus");
    Ok(())
}
#[test]
#[ignore]
fn corpus_casp() -> Result<()> {
    corpus(rtype::CASP, "CASP", Casp::parse)
}
#[test]
#[ignore]
fn corpus_tone() -> Result<()> {
    corpus(rtype::TONE, "TONE", Tone::parse)
}
#[test]
#[ignore]
fn corpus_smod() -> Result<()> {
    corpus(rtype::SIM_MODIFIER, "SMOD", Smod::parse)
}
#[test]
#[ignore]
fn corpus_sculpt() -> Result<()> {
    corpus(rtype::SCULPT, "Sculpt", Sculpt::parse)
}
#[test]
#[ignore]
fn corpus_stbl() -> Result<()> {
    corpus(rtype::STBL, "STBL", parse_stbl)
}
