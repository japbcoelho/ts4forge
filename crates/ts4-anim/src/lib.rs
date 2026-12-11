//! Game animations.
//! CLIP resources (type 0x6B20C4F3): header (clip name, actor/rig info, events) + embedded clip data with
//! compressed channels per bone (translation, orientation, scale; facial bones too). Layout reference:
//! https://github.com/Llama-Logic/Binary-Templates (Clip_0x6b20c4f3.bt). Curve sampling runs on the GPU;
//! parsing is CPU work.

use serde::{Deserialize, Serialize};
use ts4_types::{Age, ResourceKey, Species};

pub type Result<T> = anyhow::Result<T>;

pub const CLIP_TYPE: u32 = 0x6B20_C4F3;

/// Cheap header-level description of one clip, for the catalog.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipInfo {
    pub key: ResourceKey,
    pub name: String,
    /// Actor prefix of the name ("a", "c", "p", "i", "ad", "ac", "al", "cd", "cc", "ah", "a2a"...).
    pub prefix: String,
    /// Ages/species this clip is made for (from the prefix, checked against the rig's bones).
    pub ages: Vec<Age>,
    pub species: Species,
    pub frame_count: u32,
    pub fps: f32,
    pub duration: f32,
    /// Animates face bones (expressions, lip sync).
    pub facial: bool,
    /// "base", pack folder or "mod:<path>".
    pub source: String,
}

/// One bone's channels, already decompressed to keyframes (seconds).
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub bone_hash: u32,
    pub translations: Vec<(f32, [f32; 3])>,
    pub rotations: Vec<(f32, [f32; 4])>,
    pub scales: Vec<(f32, [f32; 3])>,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub info: ClipInfo,
    pub tracks: Vec<Track>,
}

/// Parse only what the catalog needs (fast).
pub use clip::{DecodedChannel, decode_channels, parse_clip, parse_clip_info};

/// Every clip of the content index (game, packs, mods).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ClipCatalog {
    pub clips: Vec<ClipInfo>,
    pub failures: Vec<(ResourceKey, String)>,
}

/// A clip sampled at a fixed rate onto a rig: per bone of the rig (index order), local TRS per frame.
#[derive(Clone, Debug)]
pub struct SampledClip {
    pub name: String,
    pub fps: f32,
    pub frame_count: u32,
    /// (rig bone index, translations[frame], rotations[frame], scales[frame]); bones the clip does not move are absent.
    pub channels: Vec<(usize, Vec<[f32; 3]>, Vec<[f32; 4]>, Vec<[f32; 3]>)>,
}

/// Samples clips on the RTX (WGSL compute): curve evaluation, quaternion normalisation, rig mapping.
pub use sampler::AnimSampler;

mod catalog;
mod clip;
mod glb;
mod sampler;
pub use glb::{AnimationWriter, ClipRequest, append_to_glb, subtree_hashes, write_animation_glb};
