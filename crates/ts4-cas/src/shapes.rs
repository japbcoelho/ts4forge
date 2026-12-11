//! SMOD.cs and Sculpt.cs share an ITG key container. STBL v5 follows sims4-strings.
use crate::{AgeGender, ResourceKey, Result, Sculpt, Smod, binary::Reader};
use anyhow::ensure;

fn shape_object(bytes: &[u8]) -> Result<(Reader<'_>, Vec<ResourceKey>)> {
    let mut r = Reader(bytes);
    r.u32()?; // context version
    let public = r.count(16)?;
    let external = r.count(16)?;
    let delayed = r.count(16)?;
    let objects = r.count(8)?;
    r.take(public * 16)?;
    r.take(external * 16)?;
    let bgeo = (0..delayed).map(|_| r.itg()).collect::<Result<_>>()?;
    // Positions are absolute in this container. Restrict reads to the declared object.
    let mut records = Reader(r.take(objects * 8)?);
    if objects != 0 {
        let pos = records.u32()? as usize;
        let len = records.u32()? as usize;
        ensure!(
            pos >= bytes.len() - r.0.len(),
            "object overlaps resource header"
        );
        let data = bytes
            .get(pos..)
            .and_then(|b| b.get(..len))
            .ok_or_else(|| anyhow::anyhow!("object extends beyond resource"))?;
        r = Reader(data);
    }
    Ok((r, bgeo))
}

impl Smod {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let (mut r, bgeo) = shape_object(bytes)?;
        let version = r.u32()?;
        let age_gender = AgeGender(r.u32()?);
        let region = r.u32()?;
        let sub_region = if version >= 144 { r.u32()? } else { 0 };
        let link_tag = r.u32()?;
        let bone_pose = r.optional_itg()?;
        let dmap_shape = r.optional_itg()?;
        let dmap_normal = r.optional_itg()?;
        let bone_entries = (0..r.count(8)?)
            .map(|_| Ok((r.u32()?, r.float()?)))
            .collect::<Result<_>>()?;
        Ok(Self {
            version,
            age_gender,
            region,
            sub_region,
            link_tag,
            bone_pose,
            dmap_shape,
            dmap_normal,
            bone_entries,
            bgeo,
        })
    }
}

impl Sculpt {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let (mut r, bgeo) = shape_object(bytes)?;
        let version = r.u32()?;
        let age_gender = AgeGender(r.u32()?);
        let region = r.u32()?;
        let modern = version > 0x60;
        let sub_region = if modern { r.u32()? } else { 0 };
        let link_tag = r.u32()?;
        let texture = r.optional_itg()?;
        let (specular, bumpmap) = if modern {
            (r.optional_itg()?, r.optional_itg()?)
        } else {
            (None, None)
        };
        r.byte()?;
        let dmap_shape = r.optional_itg()?;
        let dmap_normal = r.optional_itg()?;
        let bone_delta = if modern {
            let k = r.optional_itg()?;
            r.u32()?;
            k
        } else {
            None
        };
        Ok(Self {
            version,
            age_gender,
            region,
            sub_region,
            link_tag,
            texture,
            specular,
            bumpmap,
            dmap_shape,
            dmap_normal,
            bone_delta,
            bgeo,
        })
    }
}

pub fn parse_stbl(bytes: &[u8]) -> Result<Vec<(u32, String)>> {
    let mut r = Reader(bytes);
    ensure!(r.take(4)? == b"STBL", "invalid STBL magic");
    ensure!(r.u16()? == 5, "unsupported STBL version");
    ensure!(r.byte()? == 0, "unsupported internal STBL compression");
    let count = r.u64()?;
    r.take(6)?; // Reserved, aggregate string length (including terminators)
    ensure!(count <= (r.0.len() / 7) as u64, "invalid STBL entry count");
    (0..count)
        .map(|_| {
            let key = r.u32()?;
            r.byte()?; // Entry flags
            let len = r.u16()?;
            let text = String::from_utf8_lossy(r.take(len.into())?).into_owned();
            Ok((key, text))
        })
        .collect()
}

pub(crate) fn name_map(bytes: &[u8]) -> Result<Vec<(u64, String)>> {
    let mut r = Reader(bytes);
    ensure!(r.u32()? == 1, "unsupported name-map version");
    (0..r.count(12)?)
        .map(|_| {
            let key = r.u64()?;
            let len = r.u32()? as usize;
            Ok((key, String::from_utf8(r.take(len)?.to_vec())?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(game_fixtures)]
    #[test]
    fn named_map_counts_lengths_and_utf8() {
        let raw = include_bytes!("../tests/data/0166038C_138200913D5B05A0.bin");
        let names = name_map(raw).unwrap();
        assert_eq!(names.len(), 5);
        assert_eq!(names[0].1, "SimulationFullBuild0");
        let mut bytes = 1u32.to_le_bytes().to_vec();
        bytes.extend(1u32.to_le_bytes());
        bytes.extend(12u64.to_le_bytes());
        bytes.extend(2u32.to_le_bytes());
        bytes.extend("é".as_bytes());
        assert_eq!(name_map(&bytes).unwrap(), [(12, "é".to_owned())]);
        assert!(name_map(&bytes[..bytes.len() - 1]).is_err());
        bytes[0] = 0;
        assert!(name_map(&bytes).is_err());
    }
}
