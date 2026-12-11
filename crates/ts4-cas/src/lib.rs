//! CAS resources and the catalog.
//! References: TS4SimRipper CASP.cs, TONE.cs, SMOD.cs, Sculpt.cs, CASModifierTuning.cs, GameFileHandler.cs
//! (how names/STBLs are looked up); sims4-strings (STBL, CASP name parsing).

mod binary;
mod casp;
mod catalog;
mod shapes;
mod tone;
mod tuning;

use serde::{Deserialize, Serialize};
use ts4_types::{AgeGender, BodyType, ResourceKey};

pub type Result<T> = anyhow::Result<T>;

/// One LOD of a CAS part: its GEOM keys.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CaspLod {
    pub level: u8,
    pub geoms: Vec<ResourceKey>,
}

/// CAS part (CASP), every version up to the current game (0x2C..0x34+; unknown trailing data kept).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Casp {
    pub version: u32,
    pub name: String,
    pub sort_priority: f32,
    pub swatch_order: u16,
    pub outfit_id: u32,
    pub material_hash: u32,
    pub param_flags: u8,
    pub param_flags2: u8,
    pub exclude_part_flags: u64,
    pub exclude_part_flags2: u64,
    pub exclude_modifier_region_flags: u64,
    /// (category, value) tag pairs.
    pub tags: Vec<(u16, u32)>,
    pub title_key: u32,
    pub desc_key: u32,
    pub texture_space: u8,
    pub body_type: BodyType,
    pub body_sub_type: u32,
    pub age_gender: AgeGender,
    pub species: u32,
    pub pack_id: u16,
    /// Swatch colours, ARGB.
    pub swatch_colors: Vec<u32>,
    pub occult_bits: u32,
    pub opposite_gender_part: u64,
    pub fallback_part: u64,
    pub naked_key: Option<ResourceKey>,
    pub parent_key: Option<ResourceKey>,
    pub sort_layer: i32,
    pub lods: Vec<CaspLod>,
    pub slot_keys: Vec<ResourceKey>,
    pub diffuse: Option<ResourceKey>,
    pub shadow: Option<ResourceKey>,
    pub composition_method: u8,
    pub region_map: Option<ResourceKey>,
    /// (region, layer) overrides.
    pub overrides: Vec<(u8, f32)>,
    pub normal_map: Option<ResourceKey>,
    pub specular: Option<ResourceKey>,
    pub uv_override: u32,
    pub emission: Option<ResourceKey>,
    /// Full resource reference table (I64GT).
    pub refs: Vec<ResourceKey>,
    pub exclude_part_flags_list: Vec<u64>,
    /// Unrecognized data between known fields and the reference table.
    pub unknown_before_refs: Vec<u8>,
    pub trailing_bytes: Vec<u8>,
}

/// Skin tone (TONE), versions 6..12+.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tone {
    pub version: u32,
    /// Per age/gender skin texture instance (RLE2/DST) for versions < 10, or skin sets for >= 10.
    pub skin_sets: Vec<ToneSkinSet>,
    pub overlays: Vec<(AgeGender, u64)>,
    pub opacity: u32,
    pub swatch_colors: Vec<u32>,
    pub sort_order: f32,
    pub tuning_instance: u64,
    pub tags: Vec<(u16, u32)>,
    pub slider_low: f32,
    pub slider_high: f32,
    pub slider_increment: f32,
    pub saturation: u16,
    pub hue: u16,
    pub skin_panel: u16,
    /// Three additional floats found after the slider in version 12.
    pub version12_parameters: Option<[f32; 3]>,
    pub trailing_bytes: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToneSkinSet {
    pub texture: u64,
    pub overlay_texture: u64,
    pub overlay_multiplier: f32,
    pub makeup_opacity: f32,
    pub makeup_opacity2: f32,
    pub overlays: Vec<(AgeGender, u64)>,
}

/// Sim modifier (SMOD): face/body slider.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Smod {
    pub version: u32,
    pub age_gender: AgeGender,
    pub region: u32,
    pub sub_region: u32,
    pub link_tag: u32,
    pub bone_pose: Option<ResourceKey>,
    pub dmap_shape: Option<ResourceKey>,
    pub dmap_normal: Option<ResourceKey>,
    pub bgeo: Vec<ResourceKey>,
    /// (bone hash, multiplier).
    pub bone_entries: Vec<(u32, f32)>,
}

/// Sculpt: preset face/body shape.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sculpt {
    pub version: u32,
    pub age_gender: AgeGender,
    pub region: u32,
    pub sub_region: u32,
    pub link_tag: u32,
    pub texture: Option<ResourceKey>,
    pub specular: Option<ResourceKey>,
    pub bumpmap: Option<ResourceKey>,
    pub dmap_shape: Option<ResourceKey>,
    pub dmap_normal: Option<ResourceKey>,
    pub bone_delta: Option<ResourceKey>,
    pub bgeo: Vec<ResourceKey>,
}

/// String table (STBL v5): key hash -> text.
pub use shapes::parse_stbl;

/// Name and modifier-scale tuning (CASModifierTuning): per age/species scale of each SMOD/sculpt.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModifierTuning {
    /// (modifier instance, age_gender, species) -> scale
    pub scales: Vec<(u64, AgeGender, u32, f32)>,
    #[serde(default)]
    pub occult_scales: std::collections::BTreeMap<String, Vec<(u64, AgeGender, u32, f32)>>,
}

/// What kind of item a catalog entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemKind {
    Part,
    SkinTone,
    Modifier,
    Sculpt,
}

/// One searchable catalog entry (parts, skin tones, sliders, sculpts), from game, packs or mods.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogItem {
    pub kind: ItemKind,
    pub key: ResourceKey,
    /// Internal name (CASP name, SMOD/sculpt name from the NameMap or resource).
    pub name: String,
    /// Display name from the string tables (language given to `Catalog::build`), when known.
    pub display_name: Option<String>,
    pub body_type: Option<BodyType>,
    pub age_gender: AgeGender,
    pub species: u32,
    pub swatch_colors: Vec<u32>,
    /// "base", pack folder ("EP01") or "mod:<relative path>".
    pub source: String,
    pub tags: Vec<(u16, u32)>,
    /// Thumbnail resource key when one exists.
    pub thumbnail: Option<ResourceKey>,
    /// Allowed in CAS random / shown in CAS UI (param flags).
    pub show_in_ui: bool,
    pub allow_random: bool,
}

/// Searchable catalog of everything a Sim can wear or be shaped with.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub items: Vec<CatalogItem>,
    pub failures: Vec<(ResourceKey, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct CatalogQuery {
    pub kind: Option<ItemKind>,
    pub body_type: Option<BodyType>,
    pub age_gender: Option<AgeGender>,
    pub species: Option<u32>,
    /// Case-insensitive substring of name or display name.
    pub text: Option<String>,
    pub source: Option<String>,
    pub only_mods: bool,
    pub only_ui: bool,
}
