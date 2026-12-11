//! Client_CASModifierTuning and modifier/sculpt names from TS4SimRipper CASModifierTuning.cs.
use crate::{AgeGender, ModifierTuning, ResourceKey, Result};
use anyhow::Context;
use roxmltree::{Document, Node};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use ts4_dbpf::{ContentIndex, Package};
use ts4_types::{fnv::fnv64, rtype};

type Names = HashMap<u64, String>;

#[derive(Default)]
pub(crate) struct TuningData {
    pub tuning: ModifierTuning,
    pub names: Names,
    pub species: HashMap<u64, u32>,
    pub failures: Vec<(ResourceKey, String)>,
    covered: HashSet<(String, u32, u32, u32)>,
}

fn attribute_value<'a, 'b>(node: Node<'a, 'b>, field: &str) -> Option<&'a str> {
    node.children()
        .find(|child| child.attribute("n") == Some(field))?
        .text()
        .map(str::trim)
}
fn mask(root: Node<'_, '_>, field: &str) -> u32 {
    root.children()
        .filter(|n| n.attribute("n") == Some(field))
        .flat_map(|n| n.descendants())
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .fold(0, |bits, s| {
            bits | match s.trim() {
                "BABY" => 1,
                "TODDLER" => 2,
                "CHILD" => 4,
                "TEEN" => 8,
                "YOUNGADULT" => 16,
                "ADULT" => 32,
                "ELDER" => 64,
                "INFANT" => 128,
                "MALE" => 0x1000,
                "FEMALE" => 0x2000,
                _ => 0,
            }
        })
}

// Returns false for unrelated tuning classes or a binary companion resource.
fn parse_xml(bytes: &[u8], data: &mut TuningData) -> Result<bool> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Ok(false);
    };
    if !text.contains("Client_CASModifier") {
        return Ok(false);
    }
    let doc = Document::parse(text.trim_start_matches('\u{feff}'))?;
    let root = doc.root_element();
    let class = root.attribute("c");
    if !matches!(
        class,
        Some(
            "Client_CASModifierTuning"
                | "Client_CASModifierDampening"
                | "Client_CASModifierPartGenderDmaps"
        )
    ) {
        return Ok(false);
    }
    let species = match attribute_value(root, "Species").unwrap_or("HUMAN") {
        "HUMAN" => 1,
        "DOG" => 2,
        "CAT" => 3,
        "SMALLDOG" => 4,
        "FOX" => 5,
        "HORSE" => 6,
        _ => 0,
    };
    let age = mask(root, "Ages");
    let gender = mask(root, "Genders");
    let gender = if gender == 0 {
        AgeGender::GENDER_MASK
    } else {
        gender
    };
    let occult = attribute_value(root, "OccultType").unwrap_or("HUMAN");
    let mut scales = Vec::new();
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for node in root.descendants().filter(|n| {
        matches!(
            n.attribute("n"),
            Some("ModifierName" | "SculptName" | "Modifier")
        )
    }) {
        let Some(name) = node.text().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let hash = fnv64(name);
        names.push((hash, name));
        if class == Some("Client_CASModifierTuning")
            && node.attribute("n") == Some("ModifierName")
            && let Some(scale) = node
                .parent_element()
                .and_then(|p| attribute_value(p, "Scale"))
            && seen.insert(hash)
        {
            scales.push((
                hash,
                AgeGender(age | gender),
                species,
                scale.parse::<f32>().context("invalid modifier scale")?,
            ));
        }
    }
    for (hash, name) in names {
        if class != Some("Client_CASModifierPartGenderDmaps") {
            data.species.entry(hash).or_insert(species);
        }
        data.names.entry(hash).or_insert_with(|| name.to_owned());
    }
    if class == Some("Client_CASModifierTuning") {
        // The reference selects the first whole tuning table for each age, gender and form.
        let mut available = 0;
        for bit in [AgeGender::MALE.0, AgeGender::FEMALE.0] {
            if gender & bit != 0 && data.covered.insert((occult.to_owned(), species, age, bit)) {
                available |= bit;
            }
        }
        if available == 0 {
            return Ok(true);
        }
        for row in &mut scales {
            row.1 = AgeGender(age | available);
        }
    }
    if occult == "HUMAN" {
        data.tuning.scales.extend(scales);
    } else {
        data.tuning
            .occult_scales
            .entry(occult.to_owned())
            .or_default()
            .extend(scales);
    }
    Ok(true)
}

impl TuningData {
    pub fn load(index: &ContentIndex) -> Result<Self> {
        let mut result = Self::default();
        let mut handled = HashSet::new();
        let priorities: HashMap<_, _> = index
            .packages()
            .into_iter()
            .enumerate()
            .map(|(i, s)| (s.package, i))
            .collect();
        let mut keys = index.keys_of_type(rtype::TUNING1);
        keys.extend(index.keys_of_type(rtype::TUNING2));
        keys.sort_by_cached_key(|k| {
            (
                std::cmp::Reverse(
                    index
                        .source(k)
                        .and_then(|s| priorities.get(&s.package).copied()),
                ),
                k.rtype != rtype::TUNING1,
                *k,
            )
        });
        for key in keys {
            if handled.contains(&key.instance) {
                continue;
            }
            match index
                .get(&key)
                .and_then(|b| parse_xml(&b.context("missing tuning bytes")?, &mut result))
            {
                Ok(true) => {
                    handled.insert(key.instance);
                }
                Ok(false) => {}
                Err(e) => result.failures.push((key, e.to_string())),
            }
        }
        // Package::open takes a path. Embed the bundled package so an installed executable also has it.
        let mut file = tempfile::NamedTempFile::new()?;
        file.write_all(include_bytes!("../data/CASModifierTuning.package"))?;
        let bundled = Package::open(file.path())?;
        for e in bundled
            .entries()
            .iter()
            .filter(|e| e.key.rtype == rtype::TUNING1 && !handled.contains(&e.key.instance))
        {
            parse_xml(&bundled.read(e)?, &mut result)
                .with_context(|| format!("bundled tuning {}", e.key))?;
        }
        Ok(result)
    }
}

impl ModifierTuning {
    /// Read winning game/mod tuning first and supply missing instances from the bundled package.
    pub fn load(index: &ContentIndex) -> Result<Self> {
        Ok(TuningData::load(index)?.tuning)
    }
    pub fn scale(&self, modifier: u64, age_gender: AgeGender, species: u32) -> f32 {
        self.scale_for_occult(modifier, age_gender, species, "HUMAN")
    }
    /// Select the occult form named by the tuning XML, e.g. HUMAN or VAMPIRE.
    pub fn scale_for_occult(
        &self,
        modifier: u64,
        age_gender: AgeGender,
        species: u32,
        occult: &str,
    ) -> f32 {
        let scales = if occult.eq_ignore_ascii_case("HUMAN") {
            &self.scales[..]
        } else {
            self.occult_scales
                .get(&occult.to_ascii_uppercase())
                .map(Vec::as_slice)
                .unwrap_or_default()
        };
        scales
            .iter()
            .find(|(id, ag, sp, _)| {
                *id == modifier
                    && *sp == species
                    && ag.age() == age_gender.age()
                    && (age_gender.gender().0 == 0 || ag.gender().intersects(age_gender.gender()))
            })
            .map(|row| row.3)
            .unwrap_or(1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_forms_precedence_and_sculpt_names() -> Result<()> {
        let mut data = TuningData::default();
        let doc = r#"<I c="Client_CASModifierTuning"><L n="Modifiers">
          <U><T n="Scale">0.4</T><T n="ModifierName">Face</T></U>
          <U><T n="ModifierName">Face</T><T n="Scale">9</T></U></L>
          <E n="OccultType">VAMPIRE</E><E n="Species">CAT</E>
          <L n="Ages"><E>ADULT</E></L></I>"#;
        assert!(parse_xml(doc.as_bytes(), &mut data)?);
        assert!(parse_xml(doc.replace("0.4", "0.8").as_bytes(), &mut data)?);
        let id = fnv64("Face");
        let ag = AgeGender::ADULT | AgeGender::FEMALE;
        assert_eq!(data.tuning.scale_for_occult(id, ag, 3, "vampire"), 0.4);
        assert_eq!(data.tuning.scale(id, ag, 3), 1.);
        assert_eq!(
            data.tuning
                .scale_for_occult(id, AgeGender::CHILD | AgeGender::MALE, 3, "VAMPIRE"),
            1.
        );
        let damp = br#"<I c="Client_CASModifierDampening"><T n="SculptName">Mouth</T></I>"#;
        assert!(parse_xml(damp, &mut data)?);
        assert_eq!(data.names[&fnv64("Mouth")], "Mouth");
        assert!(!parse_xml(b"<I/>", &mut data)?);
        assert!(!parse_xml(&[255], &mut data)?);
        let mut empty = TuningData::default();
        assert!(parse_xml(doc.replace("0.4", "broken").as_bytes(), &mut empty).is_err());
        assert!(empty.names.is_empty() && empty.tuning.scales.is_empty());
        Ok(())
    }
}
