//! Sim texture compositing on the GPU.
//! References: TS4SimRipper SkinBlender.cs (skin tone + overlays + age/physique detail, makeup, tattoos,
//! composition methods, sort layers), PeltBlender.cs/PeltLayer.cs (pets), ColorShift.cs, PreviewControl.cs
//! (how diffuse/normal/specular atlases are built per part and which parts share the body atlas).
//! Compositing runs on the GPU (ts4_gpu::Gpu, WGSL compute or render passes); decoding
//! the source textures is CPU work in ts4-image.

use ts4_assemble::{AssembledSim, PartTextures};
use ts4_image::Rgba8Image;

pub type Result<T> = anyhow::Result<T>;

#[derive(Clone, Debug)]
pub struct TextureOptions {
    /// Atlas size; TS4 body atlas is 1024x2048, `hq` doubles it.
    pub hq: bool,
    /// Bake the skin tone into clothing alpha holes (like SimRipper) or keep separate.
    pub bake_skin_under_clothes: bool,
}

impl Default for TextureOptions {
    fn default() -> Self {
        Self {
            hq: false,
            bake_skin_under_clothes: true,
        }
    }
}

/// One material's texture set.
#[derive(Clone, Debug)]
pub struct MaterialTextures {
    pub name: String,
    pub diffuse: Rgba8Image,
    pub normal: Option<Rgba8Image>,
    pub specular: Option<Rgba8Image>,
    pub emission: Option<Rgba8Image>,
    /// Uses alpha (hair, lashes, glasses): exporters set alpha blend/clip.
    pub alpha: bool,
}

/// Every material of the Sim. `materials[0]` is the shared body atlas (skin + clothing); parts with
/// their own texture space (hair, accessories, eyes) get their own entries. `part_material[i]` maps
/// `AssembledSim::parts[i]` to its material index.
#[derive(Clone, Debug)]
pub struct SimTextures {
    pub materials: Vec<MaterialTextures>,
    pub part_material: Vec<usize>,
}

mod device;
mod material;
pub mod pelt;
mod skin;
mod sources;
#[cfg(test)]
mod tests;

use anyhow::Context;
use material::{Layer, Maps, atlas_size};
use sources::Sources;
use ts4_cas::Tone;
use ts4_types::{BodyType, Species, rtype};

pub struct Compositor {
    painter: device::Painter,
}

fn garment(body: BodyType) -> bool {
    matches!(
        body,
        BodyType::BODY
            | BodyType::TOP
            | BodyType::BOTTOM
            | BodyType::SHOES
            | BodyType::GLOVES
            | BodyType::SOCKS
            | BodyType::TIGHTS
            | BodyType::SADDLE
            | BodyType::BLANKET
    )
}

impl Compositor {
    pub fn new(gpu: &ts4_gpu::Gpu) -> Result<Self> {
        Ok(Self {
            painter: device::Painter::new(gpu),
        })
    }

    pub fn composite(
        &self,
        index: &ts4_dbpf::ContentIndex,
        sim: &AssembledSim,
        opts: &TextureOptions,
    ) -> Result<SimTextures> {
        let sources = Sources {
            index,
            painter: &self.painter,
        };
        let desc = &sim.description;
        let size = atlas_size(desc.species, opts.hq);
        let tone = if desc.skin_tone != 0 {
            index
                .get_instance(rtype::TONE, desc.skin_tone)?
                .map(|b| Tone::parse(&b))
                .transpose()
                .with_context(|| format!("skin tone {:016X}", desc.skin_tone))?
        } else {
            None
        };
        let makeup = tone
            .as_ref()
            .and_then(|t| t.skin_sets.first())
            .map_or([1.; 2], |set| [set.makeup_opacity, set.makeup_opacity2]);
        let mut layers = Vec::new();
        let mut own = Vec::new();
        let mut part_material = vec![0; sim.parts.len()];
        for (i, part) in sim.parts.iter().enumerate() {
            let mut layer = Layer {
                body: part.body_type,
                textures: part.textures.clone(),
                mesh: !part.meshes.is_empty(),
            };
            let split_clothing = !opts.bake_skin_under_clothes
                && layer.mesh
                && garment(layer.body)
                && layer.textures.diffuse.is_some();
            // Keep a separated garment's cast shadow on the body. Baking it
            // into the garment itself would fill otherwise transparent holes.
            if split_clothing
                && !part.own_texture_space
                && let Some(shadow) = layer.textures.shadow.take()
            {
                layers.push(Layer {
                    body: layer.body,
                    mesh: false,
                    textures: PartTextures {
                        shadow: Some(shadow),
                        sort_layer: layer.textures.sort_layer,
                        composition_method: layer.textures.composition_method,
                        ..Default::default()
                    },
                });
            }
            if part.own_texture_space || split_clothing {
                own.push((i, layer));
            } else {
                layers.push(layer);
            }
        }
        layers.extend(sim.overlay_parts.iter().map(|(body, _, textures)| Layer {
            body: *body,
            textures: textures.clone(),
            mesh: false,
        }));
        layers.sort_by_key(|l| {
            (
                std::cmp::Reverse(l.textures.composition_method),
                l.textures.sort_layer,
            )
        });
        let human_skin = desc.species == Species::Human && desc.occult & 32 == 0;
        let skin = if human_skin {
            let details: Vec<_> = layers
                .iter()
                .filter(|l| l.textures.composition_method == 3)
                .map(|l| l.textures.diffuse)
                .collect();
            sources.skin(desc, tone.as_ref(), size, &details)?
        } else {
            let fur = sources.fur(desc, size, None)?;
            if desc.species == Species::Human {
                let mut skin = self.painter.canvas(size);
                self.painter.draw(
                    &mut skin,
                    &fur.image,
                    None,
                    device::Params::new(device::Op::CropSkin),
                );
                skin
            } else {
                fur
            }
        };
        let mut body = Maps::new(skin);
        for layer in layers {
            let diffuse = sources.diffuse(layer.textures.diffuse)?;
            body.layer(
                &sources,
                &layer,
                diffuse.as_ref(),
                desc.species,
                true,
                makeup,
                human_skin,
            )?;
        }
        let mut materials = vec![body.finish(&sources, "body".to_owned(), false)?];
        for (i, layer) in own {
            let part = &sim.parts[i];
            let diffuse = sources.diffuse(layer.textures.diffuse)?;
            let (aw, ah) = atlas_size(desc.species, false);
            let atlas_layout = diffuse.as_ref().is_none_or(|t| {
                u64::from(t.width()) * u64::from(ah) == u64::from(t.height()) * u64::from(aw)
            });
            let dims = if atlas_layout {
                size
            } else {
                let t = diffuse.as_ref().expect("native texture size");
                (t.width(), t.height())
            };
            let mut maps = Maps::new(self.painter.canvas(dims));
            maps.layer(
                &sources,
                &layer,
                diffuse.as_ref(),
                desc.species,
                atlas_layout,
                makeup,
                false,
            )?;
            if layer.body == BodyType::WINGS
                && desc.occult & 64 != 0
                && !desc.pelt_layers.is_empty()
            {
                maps.diffuse = sources.fur(desc, dims, Some(&maps.diffuse.image))?;
            }
            let name = format!("{}_{:016X}_{i}", part.casp_name, part.casp.instance);
            part_material[i] = materials.len();
            materials.push(maps.finish(&sources, name, true)?);
        }
        Ok(SimTextures {
            materials,
            part_material,
        })
    }
}
