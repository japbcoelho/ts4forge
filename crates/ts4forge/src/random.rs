use crate::{Global, catalog::Fit, content, sims};
use anyhow::{Result, ensure};
use clap::Args;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use ts4_cas::{CatalogQuery, ItemKind};
use ts4_sim::SimSpec;
use ts4_types::{Age, BodyType, Gender, Species};

#[derive(Args)]
pub struct Options {
    #[command(flatten)]
    fit: Fit,
    #[arg(long)]
    seed: Option<u64>,
    #[arg(long, default_value_t = 1)]
    count: usize,
    #[arg(long, value_delimiter = ',')]
    sources: Vec<String>,
    #[arg(long)]
    out: PathBuf,
}

pub fn run(opts: &Options, g: &Global) -> Result<Value> {
    let index = content::index(g)?;
    let catalog = content::catalog(&index, g.verbose)?;
    let seed = opts.seed.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    });
    let species = opts.fit.species.unwrap_or(Species::Human);
    let age = opts.fit.age.unwrap_or(if species == Species::Human {
        Age::YoungAdult
    } else {
        Age::Adult
    });
    let mut files = Vec::new();
    for n in 0..opts.count {
        let current = seed.wrapping_add(n as u64);
        let gender = opts.fit.gender.unwrap_or(if current & 1 == 0 {
            Gender::Female
        } else {
            Gender::Male
        });
        let mut spec = SimSpec {
            first_name: "Random".into(),
            last_name: format!("{:04}", n + 1),
            age: Some(format!("{age:?}")),
            gender: Some(format!("{gender:?}")),
            species: Some(format!("{species:?}")),
            seed: Some(current),
            random_sources: opts.sources.clone(),
            ..Default::default()
        };
        let slots: &[BodyType] = match species {
            Species::Human => &[
                BodyType::HEAD,
                BodyType::HAIR,
                BodyType::TOP,
                BodyType::BOTTOM,
                BodyType::SHOES,
                BodyType::EYECOLOR,
            ],
            Species::Horse => &[
                BodyType::BODY,
                BodyType::HEAD,
                BodyType::HAIR_MANE,
                BodyType::HAIR_TAIL,
            ],
            _ => &[
                BodyType::BODY,
                BodyType::HEAD,
                BodyType::FUR,
                BodyType::EARS,
                BodyType::TAIL,
                BodyType::EYECOLOR,
            ],
        };
        for &slot in slots {
            let query = CatalogQuery {
                kind: Some(ItemKind::Part),
                age_gender: Some(age.flag() | gender.flag()),
                body_type: Some(slot),
                species: Some(species as u32),
                ..Default::default()
            };
            if catalog.query(&query).iter().any(|item| {
                item.allow_random
                    && (opts.sources.is_empty()
                        || opts.sources.iter().any(|s| {
                            item.source.eq_ignore_ascii_case(s)
                                || (s.eq_ignore_ascii_case("mods")
                                    && item.source.starts_with("mod:"))
                        }))
            }) {
                spec.parts
                    .insert(slot.name().unwrap().into(), "random".into());
            }
        }
        ensure!(
            !spec.parts.is_empty(),
            "no randomizable parts match these filters"
        );
        if species == Species::Human
            && catalog.items.iter().any(|i| {
                i.kind == ItemKind::SkinTone
                    && i.allow_random
                    && (opts.sources.is_empty()
                        || opts.sources.iter().any(|s| {
                            i.source.eq_ignore_ascii_case(s)
                                || (s.eq_ignore_ascii_case("mods") && i.source.starts_with("mod:"))
                        }))
            })
        {
            spec.skin_tone = Some("random".into());
        }
        let resolved = spec.resolve(&catalog)?.to_spec(Some(&catalog));
        let path = opts.out.join(format!("random-{:04}.toml", n + 1));
        sims::write_spec(&resolved, &path)?;
        files.push(path);
    }
    Ok(json!({"seed":seed,"count":files.len(),"files":files}))
}
