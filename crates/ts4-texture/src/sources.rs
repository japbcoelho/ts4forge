//! Texture lookup follows TS4SimRipper GameFileHandler.cs. Diffuse resources can
//! migrate from RLE2 to LRLE while the CAS part still carries the old key.
use crate::{Result, device::Painter};
use anyhow::Context;
use ts4_dbpf::{ContentIndex, Origin};
use ts4_types::{ResourceKey, rtype};
use wgpu::Texture;

pub(super) struct Sources<'a> {
    pub index: &'a ContentIndex,
    pub painter: &'a Painter,
}

impl Sources<'_> {
    pub fn exact(&self, key: Option<ResourceKey>) -> Result<Option<Texture>> {
        let Some(key) = key.filter(|k| k.instance != 0) else {
            return Ok(None);
        };
        self.index
            .get(&key)?
            .map(|bytes| {
                self.painter
                    .upload(&bytes)
                    .with_context(|| format!("decode texture {key}"))
            })
            .transpose()
    }

    pub fn diffuse(&self, key: Option<ResourceKey>) -> Result<Option<Texture>> {
        let Some(key) = key.filter(|k| k.instance != 0) else {
            return Ok(None);
        };
        self.texture(key.instance, Some(key))
    }

    pub fn instance(&self, instance: u64) -> Result<Option<Texture>> {
        if instance == 0 {
            return Ok(None);
        }
        self.texture(instance, None)
    }

    fn texture(&self, instance: u64, reference: Option<ResourceKey>) -> Result<Option<Texture>> {
        let mut candidates = Vec::new();
        for ty in [
            Some(rtype::LRLE),
            reference.map(|k| k.rtype),
            Some(rtype::RLE2),
            Some(rtype::DDS),
            Some(rtype::DDS_UNCOMPRESSED),
            Some(rtype::PNG_IMAGE),
        ]
        .into_iter()
        .flatten()
        {
            let key = match reference {
                Some(k) => ResourceKey::new(ty, k.group, instance),
                None => match self.index.find_instance(ty, instance) {
                    Some(k) => k,
                    None => continue,
                },
            };
            if candidates.iter().any(|&(_, prev)| prev == key) {
                continue;
            }
            if let Some(source) = self.index.source(&key) {
                candidates.push((!matches!(source.origin, Origin::Mod(_)), key));
            }
        }
        // Preserve the game's format preference within each origin tier.
        candidates.sort_by_key(|&(game, _)| game);
        let mut last_error = None;
        for (_, key) in candidates {
            match self.exact(Some(key)) {
                Ok(Some(t)) => return Ok(Some(t)),
                Ok(None) => (),
                Err(e) => last_error = Some(e),
            }
        }
        match last_error {
            Some(e) => Err(e),
            None => Ok(None),
        }
    }
}
