//! Package discovery follows TS4SimRipper GameFileHandler.cs and the frozen ts4forge override order.
use crate::{ContentConfig, Origin, Result, SourceInfo};
use anyhow::Context;
use glob::{MatchOptions, Pattern};
use std::{fs, path::Path};
use walkdir::WalkDir;

fn pack_name(name: &str) -> bool {
    let name = name.as_bytes();
    name.len() > 2
        && [b"EP", b"GP", b"SP", b"FP"]
            .iter()
            .any(|p| name[..2].eq_ignore_ascii_case(*p))
}

fn allowed(cfg: &ContentConfig, name: &str) -> bool {
    cfg.packs
        .as_ref()
        .is_none_or(|packs| packs.iter().any(|p| p.eq_ignore_ascii_case(name)))
}

fn walk(
    root: &Path,
    max_depth: usize,
    mods: bool,
    mut visit: impl FnMut(&Path) -> Result<()>,
) -> Result<()> {
    if !root.try_exists()? {
        return Ok(());
    }
    for entry in WalkDir::new(root)
        .follow_links(true)
        .max_depth(max_depth)
        .into_iter()
        .filter_entry(|e| {
            !mods || e.depth() == 0 || !e.file_name().as_encoded_bytes().starts_with(b".")
        })
    {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type().is_file()
            && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("package"))
        {
            visit(path)?;
        }
    }
    Ok(())
}

pub(crate) fn discover(cfg: &ContentConfig) -> Result<Vec<SourceInfo>> {
    let mut paths = Vec::new();
    let globs = cfg
        .extra_game_globs
        .iter()
        .map(|p| Pattern::new(p))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let opts = MatchOptions {
        case_sensitive: false,
        require_literal_separator: false,
        require_literal_leading_dot: false,
    };
    let mut game_file = |path: &Path, pack: Option<&str>, delta: bool| {
        let name = path.file_name().unwrap().to_string_lossy();
        if !globs.is_empty() && !globs.iter().any(|p| p.matches_with(&name, opts)) {
            return Ok(());
        }
        let delta = delta || name.to_ascii_lowercase().contains("delta");
        let priority = u8::from(pack.is_some()) * 2 + u8::from(delta);
        let origin = pack.map_or(Origin::BaseGame, |p| Origin::Pack(p.into()));
        paths.push((
            priority,
            SourceInfo {
                package: path.into(),
                origin,
            },
        ));
        Ok(())
    };

    if !cfg.game_dir.as_os_str().is_empty() {
        let game = std::path::absolute(&cfg.game_dir)?;
        let dirs = fs::read_dir(&game)
            .with_context(|| format!("listing game folder {}", game.display()))?;
        for folder in ["Data/Client", "Data/Simulation"] {
            walk(&game.join(folder), usize::MAX, false, |p| {
                game_file(p, None, false)
            })?;
        }
        let delta = game.join("Delta");
        walk(&delta, usize::MAX, false, |p| {
            let first = p
                .strip_prefix(&delta)?
                .components()
                .next()
                .and_then(|c| c.as_os_str().to_str());
            let pack = first.filter(|s| pack_name(s) && p.parent() != Some(delta.as_path()));
            if pack.is_none_or(|s| allowed(cfg, s)) {
                game_file(p, pack, true)?;
            }
            Ok(())
        })?;
        for dir in dirs {
            let dir = dir?;
            let name = dir.file_name();
            let Some(pack) = name.to_str().filter(|s| pack_name(s) && allowed(cfg, s)) else {
                continue;
            };
            let root = dir.path();
            if !root.is_dir() {
                continue;
            }
            walk(&root, 1, false, |p| game_file(p, Some(pack), false))?;
            for folder in ["Data/Client", "Data/Simulation", "Delta"] {
                walk(&root.join(folder), usize::MAX, false, |p| {
                    game_file(p, Some(pack), folder == "Delta")
                })?;
            }
        }
    }
    for root in &cfg.mods_dirs {
        let root = std::path::absolute(root)?;
        walk(&root, 6, true, |p| {
            let origin = Origin::Mod(p.strip_prefix(&root)?.to_owned());
            paths.push((
                4,
                SourceInfo {
                    package: p.into(),
                    origin,
                },
            ));
            Ok(())
        })?;
    }
    paths.sort_by(|a, b| (a.0, &a.1.package).cmp(&(b.0, &b.1.package)));
    paths.dedup_by(|a, b| a.0 == b.0 && a.1.package == b.1.package);
    Ok(paths.into_iter().map(|(_, s)| s).collect())
}
