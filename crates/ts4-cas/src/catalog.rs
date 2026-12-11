//! Catalog joins over the winning resources, following GameFileHandler.cs and Form1.cs.
use crate::{
    AgeGender, Casp, Catalog, CatalogItem, CatalogQuery, ItemKind, ResourceKey, Result, Sculpt,
    Smod, Tone, casp::matches_age, parse_stbl, shapes::name_map, tuning::TuningData,
};
use anyhow::{Context, bail, ensure};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, BufWriter, Write},
    path::Path,
};
use ts4_dbpf::{ContentIndex, Origin};
use ts4_types::rtype;

fn bytes(index: &ContentIndex, key: &ResourceKey) -> Result<Vec<u8>> {
    index
        .get(key)?
        .with_context(|| format!("missing resource {key}"))
}

fn item(
    index: &ContentIndex,
    key: ResourceKey,
    kind: ItemKind,
    tuning: &TuningData,
    strings: &HashMap<u32, String>,
) -> Result<CatalogItem> {
    let data = bytes(index, &key)?;
    let source = match index.source(&key).context("missing source package")?.origin {
        Origin::BaseGame => "base".to_owned(),
        Origin::Pack(p) => p,
        Origin::Mod(p) => format!("mod:{}", p.display()),
    };
    let thumbnail = [rtype::CAS_THUMBNAIL, rtype::THUMBNAIL]
        .into_iter()
        .find_map(|ty| index.find_instance(ty, key.instance));
    let mut entry = CatalogItem {
        kind,
        key,
        name: String::new(),
        display_name: None,
        body_type: None,
        age_gender: AgeGender(AgeGender::AGE_MASK | AgeGender::GENDER_MASK),
        species: 1,
        swatch_colors: vec![],
        source,
        tags: vec![],
        thumbnail,
        show_in_ui: true,
        allow_random: false,
    };
    match kind {
        ItemKind::Part => {
            let p = Casp::parse(&data)?;
            entry.name = p.name;
            if p.title_key != 0 {
                entry.display_name = strings.get(&p.title_key).cloned();
            }
            entry.body_type = Some(p.body_type);
            entry.age_gender = p.age_gender;
            entry.species = p.species;
            entry.swatch_colors = p.swatch_colors;
            entry.tags = p.tags;
            entry.show_in_ui = p.param_flags & 8 != 0;
            entry.allow_random = p.param_flags & 4 != 0;
        }
        ItemKind::SkinTone => {
            let t = Tone::parse(&data)?;
            entry.swatch_colors = t.swatch_colors;
            entry.tags = t.tags;
        }
        ItemKind::Modifier | ItemKind::Sculpt => {
            entry.age_gender = if kind == ItemKind::Modifier {
                Smod::parse(&data)?.age_gender
            } else {
                Sculpt::parse(&data)?.age_gender
            };
            // Neither binary object carries a species. Zero denotes unknown.
            entry.species = tuning.species.get(&key.instance).copied().unwrap_or(0);
        }
    }
    if entry.name.is_empty() {
        entry.name = tuning
            .names
            .get(&key.instance)
            .cloned()
            .unwrap_or_else(|| format!("0x{:016X}", key.instance));
    }
    Ok(entry)
}

fn source_matches(actual: &str, want: &str) -> bool {
    if want.eq_ignore_ascii_case("mods") {
        actual.starts_with("mod:")
    } else {
        actual.eq_ignore_ascii_case(want)
    }
}

impl Catalog {
    pub fn build(index: &ContentIndex, lang: u8) -> Result<Self> {
        let mut tuning = TuningData::load(index)?;
        let mut failures = std::mem::take(&mut tuning.failures);
        let mut strings = HashMap::new();
        let order: HashMap<_, _> = index
            .packages()
            .into_iter()
            .enumerate()
            .map(|(i, s)| (s.package, i))
            .collect();
        let mut keys = index.keys_of_type(rtype::NAME_MAP);
        keys.extend(
            index
                .keys_of_type(rtype::STBL)
                .into_iter()
                .filter(|k| (k.instance >> 56) as u8 == lang),
        );
        // Distinct resource keys can define the same name. Later packages override earlier definitions.
        keys.sort_by_cached_key(|k| {
            (
                index.source(k).and_then(|s| order.get(&s.package).copied()),
                *k,
            )
        });
        for key in keys {
            let parsed = bytes(index, &key).and_then(|b| {
                if key.rtype == rtype::STBL {
                    strings.extend(parse_stbl(&b)?);
                } else {
                    tuning.names.extend(name_map(&b)?);
                }
                Ok(())
            });
            if let Err(e) = parsed {
                failures.push((key, e.to_string()));
            }
        }
        let mut catalog = Self {
            items: Vec::new(),
            failures,
        };
        for (ty, kind) in [
            (rtype::CASP, ItemKind::Part),
            (rtype::TONE, ItemKind::SkinTone),
            (rtype::SIM_MODIFIER, ItemKind::Modifier),
            (rtype::SCULPT, ItemKind::Sculpt),
        ] {
            let entries: Vec<_> = index
                .keys_of_type(ty)
                .into_par_iter()
                .map(|k| (k, item(index, k, kind, &tuning, &strings)))
                .collect();
            for (key, row) in entries {
                match row {
                    Ok(row) => catalog.items.push(row),
                    Err(e) => catalog.failures.push((key, e.to_string())),
                }
            }
        }
        Ok(catalog)
    }

    pub fn query(&self, q: &CatalogQuery) -> Vec<&CatalogItem> {
        let text = q.text.as_deref().map(str::to_lowercase);
        self.items
            .iter()
            .filter(|item| {
                q.kind.is_none_or(|k| k == item.kind)
                    && q.body_type.is_none_or(|t| Some(t) == item.body_type)
                    && q.age_gender
                        .is_none_or(|ag| matches_age(item.age_gender, ag))
                    && q.species.is_none_or(|s| s == item.species)
                    && q.source
                        .as_deref()
                        .is_none_or(|s| source_matches(&item.source, s))
                    && (!q.only_mods || item.source.starts_with("mod:"))
                    && (!q.only_ui || item.show_in_ui)
                    && text.as_deref().is_none_or(|s| {
                        item.name.to_lowercase().contains(s)
                            || item
                                .display_name
                                .as_deref()
                                .is_some_and(|name| name.to_lowercase().contains(s))
                    })
            })
            .collect()
    }

    pub fn resolve(&self, kind: ItemKind, needle: &str) -> Result<&CatalogItem> {
        let needle = needle.trim();
        ensure!(!needle.is_empty(), "empty catalog identifier");
        let lower = needle.to_lowercase();
        let hex = u64::from_str_radix(lower.strip_prefix("0x").unwrap_or(&lower), 16).ok();
        let decimal = needle.parse::<u64>().ok();
        let mut best = 4;
        let mut matches = Vec::new();
        for row in self.items.iter().filter(|r| r.kind == kind) {
            let rank = if [hex, decimal].contains(&Some(row.key.instance)) {
                0
            } else {
                let name = row.name.to_lowercase();
                let display = row.display_name.as_deref().map(str::to_lowercase);
                if name == lower || display.as_deref() == Some(lower.as_str()) {
                    1
                } else if name.contains(lower.as_str())
                    || display
                        .as_deref()
                        .is_some_and(|d| d.contains(lower.as_str()))
                {
                    2
                } else {
                    continue;
                }
            };
            if rank < best {
                matches.clear();
                best = rank;
            }
            if rank == best && matches.len() < 10 {
                matches.push(row);
            }
        }
        match matches.as_slice() {
            [row] => Ok(*row),
            [] => bail!("no {kind:?} matches {needle:?}"),
            rows => bail!(
                "ambiguous {kind:?} {needle:?}: {}",
                rows.iter()
                    .map(|r| format!("{} ({})", r.name, r.key))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        #[derive(Serialize)]
        struct Cache<'a> {
            version: u32,
            catalog: &'a Catalog,
        }
        let parent = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        {
            let mut out = BufWriter::new(file.as_file_mut());
            serde_json::to_writer(
                &mut out,
                &Cache {
                    version: 1,
                    catalog: self,
                },
            )?;
            out.flush()?;
        }
        file.persist(path)?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        #[derive(Deserialize)]
        struct Cache {
            version: u32,
            catalog: Catalog,
        }
        let cache: Cache = serde_json::from_reader(BufReader::new(File::open(path)?))?;
        ensure!(
            cache.version == 1,
            "unsupported catalog cache version {}",
            cache.version
        );
        Ok(cache.catalog)
    }
}
