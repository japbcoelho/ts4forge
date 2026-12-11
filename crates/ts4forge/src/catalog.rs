use crate::{Global, content, inspect};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::path::PathBuf;
use ts4_cas::{Catalog, CatalogItem, CatalogQuery, ItemKind};
use ts4_types::{Age, BodyType, Gender, ResourceKey, Species};

#[derive(Subcommand)]
pub enum Command {
    /// Build or reuse the catalog for the selected content.
    Build,
    /// Find items matching every supplied filter.
    Search(Search),
    /// Show catalog fields, source package and decoded resource.
    Show { id: String },
    /// Extract the thumbnails for the selected items.
    Thumbs {
        #[arg(required=true,num_args=1..)]
        ids: Vec<String>,
        #[arg(long)]
        out: PathBuf,
    },
}
#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Part,
    Tone,
    Modifier,
    Sculpt,
}
#[derive(Args)]
pub struct Search {
    #[arg(long)]
    kind: Option<Kind>,
    #[arg(long,value_parser=body_type)]
    body_type: Option<BodyType>,
    #[command(flatten)]
    pub fit: Fit,
    #[arg(long)]
    text: Option<String>,
    #[arg(long)]
    source: Option<String>,
    #[arg(long)]
    limit: Option<usize>,
}

#[derive(Args)]
pub struct Fit {
    #[arg(long,value_parser=age)]
    pub age: Option<Age>,
    #[arg(long,value_parser=gender)]
    pub gender: Option<Gender>,
    #[arg(long,value_parser=species)]
    pub species: Option<Species>,
}

pub(crate) fn age(s: &str) -> Result<Age, String> {
    Ok(
        match s.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
            "baby" => Age::Baby,
            "infant" => Age::Infant,
            "toddler" => Age::Toddler,
            "child" => Age::Child,
            "teen" => Age::Teen,
            "ya" | "youngadult" => Age::YoungAdult,
            "adult" => Age::Adult,
            "elder" => Age::Elder,
            _ => return Err(format!("unknown age {s}")),
        },
    )
}
fn gender(s: &str) -> Result<Gender, String> {
    match s.to_ascii_lowercase().as_str() {
        "f" | "female" => Ok(Gender::Female),
        "m" | "male" => Ok(Gender::Male),
        _ => Err(format!("unknown gender {s}")),
    }
}
pub(crate) fn species(s: &str) -> Result<Species, String> {
    Ok(
        match s.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
            "human" => Species::Human,
            "dog" => Species::Dog,
            "cat" => Species::Cat,
            "fox" => Species::Fox,
            "littledog" | "smalldog" => Species::LittleDog,
            "horse" => Species::Horse,
            _ => return Err(format!("unknown species {s}")),
        },
    )
}
fn body_type(s: &str) -> Result<BodyType, String> {
    BodyType::from_name(s)
        .or_else(|| s.parse().ok().map(BodyType))
        .ok_or_else(|| format!("unknown body type {s}"))
}
fn item<'a>(catalog: &'a Catalog, id: &str) -> Result<&'a CatalogItem> {
    if let Ok(key) = id.parse::<ResourceKey>() {
        return catalog
            .items
            .iter()
            .find(|x| x.key == key)
            .with_context(|| format!("no catalog item {id}"));
    }
    let mut matches = Vec::new();
    for kind in [
        ItemKind::Part,
        ItemKind::SkinTone,
        ItemKind::Modifier,
        ItemKind::Sculpt,
    ] {
        if let Ok(found) = catalog.resolve(kind, id) {
            matches.push(found);
        }
    }
    match matches.as_slice() {
        [found] => Ok(*found),
        [] => bail!("no unique catalog item for {id}; search and use its full key"),
        _ => bail!("ambiguous catalog ID {id}; use a full resource key"),
    }
}

pub fn run(cmd: &Command, g: &Global) -> Result<Value> {
    let index = content::index(g)?;
    let catalog = content::catalog(&index, g.verbose)?;
    Ok(match cmd {
        Command::Build => json!({"count":catalog.items.len()}),
        Command::Search(opts) => {
            let age_gender = match (opts.fit.age, opts.fit.gender) {
                (Some(a), Some(g)) => Some(a.flag() | g.flag()),
                (Some(a), None) => Some(a.flag()),
                (None, Some(g)) => Some(g.flag()),
                _ => None,
            };
            let mods = opts
                .source
                .as_ref()
                .is_some_and(|s| s.eq_ignore_ascii_case("mods"));
            let query = CatalogQuery {
                kind: opts.kind.map(|k| match k {
                    Kind::Part => ItemKind::Part,
                    Kind::Tone => ItemKind::SkinTone,
                    Kind::Modifier => ItemKind::Modifier,
                    Kind::Sculpt => ItemKind::Sculpt,
                }),
                body_type: opts.body_type,
                age_gender,
                species: opts.fit.species.map(|s| s as u32),
                text: opts.text.clone(),
                source: if mods { None } else { opts.source.clone() },
                only_mods: mods,
                ..Default::default()
            };
            let found = catalog.query(&query);
            let count = found.len();
            let items = found
                .into_iter()
                .take(opts.limit.unwrap_or(count))
                .map(|item| {
                    let mut v = serde_json::to_value(item)?;
                    v["id"] = json!(item.key.to_string());
                    Ok(v)
                })
                .collect::<Result<Vec<_>>>()?;
            json!({"total":count,"count":items.len(),"items":items})
        }
        Command::Show { id } => {
            let item = item(&catalog, id)?;
            json!({"id":item.key.to_string(),"item":item,"resource":inspect::resource(&index,item.key)?})
        }
        Command::Thumbs { ids, out } => {
            ensure!(!ids.is_empty(), "provide at least one catalog ID");
            std::fs::create_dir_all(out)?;
            let mut files = Vec::new();
            for id in ids {
                let item = item(&catalog, id)?;
                let key = item
                    .thumbnail
                    .with_context(|| format!("no thumbnail for {id}"))?;
                let bytes = index
                    .get(&key)?
                    .with_context(|| format!("missing thumbnail {key}"))?;
                let image = crate::thumbnail::decode(&bytes)
                    .with_context(|| format!("decode thumbnail {key}"))?;
                let path = out.join(format!("{}.png", item.key.to_string().replace(':', "-")));
                ts4_image::write_png(&image, &path)?;
                files.push(path);
            }
            json!({"files":files})
        }
    })
}
