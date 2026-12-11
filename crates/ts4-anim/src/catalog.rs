use crate::{CLIP_TYPE, ClipCatalog, ClipInfo, Result, parse_clip_info};
use anyhow::Context;
use rayon::prelude::*;
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;
use ts4_dbpf::{ContentIndex, Origin};
use ts4_types::{Age, Species};

fn fits(c: &ClipInfo, species: Species, age: Age) -> bool {
    (c.species == species
        || (age == Age::Child && species == Species::LittleDog && c.species == Species::Dog))
        && c.ages.contains(&age)
}
impl ClipCatalog {
    pub fn build(index: &ContentIndex) -> Result<Self> {
        let rows = index
            .keys_of_type(CLIP_TYPE)
            .into_par_iter()
            .map(|key| {
                let info = (|| -> Result<ClipInfo> {
                    let bytes = index.get(&key)?.context("missing indexed clip")?;
                    let mut c = parse_clip_info(key, &bytes)?;
                    c.source = match index.source(&key).context("missing package origin")?.origin {
                        Origin::BaseGame => "base".into(),
                        Origin::Pack(pack) => pack,
                        Origin::Mod(path) => format!("mod:{}", path.display()),
                    };
                    Ok(c)
                })();
                (key, info)
            })
            .collect::<Vec<_>>();
        let mut out = Self::default();
        for (key, result) in rows {
            match result {
                Ok(c) => out.clips.push(c),
                Err(e) => out.failures.push((key, format!("{e:#}"))),
            }
        }
        out.clips
            .sort_unstable_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
        Ok(out)
    }
    pub fn fitting(&self, species: Species, age: Age) -> Vec<&ClipInfo> {
        self.clips
            .iter()
            .filter(|c| fits(c, species, age))
            .collect()
    }
    pub fn search(&self, text: &str, fit: Option<(Species, Age)>) -> Vec<&ClipInfo> {
        self.search_filtered(text, fit.map(|f| f.0), fit.map(|f| f.1))
    }
    /// CLI search accepts either filter independently. A puppy clip also fits
    /// the small dog species, which shares the puppy rig.
    pub fn search_filtered(
        &self,
        text: &str,
        species: Option<Species>,
        age: Option<Age>,
    ) -> Vec<&ClipInfo> {
        let text = text.to_lowercase();
        self.clips
            .iter()
            .filter(|c| {
                age.is_none_or(|a| c.ages.contains(&a))
                    && species.is_none_or(|s| {
                        c.ages
                            .iter()
                            .any(|&a| fits(c, s, a) && age.is_none_or(|wanted| a == wanted))
                    })
                    && c.name.to_lowercase().contains(&text)
            })
            .collect()
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        let file = tempfile::NamedTempFile::new_in(crate::glb::parent(path))?;
        let mut out = BufWriter::new(file.as_file());
        serde_json::to_writer(&mut out, self)?;
        out.flush()?;
        drop(out);
        file.persist(path)?;
        Ok(())
    }
    pub fn load(path: &Path) -> Result<Self> {
        Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
    }
}
