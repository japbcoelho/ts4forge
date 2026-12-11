#[path = "../src/thumbnail.rs"]
mod thumbnail;

use anyhow::{Context, Result};
use std::path::PathBuf;
use ts4_dbpf::{ContentConfig, ContentIndex, Package};
use ts4_types::rtype::{CAS_THUMBNAIL, THUMBNAIL};

fn game() -> Option<PathBuf> {
    let path = std::env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default();
    path.is_dir().then_some(path)
}

#[test]
fn cas_thumbnail_has_opacity() -> Result<()> {
    let Some(game) = game() else {
        return Ok(());
    };
    let package = Package::open(&game.join("Data/Client/thumbnails.package"))?;
    let entry = package
        .entries()
        .iter()
        .find(|e| e.key.rtype == CAS_THUMBNAIL && e.key.instance == 0x1F1BE && !e.is_deleted())
        .context("missing reference CAS thumbnail")?;
    let img = thumbnail::decode(&package.read(entry)?)?;
    assert!(img.width > 0 && img.height > 0);
    assert!(img.data.chunks_exact(4).any(|p| p[3] < 255));
    assert!(img.data.chunks_exact(4).any(|p| p[3] > 0));
    Ok(())
}

#[test]
#[ignore = "decodes every installed winning CAS and Sim thumbnail"]
fn corpus_thumbnails() -> Result<()> {
    let Some(game_dir) = game() else {
        return Ok(());
    };
    let index = ContentIndex::build(&ContentConfig {
        game_dir,
        ..Default::default()
    })?;
    let mut ok = 0;
    let mut failed = 0;
    for ty in [CAS_THUMBNAIL, THUMBNAIL] {
        for key in index.keys_of_type(ty) {
            match index
                .get(&key)
                .and_then(|bytes| thumbnail::decode(&bytes.context("missing thumbnail")?))
            {
                Ok(_) => ok += 1,
                Err(error) => {
                    if failed < 20 {
                        eprintln!("{key}: {error:#}");
                    }
                    failed += 1;
                }
            }
        }
    }
    println!("CORPUS thumbnail: ok={ok} failed={failed}");
    assert_eq!(failed, 0);
    Ok(())
}
