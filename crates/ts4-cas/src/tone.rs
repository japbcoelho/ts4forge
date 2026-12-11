//! Skin swatches and age-specific overlays from TS4SimRipper TONE.cs.
use crate::{AgeGender, Result, Tone, ToneSkinSet, binary::Reader};

impl Default for ToneSkinSet {
    fn default() -> Self {
        Self {
            texture: 0,
            overlay_texture: 0,
            overlay_multiplier: 1.,
            makeup_opacity: 0.5,
            makeup_opacity2: 0.5,
            overlays: Vec::new(),
        }
    }
}

impl Tone {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader(bytes);
        let version = r.u32()?;
        let mut skin_sets = Vec::new();
        if version >= 10 {
            for _ in 0..r.byte()? {
                skin_sets.push(ToneSkinSet {
                    texture: r.u64()?,
                    overlay_texture: r.u64()?,
                    overlay_multiplier: r.float()?,
                    makeup_opacity: r.float()?,
                    makeup_opacity2: r.float()?,
                    overlays: Vec::new(),
                });
            }
        } else {
            skin_sets.push(ToneSkinSet {
                texture: r.u64()?,
                ..Default::default()
            });
        }
        while skin_sets.len() < 3 {
            skin_sets.push(ToneSkinSet::default());
        }
        let overlays = (0..r.count(12)?)
            .map(|_| Ok((AgeGender(r.u32()?), r.u64()?)))
            .collect::<Result<_>>()?;
        let saturation = r.u16()?;
        let hue = r.u16()?;
        let opacity = r.u32()?;
        let tags = r.tags(version >= 7)?;
        if version < 10 {
            let makeup = r.float()?;
            for set in &mut skin_sets {
                set.makeup_opacity = makeup;
            }
        }
        let swatch_colors = r.colors()?;
        let sort_order = r.float()?;
        if version < 10 {
            let makeup = r.float()?;
            for set in &mut skin_sets {
                set.makeup_opacity2 = makeup;
            }
        }
        let tuning_instance = if version >= 8 { r.u64()? } else { 0 };
        let (skin_panel, slider_low, slider_high, slider_increment) = if version > 10 {
            (r.u16()?, r.float()?, r.float()?, r.float()?)
        } else {
            (0, 0., 0., 0.)
        };
        Ok(Self {
            version,
            skin_sets,
            overlays,
            saturation,
            hue,
            opacity,
            tags,
            swatch_colors,
            sort_order,
            tuning_instance,
            skin_panel,
            slider_low,
            slider_high,
            slider_increment,
            version12_parameters: if version >= 12 {
                Some([r.float()?, r.float()?, r.float()?])
            } else {
                None
            },
            trailing_bytes: r.0.to_vec(),
        })
    }
}
