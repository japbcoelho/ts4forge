use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use ts4_assemble::{AssembleOptions, Assembler};
use ts4_dbpf::{ContentConfig, ContentIndex};
use ts4_image::{Rgba8Image, read_png, write_png};
use ts4_texture::{Compositor, TextureOptions, pelt};

fn game_index() -> Result<Option<ContentIndex>> {
    let game_dir = std::env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default();
    if !game_dir.is_dir() {
        return Ok(None);
    }
    let cfg = ContentConfig {
        game_dir,
        ..Default::default()
    };
    Ok(Some(ContentIndex::build(&cfg)?))
}

#[test]
fn eric_lewis_diffuse_matches_golden() -> Result<()> {
    let Some(index) = game_index()? else {
        return Ok(());
    };
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let listings = ts4_sim::read_save(&data.join("saves-newgame.save"))?;
    let eric = &listings
        .iter()
        .find(|s| s.index == 1)
        .context("missing Sim #1")?
        .sim;
    ensure!(
        eric.first_name == "Eric" && eric.last_name == "Lewis",
        "unexpected Sim #1"
    );
    let gpu = ts4_gpu::Gpu::new()?;
    let morph = ts4_morph::MorphEngine::new(&gpu)?;
    let catalog = ts4_cas::Catalog::build(&index, 0)?;
    let assembled =
        Assembler::new(&index, &catalog, &morph)?.assemble(eric, &AssembleOptions::default())?;
    let textures =
        Compositor::new(&gpu)?.composite(&index, &assembled, &TextureOptions::default())?;
    assert_eq!(textures.part_material.len(), assembled.parts.len());
    for (part, &id) in assembled.parts.iter().zip(&textures.part_material) {
        assert!(id < textures.materials.len());
        if part.own_texture_space {
            assert!(id > 0 && textures.materials[id].alpha);
        }
    }
    let golden = read_png(&data.join("golden/simripper/out/0001_Eric_Lewis_diffuse.png"))?;
    let actual = &textures
        .materials
        .first()
        .context("missing body atlas")?
        .diffuse;
    check_diff(actual, &golden)
}

fn check_diff(actual: &Rgba8Image, golden: &Rgba8Image) -> Result<()> {
    let mut sums = [0u64; 4];
    let mut diff = Rgba8Image::new(golden.width, golden.height, [0; 4]);
    for y in 0..golden.height {
        for x in 0..golden.width {
            let a = if x < actual.width && y < actual.height {
                actual.pixel(x, y)
            } else {
                [0; 4]
            };
            let g = golden.pixel(x, y);
            let d = std::array::from_fn::<_, 4, _>(|c| a[c].abs_diff(g[c]));
            for (sum, delta) in sums.iter_mut().zip(d) {
                *sum += u64::from(delta);
            }
            // Show an alpha mismatch even where both RGB planes are black.
            diff.put(x, y, [d[0].max(d[3]), d[1].max(d[3]), d[2].max(d[3]), 255]);
        }
    }
    let means = sums.map(|s| s as f64 / (f64::from(golden.width) * f64::from(golden.height)));
    if actual.width != golden.width
        || actual.height != golden.height
        || means.iter().any(|&v| v >= 8.)
    {
        let path = PathBuf::from(format!(
            "/tmp/ts4forge-eric-diff-{}.png",
            std::process::id()
        ));
        write_png(&diff, &path)?;
        anyhow::bail!(
            "Sim #1 diffuse {}x{}, reference {}x{}, RGBA mean absolute errors {means:?} / 255; diff {}",
            actual.width,
            actual.height,
            golden.width,
            golden.height,
            path.display()
        );
    }
    Ok(())
}

#[test]
#[ignore]
fn corpus_pelt_layers() -> Result<()> {
    let Some(index) = game_index()? else {
        return Ok(());
    };
    let mut ok = 0;
    let mut failed = 0;
    for source in index.packages() {
        let package = ts4_dbpf::Package::open(&source.package)?;
        for entry in package
            .entries()
            .iter()
            .filter(|e| e.key.rtype == ts4_types::rtype::PELT_LAYER && !e.is_deleted())
        {
            match package.read(entry).and_then(|b| pelt::mask_instance(&b)) {
                Ok(_) => ok += 1,
                Err(e) => {
                    failed += 1;
                    if failed <= 20 {
                        eprintln!("{} {} {e:#}", source.package.display(), entry.key);
                    }
                }
            }
        }
    }
    println!("CORPUS PeltLayer: ok={ok} failed={failed}");
    ensure!(failed == 0, "{failed} invalid pelts");
    Ok(())
}
