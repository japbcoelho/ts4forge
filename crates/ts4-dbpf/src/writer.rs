//! Minimal DBPF 2.1 writer for uncompressed resources and deletion markers.
use crate::{ResourceKey, Result};
use anyhow::{Context, ensure};
use std::io::{Seek, SeekFrom, Write};

/// Write a complete package to an empty, seekable destination. An absent payload marks deletion.
/// Duplicate keys and their order are preserved. Only the index is buffered.
pub fn write<'a>(
    output: &mut (impl Write + Seek),
    entries: impl IntoIterator<Item = (ResourceKey, Option<&'a [u8]>)>,
) -> Result<()> {
    ensure!(
        output.stream_position()? == 0,
        "package must start at offset zero"
    );
    let mut header = [0; 96];
    output.write_all(&header)?;
    let mut index = vec![0; 4];
    let mut count = 0u32;
    let mut offset = 96u64;
    for (key, data) in entries {
        let payload = data.unwrap_or_default();
        let size = u32::try_from(payload.len())?;
        ensure!(size < 0x8000_0000, "payload exceeds DBPF stored size field");
        for word in [
            key.rtype,
            key.group,
            (key.instance >> 32) as u32,
            key.instance as u32,
            u32::try_from(offset)?,
            size | 0x8000_0000,
            size,
        ] {
            index.extend_from_slice(&word.to_le_bytes());
        }
        let codec: u16 = if data.is_some() { 0 } else { 0xffe0 };
        index.extend_from_slice(&codec.to_le_bytes());
        index.extend_from_slice(&1u16.to_le_bytes());
        output.write_all(payload)?;
        offset += u64::from(size);
        count = count.checked_add(1).context("too many DBPF entries")?;
    }
    header[..4].copy_from_slice(b"DBPF");
    for (pos, value) in [
        (4, 2u32),
        (8, 1),
        (0x24, count),
        (0x2c, u32::try_from(index.len())?),
        (0x3c, 3),
    ] {
        header[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
    }
    header[0x40..0x48].copy_from_slice(&offset.to_le_bytes());
    output.write_all(&index)?;
    output.seek(SeekFrom::Start(0))?;
    output.write_all(&header)?;
    output.seek(SeekFrom::Start(offset + index.len() as u64))?;
    Ok(())
}
