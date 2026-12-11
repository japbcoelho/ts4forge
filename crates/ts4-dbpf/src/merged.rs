//! Resource precedence and type/instance lookup, based on TS4SimRipper GameFileHandler.cs.
use crate::{
    ContentConfig, ContentIndex, IndexEntry, ResourceKey, Result, SourceInfo,
    cache::{self, IndexedFile, Stamp, Table},
    package,
};
use anyhow::{Context, anyhow, ensure};
use bytemuck::{Pod, Zeroable};
use memmap2::Mmap;
use rayon::prelude::*;
use std::{cmp::Reverse, collections::VecDeque, fs::File, path::Path, sync::Arc};

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Winner {
    instance: u64,
    rtype: u32,
    group: u32,
    file: u32,
    entry: u32,
}

impl Winner {
    fn key(&self) -> ResourceKey {
        ResourceKey::new(self.rtype, self.group, self.instance)
    }
    // Later packages win. Within a package use its first matching entry, as Package::find does.
    fn precedence(&self) -> (u32, Reverse<u32>) {
        (self.file, Reverse(self.entry))
    }
}

pub(crate) struct Lookup {
    pub winners: Table<Winner>,
    // Open-addressed (type, instance) hash map. A slot holds the winner's row plus one, or zero.
    pub instances: Table<u32>,
}

// Fixed SplitMix64 finalizer so lookup slots can be reused in a different process.
fn hash(rtype: u32, instance: u64) -> usize {
    let mut n = instance ^ u64::from(rtype).wrapping_mul(0x9e3779b97f4a7c15);
    n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
    (n ^ (n >> 31)) as usize
}

impl Lookup {
    pub fn build(files: &[IndexedFile]) -> Result<Self> {
        let total: usize = files.iter().map(|p| p.entries.len()).sum();
        let mut winners = Vec::with_capacity(total);
        for (fi, f) in files.iter().enumerate() {
            let file = u32::try_from(fi)?;
            for i in 0..f.entries.len() {
                let e = f.entries.get(i).unwrap();
                winners.push(Winner {
                    rtype: e.rtype,
                    group: e.group,
                    instance: e.instance,
                    file,
                    entry: u32::try_from(i)?,
                });
            }
        }
        winners.par_sort_unstable_by_key(|w| (w.key(), Reverse(w.precedence())));
        winners.dedup_by_key(|w| w.key());
        winners.retain(|w| {
            files[w.file as usize]
                .entries
                .get(w.entry as usize)
                .unwrap()
                .compression
                != 0xffe0
        });
        ensure!(
            winners.len() < u32::MAX as usize,
            "too many winning resources"
        );
        let capacity = winners
            .len()
            .checked_add(winners.len() / 2 + 1)
            .and_then(usize::checked_next_power_of_two)
            .context("instance index too large")?;
        let mut slots = vec![0u32; capacity];
        for (i, w) in winners.iter().enumerate() {
            let mut pos = hash(w.rtype, w.instance) & (capacity - 1);
            loop {
                let slot = &mut slots[pos];
                if *slot == 0 {
                    *slot = (i + 1) as u32;
                    break;
                }
                let prev = winners[(*slot - 1) as usize];
                if (prev.rtype, prev.instance) == (w.rtype, w.instance) {
                    if w.precedence() > prev.precedence() {
                        *slot = (i + 1) as u32;
                    }
                    break;
                }
                pos = (pos + 1) & (capacity - 1);
            }
        }
        Ok(Self {
            winners: Table::Owned(winners),
            instances: Table::Owned(slots),
        })
    }

    fn partition(&self, before: impl Fn(Winner) -> bool) -> usize {
        let (mut lo, mut hi) = (0, self.winners.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if before(self.winners.get(mid).unwrap()) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
    fn exact(&self, key: &ResourceKey) -> Option<Winner> {
        self.winners
            .get(self.partition(|w| w.key() < *key))
            .filter(|w| w.key() == *key)
    }
    fn instance(&self, rtype: u32, instance: u64) -> Option<Winner> {
        let capacity = self.instances.len();
        let mut pos = hash(rtype, instance) & (capacity - 1);
        for _ in 0..capacity {
            let index = self.instances.get(pos)?.checked_sub(1)?;
            let w = self.winners.get(index as usize)?;
            if (w.rtype, w.instance) == (rtype, instance) {
                return Some(w);
            }
            pos = (pos + 1) & (capacity - 1);
        }
        None
    }
}

#[derive(Default)]
pub(crate) struct Handles(VecDeque<(usize, Arc<Mmap>)>);

impl Handles {
    fn open(&mut self, id: usize, path: &Path, stamp: Stamp) -> Result<Arc<Mmap>> {
        if let Some(pos) = self.0.iter().position(|(i, _)| *i == id) {
            let (_, map) = self.0.remove(pos).unwrap();
            self.0.push_front((id, Arc::clone(&map)));
            return Ok(map);
        }
        let file = File::open(path)?;
        ensure!(
            Stamp::read(&file.metadata()?)? == stamp,
            "package changed since indexing"
        );
        let map = Arc::new(package::map(&file)?);
        if self.0.len() == 256 {
            self.0.pop_back();
        }
        self.0.push_front((id, Arc::clone(&map)));
        Ok(map)
    }
}

impl ContentIndex {
    pub fn build(cfg: &ContentConfig) -> Result<Self> {
        let sources = cfg.discover_packages()?;
        let (files, merged) = cache::build(&sources, cfg.cache_dir.as_deref())?;
        Ok(Self {
            config: cfg.clone(),
            sources,
            files,
            merged,
            handles: Default::default(),
        })
    }

    pub fn config(&self) -> &ContentConfig {
        &self.config
    }

    fn read_winner(&self, w: Winner) -> Result<Vec<u8>> {
        let id = w.file as usize;
        let f = self
            .files
            .get(id)
            .context("invalid package in content cache")?;
        let path = &self.sources[id].package;
        let entry: IndexEntry = f
            .entries
            .get(w.entry as usize)
            .context("invalid resource in content cache")?
            .into();
        ensure!(entry.key == w.key(), "inconsistent content cache key");
        let map = self
            .handles
            .lock()
            .map_err(|_| anyhow!("package handle lock poisoned"))?
            .open(id, path, f.stamp)
            .with_context(|| format!("opening {}", path.display()))?;
        package::read(&map, &entry)
            .with_context(|| format!("reading {} in {}", entry.key, path.display()))
    }

    /// Decompressed bytes of the winning copy of the exact key.
    pub fn get(&self, key: &ResourceKey) -> Result<Option<Vec<u8>>> {
        self.merged
            .exact(key)
            .map(|w| self.read_winner(w))
            .transpose()
    }
    /// Highest-priority surviving group for this type and instance.
    pub fn find_instance(&self, rtype: u32, instance: u64) -> Option<ResourceKey> {
        self.merged.instance(rtype, instance).map(|w| w.key())
    }
    pub fn get_instance(&self, rtype: u32, instance: u64) -> Result<Option<Vec<u8>>> {
        self.merged
            .instance(rtype, instance)
            .map(|w| self.read_winner(w))
            .transpose()
    }
    /// Every winning key of the type, in ResourceKey order.
    pub fn keys_of_type(&self, rtype: u32) -> Vec<ResourceKey> {
        let start = self.merged.partition(|w| w.rtype < rtype);
        let end = self.merged.partition(|w| w.rtype <= rtype);
        (start..end)
            .map(|i| self.merged.winners.get(i).unwrap().key())
            .collect()
    }
    pub fn source(&self, key: &ResourceKey) -> Option<SourceInfo> {
        self.sources
            .get(self.merged.exact(key)?.file as usize)
            .cloned()
    }
    pub fn packages(&self) -> Vec<SourceInfo> {
        self.sources.clone()
    }
    pub fn len(&self) -> usize {
        self.merged.winners.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writer;

    #[test]
    fn handles_are_lazy_and_evict_least_recently_used() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.package");
        let key = ResourceKey::new(1, 2, 3);
        writer::write(
            &mut File::create(&path).unwrap(),
            [(key, Some(b"test".as_slice()))],
        )
        .unwrap();
        let index = ContentIndex::build(&ContentConfig {
            mods_dirs: vec![dir.path().into()],
            ..Default::default()
        })
        .unwrap();
        assert!(index.handles.lock().unwrap().0.is_empty());
        assert_eq!(index.get(&key).unwrap().unwrap(), b"test");
        let mut handles = index.handles.lock().unwrap();
        let stamp = index.files[0].stamp;
        for id in 1..256 {
            handles.open(id, &path, stamp).unwrap();
        }
        handles.open(0, &path, stamp).unwrap();
        handles.open(256, &path, stamp).unwrap();
        assert_eq!(handles.0.len(), 256);
        assert!(handles.0.iter().any(|(id, _)| *id == 0));
        assert!(!handles.0.iter().any(|(id, _)| *id == 1));
    }
}
