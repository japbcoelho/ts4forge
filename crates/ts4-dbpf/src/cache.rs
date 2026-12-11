//! A postcard snapshot stores each package index and both merged lookup tables.
//! Tables are postcard byte strings so a warm build only visits the file manifest.
use crate::{IndexEntry, Result, SourceInfo, merged::Lookup, package};
use anyhow::{Context, ensure};
use bytemuck::{Pod, Zeroable};
use memmap2::Mmap;
use rayon::prelude::*;
use serde::{Deserialize, Serialize, Serializer};
use std::{
    collections::HashMap,
    fs::{self, File, Metadata},
    io::{BufWriter, Write},
    mem::size_of,
    ops::Range,
    path::Path,
    sync::Arc,
    time::UNIX_EPOCH,
};

const CACHE_FILE: &str = "content-index.postcard";
// Tables are native-endian POD records. Rebuild on endian or format changes.
const VERSION: u32 = if cfg!(target_endian = "little") { 1 } else { 2 };

pub(crate) enum Table<T> {
    Owned(Vec<T>),
    Mapped { map: Arc<Mmap>, range: Range<usize> },
}

impl<T: Pod> Table<T> {
    fn mapped(map: &Arc<Mmap>, bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() % size_of::<T>() == 0,
            "invalid cached row length"
        );
        if bytes.is_empty() {
            return Ok(Self::Owned(Vec::new()));
        }
        let start = (bytes.as_ptr() as usize)
            .checked_sub(map.as_ptr() as usize)
            .context("cache range")?;
        let end = start.checked_add(bytes.len()).context("cache range")?;
        ensure!(end <= map.len(), "cache row outside snapshot");
        Ok(Self::Mapped {
            map: Arc::clone(map),
            range: start..end,
        })
    }
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Owned(rows) => bytemuck::cast_slice(rows),
            Self::Mapped { map, range } => &map[range.clone()],
        }
    }
    pub(crate) fn len(&self) -> usize {
        self.bytes().len() / size_of::<T>()
    }
    pub(crate) fn get(&self, i: usize) -> Option<T> {
        match self {
            Self::Owned(rows) => rows.get(i).copied(),
            Self::Mapped { .. } => {
                let rest = self.bytes().get(i.checked_mul(size_of::<T>())?..)?;
                Some(bytemuck::pod_read_unaligned(rest.get(..size_of::<T>())?))
            }
        }
    }
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct StoredEntry {
    pub instance: u64,
    pub rtype: u32,
    pub group: u32,
    offset: u32,
    file_size: u32,
    mem_size: u32,
    pub compression: u16,
    padding: u16,
}

impl From<IndexEntry> for StoredEntry {
    fn from(e: IndexEntry) -> Self {
        // DBPF 2.1 index offsets are 32-bit, even with a 64-bit header index position.
        Self {
            instance: e.key.instance,
            rtype: e.key.rtype,
            group: e.key.group,
            offset: e.offset as u32,
            file_size: e.file_size,
            mem_size: e.mem_size,
            compression: e.compression,
            padding: 0,
        }
    }
}
impl From<StoredEntry> for IndexEntry {
    fn from(e: StoredEntry) -> Self {
        Self {
            key: crate::ResourceKey::new(e.rtype, e.group, e.instance),
            offset: e.offset.into(),
            file_size: e.file_size,
            mem_size: e.mem_size,
            compression: e.compression,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Stamp {
    size: u64,
    mtime_ns: i128,
}

impl Stamp {
    pub(crate) fn read(meta: &Metadata) -> Result<Self> {
        let mtime_ns = match meta.modified()?.duration_since(UNIX_EPOCH) {
            Ok(t) => t.as_nanos() as i128,
            Err(e) => -(e.duration().as_nanos() as i128),
        };
        Ok(Self {
            size: meta.len(),
            mtime_ns,
        })
    }
}

pub(crate) struct IndexedFile {
    pub stamp: Stamp,
    pub entries: Table<StoredEntry>,
}

fn bytes<S: Serializer>(value: &&[u8], s: S) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_bytes(value)
}
#[derive(Serialize, Deserialize)]
struct SavedFile<'a> {
    #[serde(serialize_with = "bytes")]
    path: &'a [u8],
    stamp: Stamp,
    #[serde(serialize_with = "bytes")]
    entries: &'a [u8],
}
#[derive(Serialize, Deserialize)]
struct Snapshot<'a> {
    version: u32,
    #[serde(borrow)]
    files: Vec<SavedFile<'a>>,
    #[serde(serialize_with = "bytes")]
    winners: &'a [u8],
    #[serde(serialize_with = "bytes")]
    instances: &'a [u8],
}

struct Previous {
    order: Vec<Vec<u8>>,
    files: HashMap<Vec<u8>, IndexedFile>,
    lookup: Lookup,
}

impl Previous {
    fn load(path: &Path) -> Result<Self> {
        let map = Arc::new(package::map(&File::open(path)?)?);
        let (s, tail): (Snapshot<'_>, _) = postcard::take_from_bytes(&map)?;
        ensure!(
            s.version == VERSION && tail.is_empty(),
            "stale or incomplete cache"
        );
        let mut files = HashMap::with_capacity(s.files.len());
        let mut order = Vec::with_capacity(s.files.len());
        for f in s.files {
            files.insert(
                f.path.to_vec(),
                IndexedFile {
                    stamp: f.stamp,
                    entries: Table::mapped(&map, f.entries)?,
                },
            );
            order.push(f.path.to_vec());
        }
        let lookup = Lookup {
            winners: Table::mapped(&map, s.winners)?,
            instances: Table::mapped(&map, s.instances)?,
        };
        ensure!(
            lookup.instances.len().is_power_of_two() && lookup.winners.len() < u32::MAX as usize,
            "invalid lookup dimensions"
        );
        Ok(Self {
            files,
            order,
            lookup,
        })
    }
}

fn save(path: &Path, sources: &[SourceInfo], files: &[IndexedFile], lookup: &Lookup) -> Result<()> {
    let dir = path.parent().context("cache path missing parent")?;
    fs::create_dir_all(dir)?;
    let snapshot = Snapshot {
        version: VERSION,
        files: sources
            .iter()
            .zip(files)
            .map(|(s, f)| SavedFile {
                path: s.package.as_os_str().as_encoded_bytes(),
                stamp: f.stamp,
                entries: f.entries.bytes(),
            })
            .collect(),
        winners: lookup.winners.bytes(),
        instances: lookup.instances.bytes(),
    };
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    postcard::to_io(&snapshot, BufWriter::new(temp.as_file_mut()))?.flush()?;
    temp.persist(path)?;
    Ok(())
}

pub(crate) fn build(
    sources: &[SourceInfo],
    dir: Option<&Path>,
) -> Result<(Vec<IndexedFile>, Lookup)> {
    let path = dir.map(|d| d.join(CACHE_FILE));
    let mut previous = path.as_ref().and_then(|p| Previous::load(p).ok());
    let ordered = previous.as_ref().is_some_and(|p| {
        p.order.iter().map(Vec::as_slice).eq(sources
            .iter()
            .map(|s| s.package.as_os_str().as_encoded_bytes()))
    });
    let cached: Vec<_> = sources
        .iter()
        .map(|s| {
            previous
                .as_mut()
                .and_then(|p| p.files.remove(s.package.as_os_str().as_encoded_bytes()))
        })
        .collect();
    let results = sources
        .par_iter()
        .zip(cached)
        .map(|(s, old)| -> Result<_> {
            let result = (|| -> Result<_> {
                let stamp = Stamp::read(&fs::metadata(&s.package)?)?;
                if let Some(f) = old.filter(|f| f.stamp == stamp) {
                    return Ok((f, true));
                }
                let file = File::open(&s.package)?;
                let data = package::map(&file)?;
                let entries = package::parse(&data)?
                    .into_iter()
                    .map(StoredEntry::from)
                    .collect();
                ensure!(
                    Stamp::read(&file.metadata()?)? == stamp,
                    "package changed during indexing"
                );
                Ok((
                    IndexedFile {
                        stamp,
                        entries: Table::Owned(entries),
                    },
                    false,
                ))
            })();
            result.with_context(|| format!("indexing {}", s.package.display()))
        })
        .collect::<Result<Vec<_>>>()?;
    let fresh = ordered && results.iter().all(|(_, reused)| *reused);
    let files: Vec<_> = results.into_iter().map(|(f, _)| f).collect();
    if fresh {
        return Ok((files, previous.unwrap().lookup));
    }
    drop(previous);
    let lookup = Lookup::build(&files)?;
    if let Some(path) = path {
        save(&path, sources, &files, &lookup)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    Ok((files, lookup))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Origin, ResourceKey, writer};
    use std::time::Duration;

    #[test]
    fn reuses_unchanged_packages_and_invalidates_equal_size_edits() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let sources: Vec<_> = ["a.package", "b.package"]
            .map(|name| SourceInfo {
                package: dir.path().join(name),
                origin: Origin::BaseGame,
            })
            .into();
        for s in &sources {
            writer::write(
                &mut File::create(&s.package).unwrap(),
                [(ResourceKey::new(1, 2, 3), Some(b"x".as_slice()))],
            )
            .unwrap();
        }
        let (cold, _) = build(&sources, Some(&cache)).unwrap();
        assert!(cold.iter().all(|f| matches!(f.entries, Table::Owned(_))));
        let (warm, _) = build(&sources, Some(&cache)).unwrap();
        assert!(
            warm.iter()
                .all(|f| matches!(f.entries, Table::Mapped { .. }))
        );

        let changed = &sources[1].package;
        let modified = fs::metadata(changed).unwrap().modified().unwrap();
        let mut f = File::create(changed).unwrap();
        writer::write(&mut f, [(ResourceKey::new(1, 2, 4), Some(b"y".as_slice()))]).unwrap();
        f.set_modified(modified + Duration::from_secs(5)).unwrap();
        let (partial, lookup) = build(&sources, Some(&cache)).unwrap();
        assert!(matches!(partial[0].entries, Table::Mapped { .. }));
        assert!(matches!(partial[1].entries, Table::Owned(_)));
        assert_eq!(lookup.winners.len(), 2);
        let (_, reduced) = build(&sources[..1], Some(&cache)).unwrap();
        assert_eq!(reduced.winners.len(), 1);

        // Replace the snapshot by rename while an older mapping is still live.
        let invalid = dir.path().join("invalid");
        fs::write(&invalid, b"bad postcard").unwrap();
        fs::rename(invalid, cache.join(CACHE_FILE)).unwrap();
        let (recovered, _) = build(&sources, Some(&cache)).unwrap();
        assert!(
            recovered
                .iter()
                .all(|f| matches!(f.entries, Table::Owned(_)))
        );
        assert_eq!(warm[1].entries.get(0).unwrap().instance, 3);
    }
}
