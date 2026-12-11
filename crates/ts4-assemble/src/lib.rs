//! Builds the 3D Sim.
//! Reference: TS4SimRipper PreviewControl.cs GetCurrentModel (part selection, LOD, frame change,
//! physique/age morphs, SMOD sliders, sculpts, BOND, exclusion flags and region maps, waist filler,
//! head/body base meshes from Resources/*.simgeom), Form1.cs (modifier lists), RegionMap.cs.
//! Morphs run on the RTX through ts4_morph::MorphEngine.

mod parts;
mod regions;
mod shaping;

use anyhow::Context;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use ts4_cas::{Casp, ModifierTuning};
use ts4_mesh::{Geom, Rig};
use ts4_sim::SimDescription;
use ts4_types::{Age, AgeGender, Gender, Species, fnv::fnv64, rtype};
use ts4_types::{BodyType, ResourceKey};

pub type Result<T> = anyhow::Result<T>;

#[derive(Clone, Debug)]
pub struct AssembleOptions {
    /// 0 = highest detail.
    pub lod: u8,
    /// Which outfit of the description; None = `current_outfit`.
    pub outfit: Option<usize>,
    pub apply_morphs: bool,
    /// Replace parts per body type before building (spec edits).
    pub overrides: Vec<(BodyType, u64)>,
}

impl Default for AssembleOptions {
    fn default() -> Self {
        Self {
            lod: 0,
            outfit: None,
            apply_morphs: true,
            overrides: Vec::new(),
        }
    }
}

/// Texture references a part needs for compositing (filled from the CASP and the GEOM shader params).
#[derive(Clone, Debug, Default)]
pub struct PartTextures {
    pub diffuse: Option<ResourceKey>,
    pub shadow: Option<ResourceKey>,
    pub normal: Option<ResourceKey>,
    pub specular: Option<ResourceKey>,
    pub emission: Option<ResourceKey>,
    pub composition_method: u8,
    pub sort_layer: i32,
    pub color_shift: u64,
}

/// One part of the built Sim (a hair, a top, the head...).
#[derive(Clone, Debug)]
pub struct AssembledPart {
    pub body_type: BodyType,
    /// Selected CASP. Instance zero denotes a base mesh loaded directly without a CASP.
    pub casp: ResourceKey,
    pub casp_name: String,
    /// Morphed meshes of this part (a part may have several GEOMs).
    pub meshes: Vec<Geom>,
    pub textures: PartTextures,
    /// Uses its own texture space (hair, accessories) instead of the shared body atlas.
    pub own_texture_space: bool,
}

/// The built Sim: parts with morphed meshes, the rig, and texture-only layers (makeup, tattoos...).
#[derive(Clone, Debug)]
pub struct AssembledSim {
    pub description: SimDescription,
    pub rig: Rig,
    pub parts: Vec<AssembledPart>,
    /// CASPs without geometry that only paint the atlas (makeup, tattoos, freckles...), in layer order.
    pub overlay_parts: Vec<(BodyType, ResourceKey, PartTextures)>,
    /// Non-fatal problems (missing mod part, unreadable map) for the log.
    pub warnings: Vec<String>,
}

pub struct Assembler<'a> {
    pub index: &'a ts4_dbpf::ContentIndex,
    pub catalog: &'a ts4_cas::Catalog,
    pub morph: &'a ts4_morph::MorphEngine,
    tuning: ModifierTuning,
    tuning_warning: Option<String>,
    casps: Mutex<HashMap<ResourceKey, Arc<Casp>>>,
    rigs: Mutex<HashMap<(Species, Age, u64), (Rig, Vec<String>)>>,
}

/// Working metadata for choosing per-mesh deformations. All meshes of a part share the selected LOD.
struct BuildPart {
    part: AssembledPart,
    gender: AgeGender,
    lod: u8,
}

fn adult_frame(sim: &SimDescription) -> bool {
    sim.species == Species::Human
        && matches!(
            sim.age,
            Age::Teen | Age::YoungAdult | Age::Adult | Age::Elder
        )
}

fn species_letter(species: Species, age: Age) -> char {
    match species {
        Species::Human => 'u',
        Species::Dog => 'd',
        Species::LittleDog if age == Age::Child => 'd',
        Species::LittleDog => 'l',
        Species::Cat => 'c',
        Species::Horse => 'h',
        Species::Fox => 'f',
    }
}

fn gender_letter(gender: Gender) -> char {
    match gender {
        Gender::Female => 'f',
        Gender::Male => 'm',
    }
}

fn rig_id(sim: &SimDescription) -> u64 {
    if sim.species == Species::Human {
        if sim.occult & 32 != 0 {
            return 0x60fa_a42f_9b0b_4e39;
        }
        if sim.occult & 64 != 0 {
            return fnv64("nuRig");
        }
    }
    let age = match (sim.age, sim.species) {
        (Age::Infant, Species::Human) => 'i',
        (Age::Toddler, Species::Human) => 'p',
        (Age::Infant | Age::Toddler | Age::Child, _) => 'c',
        _ => 'a',
    };
    fnv64(&format!("{age}{}Rig", species_letter(sim.species, sim.age)))
}

fn asset(name: &str) -> Result<&'static [u8]> {
    macro_rules! lookup {
        ($($file:literal),+ $(,)?) => {
            match name {
                $($file => Ok(include_bytes!(concat!("../data/", $file)).as_slice()),)+
                _ => anyhow::bail!("no bundled {name}"),
            }
        };
    }
    lookup!(
        "cuHead_lod0.simgeom",
        "cuBodyComplete_lod0.simgeom",
        "puHead_lod0.simgeom",
        "puBodyComplete_lod0.simgeom",
        "yfHead_lod0.simgeom",
        "yfBodyComplete_lod0.simgeom",
        "ymHead_lod0.simgeom",
        "ymBodyComplete_lod0.simgeom",
        "WaistFiller.simgeom",
        "yfBody_Male_Shape.deformermap",
        "yfBody_Male_Normals.deformermap",
        "ymBody_Female_Shape.deformermap",
        "ymBody_Female_Normals.deformermap",
    )
}

fn warned<T>(result: Result<T>, warnings: &mut Vec<String>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            warnings.push(format!("{error:#}"));
            None
        }
    }
}

impl<'a> Assembler<'a> {
    pub fn new(
        index: &'a ts4_dbpf::ContentIndex,
        catalog: &'a ts4_cas::Catalog,
        morph: &'a ts4_morph::MorphEngine,
    ) -> Result<Self> {
        let (tuning, tuning_warning) = match ModifierTuning::load(index) {
            Ok(tuning) => (tuning, None),
            Err(error) => (
                ModifierTuning::default(),
                Some(format!("Modifier tuning: {error:#}; using unit scales")),
            ),
        };
        Ok(Self {
            index,
            catalog,
            morph,
            tuning,
            tuning_warning,
            casps: Mutex::default(),
            rigs: Mutex::default(),
        })
    }

    fn key(&self, kind: u32, instance: u64) -> ResourceKey {
        self.index
            .find_instance(kind, instance)
            .unwrap_or(ResourceKey::new(kind, 0, instance))
    }

    fn read<T>(&self, key: ResourceKey, parse: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
        let bytes = self
            .index
            .get(&key)
            .with_context(|| format!("reading {key}"))?
            .with_context(|| format!("missing resource {key}"))?;
        parse(&bytes).with_context(|| format!("decoding {key}"))
    }

    fn casp(&self, key: ResourceKey) -> Result<Arc<Casp>> {
        if let Some(part) = self
            .casps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return Ok(Arc::clone(part));
        }
        let part = Arc::new(self.read(key, Casp::parse)?);
        self.casps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, Arc::clone(&part));
        Ok(part)
    }

    fn rig(&self, sim: &SimDescription, warnings: &mut Vec<String>) -> Rig {
        let id = rig_id(sim);
        let cache_key = (sim.species, sim.age, id);
        if let Some((rig, notes)) = self
            .rigs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&cache_key)
        {
            warnings.extend_from_slice(notes);
            return rig.clone();
        }
        let mut notes = Vec::new();
        let rig = warned(
            self.read(self.key(rtype::RIG, id), |bytes| {
                let rig = Rig::parse(bytes)?;
                anyhow::ensure!(!rig.bones.is_empty(), "empty rig");
                Ok(rig)
            }),
            &mut notes,
        )
        .or_else(|| {
            warned(
                Rig::bundled(sim.species, sim.age)
                    .with_context(|| format!("bundled {:?} {:?} rig", sim.species, sim.age)),
                &mut notes,
            )
        })
        .unwrap_or_default();
        self.rigs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(cache_key, (rig.clone(), notes.clone()));
        warnings.extend(notes);
        rig
    }

    pub fn assemble(&self, sim: &SimDescription, opts: &AssembleOptions) -> Result<AssembledSim> {
        let mut warnings: Vec<_> = self.tuning_warning.iter().cloned().collect();
        let mut rig = self.rig(sim, &mut warnings);
        let mut overlays = Vec::new();
        let mut parts = self.parts(sim, opts, &mut overlays, &mut warnings)?;
        if opts.apply_morphs && !parts.is_empty() {
            self.shape(sim, &mut parts, &mut rig, &mut warnings)?;
        }
        overlays.sort_by_key(|(_, _, textures)| textures.sort_layer);
        Ok(AssembledSim {
            description: sim.clone(),
            rig,
            parts: parts.into_iter().map(|p| p.part).collect(),
            overlay_parts: overlays,
            warnings,
        })
    }
}
