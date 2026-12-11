//! DBPF layout from sims4-strings/src/main.rs and the s4pi Package reader used by GameFileHandler.cs.
use crate::{IndexEntry, Package, ResourceKey, Result, compression};
use anyhow::{Context, ensure};
use memmap2::Mmap;
use std::{fs::File, path::Path};

pub(crate) fn map(file: &File) -> Result<Mmap> {
    // Game packages and published cache snapshots must stay unmodified while mapped.
    // Cache updates replace the file by rename, so existing readers keep their snapshot.
    Ok(unsafe { Mmap::map(file)? })
}

fn take<const N: usize>(input: &mut &[u8]) -> Result<[u8; N]> {
    let bytes = input.split_off(..N).context("short DBPF index")?;
    Ok(bytes.try_into().unwrap())
}

fn word(input: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_le_bytes(take(input)?))
}

pub(crate) fn parse(data: &[u8]) -> Result<Vec<IndexEntry>> {
    let header = data.get(..96).context("short DBPF header")?;
    let h32 = |i: usize| u32::from_le_bytes(header[i..i + 4].try_into().unwrap());
    ensure!(
        &header[..4] == b"DBPF" && (h32(4), h32(8)) == (2, 1),
        "expected DBPF version 2.1"
    );
    let count = h32(0x24) as usize;
    let length = h32(0x2c) as usize;
    if count == 0 && length == 0 {
        return Ok(Vec::new());
    }
    let wide = u64::from_le_bytes(header[0x40..0x48].try_into().unwrap());
    let offset = if wide == 0 {
        h32(0x28) as usize
    } else {
        usize::try_from(wide)?
    };
    ensure!(offset >= 96, "index overlaps DBPF header");
    let mut index = data
        .get(offset..)
        .and_then(|s| s.get(..length))
        .context("index outside package")?;
    let flags = word(&mut index)?;
    ensure!(flags & !7 == 0, "unknown DBPF index flags {flags:#x}");
    let mut shared = [None; 3];
    for (bit, field) in shared.iter_mut().enumerate() {
        if flags & (1 << bit) != 0 {
            *field = Some(word(&mut index)?);
        }
    }
    let min_stride = 28 - flags.count_ones() as usize * 4;
    ensure!(
        count <= index.len() / min_stride,
        "short DBPF index for {count} entries"
    );
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let mut field = |bit: usize| -> Result<u32> {
            match shared[bit] {
                Some(v) => Ok(v),
                None => word(&mut index),
            }
        };
        let rtype = field(0)?;
        let group = field(1)?;
        let high = field(2)?;
        let instance = (u64::from(high) << 32) | u64::from(word(&mut index)?);
        let offset = u64::from(word(&mut index)?);
        let stored = word(&mut index)?;
        let mem_size = word(&mut index)?;
        let compression = if stored & 0x8000_0000 != 0 {
            let codec = u16::from_le_bytes(take(&mut index)?);
            let _committed = take::<2>(&mut index)?;
            codec
        } else {
            0
        };
        entries.push(IndexEntry {
            key: ResourceKey::new(rtype, group, instance),
            offset,
            file_size: stored & 0x7fff_ffff,
            mem_size,
            compression,
        });
    }
    Ok(entries)
}

pub(crate) fn read(data: &[u8], entry: &IndexEntry) -> Result<Vec<u8>> {
    ensure!(!entry.is_deleted(), "resource {} is deleted", entry.key);
    let offset = usize::try_from(entry.offset)?;
    let bytes = data
        .get(offset..)
        .and_then(|s| s.get(..entry.file_size as usize))
        .context("resource outside package")?;
    compression::decode(entry.compression, bytes, entry.mem_size as usize)
}

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let data = map(&file).with_context(|| format!("mapping {}", path.display()))?;
        let entries = parse(&data).with_context(|| format!("index of {}", path.display()))?;
        Ok(Self {
            path: path.into(),
            data,
            entries,
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }
    pub fn read(&self, entry: &IndexEntry) -> Result<Vec<u8>> {
        read(&self.data, entry)
            .with_context(|| format!("reading {} in {}", entry.key, self.path.display()))
    }
    pub fn find(&self, key: &ResourceKey) -> Option<&IndexEntry> {
        self.entries.iter().find(|e| &e.key == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(flags: u32, legacy: bool) -> Vec<u8> {
        let mut b = vec![0; 96];
        b[..4].copy_from_slice(b"DBPF");
        for (offset, v) in [
            (4, 2u32),
            (8, 1),
            (36, 2),
            (if legacy { 40 } else { 64 }, 100),
        ] {
            b[offset..offset + 4].copy_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(b"abcd");
        b.extend_from_slice(&flags.to_le_bytes());
        for bit in 0..3 {
            if flags & (1 << bit) != 0 {
                b.extend_from_slice(&(10u32 + bit).to_le_bytes());
            }
        }
        for i in 0..2u32 {
            for bit in 0..3 {
                if flags & (1 << bit) == 0 {
                    b.extend_from_slice(&(10u32 + bit + i).to_le_bytes());
                }
            }
            for word in [40 + i, 96 + 2 * i, 2 | (i << 31), 2] {
                b.extend_from_slice(&word.to_le_bytes());
            }
            if i != 0 {
                b.extend_from_slice(&[0, 0, 1, 0]);
            }
        }
        let len = (b.len() - 100) as u32;
        b[44..48].copy_from_slice(&len.to_le_bytes());
        b
    }

    #[test]
    fn every_constant_field_combination_and_both_offsets() {
        for flags in 0..8 {
            for legacy in [false, true] {
                let data = fixture(flags, legacy);
                let entries = parse(&data).unwrap();
                assert_eq!(entries.len(), 2);
                for (i, e) in entries.iter().enumerate() {
                    let field =
                        |bit: u32| 10 + bit + if flags & (1 << bit) == 0 { i as u32 } else { 0 };
                    assert_eq!(
                        e.key,
                        ResourceKey::new(
                            field(0),
                            field(1),
                            (u64::from(field(2)) << 32) + 40 + i as u64
                        )
                    );
                    assert_eq!(read(&data, e).unwrap(), &b"abcd"[i * 2..i * 2 + 2]);
                }
            }
        }
    }

    #[test]
    fn invalid_headers_indexes_and_payload_ranges() {
        assert!(parse(b"DBPF").is_err());
        let good = fixture(0, false);
        for (where_, value) in [
            (0, 0u32),
            (4, 1),
            (8, 2),
            (36, u32::MAX),
            (44, 8),
            (64, 16),
            (68, u32::MAX),
            (100, 8),
        ] {
            let mut b = good.clone();
            b[where_..where_ + 4].copy_from_slice(&value.to_le_bytes());
            assert!(parse(&b).is_err());
        }
        let mut short = good.clone();
        short.pop();
        assert!(parse(&short).is_err());
        let mut missing = parse(&good).unwrap().remove(0);
        missing.offset = u64::MAX;
        assert!(read(&good, &missing).is_err());
        let mut empty = good[..96].to_vec();
        empty[36..48].fill(0);
        assert!(parse(&empty).unwrap().is_empty());
    }
}
