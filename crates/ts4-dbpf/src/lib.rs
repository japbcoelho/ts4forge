//! DBPF v2.1 package reader and the merged content index (game + packs + delta builds + mods).
//! Reference: TS4SimRipper GameFileHandler.cs, s4pi Package,
//! and an earlier Rust string reader (zlib, RefPack).

mod cache;
mod compression;
mod discovery;
pub mod locate;
mod merged;
mod package;
pub mod writer;

use memmap2::Mmap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use ts4_types::ResourceKey;

pub type Result<T> = anyhow::Result<T>;

/// One index entry of a package.
#[derive(Clone, Debug)]
pub struct IndexEntry {
    pub key: ResourceKey,
    pub offset: u64,
    pub file_size: u32,
    pub mem_size: u32,
    /// 0x0000 none, 0x5A42 zlib, 0xFFFF / 0xFFFE RefPack, 0xFFE0 deleted record.
    pub compression: u16,
}

impl IndexEntry {
    pub fn is_deleted(&self) -> bool {
        self.compression == 0xFFE0
    }
}

/// An open .package file (memory-mapped).
pub struct Package {
    path: PathBuf,
    data: Mmap,
    entries: Vec<IndexEntry>,
}

/// Where a resource came from.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Origin {
    /// Base game (Data/Client, Data/Simulation, Delta/...).
    BaseGame,
    /// Expansion/Game/Stuff/Free pack folder name, e.g. "EP01", "SP20".
    Pack(String),
    /// Mods folder (custom content); path relative to the mods root.
    Mod(PathBuf),
}

#[derive(Clone, Debug)]
pub struct SourceInfo {
    pub package: PathBuf,
    pub origin: Origin,
}

/// What to load. `game_dir` is the folder holding `Data/`, `Delta/`, `EP01/`...
#[derive(Clone, Debug, Default)]
pub struct ContentConfig {
    pub game_dir: PathBuf,
    /// Mods folders, scanned recursively for *.package (Resource.cfg depth rules: up to 5 levels).
    pub mods_dirs: Vec<PathBuf>,
    /// Folder for the on-disk index cache (rebuilt when a package's size or mtime changes). None = no cache.
    pub cache_dir: Option<PathBuf>,
    /// Restrict packs (e.g. ["EP01","GP02"]); None = every installed pack.
    pub packs: Option<Vec<String>>,
    /// Package file name filters for the game (default: every *.package under Data/Client, Data/Simulation,
    /// Delta and each pack's Data/Client + Delta). Leave empty for the default.
    pub extra_game_globs: Vec<String>,
}

/// Merged view of every package. Override order (later wins): base full builds < base deltas <
/// pack full builds < pack deltas < mods (alphabetical path order, like the game). Deleted records
/// in a delta hide the earlier resource.
pub struct ContentIndex {
    config: ContentConfig,
    sources: Vec<SourceInfo>,
    files: Vec<cache::IndexedFile>,
    merged: merged::Lookup,
    handles: Mutex<merged::Handles>,
}

pub fn docs_mods_dir(docs: &Path) -> PathBuf {
    docs.join("Mods")
}

/// The located game, the located data folder's `Mods/` and the cache folder (see [`locate`]).
/// `None` when the game cannot be found.
pub fn default_config() -> Option<ContentConfig> {
    Some(ContentConfig {
        game_dir: locate::game_dir()?,
        mods_dirs: locate::docs_dir()
            .map(|docs| vec![docs_mods_dir(&docs)])
            .unwrap_or_default(),
        cache_dir: locate::cache_dir(),
        ..Default::default()
    })
}

impl ContentConfig {
    /// Discover package paths in override order without parsing any package index.
    pub fn discover_packages(&self) -> Result<Vec<SourceInfo>> {
        discovery::discover(self)
    }
}
