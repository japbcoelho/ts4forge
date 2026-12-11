//! Real pixel expectations come from the installed mip headers, endpoint,
//! selector, mask and LRLE palette bytes. All package access uses Package.
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use ts4_dbpf::Package;
use ts4_image::{TextureFormat, decode, decode_rles_planes, detect};
use ts4_types::rtype;

fn game() -> Option<PathBuf> {
    let dir = std::env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default();
    dir.is_dir().then_some(dir)
}

fn fixture(game: &Path, pkg: &str, ty: u32, id: u64) -> Result<Vec<u8>> {
    let p = Package::open(&game.join("Data/Client").join(pkg))?;
    let e = p
        .entries()
        .iter()
        .find(|e| !e.is_deleted() && e.key.rtype == ty && e.key.instance == id)
        .with_context(|| format!("missing {ty:08X}:{id:016X} in {pkg}"))?;
    p.read(e)
}

#[test]
fn real_skin_rle2() -> Result<()> {
    let Some(dir) = game() else { return Ok(()) };
    // SkinBlender.cs, young adult male neutral detail.
    let bytes = fixture(
        &dir,
        "ClientFullBuild8.package",
        rtype::RLE2,
        0x58F8275474E1AE00,
    )?;
    assert_eq!(detect(&bytes), Some(TextureFormat::Rle2));
    let img = decode(&bytes)?;
    assert_eq!((img.width, img.height), (1024, 2048));
    assert_eq!(img.pixel(0, 0), [252, 252, 252, 255]);
    Ok(())
}

#[test]
fn real_shoe_dst5() -> Result<()> {
    let Some(dir) = game() else { return Ok(()) };
    // Referenced by ymShoes_Ankle... CASP instance CEC.
    let bytes = fixture(
        &dir,
        "ClientFullBuild7.package",
        rtype::DDS,
        0xF79C8C72F0951ECD,
    )?;
    assert_eq!(detect(&bytes), Some(TextureFormat::Dst));
    let img = decode(&bytes)?;
    assert_eq!((img.width, img.height), (1024, 512));
    assert_eq!(img.pixel(0, 0), [132, 132, 132, 132]);
    Ok(())
}

#[test]
fn real_rles_mask() -> Result<()> {
    let Some(dir) = game() else { return Ok(()) };
    let bytes = fixture(
        &dir,
        "ClientFullBuild6.package",
        rtype::RLES,
        0xAA8ABE0D9B1B5879,
    )?;
    let (main, mask) = decode_rles_planes(&bytes)?;
    let mask = mask.context("missing RLES mask")?;
    assert_eq!((main.width, main.height), (512, 1024));
    // 16383 + 67 skipped blocks; first explicit block stores 0x92 in its final texel.
    assert_eq!(mask.pixel(267, 515), [146, 146, 146, 255]);
    Ok(())
}

#[test]
fn real_lrle_legacy_and_palette() -> Result<()> {
    let Some(dir) = game() else { return Ok(()) };
    for (pkg, id, x, y, expected) in [
        (
            "ClientDeltaBuild6.package",
            0x8D8B43462E5163C0,
            407,
            687,
            [32, 77, 53, 1],
        ),
        (
            "ClientDeltaBuild7.package",
            0x0545A4DC8D17CAAD,
            462,
            587,
            [215, 215, 215, 1],
        ),
    ] {
        let bytes = fixture(&dir, pkg, rtype::LRLE, id)?;
        assert_eq!(detect(&bytes), Some(TextureFormat::Lrle));
        let img = decode(&bytes)?;
        assert_eq!((img.width, img.height), (1024, 2048));
        assert_eq!(img.pixel(x, y), expected);
    }
    Ok(())
}

#[test]
fn real_png_resource() -> Result<()> {
    let Some(dir) = game() else { return Ok(()) };
    let bytes = fixture(
        &dir,
        "ClientFullBuild0.package",
        rtype::PNG_IMAGE,
        0xDA57DE012D0207B4,
    )?;
    assert_eq!(detect(&bytes), Some(TextureFormat::Png));
    let img = decode(&bytes)?;
    assert_eq!((img.width, img.height), (640, 640));
    Ok(())
}

fn packages(root: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            packages(&entry.path(), files)?;
        } else if ty.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("package"))
        {
            files.push(entry.path());
        }
    }
    Ok(())
}

fn thumbnail(ty: u32) -> bool {
    // LlamaLogic.Packages ResourceType.cs, TS4 translucent JPEG family.
    matches!(
        ty,
        rtype::CAS_THUMBNAIL
            | rtype::THUMBNAIL
            | 0xab19bcba
            | 0xbd491726
            | 0xd33c281e
            | 0x3c2a8647
            | 0x0d338a3a
            | 0x8e71065d
            | 0xb67673a2
            | 0x0119b36d
            | 0xcd9de247
            | 0x3bd45407
            | 0x9c925813
            | 0xa1ff2fc4
            | 0xf8e1457a
            | 0x0f
            | 0x10
            | 0x12..=0x15
    )
}

#[test]
#[ignore = "decodes all installed game textures"]
fn corpus_textures() -> Result<()> {
    let Some(dir) = game() else { return Ok(()) };
    let mut files = Vec::new();
    packages(&dir, &mut files)?;
    files.sort();
    let (mut ok, mut failed, mut jpeg, mut lrle_thumbnails) = (0u64, 0u64, 0u64, 0u64);
    for path in files {
        let p = Package::open(&path).with_context(|| path.display().to_string())?;
        for entry in p.entries() {
            let ty = entry.key.rtype;
            let thumb = thumbnail(ty);
            if entry.is_deleted()
                || !(thumb
                    || matches!(
                        ty,
                        rtype::RLE2
                            | rtype::RLES
                            | rtype::DDS
                            | rtype::DDS_UNCOMPRESSED
                            | rtype::LRLE
                            | rtype::PNG_IMAGE
                            | 0x2f7d0006
                            | 0x2ad195f2
                    ))
            {
                continue;
            }
            let result = (|| -> Result<()> {
                let bytes = p.read(entry)?;
                if thumb && bytes.starts_with(&[0xff, 0xd8, 0xff]) {
                    jpeg += 1;
                    return Ok(());
                }
                let format = detect(&bytes).context("unknown texture signature")?;
                let image = if format == TextureFormat::Rles {
                    let (main, mask) = decode_rles_planes(&bytes)?;
                    let mask = mask.context("missing RLES mask")?;
                    ensure!(
                        (main.width, main.height) == (mask.width, mask.height),
                        "mask dimensions differ"
                    );
                    main
                } else {
                    decode(&bytes)?
                };
                ensure!(
                    image.width > 0
                        && image.height > 0
                        && image.data.len() == image.width as usize * image.height as usize * 4,
                    "bad RGBA dimensions"
                );
                if thumb && format == TextureFormat::Lrle {
                    lrle_thumbnails += 1;
                }
                ok += 1;
                Ok(())
            })();
            if let Err(err) = result {
                failed += 1;
                if failed <= 20 {
                    eprintln!("{} {}: {err:#}", path.display(), entry.key);
                }
            }
        }
    }
    println!("CORPUS texture: ok={ok} failed={failed}");
    println!(
        "JPEG thumbnails outside decoder scope: {jpeg}; LRLE thumbnails decoded: {lrle_thumbnails}"
    );
    ensure!(
        ok > 0 && failed == 0,
        "texture corpus has {failed} failures and {ok} decoded images"
    );
    Ok(())
}

#[test]
fn real_uncompressed_dds() -> Result<()> {
    let Some(dir) = game() else { return Ok(()) };
    let bytes = fixture(
        &dir,
        "ClientFullBuild6.package",
        rtype::DDS_UNCOMPRESSED,
        0x9DAE380C85D28E27,
    )?;
    let img = decode(&bytes)?;
    assert_eq!((img.width, img.height), (1024, 2048));
    assert_eq!(img.pixel(0, 0), [61, 45, 35, 255]);
    Ok(())
}
