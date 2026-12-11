//! Terminal interface to the ts4forge workspace.
mod anim;
mod catalog;
mod compare;
mod content;
mod export;
mod inspect;
mod random;
mod sims;
mod thumbnail;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(version, about = "Search The Sims 4 and export Sims for Blender")]
struct Cli {
    #[command(flatten)]
    global: Global,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Global {
    /// Game folder (holds Data/Client). Default: TS4_GAME_DIR, the config file, or a usual install location.
    #[arg(long, global = true, value_name = "DIR")]
    game: Option<PathBuf>,
    /// Game data folder (Documents/Electronic Arts/The Sims 4). Default: TS4_DOCS_DIR, the config
    /// file, or a usual location.
    #[arg(long, global = true, value_name = "DIR")]
    docs: Option<PathBuf>,
    /// Mods folder; repeat for several. Default: Mods in the game data folder.
    #[arg(long, global = true, value_name = "DIR", conflicts_with = "no_mods")]
    mods: Vec<PathBuf>,
    /// Use game and pack content only.
    #[arg(long, global = true)]
    no_mods: bool,
    /// Folder for the package index and catalog. Default: the user cache folder.
    #[arg(long, global = true, value_name = "DIR")]
    cache: Option<PathBuf>,
    /// Print the result as JSON.
    #[arg(long, global = true)]
    json: bool,
    /// Report index and catalog activity on standard error.
    #[arg(short, global = true, action = clap::ArgAction::Count)]
    verbose: u8,
}

#[derive(Subcommand)]
enum Command {
    /// Identify the NVIDIA Vulkan adapter.
    Gpu,
    /// Refresh the index of installed packages.
    Index,
    /// Search parts, skin tones, sliders and presets of the game and mods.
    #[command(subcommand)]
    Catalog(catalog::Command),
    /// List the Sims of a save or household and write specs from them.
    #[command(subcommand)]
    Sims(sims::Command),
    /// Game animations.
    #[command(subcommand)]
    Anim(anim::Command),
    /// Export a numbered Sim or a creation spec.
    Export(export::Export),
    /// Resume exporting Sims from a save or household.
    ExportAll(export::Batch),
    /// Write seeded creation specs.
    Random(random::Options),
    /// Render named views of a Sim on the GPU.
    Preview(export::Preview),
    /// Decode a resource using its winning package.
    Inspect(inspect::Options),
    /// Compare an export with a reference OBJ.
    Compare(compare::Options),
}

fn gpu() -> Result<ts4_gpu::Gpu> {
    ts4_gpu::Gpu::new().context("could not open the NVIDIA RTX through Vulkan")
}

fn run(cli: &Cli) -> Result<(Value, u8)> {
    let g = &cli.global;
    let value = match &cli.command {
        Command::Gpu => json!({"adapter":gpu()?.adapter_name,"backend":"Vulkan"}),
        Command::Index => content::summary(&content::index(g)?)?,
        Command::Catalog(cmd) => catalog::run(cmd, g)?,
        Command::Sims(cmd) => sims::run(cmd)?,
        Command::Anim(cmd) => anim::run(cmd, g)?,
        Command::Random(opts) => random::run(opts, g)?,
        Command::Inspect(opts) => inspect::run(opts, &content::index(g)?)?,
        Command::Export(opts) => export::one(opts, g)?,
        Command::ExportAll(opts) => export::batch(opts, g)?,
        Command::Preview(opts) => export::preview(opts, g)?,
        Command::Compare(opts) => {
            let report = compare::run(opts)?;
            let code = if report["passed"] == true { 0 } else { 2 };
            return Ok((report, code));
        }
    };
    Ok((value, 0))
}

fn cell(v: &Value) -> String {
    match v {
        Value::Null => String::from("-"),
        Value::String(s) => s.replace(['\t', '\r', '\n'], " "),
        _ => v.to_string(),
    }
}

fn print_fields(label: &str, value: &Value) {
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                print_fields(&format!("{label} {name}"), field);
            }
        }
        Value::Array(rows) if rows.iter().all(Value::is_string) => {
            for row in rows {
                println!("{label}\t{}", cell(row));
            }
        }
        Value::Null => {}
        _ => println!("{label}\t{}", cell(value)),
    }
}

fn print_result(cli: &Cli, v: &Value) -> Result<()> {
    if cli.global.json {
        println!("{}", serde_json::to_string(v)?);
    } else if matches!(
        &cli.command,
        Command::Sims(sims::Command::Show { .. })
            | Command::Inspect(_)
            | Command::Catalog(catalog::Command::Show { .. })
    ) {
        println!("{}", serde_json::to_string_pretty(v)?);
    } else if let Some((rows, fields)) = v["sims"]
        .as_array()
        .map(|rows| {
            (
                rows,
                &[
                    "index",
                    "first_name",
                    "last_name",
                    "age",
                    "gender",
                    "species",
                    "household",
                    "world",
                ][..],
            )
        })
        .or_else(|| {
            v["items"]
                .as_array()
                .map(|rows| (rows, &["id", "kind", "name", "source"][..]))
        })
    {
        println!("{}", fields.join("\t"));
        for row in rows {
            println!(
                "{}",
                fields
                    .iter()
                    .map(|k| cell(&row[*k]))
                    .collect::<Vec<_>>()
                    .join("\t")
            );
        }
        println!("{} rows", rows.len());
    } else if let Some(obj) = v.as_object() {
        for (k, value) in obj {
            print_fields(k, value);
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let help = !error.use_stderr();
            if !help && std::env::args_os().any(|arg| arg == "--json") {
                eprintln!("{}", json!({"error":error.to_string()}));
            } else {
                let _ = error.print();
            }
            return ExitCode::from(if help { 0 } else { 1 });
        }
    };
    match run(&cli).and_then(|(v, code)| {
        print_result(&cli, &v)?;
        Ok(code)
    }) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            let message = format!("{error:#}");
            if cli.global.json {
                eprintln!("{}", json!({"error":message}));
            } else {
                eprintln!("ts4forge: {message}");
            }
            ExitCode::FAILURE
        }
    }
}
