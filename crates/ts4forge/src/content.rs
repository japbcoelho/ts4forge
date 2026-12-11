use crate::Global;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use ts4_cas::Catalog;
use ts4_dbpf::{ContentConfig, ContentIndex, Origin};

pub fn lock(path: &Path) -> Result<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.lock()
        .with_context(|| format!("lock {}", path.display()))?;
    Ok(file)
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.persist(path)
        .with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

pub fn cache_dir(g: &Global) -> Result<PathBuf> {
    match &g.cache {
        Some(path) => Ok(path.clone()),
        None => ts4_dbpf::locate::cache_dir().context("no cache folder found: pass --cache DIR"),
    }
}

/// The game folder from --game or [`ts4_dbpf::locate::game_dir`].
pub fn game_dir(g: &Global) -> Result<PathBuf> {
    let dir = match &g.game {
        Some(dir) => dir.clone(),
        None => ts4_dbpf::locate::game_dir().context(
            "The Sims 4 was not found: pass --game DIR, set TS4_GAME_DIR or write `game` in the config file",
        )?,
    };
    anyhow::ensure!(
        ts4_dbpf::locate::is_game_dir(&dir),
        "{} is not a The Sims 4 folder (no Data/Client inside)",
        dir.display()
    );
    Ok(dir)
}

/// The game data folder from --docs or [`ts4_dbpf::locate::docs_dir`], if any.
pub fn docs_dir(g: &Global) -> Option<PathBuf> {
    g.docs.clone().or_else(ts4_dbpf::locate::docs_dir)
}

pub fn index(g: &Global) -> Result<ContentIndex> {
    let cache_dir = cache_dir(g)?;
    fs::create_dir_all(&cache_dir)?;
    let game = game_dir(g)?;
    let mods_dirs = if g.no_mods {
        vec![]
    } else if g.mods.is_empty() {
        docs_dir(g).map(|d| d.join("Mods")).into_iter().collect()
    } else {
        g.mods.clone()
    };
    if g.verbose > 0 {
        eprintln!(
            "Indexing {} with {} mods directories",
            game.display(),
            mods_dirs.len()
        );
    }
    let _guard = lock(&cache_dir.join("index.lock"))?;
    ContentIndex::build(&ContentConfig {
        game_dir: game,
        mods_dirs,
        cache_dir: Some(cache_dir),
        ..Default::default()
    })
}

pub fn summary(index: &ContentIndex) -> Result<Value> {
    let packages = index.packages();
    let mut counts = BTreeMap::<String, usize>::new();
    for package in &packages {
        let source = match &package.origin {
            Origin::BaseGame => "base",
            Origin::Pack(name) => name.as_str(),
            Origin::Mod(_) => "mods",
        };
        *counts.entry(source.into()).or_default() += 1;
    }
    Ok(json!({"resources":index.len(),"packages":packages.len(),"packages_by_origin":counts}))
}

pub fn package_manifest(index: &ContentIndex) -> Result<Vec<u8>> {
    let mut packages = Vec::new();
    for package in index.packages() {
        let path = package.package.canonicalize()?;
        let metadata = fs::metadata(&path)?;
        packages.push((
            path,
            package.origin,
            metadata.len(),
            metadata
                .modified()?
                .duration_since(UNIX_EPOCH)?
                .as_nanos()
                .to_string(),
        ));
    }
    // Preserve override order and origin. A different mods root can change catalog labels.
    Ok(serde_json::to_vec(&(1, 0, packages))?)
}

pub fn fingerprint(manifest: &[u8]) -> String {
    use std::hash::{DefaultHasher, Hasher};
    let mut hash = DefaultHasher::new();
    hash.write(manifest);
    format!("{:016x}", hash.finish())
}

pub fn catalog(index: &ContentIndex, verbose: u8) -> Result<Catalog> {
    let dir = index
        .config()
        .cache_dir
        .as_ref()
        .context("missing catalog cache path")?;
    let _guard = lock(&dir.join("catalog.lock"))?;
    let path = dir.join("catalog.bin");
    let manifest = dir.join("catalog-packages.json");
    let expected = package_manifest(index)?;
    if fs::read(&manifest).ok().as_ref() == Some(&expected) {
        if let Ok(catalog) = Catalog::load(&path) {
            return Ok(catalog);
        }
    }
    if verbose > 0 {
        eprintln!("Rebuilding English catalog in {}", dir.display());
    }
    let catalog = Catalog::build(index, 0)?;
    let temp = tempfile::NamedTempFile::new_in(dir)?;
    catalog.save(temp.path())?;
    // Invalidate the old stamp before replacing the data so an interrupted swap is recoverable.
    atomic_write(&manifest, b"null")?;
    temp.persist(&path)?;
    atomic_write(&manifest, &expected)?;
    Ok(catalog)
}
