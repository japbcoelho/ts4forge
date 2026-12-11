//! Slider deltas and region layers, from TS4SimRipper BOND.cs, BGEO.cs and RegionMap.cs.
use crate::binary::{Reader, payload};
use crate::{Bgeo, BgeoLod, Bond, BoneAdjust, RegionMap, Result};
use anyhow::{Context, ensure};
use glam::Vec3;

impl Bond {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = payload(bytes)?;
        let _version = r.u32()?;
        let adjustments = r.list(44, |r| {
            Ok(BoneAdjust {
                bone_hash: r.u32()?,
                offset: r.v3()?,
                scale: r.v3()?,
                rotation: r.quat()?,
            })
        })?;
        Ok(Self { adjustments })
    }
}

impl RegionMap {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = payload(bytes)?;
        let _version = r.u32()?;
        let entries = r.list(13, |r| {
            Ok((r.u32()?, r.f32()?, r.byte()? != 0, r.list(16, Reader::itg)?))
        })?;
        Ok(Self { entries })
    }
}

impl Bgeo {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = payload(bytes)?;
        ensure!(
            r.take(4)? == b"BGEO" && r.u32()? == 0x600,
            "invalid BGEO tag or version"
        );
        let lod_count = r.u32()? as usize;
        let vertex_count = r.u32()? as usize;
        let vector_count = r.u32()? as usize;
        r.check_count(lod_count, 12)?;
        let mut headers = Vec::with_capacity(lod_count);
        for _ in 0..lod_count {
            headers.push((r.u32()?, r.u32()?, r.u32()?));
        }
        ensure!(
            headers.iter().map(|h| u64::from(h.1)).sum::<u64>() == vertex_count as u64,
            "BGEO vertex counts disagree"
        );
        r.check_count(vertex_count, 2)?;
        let mut blends = Reader::new(r.take(vertex_count * 2)?);
        r.check_count(vector_count, 6)?;
        let vectors = r.take(vector_count * 6)?;
        let vector = |index: i64| -> Result<Vec3> {
            let index = usize::try_from(index).context("negative BGEO vector index")?;
            ensure!(index < vector_count, "BGEO vector {index} out of range");
            let mut v = Reader::new(&vectors[index * 6..]);
            let decode = |word: u16| ((word ^ 0x8000) as i16) as f32 / 8000.0;
            Ok(Vec3::new(
                decode(v.u16()?),
                decode(v.u16()?),
                decode(v.u16()?),
            ))
        };
        let mut lods = Vec::with_capacity(lod_count);
        let mut cursor = 0i64;
        for (base, count, vector_span) in headers {
            let mut deltas = Vec::new();
            for vertex in 0..count {
                let entry = blends.u16()? as i16;
                cursor += i64::from(entry >> 2);
                if entry & 3 == 0 {
                    continue;
                }
                let position = entry & 1 != 0;
                let pos = if position {
                    vector(cursor)?
                } else {
                    Vec3::ZERO
                };
                let normal = if entry & 2 != 0 {
                    vector(cursor + i64::from(position))?
                } else {
                    Vec3::ZERO
                };
                deltas.push((
                    base.checked_add(vertex)
                        .context("BGEO vertex ID overflow")?,
                    pos,
                    normal,
                ));
            }
            lods.push(BgeoLod { deltas });
            // Offsets at the next LOD are relative to the previous *last* index plus its vector span.
            cursor += i64::from(vector_span);
        }
        Ok(Self { lods })
    }
}
