use crate::content::atomic_write;
use anyhow::{Context, Result, bail};
use clap::Subcommand;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use ts4_sim::{SimDescription, SimListing, SimSpec};

#[derive(Subcommand)]
pub enum Command {
    /// List all Sims in a save or tray household.
    List { file: PathBuf },
    /// Print the full Sim description.
    Show { input: String },
    /// Save a resolved spec for editing.
    Spec {
        input: String,
        #[arg(short = 'o', long)]
        out: PathBuf,
    },
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub fn listings(path: &Path) -> Result<Vec<SimListing>> {
    match extension(path).as_str() {
        "save" => ts4_sim::read_save(path),
        "trayitem" | "householdbinary" | "sgi" | "hhi" => ts4_sim::read_tray(path),
        ext if ext.starts_with("ver")
            && path
                .file_stem()
                .is_some_and(|s| Path::new(s).extension().is_some_and(|e| e == "save")) =>
        {
            ts4_sim::read_save(path)
        }
        _ => bail!("expected a save or tray household, got {}", path.display()),
    }
    .with_context(|| format!("read {}", path.display()))
}

pub fn selected(input: &str) -> Result<(usize, SimDescription)> {
    let (file, n) = input
        .rsplit_once('#')
        .context("select a Sim with PATH#N, using the index from sims list")?;
    let n: usize = n.parse().context("invalid Sim number")?;
    let rows = listings(Path::new(file))?;
    let total = rows.len();
    let row = rows
        .into_iter()
        .find(|row| row.index == n)
        .with_context(|| format!("no Sim #{n} in {file} ({total} entries)"))?;
    Ok((n, row.sim))
}

pub fn input(input: &str, catalog: &ts4_cas::Catalog) -> Result<(usize, SimDescription)> {
    let path = Path::new(input);
    if matches!(extension(path).as_str(), "toml" | "json") {
        Ok((1, SimSpec::from_path(path)?.resolve(catalog)?))
    } else {
        selected(input)
    }
}

pub fn write_spec(spec: &SimSpec, out: &Path) -> Result<()> {
    let bytes = match extension(out).as_str() {
        "json" => serde_json::to_vec_pretty(spec)?,
        "toml" => toml::to_string_pretty(spec)?.into_bytes(),
        _ => bail!("spec output needs a .toml or .json extension"),
    };
    atomic_write(out, &bytes)
}

pub fn run(cmd: &Command) -> Result<Value> {
    Ok(match cmd {
        Command::List { file } => {
            let rows: Vec<_> = listings(file)?.into_iter().map(|row| {
                let s = row.sim;
                json!({"index":row.index,"first_name":s.first_name,"last_name":s.last_name,"age":s.age,
                    "gender":s.gender,"species":s.species,"household":s.household,"world":row.world})
            }).collect();
            json!({"count":rows.len(),"sims":rows})
        }
        Command::Show { input } => serde_json::to_value(selected(input)?.1)?,
        Command::Spec { input, out } => {
            let (index, sim) = selected(input)?;
            write_spec(&sim.to_spec(None), out)?;
            json!({"index":index,"spec":out})
        }
    })
}
