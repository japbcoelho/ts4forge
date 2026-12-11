//! Part metadata, LODs and I64GT references from TS4SimRipper CASP.cs.
use crate::{AgeGender, BodyType, Casp, CaspLod, ResourceKey, Result, binary::Reader};
use anyhow::Context;

pub(crate) fn matches_age(available: AgeGender, requested: AgeGender) -> bool {
    [AgeGender::AGE_MASK, AgeGender::GENDER_MASK]
        .into_iter()
        .all(|mask| requested.0 & mask == 0 || available.0 & requested.0 & mask != 0)
}

impl Casp {
    /// Any requested age and any requested gender must match independently.
    pub fn fits(&self, age_gender: AgeGender) -> bool {
        matches_age(self.age_gender, age_gender)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut header = Reader(bytes);
        let version = header.u32()?;
        let offset = header.u32()? as usize;
        let mut r = Reader(header.take(offset).context("CASP reference table offset")?);
        let mut table = header;
        let refs = (0..table.byte()?)
            .map(|_| {
                let instance = table.u64()?;
                let group = table.u32()?;
                Ok(ResourceKey::new(table.u32()?, group, instance))
            })
            .collect::<Result<Vec<_>>>()?;
        let reference = |idx: u8| {
            refs.get(usize::from(idx))
                .copied()
                .filter(|k| idx != 255 && k.instance != 0)
        };
        r.u32()?; // Legacy preset-count field, consumed as in CASP.cs.
        let name = r.utf16_name()?;
        let sort_priority = r.float()?;
        let swatch_order = r.u16()?;
        let outfit_id = r.u32()?;
        let material_hash = r.u32()?;
        let param_flags = r.byte()?;
        let param_flags2 = if version >= 39 { r.byte()? } else { 0 };
        if version >= 50 {
            r.take(2)?;
        }
        let flags_count = if version >= 51 {
            r.count(8)?
        } else if version >= 41 {
            2
        } else {
            1
        };
        let exclude_part_flags_list = (0..flags_count)
            .map(|_| r.u64())
            .collect::<Result<Vec<_>>>()?;
        let exclude_part_flags = exclude_part_flags_list.first().copied().unwrap_or_default();
        let exclude_part_flags2 = exclude_part_flags_list.get(1).copied().unwrap_or_default();
        let exclude_modifier_region_flags = if version > 36 {
            r.u64()?
        } else {
            u64::from(r.u32()?)
        };
        let tags = r.tags(version >= 37)?;
        r.take(4)?; // Price
        let title_key = r.u32()?;
        let desc_key = r.u32()?;
        if version >= 43 {
            r.take(4)?;
        }
        let texture_space = r.byte()?;
        let body_type = BodyType(r.u32()?);
        let body_sub_type = r.u32()?;
        let age_gender = AgeGender(r.u32()?);
        let species = if version >= 32 { r.u32()? } else { 1 };
        let pack_id = if version >= 34 {
            let id = r.u16()?;
            r.take(10)?;
            id
        } else {
            if r.byte()? != 0 {
                r.byte()?;
            }
            0
        };
        let swatch_colors = r.colors()?;
        r.take(2)?; // Buff and swatch resource indexes
        if version >= 28 {
            r.take(8)?;
        }
        if version >= 30 && r.byte()? > 0 {
            r.take(12)?;
        }
        let occult_bits = if version >= 31 { r.u32()? } else { 0 };
        if version >= 46 {
            r.take(8)?;
        }
        let opposite_gender_part = if version >= 38 { r.u64()? } else { 0 };
        let fallback_part = if version >= 39 { r.u64()? } else { 0 };
        if version >= 44 {
            r.take(44)?;
        }
        if version >= 46 {
            let n = r.byte()?;
            r.take(n.into())?;
        }
        let naked_key = reference(r.byte()?);
        let parent_key = reference(r.byte()?);
        let sort_layer = r.u32()? as i32;
        let lods = (0..r.byte()?)
            .map(|_| {
                let level = r.byte()?;
                r.take(4)?;
                let assets = r.byte()?;
                r.take(usize::from(assets) * 12)?;
                let n = r.byte()?;
                let geoms = r
                    .take(n.into())?
                    .iter()
                    .filter_map(|&i| reference(i))
                    .collect();
                Ok(CaspLod { level, geoms })
            })
            .collect::<Result<Vec<_>>>()?;
        let n = r.byte()?;
        let slot_keys = r
            .take(n.into())?
            .iter()
            .filter_map(|&i| reference(i))
            .collect();
        let diffuse = reference(r.byte()?);
        let shadow = reference(r.byte()?);
        let composition_method = r.byte()?;
        let region_map = reference(r.byte()?);
        let overrides = (0..r.byte()?)
            .map(|_| Ok((r.byte()?, r.float()?)))
            .collect::<Result<_>>()?;
        let normal_map = reference(r.byte()?);
        let specular = reference(r.byte()?);
        let uv_override = if version >= 27 { r.u32()? } else { 0 };
        let emission = if version >= 29 {
            reference(r.byte()?)
        } else {
            None
        };
        for since in [42, 49, 52] {
            if version >= since {
                r.byte()?;
            }
        }
        Ok(Self {
            version,
            name,
            sort_priority,
            swatch_order,
            outfit_id,
            material_hash,
            param_flags,
            param_flags2,
            exclude_part_flags,
            exclude_part_flags2,
            exclude_modifier_region_flags,
            tags,
            title_key,
            desc_key,
            texture_space,
            body_type,
            body_sub_type,
            age_gender,
            species,
            pack_id,
            swatch_colors,
            occult_bits,
            opposite_gender_part,
            fallback_part,
            naked_key,
            parent_key,
            sort_layer,
            lods,
            slot_keys,
            diffuse,
            shadow,
            composition_method,
            region_map,
            overrides,
            normal_map,
            specular,
            uv_override,
            emission,
            refs,
            exclude_part_flags_list,
            unknown_before_refs: r.0.to_vec(),
            trailing_bytes: table.0.to_vec(),
        })
    }
}
