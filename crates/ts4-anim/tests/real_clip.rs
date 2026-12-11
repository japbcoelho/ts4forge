use anyhow::{Context, Result, ensure};
use std::collections::HashMap;
use std::path::PathBuf;
use ts4_anim::{CLIP_TYPE, parse_clip, parse_clip_info};
use ts4_dbpf::{ContentConfig, ContentIndex, Package};
use ts4_types::{Age, ResourceKey, Species};

fn game() -> PathBuf {
    std::env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default()
}

#[test]
fn twenty_named_game_clips() -> Result<()> {
    let root = game();
    if !root.is_dir() {
        return Ok(());
    }
    let mut packages = HashMap::new();
    let mut count = 0;
    for line in include_str!("data/clips.tsv").lines() {
        let row: Vec<_> = line.split('\t').collect();
        let path = root.join(row[0]);
        if !path.is_file() && row[0].starts_with("EP04/") {
            continue;
        }
        if !packages.contains_key(row[0]) {
            packages.insert(row[0], Package::open(&path)?);
        }
        let p = &packages[row[0]];
        let id = u64::from_str_radix(row[1], 16)?;
        let entry = p
            .entries()
            .iter()
            .find(|e| e.key.rtype == CLIP_TYPE && e.key.instance == id)
            .context("missing fixture resource")?;
        let bytes = p.read(entry)?;
        let clip = parse_clip(entry.key, &bytes)?;
        let info = parse_clip_info(entry.key, &bytes)?;
        assert_eq!(info.name, row[2]);
        assert_eq!(clip.info.name, info.name);
        assert_eq!(info.frame_count, row[3].parse::<u32>()?);
        assert!((info.duration - row[4].parse::<f32>()?).abs() < 1e-5);
        assert!((info.fps - 30.).abs() < 1e-4);
        match info.name.as_str() {
            "c_facialOverlay_happy_01_x" => assert!(info.facial),
            "a2cd_soc_T_friendly_sniffHand_y" => {
                assert_eq!((info.species, info.ages), (Species::Dog, vec![Age::Child]))
            }
            "cd2al_soc_T_play_loop1_y" => assert_eq!(info.species, Species::LittleDog),
            "a2o_treadMill_idle_medEnergy_treadMill" => assert!(info.ages.is_empty()),
            _ => {}
        }
        count += 1;
    }
    if root.join("EP04/ClientFullBuild0.package").exists() {
        assert_eq!(count, 20);
    }
    Ok(())
}

#[test]
fn bundled_toddler_and_object() -> Result<()> {
    for (id, age) in [
        (0x3CA03B41D1B25315, Some(Age::Toddler)),
        (0x2260C56FB67CE40D, None),
    ] {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/{id:016X}.bin"));
        let blob = match std::fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        let clip = parse_clip(ResourceKey::new(CLIP_TYPE, 0, id), &blob)?;
        assert_eq!(clip.info.ages.first().copied(), age);
    }
    Ok(())
}

fn corpus(label: &str, full: bool) -> Result<()> {
    let root = game();
    if !root.is_dir() {
        return Ok(());
    }
    let idx = ContentIndex::build(&ContentConfig {
        game_dir: root,
        ..Default::default()
    })?;
    let (mut ok, mut failed) = (0, 0);
    for key in idx.keys_of_type(CLIP_TYPE) {
        let result = (|| -> Result<()> {
            let bytes = idx.get(&key)?.context("indexed CLIP missing")?;
            if full {
                parse_clip(key, &bytes)?;
            } else {
                parse_clip_info(key, &bytes)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            failed += 1;
            if failed <= 20 {
                eprintln!("{key} {e:#}");
            }
        } else {
            ok += 1;
        }
    }
    println!("CORPUS {label}: ok={ok} failed={failed}");
    ensure!(ok > 0 && failed == 0, "corpus incomplete");
    Ok(())
}
#[test]
#[ignore]
fn corpus_clip_info() -> Result<()> {
    corpus("clip_info", false)
}
#[test]
#[ignore]
fn corpus_clip_decode() -> Result<()> {
    corpus("clip_decode", true)
}
