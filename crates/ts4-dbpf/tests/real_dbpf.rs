use std::{
    env,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use ts4_dbpf::{ContentConfig, ContentIndex, Origin, Package};
use ts4_types::rtype;

fn game() -> Option<ContentConfig> {
    let dir = env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default();
    dir.is_dir().then_some(ContentConfig {
        game_dir: dir,
        ..Default::default()
    })
}
fn filename(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

#[test]
fn real_resource_types_and_delta_override() {
    let Some(cfg) = game() else { return };
    let index = ContentIndex::build(&cfg).unwrap();
    for kind in [rtype::CASP, rtype::GEOM, rtype::DEFORMER_MAP, rtype::TONE] {
        assert!(
            !index.keys_of_type(kind).is_empty(),
            "missing type {kind:08X}"
        );
    }
    let client = std::path::absolute(&cfg.game_dir)
        .unwrap()
        .join("Data/Client");
    for s in index.packages() {
        if s.origin != Origin::BaseGame
            || s.package.parent() != Some(client.as_path())
            || !filename(&s.package).contains("FullBuild")
        {
            continue;
        }
        let full = Package::open(&s.package).unwrap();
        for e in full.entries().iter().filter(|e| !e.is_deleted()) {
            let Some(winner) = index.source(&e.key) else {
                continue;
            };
            if !filename(&winner.package).contains("DeltaBuild") {
                continue;
            }
            let delta = Package::open(&winner.package).unwrap();
            let expected = delta.read(delta.find(&e.key).unwrap()).unwrap();
            if full.read(e).unwrap() == expected {
                continue;
            }
            assert_eq!(index.get(&e.key).unwrap().unwrap(), expected);
            return;
        }
    }
    panic!("no delta winner also present in a base full build");
}

#[test]
#[ignore = "reads every physical resource of every installed game package"]
fn corpus_read_all() {
    let Some(cfg) = game() else { return };
    let mut ok = 0u64;
    let mut failed = 0u64;
    let mut failure = |path: &Path, key: String, e: anyhow::Error| {
        failed += 1;
        if failed <= 20 {
            eprintln!("{} {key}: {e:#}", path.display());
        }
    };
    for src in cfg.discover_packages().unwrap() {
        match Package::open(&src.package) {
            Ok(pkg) => {
                for e in pkg.entries() {
                    if e.is_deleted() {
                        continue;
                    }
                    match pkg.read(e) {
                        Ok(_) => ok += 1,
                        Err(err) => failure(pkg.path(), e.key.to_string(), err),
                    }
                }
            }
            Err(err) => failure(&src.package, "<index>".into(), err),
        }
    }
    eprintln!("CORPUS DBPF: ok={ok} failed={failed}");
    assert_eq!(failed, 0);
}

#[test]
#[ignore = "measures cold and warm build on the installed game"]
fn real_cache_build_budget() {
    let Some(mut cfg) = game() else { return };
    let cache = tempfile::tempdir().unwrap();
    cfg.cache_dir = Some(cache.path().into());
    let start = Instant::now();
    let index = ContentIndex::build(&cfg).unwrap();
    let cold = start.elapsed();
    let len = index.len();
    drop(index);
    let start = Instant::now();
    let index = ContentIndex::build(&cfg).unwrap();
    let warm = start.elapsed();
    assert_eq!(index.len(), len);
    eprintln!("DBPF {len} winning resources, cold {cold:?}, warm {warm:?}");
    assert!(cold < Duration::from_secs(60));
    assert!(warm < Duration::from_secs(2));
}
