//! Game animations (CLIP): cached clip catalog, `anim search`, and the clip set an export carries.
use crate::{Global, content};
use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use ts4_anim::{ClipCatalog, ClipInfo};
use ts4_dbpf::ContentIndex;
use ts4_types::{Age, Gender, Species};

#[derive(Subcommand)]
pub enum Command {
    /// Search game and mod animations by name.
    Search(Search),
}

#[derive(Args)]
pub struct Search {
    /// Case-insensitive part of the clip name (empty lists everything).
    #[arg(default_value = "")]
    text: String,
    #[arg(long, value_parser = crate::catalog::age)]
    age: Option<Age>,
    #[arg(long, value_parser = crate::catalog::species)]
    species: Option<Species>,
    #[arg(long)]
    limit: Option<usize>,
}

/// Loads the clip catalog from the cache, rebuilding it when the package set changed.
pub fn catalog(index: &ContentIndex, verbose: u8) -> Result<ClipCatalog> {
    let dir = index
        .config()
        .cache_dir
        .as_ref()
        .context("missing clip catalog cache path")?;
    let _guard = content::lock(&dir.join("clips.lock"))?;
    let path = dir.join("clips.json");
    let manifest = dir.join("clips-packages.json");
    let expected = content::package_manifest(index)?;
    if fs::read(&manifest).ok().as_ref() == Some(&expected)
        && let Ok(catalog) = ClipCatalog::load(&path)
    {
        return Ok(catalog);
    }
    if verbose > 0 {
        eprintln!("Rebuilding the animation catalog in {}", dir.display());
    }
    let catalog = ClipCatalog::build(index)?;
    catalog.save(&path)?;
    content::atomic_write(&manifest, &expected)?;
    Ok(catalog)
}

fn row(c: &ClipInfo) -> Value {
    json!({"name":c.name,"key":c.key.to_string(),"prefix":c.prefix,"species":format!("{:?}",c.species),
        "ages":c.ages.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>(),"duration_s":c.duration,
        "frames":c.frame_count,"facial":c.facial,"source":c.source})
}

pub fn run(cmd: &Command, g: &Global) -> Result<Value> {
    match cmd {
        Command::Search(opts) => {
            let index = content::index(g)?;
            let catalog = catalog(&index, g.verbose)?;
            let found = catalog.search_filtered(&opts.text, opts.species, opts.age);
            let count = found.len();
            let clips: Vec<Value> = found
                .into_iter()
                .take(opts.limit.unwrap_or(count))
                .map(row)
                .collect();
            Ok(json!({"count":count,"clips":clips}))
        }
    }
}

/// Roles of the default clip set: body idle, walk, run, sit idle; face
/// neutral, happy, sad, angry, surprised, flirty.
pub const MAIN_ROLES: [&str; 10] = [
    "idle",
    "walk",
    "run",
    "sit_idle",
    "face_neutral",
    "face_happy",
    "face_sad",
    "face_angry",
    "face_surprised",
    "face_flirty",
];

/// Picks one clip per main role among the clips that fit the Sim, plus every clip named in
/// `extra` (exact names, or substrings when no exact name matches).
pub fn select<'a>(
    catalog: &'a ClipCatalog,
    species: Species,
    age: Age,
    gender: Gender,
    extra: &[String],
) -> Selection<'a> {
    let fitting = catalog.fitting(species, age);
    let by_name: HashMap<&str, &ClipInfo> = fitting.iter().map(|c| (c.name.as_str(), *c)).collect();
    let prefix = actor_prefix(species, age);
    let gender = if gender == Gender::Male {
        "male"
    } else {
        "female"
    };
    let mut chosen: Vec<&ClipInfo> = Vec::new();
    let mut push = |c: &'a ClipInfo, chosen: &mut Vec<&'a ClipInfo>| {
        if !chosen.iter().any(|x| x.key == c.key) {
            chosen.push(c);
        }
    };
    let mut missing = Vec::new();
    let mut face_copies = Vec::new();
    for role in MAIN_ROLES {
        let found = candidates(role).iter().find_map(|t| {
            let name = t.replace("{p}", prefix).replace("{g}", gender);
            by_name.get(name.as_str()).copied()
        });
        match found {
            Some(c) => {
                push(c, &mut chosen);
                // Human full-body expressions also go out as a face-only copy.
                if species == Species::Human
                    && FULL_BODY_FACES.contains(&role)
                    && !c.name.contains("facialOverlay")
                {
                    face_copies.push(c);
                }
            }
            None => missing.push(format!("no {role} clip for {species:?} {age:?}")),
        }
    }
    for name in extra {
        let mut found: Vec<&ClipInfo> = by_name.get(name.as_str()).copied().into_iter().collect();
        if found.is_empty() {
            let lower = name.to_lowercase();
            found = fitting
                .iter()
                .filter(|c| c.name.to_lowercase().contains(&lower))
                .copied()
                .collect();
        }
        if found.is_empty() {
            missing.push(format!("no clip named {name} fits {species:?} {age:?}"));
        }
        for c in found {
            push(c, &mut chosen);
        }
    }
    Selection {
        clips: chosen,
        face_copies,
        missing,
    }
}

/// Face roles whose game clips move the whole body (mood poses, reactions).
const FULL_BODY_FACES: [&str; 3] = ["face_neutral", "face_flirty", "face_surprised"];

/// Clips to export: whole clips, clips that also get a face-only copy (`<name>_face`), and
/// roles or names nothing matched.
pub struct Selection<'a> {
    pub clips: Vec<&'a ClipInfo>,
    pub face_copies: Vec<&'a ClipInfo>,
    pub missing: Vec<String>,
}

impl<'a> Selection<'a> {
    /// Write requests: every clip whole, then the face-only copies (head bone and below).
    pub fn requests(&self, rig: &ts4_mesh::Rig) -> Vec<ts4_anim::ClipRequest<'a>> {
        let head = ts4_anim::subtree_hashes(rig, "b__Head__");
        let mut out: Vec<_> = self
            .clips
            .iter()
            .map(|c| ts4_anim::ClipRequest::whole(c))
            .collect();
        if !head.is_empty() {
            out.extend(self.face_copies.iter().map(|c| ts4_anim::ClipRequest {
                info: c,
                name: Some(format!("{}_face", c.name)),
                bones: Some(head.clone()),
            }));
        }
        out
    }
}

/// Actor prefix of the game's clip names for one Sim kind.
fn actor_prefix(species: Species, age: Age) -> &'static str {
    let young = matches!(age, Age::Baby | Age::Infant | Age::Toddler | Age::Child);
    match species {
        Species::Human => match age {
            Age::Baby | Age::Infant => "i",
            Age::Toddler => "p",
            Age::Child => "c",
            _ => "a",
        },
        Species::Dog if young => "cd",
        Species::Dog => "ad",
        Species::LittleDog if young => "cd",
        Species::LittleDog => "al",
        Species::Cat if young => "cc",
        Species::Cat => "ac",
        Species::Fox => "af",
        Species::Horse if young => "ch",
        Species::Horse => "ah",
    }
}

/// Clip names per main role, best first; `{p}` is the actor prefix and `{g}` "male" or "female".
/// Names checked against game 1.124 (2026-12-07). Pets have no facial overlays: their face roles
/// use the matching mood reaction.
fn candidates(role: &str) -> &'static [&'static str] {
    match role {
        "idle" => &[
            "{p}_idle_neutral_loop_1_x",
            "{p}_idle_breathe_x",
            "{p}_CAS_idle_stand_x",
            // Infants stand only with support; this is their standing breathe.
            "{p}_idle_breathe_stand_x",
        ],
        "walk" => &[
            "{p}_loco_default_walk_fullCycle_medium_x",
            "{p}_loco_default_walk_LFoot_x",
            "{p}_loco_walk",
            // Toddlers: tier02 is the steady walk after the walking skill grows.
            "{p}_loco_tier02_walk_LFoot_medium_x",
            "{p}_loco_tier01_walk_LFoot_medium_x",
            "{p}_loco_crawl_medium_x",
            // Horses.
            "{p}_loco_walk_x",
        ],
        "run" => &["{p}_loco_run_LFoot_x", "{p}_loco_run", "{p}_loco_canter_x"],
        "sit_idle" => &[
            "{p}_idle_watch_01_seated_x",
            "{p}_idle_breathe_seated_x",
            "{p}_CAS_idle_sit_x",
            "{p}_CAS_idle_sit_02_x",
            // Horses do not sit; they lie down.
            "{p}_idle_laydown_breathe_x",
        ],
        "face_neutral" => &[
            "{p}_UI_mood_fine_x",
            "{p}_CAS_idle_stand_x",
            "{p}_CAS_idle_breathe_x",
        ],
        "face_happy" => &[
            "{p}_facialOverlay_happy_01_x",
            "{p}_facialOverlay_happy_x",
            "{p}_UI_mood_happy_x",
            "{p}_react_happy_perkUp_x",
            "{p}_idle_perkUpHappy_x",
        ],
        "face_sad" => &[
            "{p}_facialOverlay_sad_x",
            "{p}_UI_mood_sad_x",
            "{p}_idle_breathe_sad_loop_x",
            "{p}_react_sad_whimper_x",
            "{p}_death_mourn_breathSad_loop1_x",
            "{p}_react_sad_sniffle_x",
        ],
        "face_angry" => &[
            "{p}_facialOverlay_angry_x",
            "{p}_UI_mood_angry_x",
            "{p}_react_angry_growl_x",
            "{p}_react_angry_hissAt_x",
            "{p}_react_angry_snortStompFeet_x",
        ],
        "face_surprised" => &[
            "{p}_react_surprised_x",
            "{p}_react_shocked_01_x",
            "{p}_react_scared_skittish_x",
            "{p}_react_shocked_01_seated_x",
            "{p}_idle_spooked_breathe_x",
        ],
        "face_flirty" => &["{p}_UI_mood_flirty_{g}_x", "{p}_UI_mood_flirty_x"],
        _ => &[],
    }
}
