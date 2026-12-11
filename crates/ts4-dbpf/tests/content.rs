use std::{fs, path::Path};
use tempfile::tempdir;
use ts4_dbpf::{ContentConfig, ContentIndex, Origin, Package, writer};
use ts4_types::ResourceKey;

fn key(group: u32, instance: u64) -> ResourceKey {
    ResourceKey::new(5, group, instance)
}

fn write(path: &Path, entries: &[(ResourceKey, Option<&[u8]>)]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = fs::File::create(path).unwrap();
    writer::write(&mut file, entries.iter().copied()).unwrap();
}

#[test]
fn three_packages_override_delete_and_restore() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let base = root.join("Data/Client/ClientFullBuild0.package");
    let delta = root.join("Data/Client/ClientDeltaBuild0.package");
    let mods = root.join("Mods");
    let custom = mods.join("set/hair.package");
    let a = key(0, 1);
    let b = key(7, 1);
    let c = key(9, 2);
    write(
        &base,
        &[
            (a, Some(b"base")),
            (b, Some(b"other group")),
            (c, Some(b"old")),
        ],
    );
    write(&delta, &[(a, Some(b"delta")), (b, None), (c, None)]);
    write(&custom, &[(c, Some(b"restored"))]);
    let cfg = ContentConfig {
        game_dir: root.into(),
        mods_dirs: vec![mods],
        cache_dir: Some(root.join("cache")),
        ..Default::default()
    };
    for _ in 0..2 {
        let index = ContentIndex::build(&cfg).unwrap();
        assert_eq!(index.len(), 2);
        assert_eq!(index.find_instance(5, 1), Some(a));
        assert_eq!(
            index.get_instance(5, 1).unwrap().as_deref(),
            Some(b"delta".as_slice())
        );
        assert_eq!(index.source(&a).unwrap().package, delta);
        assert_eq!(index.get(&c).unwrap().unwrap(), b"restored");
        assert_eq!(
            index.source(&c).unwrap().origin,
            Origin::Mod("set/hair.package".into())
        );
        assert!(index.get(&b).unwrap().is_none());
        assert_eq!(index.keys_of_type(5), vec![a, c]);
        assert_eq!(
            index
                .packages()
                .iter()
                .map(|s| &s.package)
                .collect::<Vec<_>>(),
            [&base, &delta, &custom]
        );
    }
    write(&custom, &[(b, Some(b"another revision"))]);
    let index = ContentIndex::build(&cfg).unwrap();
    assert_eq!(index.find_instance(5, 1), Some(b));
    assert!(index.source(&c).is_none());
    assert_eq!(index.get(&b).unwrap().unwrap(), b"another revision");
}

#[test]
fn discovery_respects_depth_pack_filters_and_mod_order() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let k = key(0, 1);
    let paths = [
        "Data/Simulation/a.package",
        "Delta/base.package",
        "EP01/ClientFullBuild0.package",
        "GP02/Data/Simulation/b.package",
        "Delta/EP01/direct.package",
        "GP02/Delta/patch.package",
        "Mods/a.package",
        "Mods/x/x/x/x/x/z.PACKAGE",
    ];
    for name in paths.iter().chain(
        [
            "FP01/full.package",
            "Delta/FP01/patch.package",
            "Mods/.hidden/n.package",
            "Mods/.skip.package",
            "Mods/x/x/x/x/x/x/too-deep.package",
        ]
        .iter(),
    ) {
        write(&root.join(name), &[(k, Some(name.as_bytes()))]);
    }
    let cfg = ContentConfig {
        game_dir: root.into(),
        mods_dirs: vec![root.join("Mods")],
        packs: Some(vec!["ep01".into(), "GP02".into()]),
        ..Default::default()
    };
    let index = ContentIndex::build(&cfg).unwrap();
    assert_eq!(
        index
            .packages()
            .into_iter()
            .map(|s| s.package)
            .collect::<Vec<_>>(),
        paths.map(|p| root.join(p))
    );
    assert_eq!(index.get(&k).unwrap().unwrap(), paths[7].as_bytes());
    let cfg = ContentConfig {
        extra_game_globs: vec!["*FullBuild?.package".into()],
        ..cfg
    };
    assert_eq!(ContentIndex::build(&cfg).unwrap().packages().len(), 3);
}

#[test]
fn package_find_returns_first_duplicate() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("dup.package");
    let k = key(42, 1);
    write(
        &path,
        &[(k, Some(b"first")), (k, Some(b"second")), (key(0, 2), None)],
    );
    let package = Package::open(&path).unwrap();
    assert_eq!(package.path(), path);
    assert_eq!(package.read(package.find(&k).unwrap()).unwrap(), b"first");
    assert!(package.read(&package.entries()[2]).is_err());
}
