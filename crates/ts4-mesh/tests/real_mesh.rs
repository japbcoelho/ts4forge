//! TS4SimRipper-format resources from the installed game. Fixtures retain the complete GEOM wrapper.
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use ts4_dbpf::{Package};
use ts4_mesh::{Bgeo, Bond, Geom, RegionMap, Rig};
use ts4_types::{ResourceKey, rtype};

fn game_dir() -> PathBuf {
    std::env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default()
}

#[test]
fn fixture_hair_top_head_roundtrips() -> Result<()> {
    // CASPs ymHair_SP01MediumWavyParted_Black, yfTop_SP01PanelsMetallic_MultiBlackGold, yfHead.
    // Each instance and group comes from the corresponding named part's key table.
    let fixtures = [
        (
            "hair.geom",
            "SP01/ClientFullBuild0.package",
            ResourceKey::new(rtype::GEOM, 0x0037_5109, 0xcd65_64c9_452b_4e2c),
            (12, 196, 197, 131, 0),
            0x68cb_e02f_112b_9299,
        ),
        (
            "top.geom",
            "SP01/ClientFullBuild0.package",
            ResourceKey::new(rtype::GEOM, 0x006d_9966, 0xb654_34a2_7879_77ca),
            (12, 634, 586, 559, 30),
            0xc2b8_44bc_12b2_2066,
        ),
        (
            "head.geom",
            "Data/Client/ClientDeltaBuild0.package",
            ResourceKey::new(rtype::GEOM, 0x00a9_e620, 0x3e68_f8b6_f44d_a2aa),
            (15, 96, 126, 59, 1),
            0x3e68_f8b6_f44d_a2aa,
        ),
    ];
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    for (name, package, key, counts, texture) in fixtures {
        let file = dir.join(name);
        let bytes = if file.is_file() {
            std::fs::read(file)?
        } else {
            let path = game_dir().join(package);
            if !path.is_file() {
                continue;
            }
            let pkg = Package::open(&path)?;
            pkg.read(
                pkg.find(&key)
                    .with_context(|| format!("missing {key} in {package}"))?,
            )?
        };
        let m = Geom::parse(&bytes)?;
        assert_eq!(
            (
                m.version,
                m.vertices.len(),
                m.faces.len(),
                m.uv_stitches.len(),
                m.slot_rays.len()
            ),
            counts
        );
        assert_eq!(
            m.param_texture(0x6cc0_fd85)
                .context("missing diffuse texture")?
                .instance,
            texture
        );
        let output = m.write()?;
        ensure!(bytes == output, "GEOM writer changed the game encoding");
        let reread = Geom::parse(&output)?;
        assert_eq!(m, reread);
        assert_eq!(m.layout, reread.layout);
    }
    Ok(())
}

fn instance(pkg: &Package, ty: u32, id: u64) -> Result<Vec<u8>> {
    let entry = pkg
        .entries()
        .iter()
        .find(|e| e.key.rtype == ty && e.key.instance == id && !e.is_deleted())
        .with_context(|| format!("missing {ty:08X}:{id:016X} in {}", pkg.path().display()))?;
    pkg.read(entry)
}

#[test]
fn real_base_rig_bond_bgeo_and_region() -> Result<()> {
    let game = game_dir();
    if !game.is_dir() {
        return Ok(());
    }
    let pkg = Package::open(&game.join("Data/Client/ClientFullBuild0.package"))?;
    let rig = Rig::parse(&instance(&pkg, rtype::RIG, 0x1b3a_2177_4cd0_5612)?)?;
    assert_eq!(rig.bones.len(), 5);
    let bond = Bond::parse(&instance(&pkg, rtype::BONE_DELTA, 0x92e2_5a9c_4759_8763)?)?;
    assert_eq!(bond.adjustments.len(), 53);
    assert_eq!(bond.adjustments[0].bone_hash, 0x4f8a_24be);
    let bgeo = Bgeo::parse(&instance(
        &pkg,
        rtype::BLEND_GEOMETRY,
        0x6b7c_8ffa_fd09_161d,
    )?)?;
    assert_eq!(bgeo.lods.len(), 4);
    for (lod, (lo, hi)) in
        bgeo.lods
            .iter()
            .zip([(0, 0x996), (0xba2, 0xe24), (0xe24, 0xf90), (0xf90, 0x106b)])
    {
        assert!(
            !lod.deltas.is_empty() && lod.deltas.iter().all(|(id, _, _)| (lo..hi).contains(id))
        );
    }
    let map = RegionMap::parse(&instance(&pkg, rtype::REGION_MAP, 0x0fc9_7df0_3673_fc4a)?)?;
    assert_eq!(map.entries.len(), 3);
    let (region, layer, replace, keys) = &map.entries[0];
    assert_eq!((*region, *layer, *replace, keys.len()), (2, 300., false, 4));
    assert_eq!(keys[0].instance, 0x0fc9_7df0_3673_fc4a);
    assert_eq!(keys[0].rtype, rtype::GEOM);
    Ok(())
}

#[test]
fn real_pack_versions_13_and_14() -> Result<()> {
    let game = game_dir();
    if !game.is_dir() {
        return Ok(());
    }
    for (pack, id, version) in [
        ("EP03", 0xdfc0_e40d_3413_d1a0, 13),
        ("EP04", 0xf7c6_002f_dd55_21cc, 14),
    ] {
        let path = game.join(pack).join("ClientFullBuild0.package");
        if !path.is_file() {
            continue;
        } // Both expansion packs are optional.
        let pkg = Package::open(&path)?;
        let raw = instance(&pkg, rtype::GEOM, id)?;
        let g = Geom::parse(&raw)?;
        assert_eq!(g.version, version);
        assert_eq!(Geom::parse(&g.write()?)?, g);
    }
    Ok(())
}

fn packages(dir: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let ty = entry.file_type()?;
        if ty.is_dir() {
            packages(&path, paths)?;
        } else if ty.is_file()
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("package"))
        {
            paths.push(path);
        }
    }
    Ok(())
}

fn corpus<T>(name: &str, ty: u32, parse: impl Fn(&[u8]) -> Result<T>) -> Result<()> {
    let game = game_dir();
    if !game.is_dir() {
        return Ok(());
    }
    let mut paths = Vec::new();
    packages(&game, &mut paths)?;
    paths.sort();
    let (mut ok, mut failed) = (0usize, 0usize);
    for path in paths {
        let pkg = match Package::open(&path) {
            Ok(pkg) => pkg,
            Err(err) => {
                failed += 1;
                if failed <= 20 {
                    eprintln!("{name} {}: unreadable package: {err:#}", path.display());
                }
                continue;
            }
        };
        for e in pkg
            .entries()
            .iter()
            .filter(|e| e.key.rtype == ty && !e.is_deleted())
        {
            match pkg.read(e).and_then(|raw| parse(&raw)) {
                Ok(_) => ok += 1,
                Err(err) => {
                    failed += 1;
                    if failed <= 20 {
                        eprintln!("{name} {} {}: {err:#}", e.key, path.display());
                    }
                }
            }
        }
    }
    println!("CORPUS {name}: ok={ok} failed={failed}");
    ensure!(ok + failed > 0, "no {name} resources found");
    ensure!(failed == 0, "{failed} {name} resources failed");
    Ok(())
}

#[test]
#[ignore]
fn corpus_geom() -> Result<()> {
    corpus("GEOM", rtype::GEOM, Geom::parse)
}
#[test]
#[ignore]
fn corpus_rig() -> Result<()> {
    corpus("RIG", rtype::RIG, Rig::parse)
}
#[test]
#[ignore]
fn corpus_bond() -> Result<()> {
    corpus("BOND", rtype::BONE_DELTA, Bond::parse)
}
#[test]
#[ignore]
fn corpus_bgeo() -> Result<()> {
    corpus("BGEO", rtype::BLEND_GEOMETRY, Bgeo::parse)
}
#[test]
#[ignore]
fn corpus_rmap() -> Result<()> {
    corpus("RMAP", rtype::REGION_MAP, RegionMap::parse)
}
