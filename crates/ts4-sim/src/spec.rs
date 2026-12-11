//! Compact creation specs and ordered, self-contained dumps of a saved Sim.
//! Default CAS flags follow TS4SimRipper CASP.cs and Enums.cs.

use crate::{
    Age, BodyType, Gender, Outfit, OutfitCategory, PartRef, Result, SimDescription, SimSpec,
    Species, read_save, read_tray,
};
use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::OnceLock,
};
use ts4_cas::{Casp, Catalog, CatalogItem, CatalogQuery, ItemKind};
use ts4_dbpf::{ContentConfig, ContentIndex, Origin};
use ts4_types::AgeGender;

/// Values not representable in the compact, single-outfit creation syntax.
/// Identifiers are strings so even unsigned 64-bit mod IDs fit in TOML.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpecDetails {
    pub sim_id: String,
    pub household: Option<String>,
    pub source: Option<String>,
    pub occult: u32,
    pub current_outfit: usize,
    pub outfits: Vec<SpecOutfit>,
    pub face_modifiers: Vec<(String, f32)>,
    pub body_modifiers: Vec<(String, f32)>,
    pub pelt_layers: Vec<(String, u32)>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpecOutfit {
    pub category: OutfitCategory,
    pub index: u32,
    pub parts: Vec<SpecPart>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpecPart {
    pub body_type: String,
    pub instance: String,
    pub color_shift: String,
}

fn hex(n: u64) -> String {
    format!("0x{n:016X}")
}
fn number(s: &str) -> Result<u64> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(h, 16)
    } else {
        s.parse::<u64>()
    }
    .with_context(|| format!("invalid numeric identifier {s:?}"))
}
fn slot(s: &str) -> Result<BodyType> {
    BodyType::from_name(s)
        .or_else(|| u32::try_from(number(s).ok()?).ok().map(BodyType))
        .with_context(|| format!("unknown body type {s:?}"))
}
fn slot_name(slot: BodyType) -> String {
    static NAMES: OnceLock<BTreeMap<BodyType, &'static str>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            BodyType::ALL_KNOWN
                .iter()
                .filter_map(|bt| Some((*bt, bt.name()?)))
                .collect()
        })
        .get(&slot)
        .map_or_else(|| slot.0.to_string(), |s| (*s).to_owned())
}
fn gender(s: &str) -> Result<Gender> {
    match s.to_ascii_lowercase().as_str() {
        "female" | "f" => Ok(Gender::Female),
        "male" | "m" => Ok(Gender::Male),
        _ => bail!("unknown gender {s:?}"),
    }
}
fn age(s: &str) -> Result<Age> {
    match s.to_ascii_lowercase().replace([' ', '-', '_'], "").as_str() {
        "baby" => Ok(Age::Baby),
        "infant" => Ok(Age::Infant),
        "toddler" => Ok(Age::Toddler),
        "child" => Ok(Age::Child),
        "teen" => Ok(Age::Teen),
        "youngadult" | "ya" => Ok(Age::YoungAdult),
        "adult" => Ok(Age::Adult),
        "elder" => Ok(Age::Elder),
        _ => bail!("unknown age {s:?}"),
    }
}
fn species(s: &str) -> Result<Species> {
    match s.to_ascii_lowercase().replace([' ', '-', '_'], "").as_str() {
        "human" => Ok(Species::Human),
        "dog" => Ok(Species::Dog),
        "cat" => Ok(Species::Cat),
        "littledog" | "smalldog" => Ok(Species::LittleDog),
        "horse" => Ok(Species::Horse),
        "fox" => Ok(Species::Fox),
        _ => bail!("unknown species {s:?}"),
    }
}

fn neutral() -> SimDescription {
    SimDescription {
        first_name: String::new(),
        last_name: String::new(),
        sim_id: 0,
        household: None,
        age: Age::YoungAdult,
        gender: Gender::Female,
        species: Species::Human,
        frame: Gender::Female,
        skin_tone: 0,
        skin_tone_shift: 0.0,
        physique: [0.0; 9],
        outfits: vec![Outfit {
            category: OutfitCategory::Everyday,
            index: 0,
            parts: vec![],
        }],
        current_outfit: 0,
        face_modifiers: vec![],
        body_modifiers: vec![],
        sculpts: vec![],
        pelt_layers: vec![],
        occult: 1,
        source: None,
    }
}

fn base_selector(s: &str) -> Result<(&str, &str, usize)> {
    let (kind, selector) = s
        .split_once(':')
        .context("base must be save:PATH#N or tray:PATH#N")?;
    ensure!(
        matches!(kind, "save" | "tray"),
        "unknown base kind {kind:?}"
    );
    let (path, n) = selector
        .rsplit_once('#')
        .context("base needs a zero-based #INDEX")?;
    ensure!(!path.is_empty(), "base path is empty");
    Ok((kind, path, n.parse().context("invalid base Sim index")?))
}

fn load_base(s: &str) -> Result<SimDescription> {
    let (kind, path, index) = base_selector(s)?;
    let list = if kind == "save" {
        read_save(Path::new(path))?
    } else {
        read_tray(Path::new(path))?
    };
    list.into_iter()
        .find(|l| l.index == index)
        .map(|l| l.sim)
        .with_context(|| format!("no Sim at {s}"))
}

#[derive(Clone, Copy)]
struct Fit {
    age: AgeGender,
    gender: Gender,
    species: Species,
}
impl Fit {
    fn matches(self, item: &CatalogItem) -> bool {
        let mask = item.age_gender;
        let unknown_species =
            item.species == 0 && matches!(item.kind, ItemKind::Modifier | ItemKind::Sculpt);
        (unknown_species || item.species.max(1) == self.species as u32)
            && (mask.age().0 == 0 || mask.intersects(self.age))
            && (mask.gender().0 == 0 || mask.intersects(self.gender.flag()))
    }
}

struct Choices<'a> {
    catalog: &'a Catalog,
    sources: &'a [String],
    rng: fastrand::Rng,
    fit: Fit,
}
impl Choices<'_> {
    fn saved_reference(
        &mut self,
        kind: ItemKind,
        body_type: Option<BodyType>,
        value: &str,
    ) -> Result<u64> {
        match number(value) {
            Ok(id) => Ok(id),
            Err(_) => self.lookup(kind, body_type, value),
        }
    }
    fn candidates(&self, kind: ItemKind, body_type: Option<BodyType>) -> Vec<&CatalogItem> {
        let mut rows = self.catalog.query(&CatalogQuery {
            kind: Some(kind),
            body_type,
            ..Default::default()
        });
        rows.retain(|r| self.fit.matches(r));
        rows.sort_unstable_by_key(|r| r.key);
        rows
    }
    fn lookup(&mut self, kind: ItemKind, body_type: Option<BodyType>, value: &str) -> Result<u64> {
        let value = value.trim();
        if !value.eq_ignore_ascii_case("random") {
            // Some game names repeat (a hidden copy beside the CAS one); keep the one that fits.
            let row = match self.catalog.resolve(kind, value) {
                Ok(row) => row,
                Err(error) => {
                    let rows: Vec<_> = self
                        .candidates(kind, body_type)
                        .into_iter()
                        .filter(|r| r.name.eq_ignore_ascii_case(value))
                        .collect();
                    let shown: Vec<_> = rows.iter().copied().filter(|r| r.show_in_ui).collect();
                    match (rows.as_slice(), shown.as_slice()) {
                        ([one], _) | (_, [one]) => *one,
                        _ => return Err(error),
                    }
                }
            };
            ensure!(
                self.fit.matches(row),
                "{kind:?} {value:?} does not fit this age, gender or species"
            );
            ensure!(
                body_type.is_none() || row.body_type == body_type,
                "part {value:?} does not fit slot {body_type:?}"
            );
            return Ok(row.key.instance);
        }
        let ids: Vec<_> = self
            .candidates(kind, body_type)
            .into_iter()
            .filter(|r| r.allow_random)
            .filter(|r| {
                self.sources.is_empty()
                    || self.sources.iter().any(|s| {
                        s.eq_ignore_ascii_case(&r.source)
                            || (s.eq_ignore_ascii_case("mods") && r.source.starts_with("mod:"))
                    })
            })
            .map(|r| r.key.instance)
            .collect();
        ensure!(
            !ids.is_empty(),
            "no eligible random {kind:?} for slot {body_type:?} and sources {:?}",
            self.sources
        );
        Ok(ids[self.rng.usize(..ids.len())])
    }
}

fn apply_modifiers(
    target: &mut Vec<(u64, f32)>,
    edits: &BTreeMap<String, f32>,
    choices: &mut Choices<'_>,
) -> Result<()> {
    for (name, weight) in edits {
        ensure!(
            (-1.0..=1.0).contains(weight),
            "slider {name:?} weight must be between -1 and 1"
        );
        let id = choices.lookup(ItemKind::Modifier, None, name)?;
        if let Some(entry) = target.iter_mut().find(|e| e.0 == id) {
            entry.1 = *weight;
        } else {
            target.push((id, *weight));
        }
    }
    Ok(())
}

impl SpecDetails {
    fn restore(&self, sim: &mut SimDescription, choices: &mut Choices<'_>) -> Result<()> {
        sim.sim_id = if self.sim_id.is_empty() {
            0
        } else {
            number(&self.sim_id)?
        };
        sim.source.clone_from(&self.source);
        sim.household.clone_from(&self.household);
        sim.occult = self.occult;
        sim.current_outfit = self.current_outfit;
        sim.outfits = self
            .outfits
            .iter()
            .map(|o| {
                let parts = o
                    .parts
                    .iter()
                    .map(|p| {
                        let body_type = slot(&p.body_type)?;
                        Ok(PartRef {
                            instance: choices.saved_reference(
                                ItemKind::Part,
                                Some(body_type),
                                &p.instance,
                            )?,
                            body_type,
                            color_shift: number(&p.color_shift)?,
                        })
                    })
                    .collect::<Result<_>>()?;
                Ok(Outfit {
                    category: o.category,
                    index: o.index,
                    parts,
                })
            })
            .collect::<Result<_>>()?;
        ensure!(
            sim.current_outfit < sim.outfits.len().max(1),
            "current outfit index out of range"
        );
        let mut sliders = |pairs: &[(String, f32)]| -> Result<Vec<(u64, f32)>> {
            pairs
                .iter()
                .map(|(id, weight)| {
                    Ok((
                        choices.saved_reference(ItemKind::Modifier, None, id)?,
                        *weight,
                    ))
                })
                .collect()
        };
        sim.face_modifiers = sliders(&self.face_modifiers)?;
        sim.body_modifiers = sliders(&self.body_modifiers)?;
        sim.pelt_layers = self
            .pelt_layers
            .iter()
            .map(|(id, color)| Ok((number(id)?, *color)))
            .collect::<Result<_>>()?;
        Ok(())
    }
}

// A CatalogItem omits both default flags. Read the winning CASP when a missing
// slot requires them. Callers with custom content roots can pass their index.
fn default_index() -> Result<ContentIndex> {
    // Without a located game the index is empty and only the catalog rows decide.
    let game_dir = ts4_dbpf::locate::game_dir()
        .filter(|d| ts4_dbpf::locate::is_game_dir(d))
        .unwrap_or_default();
    let mods_dirs = std::env::var_os("TS4_MODS_DIR")
        .map(|s| std::env::split_paths(&s).collect())
        .unwrap_or_default();
    ContentIndex::build(&ContentConfig {
        game_dir,
        mods_dirs,
        ..Default::default()
    })
}

fn flagged(flags: u8, flags2: u8, gender: Gender) -> bool {
    let gender_default = match gender {
        Gender::Male => 2,
        Gender::Female => 4,
    };
    flags & 1 != 0 || flags2 & gender_default != 0
}

fn fill_defaults(
    outfit: &mut Outfit,
    choices: &Choices<'_>,
    index: Option<&ContentIndex>,
) -> Result<()> {
    let has = |bt| outfit.parts.iter().any(|p| p.body_type == bt);
    let missing: Vec<_> = [
        BodyType::HEAD,
        BodyType::HAIR,
        BodyType::TOP,
        BodyType::BOTTOM,
        BodyType::SHOES,
    ]
    .into_iter()
    .filter(|bt| {
        !has(*bt) && !(has(BodyType::BODY) && matches!(*bt, BodyType::TOP | BodyType::BOTTOM))
    })
    .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let local;
    let index = if let Some(i) = index {
        i
    } else {
        local = default_index()?;
        &local
    };
    for bt in missing {
        let mut chosen = None;
        for row in choices.candidates(ItemKind::Part, Some(bt)) {
            let Some(source) = index.source(&row.key) else {
                continue;
            };
            let same_source = match source.origin {
                Origin::BaseGame => row.source == "base",
                Origin::Pack(ref pack) => row.source.eq_ignore_ascii_case(pack),
                Origin::Mod(ref path) => row.source == format!("mod:{}", path.display()),
            };
            if !same_source {
                continue;
            }
            let Some(data) = index.get(&row.key)? else {
                continue;
            };
            let part = Casp::parse(&data)
                .with_context(|| format!("checking default flags for {}", row.key))?;
            if flagged(part.param_flags, part.param_flags2, choices.fit.gender) {
                chosen = Some(row.key.instance);
                break;
            }
        }
        let instance = chosen.with_context(|| {
            format!("no fitting DefaultForBodyType part for {bt:?}; specify the slot explicitly")
        })?;
        outfit.parts.push(PartRef {
            instance,
            body_type: bt,
            color_shift: 0,
        });
    }
    Ok(())
}

/// Face regions a game Sim always carries a preset for. Each preset paints the skin
/// details of its region (eyes, nose, mouth...), which the neutral detail texture leaves
/// transparent, so a fresh spec without them shows holes in the face.
const FACE_REGIONS: std::ops::RangeInclusive<u32> = 0..=6;

fn fill_default_sculpts(
    sim: &mut SimDescription,
    choices: &Choices<'_>,
    index: Option<&ContentIndex>,
) -> Result<()> {
    let local;
    let index = if let Some(i) = index {
        i
    } else {
        local = default_index()?;
        &local
    };
    let mut covered = std::collections::BTreeSet::new();
    for &id in &sim.sculpts {
        let row = choices
            .candidates(ItemKind::Sculpt, None)
            .into_iter()
            .find(|r| r.key.instance == id);
        if let Some(row) = row
            && let Some(data) = index.get(&row.key)?
            && let Ok(s) = ts4_cas::Sculpt::parse(&data)
        {
            covered.insert(s.region);
        }
    }
    for row in choices.candidates(ItemKind::Sculpt, None) {
        if row.source != "base" || !row.show_in_ui {
            continue;
        }
        let Some(data) = index.get(&row.key)? else {
            continue;
        };
        let Ok(s) = ts4_cas::Sculpt::parse(&data) else {
            continue;
        };
        if FACE_REGIONS.contains(&s.region)
            && s.sub_region == 0
            && s.texture.is_some()
            && covered.insert(s.region)
        {
            sim.sculpts.push(row.key.instance);
        }
    }
    Ok(())
}

impl SimSpec {
    /// Read a creation spec, resolving relative base paths beside the spec file.
    pub fn from_path(path: &Path) -> Result<Self> {
        let data =
            fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut spec: Self = match ext.as_str() {
            "json" => serde_json::from_str(&data)
                .with_context(|| format!("invalid JSON in {}", path.display()))?,
            "toml" => toml::from_str(&data)
                .with_context(|| format!("invalid TOML in {}", path.display()))?,
            _ => bail!("expected a .toml or .json spec, got {}", path.display()),
        };
        if let Some(base) = &spec.base {
            let (kind, raw, index) = base_selector(base)?;
            if Path::new(raw).is_relative() {
                let parent = path.parent().unwrap_or(Path::new("."));
                let full = std::path::absolute(parent.join(raw))?;
                spec.base = Some(format!("{kind}:{}#{index}", full.display()));
            }
        }
        Ok(spec)
    }

    /// Resolve catalog names, IDs and seeded choices into an appearance.
    /// When a default part needs its flags, use TS4_GAME_DIR and TS4_MODS_DIR.
    pub fn resolve(&self, catalog: &Catalog) -> Result<SimDescription> {
        self.resolve_impl(catalog, None)
    }

    /// Use the caller's existing winning packages for DefaultForBodyType flags.
    pub fn resolve_with_index(
        &self,
        catalog: &Catalog,
        index: &ContentIndex,
    ) -> Result<SimDescription> {
        self.resolve_impl(catalog, Some(index))
    }

    fn resolve_impl(
        &self,
        catalog: &Catalog,
        index: Option<&ContentIndex>,
    ) -> Result<SimDescription> {
        ensure!(
            self.details.is_none() || self.base.is_none(),
            "base and saved details cannot both supply an appearance"
        );
        let mut sim = if let Some(b) = &self.base {
            load_base(b)?
        } else {
            neutral()
        };
        if !self.first_name.is_empty() {
            sim.first_name.clone_from(&self.first_name);
        }
        if !self.last_name.is_empty() {
            sim.last_name.clone_from(&self.last_name);
        }
        if let Some(s) = &self.age {
            sim.age = age(s)?;
        }
        if let Some(s) = &self.gender {
            let old = sim.gender;
            sim.gender = gender(s)?;
            if old != sim.gender && self.frame.is_none() {
                sim.frame = sim.gender;
            }
        }
        if let Some(s) = &self.species {
            sim.species = species(s)?;
        }
        if let Some(s) = &self.frame {
            sim.frame = match s.to_ascii_lowercase().as_str() {
                "masculine" => Gender::Male,
                "feminine" => Gender::Female,
                _ => gender(s)?,
            };
        }
        if let Some(p) = self.physique {
            sim.physique = p;
        }
        if let Some(shift) = self.skin_tone_shift {
            sim.skin_tone_shift = shift;
        }
        let mut choices = Choices {
            catalog,
            sources: &self.random_sources,
            rng: self
                .seed
                .map(fastrand::Rng::with_seed)
                .unwrap_or_else(fastrand::Rng::new),
            fit: Fit {
                age: sim.age.flag(),
                gender: sim.gender,
                species: sim.species,
            },
        };
        // Historical resource references in a dump survive missing or obsolete mods.
        // Names and random choices always go through the installed catalog.
        if let Some(details) = &self.details {
            details.restore(&mut sim, &mut choices)?;
        }
        if let Some(s) = &self.skin_tone {
            sim.skin_tone = if self.details.is_some() {
                choices.saved_reference(ItemKind::SkinTone, None, s)?
            } else {
                choices.lookup(ItemKind::SkinTone, None, s)?
            };
        } else if self.base.is_none()
            && self.details.is_none()
            && let Some(tone) = choices.candidates(ItemKind::SkinTone, None).first()
        {
            sim.skin_tone = tone.key.instance;
        }
        let fresh = self.base.is_none() && self.details.is_none();
        if !self.parts.is_empty() || (fresh && sim.species == Species::Human) {
            let outfit = sim
                .outfits
                .get_mut(sim.current_outfit)
                .context("Sim has no active outfit to edit")?;
            let mut editing_body = false;
            let mut editing_separates = false;
            for (key, value) in &self.parts {
                let bt = slot(key)?;
                if bt == BodyType::BODY {
                    editing_body = true;
                    outfit
                        .parts
                        .retain(|p| !matches!(p.body_type, BodyType::TOP | BodyType::BOTTOM));
                } else if matches!(bt, BodyType::TOP | BodyType::BOTTOM) {
                    editing_separates = true;
                    outfit.parts.retain(|p| p.body_type != BodyType::BODY);
                }
                ensure!(
                    !(editing_body && editing_separates),
                    "a full-body outfit conflicts with separate top or bottom edits"
                );
                let (value, shift) = match value.rsplit_once('@') {
                    Some((v, shift)) => (v, number(shift)?),
                    None => (value.as_str(), 0),
                };
                let instance = choices.lookup(ItemKind::Part, Some(bt), value)?;
                let new = PartRef {
                    instance,
                    body_type: bt,
                    color_shift: shift,
                };
                if let Some(old) = outfit.parts.iter_mut().find(|p| p.body_type == bt) {
                    *old = new;
                } else {
                    outfit.parts.push(new);
                }
            }
            if self.details.is_none() && sim.species == Species::Human {
                fill_defaults(outfit, &choices, index)?;
            }
        }
        apply_modifiers(&mut sim.face_modifiers, &self.face_modifiers, &mut choices)?;
        apply_modifiers(&mut sim.body_modifiers, &self.body_modifiers, &mut choices)?;
        if self.base.is_none() || !self.sculpts.is_empty() {
            sim.sculpts = self
                .sculpts
                .iter()
                .map(|s| {
                    if self.details.is_some() {
                        choices.saved_reference(ItemKind::Sculpt, None, s)
                    } else {
                        choices.lookup(ItemKind::Sculpt, None, s)
                    }
                })
                .collect::<Result<_>>()?;
        }
        if self.base.is_none() && self.details.is_none() && sim.species == Species::Human {
            fill_default_sculpts(&mut sim, &choices, index)?;
        }
        Ok(sim)
    }
}

impl SimDescription {
    /// Dump an editable spec with hexadecimal IDs, preserving the saved outfit
    /// order and appearance even when the original file is unavailable.
    pub fn to_spec(&self, _catalog: Option<&Catalog>) -> SimSpec {
        let outfits = self
            .outfits
            .iter()
            .map(|o| SpecOutfit {
                category: o.category,
                index: o.index,
                parts: o
                    .parts
                    .iter()
                    .map(|p| SpecPart {
                        body_type: slot_name(p.body_type),
                        instance: hex(p.instance),
                        color_shift: hex(p.color_shift),
                    })
                    .collect(),
            })
            .collect();
        let sliders = |xs: &[(u64, f32)]| xs.iter().map(|(k, v)| (hex(*k), *v)).collect();
        SimSpec {
            first_name: self.first_name.clone(),
            last_name: self.last_name.clone(),
            age: Some(format!("{:?}", self.age)),
            gender: Some(format!("{:?}", self.gender)),
            species: Some(format!("{:?}", self.species)),
            frame: Some(format!("{:?}", self.frame)),
            skin_tone: Some(hex(self.skin_tone)),
            skin_tone_shift: Some(self.skin_tone_shift),
            physique: Some(self.physique),
            sculpts: self.sculpts.iter().copied().map(hex).collect(),
            details: Some(SpecDetails {
                sim_id: hex(self.sim_id),
                household: self.household.clone(),
                source: self.source.clone(),
                occult: self.occult,
                current_outfit: self.current_outfit,
                outfits,
                face_modifiers: sliders(&self.face_modifiers),
                body_modifiers: sliders(&self.body_modifiers),
                pelt_layers: self
                    .pelt_layers
                    .iter()
                    .map(|(k, v)| (hex(*k), *v))
                    .collect(),
            }),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generic_and_gender_specific_default_flags() {
        assert!(flagged(1, 0, Gender::Female));
        assert!(flagged(1, 0, Gender::Male));
        assert!(flagged(0, 4, Gender::Female));
        assert!(!flagged(0, 4, Gender::Male));
        assert!(flagged(0, 2, Gender::Male));
        assert!(!flagged(0, 2, Gender::Female));
        assert!(!flagged(12, 1, Gender::Female));
    }
}
