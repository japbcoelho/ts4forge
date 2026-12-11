//! TS4SimRipper PreviewControl.cs image stack, partial maps and mask placement.
use crate::{
    MaterialTextures, Result,
    device::{Canvas, FULL, Op, Params},
    sources::Sources,
};
use ts4_assemble::PartTextures;
use ts4_types::{BodyType, Species};
use wgpu::Texture;

pub(super) struct Layer {
    pub body: BodyType,
    pub textures: PartTextures,
    pub mesh: bool,
}

pub(super) struct Maps {
    pub diffuse: Canvas,
    normal: Option<Canvas>,
    specular: Option<Canvas>,
    emission: Option<Canvas>,
}

impl Maps {
    pub fn new(diffuse: Canvas) -> Self {
        Self {
            diffuse,
            normal: None,
            specular: None,
            emission: None,
        }
    }

    pub fn finish(
        self,
        sources: &Sources<'_>,
        name: String,
        alpha: bool,
    ) -> Result<MaterialTextures> {
        let read = |canvas: Option<Canvas>| canvas.map(|c| sources.painter.read(&c)).transpose();
        Ok(MaterialTextures {
            name,
            alpha,
            diffuse: sources.painter.read(&self.diffuse)?,
            normal: read(self.normal)?,
            specular: read(self.specular)?,
            emission: read(self.emission)?,
        })
    }

    pub fn layer(
        &mut self,
        sources: &Sources<'_>,
        layer: &Layer,
        color: Option<&Texture>,
        species: Species,
        atlas_layout: bool,
        makeup: [f32; 2],
        shade_in_skin: bool,
    ) -> Result<()> {
        let painter = sources.painter;
        let textures = &layer.textures;
        if let Some(shadow) = sources.exact(textures.shadow)? {
            painter.draw(&mut self.diffuse, &shadow, None, Params::new(Op::Shadow));
        }
        if let Some(src) = color
            && !(shade_in_skin && textures.composition_method == 3)
        {
            let opacity = match textures.composition_method {
                2 => makeup[0],
                4 => makeup[1],
                _ => 1.,
            };
            painter.draw(
                &mut self.diffuse,
                src,
                None,
                Params::layer(textures.color_shift, opacity),
            );
        }
        let size = (self.diffuse.image.width(), self.diffuse.image.height());
        for (op, key, dst) in [
            (Op::Normal, textures.normal, &mut self.normal),
            (Op::Specular, textures.specular, &mut self.specular),
            (Op::Emission, textures.emission, &mut self.emission),
        ] {
            let Some(src) = sources.exact(key)? else {
                continue;
            };
            let map_size = if matches!(op, Op::Specular) {
                ((size.0 / 2).max(1), (size.1 / 2).max(1))
            } else {
                size
            };
            let canvas = dst.get_or_insert_with(|| {
                let mut canvas = painter.canvas(map_size);
                if matches!(op, Op::Normal) {
                    let neutral = painter.gpu.upload_rgba(
                        "neutral tangent normal",
                        1,
                        1,
                        &[128, 128, 255, 255],
                    );
                    painter.draw(&mut canvas, &neutral, None, Params::new(Op::Over));
                }
                canvas
            });
            let mut p = Params::new(op);
            if color.is_some() {
                p.mask_kind = if layer.mesh { 1 } else { 2 };
            }
            if atlas_layout {
                if matches!(op, Op::Specular) {
                    p.rect[1] = 1. / (map_size.1 as f32);
                } else {
                    p.rect = map_rect(
                        layer.body,
                        species,
                        (src.width(), src.height()),
                        color.is_some(),
                    );
                }
            }
            painter.draw(canvas, &src, color, p);
        }
        Ok(())
    }
}

pub(super) fn atlas_size(species: Species, hq: bool) -> (u32, u32) {
    let short = if hq { 2048 } else { 1024 };
    if species == Species::Human {
        (short, short * 2)
    } else {
        (short * 2, short)
    }
}

fn map_rect(body: BodyType, species: Species, (w, h): (u32, u32), masked: bool) -> [f32; 4] {
    let (aw, ah) = atlas_size(species, false);
    if u64::from(w) * u64::from(ah) == u64::from(h) * u64::from(aw) && w >= aw {
        return FULL;
    }
    let (x, y, rw, rh) = if species == Species::Human {
        match body {
            BodyType::BODY | BodyType::TOP | BodyType::BOTTOM => (0, 1025, 1024, 1024),
            BodyType::SHOES => (0, 1537, 1024, 512),
            BodyType::HAIR => (0, 0, 1024, 1024),
            BodyType::HAT => (513, 257, 512, 256),
            _ => (if w <= 512 { 513 } else { 0 }, 0, w, h),
        }
    } else {
        match body {
            BodyType::BODY => (1537, 0, 512, 1024),
            BodyType::NECKLACE => (1537, 0, 512, 128),
            BodyType::HAT if !masked => (1537, 0, w, h),
            _ => (0, 0, aw, ah),
        }
    };
    let (rw, rh) = if masked { (rw, rh) } else { (w, h) };
    [
        x as f32 / aw as f32,
        y as f32 / ah as f32,
        rw as f32 / aw as f32,
        rh as f32 / ah as f32,
    ]
}
