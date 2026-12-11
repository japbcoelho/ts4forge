//! Sim descriptions.
//! References: TS4SimRipper Proto/*.cs (protobuf-net classes: field numbers are in the [ProtoMember(N)]
//! attributes; SaveGameData -> sims -> SimData, OutfitList, BlobSimFacialCustomizationData, physique,
//! skin tone, pelt layers, genetics), Form1.cs (how a save is opened and SimData turned into parts,
//! modifiers and sculpts), SIMInfo.cs. Saves are DBPF packages (save data resource type 0x0000000D);
//! tray files (.trayitem, .householdbinary, .sgi) carry the same protobufs.

mod proto;
mod save;
mod spec;
mod tray;
pub use spec::{SpecDetails, SpecOutfit, SpecPart};

use serde::{Deserialize, Serialize};
use ts4_types::{Age, BodyType, Gender, OutfitCategory, Species};

pub type Result<T> = anyhow::Result<T>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartRef {
    /// CASP instance.
    pub instance: u64,
    pub body_type: BodyType,
    /// Colour shift (0 = none).
    pub color_shift: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outfit {
    pub category: OutfitCategory,
    pub index: u32,
    pub parts: Vec<PartRef>,
}

/// Everything needed to build one Sim, independent of where it came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SimDescription {
    pub first_name: String,
    pub last_name: String,
    pub sim_id: u64,
    pub household: Option<String>,
    pub age: Age,
    pub gender: Gender,
    pub species: Species,
    /// Frame (body shape) gender: masculine/feminine frame may differ from gender.
    pub frame: Gender,
    /// TONE instance and its value shift.
    pub skin_tone: u64,
    pub skin_tone_shift: f32,
    /// heavy, fit, lean, bony, pregnant, hips wide, hips narrow, waist wide, waist narrow (0..1).
    pub physique: [f32; 9],
    pub outfits: Vec<Outfit>,
    /// Index into `outfits` shown by default.
    pub current_outfit: usize,
    /// (SMOD instance, weight -1..1).
    pub face_modifiers: Vec<(u64, f32)>,
    pub body_modifiers: Vec<(u64, f32)>,
    /// Sculpt instances.
    pub sculpts: Vec<u64>,
    /// Pet pelt layers (PeltLayer instance, ARGB colour).
    pub pelt_layers: Vec<(u64, u32)>,
    /// Occult form bits (SimOccult).
    pub occult: u32,
    /// Raw source (save/tray path + index) for traceability.
    pub source: Option<String>,
}

/// One entry of a save or tray listing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SimListing {
    pub index: usize,
    pub sim: SimDescription,
    pub world: Option<String>,
}

/// Read every Sim of a .save file.
pub fn read_save(path: &std::path::Path) -> Result<Vec<SimListing>> {
    save::read(path)
}

/// Read every Sim of a tray item (.trayitem plus its sibling .householdbinary/.sgi files, same instance).
pub fn read_tray(path: &std::path::Path) -> Result<Vec<SimListing>> {
    tray::read(path)
}

/// Creation spec (TOML or JSON) written by the user or by an AI: parts/tones/sliders by catalog name,
/// instance or "random", with optional constraints. Example in crates/ts4-sim/examples/spec.toml.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimSpec {
    pub first_name: String,
    pub last_name: String,
    /// "YoungAdult", "Adult"... default YoungAdult.
    pub age: Option<String>,
    pub gender: Option<String>,
    pub species: Option<String>,
    pub frame: Option<String>,
    /// Name, instance or "random".
    pub skin_tone: Option<String>,
    pub skin_tone_shift: Option<f32>,
    pub physique: Option<[f32; 9]>,
    /// body type name -> part (name, instance or "random"); colour shift optional as "name@shift".
    pub parts: std::collections::BTreeMap<String, String>,
    /// modifier name or instance -> weight
    pub face_modifiers: std::collections::BTreeMap<String, f32>,
    pub body_modifiers: std::collections::BTreeMap<String, f32>,
    pub sculpts: Vec<String>,
    /// Start from an existing Sim ("save:PATH#INDEX" or "tray:PATH#INDEX") and apply the rest as edits.
    pub base: Option<String>,
    /// Seed for "random" choices (deterministic output).
    pub seed: Option<u64>,
    /// Restrict random choices to these sources ("base", "EP01", "mods").
    pub random_sources: Vec<String>,
    /// Ordered outfits and saved state for a standalone, lossless dump.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<SpecDetails>,
}
