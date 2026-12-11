//! Numbered directories and batch progress follow TS4SimRipper Headless.cs.
use crate::{Global, content, sims};
use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};
use ts4_assemble::{AssembleOptions, AssembledSim, Assembler};
use ts4_cas::Catalog;
use ts4_dbpf::ContentIndex;
use ts4_export::{GltfOptions, Previewer, View};
use ts4_morph::MorphEngine;
use ts4_sim::{SimDescription, SimListing};
use ts4_texture::{Compositor, SimTextures, TextureOptions};

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Glb,
    Gltf,
    Obj,
    All,
}

#[derive(Args)]
pub struct Export {
    input: String,
    /// Zero-based index into the Sim's outfits array.
    #[arg(long)]
    outfit: Option<usize>,
    #[arg(long, value_enum, default_value = "glb")]
    format: Format,
    #[arg(long)]
    hq: bool,
    #[arg(long)]
    preview: bool,
    /// Extra animations by clip name (comma-separated; a name that matches no clip exactly
    /// selects every fitting clip containing it). The main set is always included.
    #[arg(long, value_delimiter = ',', value_name = "NAMES")]
    anim: Vec<String>,
    /// Export without animations.
    #[arg(long, conflicts_with = "anim")]
    no_anim: bool,
    #[arg(long)]
    out: PathBuf,
}
#[derive(Args)]
pub struct Batch {
    file: PathBuf,
    /// Export without animations.
    #[arg(long)]
    no_anim: bool,
    #[arg(long, default_value_t = 0)]
    start: usize,
    #[arg(long)]
    count: Option<usize>,
    #[arg(long)]
    out: PathBuf,
}
#[derive(Args)]
pub struct Preview {
    input: String,
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "front,threequarter,side,back,face"
    )]
    views: Vec<Preset>,
    #[arg(long, default_value_t = 1024)]
    size: u32,
    #[arg(long)]
    out: PathBuf,
}

#[derive(Clone, Copy, ValueEnum)]
enum Preset {
    Front,
    Threequarter,
    Side,
    Back,
    Face,
}
impl Preset {
    const ALL: [Self; 5] = [
        Self::Front,
        Self::Threequarter,
        Self::Side,
        Self::Back,
        Self::Face,
    ];
    fn view(self) -> (&'static str, View) {
        match self {
            Self::Front => ("front", View::Front),
            Self::Threequarter => ("threequarter", View::ThreeQuarter),
            Self::Side => ("side", View::Side),
            Self::Back => ("back", View::Back),
            Self::Face => ("face", View::Face),
        }
    }
}

// Keep GPU pipelines and the assembler's resource caches alive across the whole batch.
struct Pipeline<'a> {
    assembler: Assembler<'a>,
    compositor: Compositor,
    previewer: Option<Previewer>,
    /// Clip catalog and RTX sampler, when the export carries animations.
    anim: Option<(ts4_anim::ClipCatalog, ts4_anim::AnimSampler)>,
}
impl<'a> Pipeline<'a> {
    fn new(
        index: &'a ContentIndex,
        catalog: &'a Catalog,
        morph: &'a MorphEngine,
        gpu: &ts4_gpu::Gpu,
        preview: bool,
    ) -> Result<Self> {
        Ok(Self {
            assembler: Assembler::new(index, catalog, morph)?,
            compositor: Compositor::new(gpu)?,
            previewer: if preview {
                Some(Previewer::new(gpu)?)
            } else {
                None
            },
            anim: None,
        })
    }
    fn assemble(
        &self,
        sim: &SimDescription,
        outfit: Option<usize>,
        hq: bool,
    ) -> Result<(AssembledSim, SimTextures)> {
        if let Some(n) = outfit {
            ensure!(
                n < sim.outfits.len(),
                "outfit {n} out of range ({} outfits)",
                sim.outfits.len()
            );
        }
        let assembled = self.assembler.assemble(
            sim,
            &AssembleOptions {
                outfit,
                ..Default::default()
            },
        )?;
        let textures = self.compositor.composite(
            self.assembler.index,
            &assembled,
            &TextureOptions {
                hq,
                ..Default::default()
            },
        )?;
        Ok((assembled, textures))
    }
    fn views(
        &self,
        sim: &AssembledSim,
        tex: &SimTextures,
        views: &[Preset],
        size: u32,
        out: &Path,
    ) -> Result<Vec<PathBuf>> {
        ensure!(size > 0, "preview size must be positive");
        let renderer = self
            .previewer
            .as_ref()
            .context("preview renderer missing")?;
        fs::create_dir_all(out)?;
        let mut files = Vec::new();
        for preset in views {
            let (name, view) = preset.view();
            let image = renderer.render(sim, tex, view, size, size)?;
            let path = out.join(format!("{name}.png"));
            ts4_image::write_png(&image, &path)?;
            files.push(path);
        }
        Ok(files)
    }

    fn write(&self, sim: &SimDescription, index: usize, opts: &Export) -> Result<Value> {
        let stem = folder(index, sim);
        let dir = opts.out.join(&stem);
        fs::create_dir_all(&dir)?;
        // A manual export into an existing batch directory invalidates its completion stamp.
        let marker = dir.join(".finished");
        if marker.exists() {
            content::atomic_write(&marker, b"null")?;
        }
        let (assembled, textures) = self.assemble(sim, opts.outfit, opts.hq)?;
        let mut models = Vec::new();
        for (fmt, ext) in [
            (Format::Glb, "glb"),
            (Format::Gltf, "gltf"),
            (Format::Obj, "obj"),
        ] {
            if opts.format != fmt && opts.format != Format::All {
                continue;
            }
            let path = dir.join(format!("{stem}.{ext}"));
            if fmt == Format::Obj {
                ts4_export::write_obj(&assembled, &textures, &path)?;
            } else {
                ts4_export::write_gltf(
                    &assembled,
                    &textures,
                    &path,
                    &GltfOptions {
                        binary: fmt == Format::Glb,
                        ..Default::default()
                    },
                )?;
            }
            models.push(path);
        }
        let mut animations = Value::Null;
        if let Some((clips, sampler)) = &self.anim {
            let selection =
                crate::anim::select(clips, sim.species, sim.age, sim.gender, &opts.anim);
            let requests = selection.requests(&assembled.rig);
            let mut written = 0;
            let mut files = Vec::new();
            for path in models
                .iter()
                .filter(|p| p.extension().is_some_and(|e| e == "glb"))
            {
                written = ts4_anim::AnimationWriter::append_with_rig(path, &assembled.rig)?
                    .write_requests(
                        self.assembler.index,
                        &requests,
                        &assembled.rig,
                        sampler,
                        30.0,
                    )
                    .with_context(|| format!("animations for {}", path.display()))?;
                files.push(path.clone());
            }
            animations = json!({"count":written,
                "clips":requests.iter().map(|r| r.name.clone().unwrap_or_else(|| r.info.name.clone())).collect::<Vec<_>>(),
                "files":files,"missing":selection.missing});
        }
        let texture_dir = dir.join("textures");
        fs::create_dir_all(&texture_dir)?;
        let mut texture_files = Vec::new();
        for (i, m) in textures.materials.iter().enumerate() {
            let prefix = if i == 0 {
                "body".into()
            } else {
                format!("{i:04}_{}", component(&m.name))
            };
            for (name, image) in [
                ("diffuse", Some(&m.diffuse)),
                ("normalmap", m.normal.as_ref()),
                ("specular", m.specular.as_ref()),
                ("emission", m.emission.as_ref()),
            ] {
                if let Some(image) = image {
                    let path = texture_dir.join(format!("{prefix}_{name}.png"));
                    ts4_image::write_png(image, &path)?;
                    texture_files.push(path);
                }
            }
        }
        let mut edited = sim.clone();
        if let Some(outfit) = opts.outfit {
            edited.current_outfit = outfit;
        }
        let spec = dir.join("sim.toml");
        sims::write_spec(&edited.to_spec(Some(self.assembler.catalog)), &spec)?;
        let log = dir.join("log.txt");
        content::atomic_write(&log, assembled.warnings.join("\n").as_bytes())?;
        let previews = if opts.preview {
            self.views(&assembled, &textures, &Preset::ALL, 1024, &dir)?
        } else {
            Vec::new()
        };
        let vertices: usize = assembled
            .parts
            .iter()
            .flat_map(|p| &p.meshes)
            .map(|m| m.vertices.len())
            .sum();
        Ok(
            json!({"index":index,"directory":dir,"models":models,"textures":texture_files,"spec":spec,
            "log":log,"previews":previews,"warnings":assembled.warnings,"vertices":vertices,
            "animations":animations}),
        )
    }
}

fn component(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect()
}
fn folder(index: usize, sim: &SimDescription) -> String {
    format!(
        "{index:04}_{}_{}",
        component(&sim.first_name),
        component(&sim.last_name)
    )
}
fn out_lock(dir: &Path) -> Result<fs::File> {
    fs::create_dir_all(dir)?;
    content::lock(&dir.join(".ts4forge.lock"))
}

pub fn one(opts: &Export, g: &Global) -> Result<Value> {
    let gpu = crate::gpu()?;
    let index = content::index(g)?;
    let catalog = content::catalog(&index, g.verbose)?;
    let (n, sim) = sims::input(&opts.input, &catalog)?;
    let morph = MorphEngine::new(&gpu)?;
    let mut pipeline = Pipeline::new(&index, &catalog, &morph, &gpu, opts.preview)?;
    if !opts.no_anim {
        pipeline.anim = Some((
            crate::anim::catalog(&index, g.verbose)?,
            ts4_anim::AnimSampler::new(&gpu)?,
        ));
    }
    let _lock = out_lock(&opts.out)?;
    pipeline.write(&sim, n, opts)
}

pub fn preview(opts: &Preview, g: &Global) -> Result<Value> {
    let gpu = crate::gpu()?;
    ensure!(
        opts.size > 0 && opts.size <= gpu.device.limits().max_texture_dimension_2d,
        "preview size is outside the adapter's supported range"
    );
    let index = content::index(g)?;
    let catalog = content::catalog(&index, g.verbose)?;
    let (n, sim) = sims::input(&opts.input, &catalog)?;
    let morph = MorphEngine::new(&gpu)?;
    let pipeline = Pipeline::new(&index, &catalog, &morph, &gpu, true)?;
    let (sim, textures) = pipeline.assemble(&sim, None, false)?;
    let files = pipeline.views(&sim, &textures, &opts.views, opts.size, &opts.out)?;
    Ok(json!({"index":n,"files":files}))
}

fn stamp(source: &Value, row: &SimListing) -> Value {
    json!({"source":source,"sim":row.sim,"index":row.index})
}
fn finished(out: &Path, row: &SimListing, source: &Value) -> bool {
    let dir = out.join(folder(row.index, &row.sim));
    fs::read(dir.join(".finished"))
        .ok()
        .is_some_and(|v| v == stamp(source, row).to_string().as_bytes())
        && dir.join("sim.toml").is_file()
        && dir
            .join(format!("{}.glb", folder(row.index, &row.sim)))
            .is_file()
}
fn write_index(
    out: &Path,
    rows: &[SimListing],
    complete: &std::collections::BTreeSet<usize>,
) -> Result<()> {
    let mut tsv = String::from("index\tfirst_name\tlast_name\tdirectory\n");
    for row in rows.iter().filter(|r| complete.contains(&r.index)) {
        writeln!(
            tsv,
            "{}\t{}\t{}\t{}",
            row.index,
            row.sim.first_name.replace(['\n', '\r', '\t'], " "),
            row.sim.last_name.replace(['\n', '\r', '\t'], " "),
            folder(row.index, &row.sim)
        )?;
    }
    content::atomic_write(&out.join("index.tsv"), tsv.as_bytes())
}

pub fn batch(opts: &Batch, g: &Global) -> Result<Value> {
    let file = opts.file.canonicalize()?;
    let rows = sims::listings(&file)?;
    let selected: Vec<_> = rows
        .iter()
        .filter(|r| r.index >= opts.start)
        .take(opts.count.unwrap_or(usize::MAX))
        .collect();
    let _guard = out_lock(&opts.out)?;
    let gpu = crate::gpu()?;
    let index = content::index(g)?;
    let catalog = content::catalog(&index, g.verbose)?;
    let morph = MorphEngine::new(&gpu)?;
    let mut pipeline = Pipeline::new(&index, &catalog, &morph, &gpu, false)?;
    if !opts.no_anim {
        pipeline.anim = Some((
            crate::anim::catalog(&index, g.verbose)?,
            ts4_anim::AnimSampler::new(&gpu)?,
        ));
    }
    // Include the decoded listing in each stamp: tray data may live in sibling files.
    let source =
        json!({"file":file,"packages":content::fingerprint(&content::package_manifest(&index)?)});
    let mut complete: std::collections::BTreeSet<_> = rows
        .iter()
        .filter(|r| finished(&opts.out, r, &source))
        .map(|r| r.index)
        .collect();
    write_index(&opts.out, &rows, &complete)?;
    let mut written = 0;
    let mut skipped = 0;
    let total = selected.len();
    let settings = Export {
        input: String::new(),
        outfit: None,
        format: Format::Glb,
        hq: false,
        preview: false,
        anim: Vec::new(),
        no_anim: opts.no_anim,
        out: opts.out.clone(),
    };
    for (i, row) in selected.into_iter().enumerate() {
        if complete.contains(&row.index) {
            skipped += 1;
        } else {
            pipeline
                .write(&row.sim, row.index, &settings)
                .with_context(|| format!("export Sim #{}", row.index))?;
            let marker = opts.out.join(folder(row.index, &row.sim)).join(".finished");
            content::atomic_write(&marker, &serde_json::to_vec(&stamp(&source, row))?)?;
            complete.insert(row.index);
            write_index(&opts.out, &rows, &complete)?;
            written += 1;
        }
        if g.json {
            eprintln!("PROGRESS {}/{total}", i + 1);
        } else {
            println!("PROGRESS {}/{total}", i + 1);
        }
    }
    Ok(
        json!({"total":total,"written":written,"skipped":skipped,"index":opts.out.join("index.tsv")}),
    )
}
