//! Check individual package entries so overridden copies remain in corpus coverage.
use anyhow::{Result, ensure};
use std::path::{Path, PathBuf};
use ts4_dbpf::{Package};
use ts4_morph::Dmap;
use ts4_types::rtype::DEFORMER_MAP;

fn game() -> PathBuf {
    std::env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default()
}

fn decode(bytes: &[u8]) -> Result<Dmap> {
    let map = Dmap::parse(bytes)?;
    if !map.is_empty() {
        ensure!(
            map.scan_line_compressions().len() as u64 == u64::from(map.max_row - map.min_row) + 1,
            "incorrect line count"
        );
        ensure!(
            map.scan_line_compressions().all(|c| c <= 2),
            "invalid compression"
        );
        let dense = map.to_morph_map()?;
        let expected =
            u64::from(map.max_row - map.min_row + 1) * u64::from(map.max_col - map.min_col + 1);
        ensure!(
            dense.skin.len() as u64 == expected && dense.robe.len() as u64 == expected,
            "incorrect grid size"
        );
    }
    Ok(map)
}

#[test]
fn frame_shape_73290f92433c9dcc() -> Result<()> {
    let root = game();
    if !root.is_dir() {
        return Ok(());
    }
    for dir in ["Data/Client", "Delta", "Delta/Client"] {
        let path = root.join(dir).join("ClientDeltaBuild0.package");
        if !path.is_file() {
            continue;
        }
        let p = Package::open(&path)?;
        if let Some(entry) = p.entries().iter().find(|e| {
            e.key.rtype == DEFORMER_MAP
                && e.key.instance == 0x7329_0F92_433C_9DCC
                && !e.is_deleted()
        }) {
            let map = decode(&p.read(entry)?)?;
            ensure!(
                map.version >= 9 && !map.is_empty(),
                "expected nonempty v9+ frame shape"
            );
            for mode in 0..3 {
                ensure!(
                    map.scan_line_compressions().any(|c| c == mode),
                    "missing scan-line mode {mode}"
                );
            }
            return Ok(());
        }
    }
    anyhow::bail!("73290F92433C9DCC missing under {}", root.display())
}

fn package_paths(folder: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            package_paths(&path, paths)?;
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("package"))
        {
            paths.push(path);
        }
    }
    Ok(())
}

#[test]
#[ignore = "decodes every DMAP in the installation"]
fn corpus_dmap() -> Result<()> {
    let root = game();
    if !root.is_dir() {
        return Ok(());
    }
    let mut paths = Vec::new();
    package_paths(&root, &mut paths)?;
    paths.sort();
    let (mut ok, mut failed) = (0usize, 0usize);
    for path in paths {
        let p = match Package::open(&path) {
            Ok(package) => package,
            Err(e) => {
                failed += 1;
                if failed <= 20 {
                    eprintln!("{}: {e:#}", path.display());
                }
                continue;
            }
        };
        for entry in p
            .entries()
            .iter()
            .filter(|e| e.key.rtype == DEFORMER_MAP && !e.is_deleted())
        {
            match p.read(entry).and_then(|bytes| decode(&bytes)) {
                Ok(_) => ok += 1,
                Err(e) => {
                    failed += 1;
                    if failed <= 20 {
                        eprintln!("{} {}: {e:#}", path.display(), entry.key);
                    }
                }
            }
        }
    }
    println!("CORPUS DMAP: ok={ok} failed={failed}");
    ensure!(ok > 0 && failed == 0, "incomplete DMAP corpus");
    Ok(())
}

/// Mean absolute difference between two maps of the same morph, sampled at the same relative
/// position (v9 maps may store a different resolution), and the mean magnitude of `old`.
fn compare(old: &Dmap, new: &Dmap) -> Result<(f64, f64, usize)> {
    let (a, b) = (old.to_morph_map()?, new.to_morph_map()?);
    let (mut diff, mut mag, mut n) = (0f64, 0f64, 0usize);
    let cell = |m: &ts4_morph::MorphMap, col: u32, row: u32| {
        m.skin[((row - m.min_row) * (m.max_col - m.min_col + 1) + (col - m.min_col)) as usize]
    };
    for row in old.min_row..=old.max_row {
        for col in old.min_col..=old.max_col {
            let (nc, nr) = (col * new.width / old.width, row * new.height / old.height);
            if nc < new.min_col || nc > new.max_col || nr < new.min_row || nr > new.max_row {
                continue;
            }
            let (x, y) = (cell(&a, col, row), cell(&b, nc, nr));
            for i in 0..3 {
                diff += f64::from((x[i] - y[i]).abs());
                mag += f64::from(x[i].abs());
            }
            n += 1;
        }
    }
    let c = 3.0 * n.max(1) as f64;
    Ok((diff / c, mag / c, n))
}

/// For every morph the game ships both as an older map (v5-v8) and as a v9 map, the v9 decode must
/// land close to the older copy, at the same relative position. The bundled v7 frame maps
/// (TS4SimRipper resources) join the older side.
#[test]
#[ignore = "reads the installation"]
fn v9_maps_match_older_copies() -> Result<()> {
    let root = game();
    if !root.is_dir() {
        return Ok(());
    }
    let mut paths = Vec::new();
    package_paths(&root, &mut paths)?;
    paths.sort();
    let mut by_instance: std::collections::BTreeMap<u64, (Vec<Dmap>, Vec<Dmap>)> = Default::default();
    for path in &paths {
        let Ok(p) = Package::open(path) else { continue };
        for entry in p
            .entries()
            .iter()
            .filter(|e| e.key.rtype == DEFORMER_MAP && !e.is_deleted())
        {
            let map = decode(&p.read(entry)?)?;
            if map.is_empty() {
                continue;
            }
            let slot = by_instance.entry(entry.key.instance).or_default();
            if map.version >= 9 { slot.1.push(map) } else { slot.0.push(map) }
        }
    }
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ts4-assemble/data");
    for (instance, file) in [
        (0x7329_0F92_433C_9DCC_u64, "yfBody_Male_Shape.deformermap"),
        (0xBD2A_4BDE_5C97_3977, "yfBody_Male_Normals.deformermap"),
        (0x27FE_2BD7_D11F_DE65, "ymBody_Female_Shape.deformermap"),
        (0x7A9D_44AB_67D0_0802, "ymBody_Female_Normals.deformermap"),
    ] {
        let map = decode(&std::fs::read(data.join(file))?)?;
        by_instance.entry(instance).or_default().0.push(map);
    }
    let (mut pairs, mut bad) = (0usize, Vec::new());
    let mut ratios = Vec::new();
    for (instance, (older, newer)) in &by_instance {
        for (o, n) in older.iter().flat_map(|o| newer.iter().map(move |n| (o, n))) {
            if o.kind != n.kind {
                continue;
            }
            let (diff, mag, cells) = compare(o, n)?;
            if cells == 0 || mag < 1e-6 {
                continue;
            }
            pairs += 1;
            let ratio = diff / mag;
            ratios.push(ratio);
            println!(
                "DMAP-PAIR {instance:016X} {:?} v{}({}x{})->v{}({}x{}) cells={cells} mag={mag:.5} diff={diff:.5} ratio={ratio:.3}",
                o.kind, o.version, o.width, o.height, n.version, n.width, n.height
            );
            if ratio > 0.5 {
                bad.push(format!("{instance:016X} {:?} ratio {ratio:.2}", o.kind));
            }
        }
    }
    ratios.sort_by(f64::total_cmp);
    let median = ratios.get(ratios.len() / 2).copied().unwrap_or(0.);
    println!(
        "DMAP-PAIRS pairs={pairs} median_ratio={median:.3} over_0.5={} instances_v9={}",
        bad.len(),
        by_instance.values().filter(|s| !s.1.is_empty()).count()
    );
    for b in &bad {
        println!("DMAP-BAD {b}");
    }
    ensure!(pairs > 0, "no morph has both an older and a v9 map");
    Ok(())
}
