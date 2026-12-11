//! Save loading and appearance selection from TS4SimRipper Form1.cs, SIMInfo.cs
//! and the golden exporter in Headless.cs.

use crate::{
    Age, BodyType, Gender, Outfit, OutfitCategory, PartRef, Result, SimDescription, SimListing,
    Species, proto::*,
};
use anyhow::{Context, bail, ensure};
use prost::Message;
use std::{collections::HashMap, path::Path};

pub(crate) fn read(path: &Path) -> Result<Vec<SimListing>> {
    let package = ts4_dbpf::Package::open(path)?;
    let entry = package
        .entries()
        .iter()
        .find(|e| e.key.rtype == 0x0d && !e.is_deleted())
        .with_context(|| format!("{} has no save-data resource", path.display()))?;
    let bytes = package.read(entry)?;
    let save = SaveGame::decode(bytes.as_slice())
        .with_context(|| format!("decoding {} in {}", entry.key, path.display()))?;
    listings(save, path)
}

fn listings(mut save: SaveGame, path: &Path) -> Result<Vec<SimListing>> {
    let neighborhoods: HashMap<_, _> = save
        .neighborhoods
        .into_iter()
        .map(|n| (n.id, n.name))
        .collect();
    let zones: HashMap<_, _> = save
        .zones
        .into_iter()
        .filter_map(|z| Some((z.id, neighborhoods.get(&z.neighborhood)?)))
        .collect();
    let households: HashMap<_, _> = save.households.into_iter().map(|h| (h.id, h)).collect();
    // Headless.cs partitions stably, so Eric stays #1 and the first pet follows all humans.
    save.sims.sort_by_key(|s| s.species > 1);
    save.sims
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            let household = households.get(&s.household_id);
            let world = zones
                .get(&s.zone)
                .or_else(|| zones.get(&household?.home_zone))
                .map(|w| w.to_string())
                .filter(|w| !w.is_empty());
            listing(s, i, path, household.map(|h| h.name.as_str()), world)
        })
        .collect()
}

pub(crate) fn listing(
    s: SimData,
    index: usize,
    path: &Path,
    household: Option<&str>,
    world: Option<String>,
) -> Result<SimListing> {
    let source = format!("{}#{index}", path.display());
    let mut sim = describe(s, household).with_context(|| format!("decoding Sim {source}"))?;
    sim.source = Some(source);
    Ok(SimListing { index, sim, world })
}

fn describe(mut s: SimData, household: Option<&str>) -> Result<SimDescription> {
    let age = [
        Age::Baby,
        Age::Infant,
        Age::Toddler,
        Age::Child,
        Age::Teen,
        Age::YoungAdult,
        Age::Adult,
        Age::Elder,
    ]
    .into_iter()
    .find(|a| a.flag().0 == s.age)
    .with_context(|| format!("unknown Sim age {:#x}", s.age))?;
    let gender = match s.gender {
        0x1000 => Gender::Male,
        0x2000 => Gender::Female,
        v => bail!("unknown Sim gender {v:#x}"),
    };
    let species = Species::from_u32(s.species.max(1))
        .with_context(|| format!("unknown Sim species {}", s.species))?;
    let attributes = s.attributes.take().unwrap_or_default();
    let traits = attributes.traits.unwrap_or_default().ids;
    let frame = match (species, age, gender) {
        (Species::Human, Age::Teen | Age::YoungAdult | Age::Adult | Age::Elder, Gender::Male)
            if traits.contains(&136878) =>
        {
            Gender::Female
        }
        (Species::Human, Age::Teen | Age::YoungAdult | Age::Adult | Age::Elder, Gender::Female)
            if traits.contains(&136877) =>
        {
            Gender::Male
        }
        _ => gender,
    };
    let tracker = attributes.occult.unwrap_or_default();
    let form = tracker
        .forms
        .into_iter()
        .find(|f| f.kind == tracker.current && !matches!(f.kind, 0 | 1 | 16));
    let occult = form.as_ref().map_or(1, |f| f.kind);
    if let Some(form) = form {
        s.tone = form.tone;
        s.tone_shift = form.tone_shift;
        s.physique = form.physique;
        s.facial = form.facial;
        s.outfits = form.outfits;
    }
    let facial =
        Facial::decode(s.facial.as_slice()).context("invalid facial customization blob")?;
    let mut physique = [0.0; 9];
    for (i, value) in s
        .physique
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .enumerate()
    {
        let dest = physique
            .get_mut(i)
            .context("more than nine physique weights")?;
        *dest = value
            .parse()
            .with_context(|| format!("invalid physique weight {value:?}"))?;
    }
    let mut outfits = Vec::new();
    let mut counts = HashMap::<u32, u32>::new();
    for raw in s.outfits.unwrap_or_default().outfits {
        let ids = raw.parts.unwrap_or_default().ids;
        if ids.is_empty() {
            continue;
        }
        let slots = raw.slots.unwrap_or_default().ids;
        ensure!(
            ids.len() == slots.len(),
            "outfit category {} has {} parts and {} body types",
            raw.category,
            ids.len(),
            slots.len()
        );
        let shifts = raw.shifts.unwrap_or_default().ids;
        let matching_shifts = shifts.len() == ids.len();
        let parts = ids
            .into_iter()
            .zip(slots)
            .enumerate()
            .map(|(i, (instance, slot))| PartRef {
                instance,
                body_type: BodyType(slot),
                color_shift: if matching_shifts {
                    shifts[i]
                } else {
                    0x4000_0000_0000_0000
                },
            })
            .collect();
        let category = OutfitCategory::from_u32(raw.category)
            .with_context(|| format!("unrepresentable outfit category {}", raw.category))?;
        let index = counts.entry(raw.category).or_default();
        outfits.push(Outfit {
            category,
            index: *index,
            parts,
        });
        *index += 1;
    }
    let current_outfit = outfits
        .iter()
        .position(|o| o.category as u32 == s.outfit_type && o.index == s.outfit_index)
        .unwrap_or(0);
    let household = if s.household_name.is_empty() {
        household.filter(|n| !n.is_empty()).map(str::to_owned)
    } else {
        Some(s.household_name)
    };
    Ok(SimDescription {
        first_name: s.first_name,
        last_name: s.last_name,
        sim_id: s.id,
        household,
        age,
        gender,
        species,
        frame,
        skin_tone: s.tone,
        skin_tone_shift: s.tone_shift,
        physique,
        outfits,
        current_outfit,
        face_modifiers: facial.face.into_iter().map(|m| (m.key, m.amount)).collect(),
        body_modifiers: facial.body.into_iter().map(|m| (m.key, m.amount)).collect(),
        sculpts: facial.sculpts,
        pelt_layers: s
            .pelt
            .unwrap_or_default()
            .layers
            .into_iter()
            .map(|l| (l.id, l.color))
            .collect(),
        occult,
        source: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn human() -> SimData {
        SimData {
            age: 16,
            gender: 4096,
            ..Default::default()
        }
    }
    #[test]
    fn packed_and_unpacked_outfit_ids_and_shifts() {
        // Fixed64 part ID 128, packed inside an IdList. The slot is an
        // unpacked varint, the color shift is a packed two-byte varint.
        let bytes = [
            0x2a, 10, 0x0a, 8, 128, 0, 0, 0, 0, 0, 0, 0, 0x3a, 2, 8, 3, 0x62, 4, 10, 2, 0x80, 1,
        ];
        let raw = OutfitData::decode(&bytes[..]).unwrap();
        let fallback = OutfitData {
            category: 1,
            shifts: None,
            ..raw.clone()
        };
        let s = SimData {
            outfit_type: 0,
            outfit_index: 1,
            outfits: Some(Outfits {
                outfits: vec![raw.clone(), fallback, raw],
            }),
            ..human()
        };
        let sim = describe(s, None).unwrap();
        assert_eq!(sim.current_outfit, 2);
        assert_eq!(sim.outfits[2].index, 1);
        assert_eq!(
            sim.outfits[0].parts[0],
            PartRef {
                instance: 128,
                body_type: BodyType::HEAD,
                color_shift: 128
            }
        );
        assert_eq!(sim.outfits[1].parts[0].color_shift, 0x4000_0000_0000_0000);
        let ids = FixedIds::decode(&[9, 5, 0, 0, 0, 0, 0, 0, 0][..]).unwrap();
        assert_eq!(ids.ids, [5]);
    }
    #[test]
    fn active_occult_face_frame_pelt_and_physique() {
        // Sculpt 8, face modifier 7 at 0.5 and body modifier 3 at -1.0.
        let facial = vec![
            8, 8, 18, 7, 8, 7, 21, 0, 0, 0, 63, 26, 7, 8, 3, 21, 0, 0, 128, 191, 72, 1,
        ];
        let attrs = Attributes {
            traits: Some(VarIds { ids: vec![136878] }),
            occult: Some(OccultTracker {
                current: 32,
                forms: vec![Form {
                    kind: 32,
                    facial,
                    physique: "0.1,0.2,".into(),
                    tone: 50,
                    tone_shift: -0.2,
                    ..Default::default()
                }],
            }),
        };
        let mut s = SimData {
            tone: 12,
            pelt: Some(Pelt {
                layers: vec![Layer {
                    id: 99,
                    color: 0xff123456,
                }],
            }),
            attributes: Some(attrs),
            ..human()
        };
        let sim = describe(s.clone(), Some("fallback")).unwrap();
        assert_eq!(
            (sim.occult, sim.skin_tone, sim.skin_tone_shift),
            (32, 50, -0.2)
        );
        assert_eq!(sim.face_modifiers, [(7, 0.5)]);
        assert_eq!(sim.body_modifiers, [(3, -1.0)]);
        assert_eq!(sim.sculpts, [8]);
        assert_eq!(sim.pelt_layers, [(99, 0xff123456)]);
        assert_eq!(sim.physique, [0.1, 0.2, 0., 0., 0., 0., 0., 0., 0.]);
        assert_eq!(sim.frame, Gender::Female);
        assert_eq!(sim.household.as_deref(), Some("fallback"));
        s.age = 128;
        s.attributes
            .as_mut()
            .unwrap()
            .occult
            .as_mut()
            .unwrap()
            .current = 16;
        let sim = describe(s, None).unwrap();
        assert_eq!(
            (sim.frame, sim.occult, sim.skin_tone),
            (Gender::Male, 1, 12)
        );
    }
    #[test]
    fn listing_join_and_stable_human_first_indices() {
        let h = SimData {
            id: 9,
            household_id: 4,
            ..human()
        };
        let save = SaveGame {
            neighborhoods: vec![Neighborhood {
                id: 2,
                name: "World".into(),
            }],
            households: vec![Household {
                id: 4,
                name: "Family".into(),
                home_zone: 8,
            }],
            zones: vec![Zone {
                id: 8,
                neighborhood: 2,
            }],
            sims: vec![
                SimData {
                    species: 3,
                    ..human()
                },
                h,
            ],
        };
        let bytes = save.encode_to_vec();
        let entries = listings(
            SaveGame::decode(bytes.as_slice()).unwrap(),
            Path::new("x.save"),
        )
        .unwrap();
        assert_eq!(entries[0].sim.sim_id, 9);
        assert_eq!(entries[0].sim.household.as_deref(), Some("Family"));
        assert_eq!(entries[0].world.as_deref(), Some("World"));
        assert_eq!(entries[1].sim.species, Species::Cat);
        assert_eq!(entries[1].sim.source.as_deref(), Some("x.save#1"));
    }
    #[test]
    fn invalid_demographics_blob_slots_category_and_physique() {
        for s in [
            SimData {
                age: 999,
                ..human()
            },
            SimData {
                gender: 0,
                ..human()
            },
            SimData {
                species: 100,
                ..human()
            },
            SimData {
                facial: vec![0xff],
                ..human()
            },
            SimData {
                physique: "bad,".into(),
                ..human()
            },
            SimData {
                physique: "0,0,0,0,0,0,0,0,0,0".into(),
                ..human()
            },
        ] {
            assert!(describe(s, None).is_err());
        }
        for (category, slots) in [(0, vec![]), (50, vec![3])] {
            let raw = OutfitData {
                category,
                parts: Some(FixedIds { ids: vec![1] }),
                slots: Some(BodyTypes { ids: slots }),
                shifts: None,
            };
            assert!(
                describe(
                    SimData {
                        outfits: Some(Outfits { outfits: vec![raw] }),
                        ..human()
                    },
                    None
                )
                .is_err()
            );
        }
    }
}
