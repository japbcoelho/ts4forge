//! Golden geometry from the TS4SimRipper save export in testdata/golden.
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};
use ts4_assemble::{AssembleOptions, Assembler};
use ts4_types::BodyType;

#[derive(Default)]
struct Bounds {
    range: Option<(f32, f32)>,
    count: usize,
}

impl Bounds {
    fn vertex(&mut self, y: f32) -> Result<()> {
        ensure!(y.is_finite(), "non-finite vertical coordinate");
        let (low, high) = self.range.get_or_insert((y, y));
        *low = low.min(y);
        *high = high.max(y);
        self.count += 1;
        Ok(())
    }

    fn height(&self) -> Result<f32> {
        let (low, high) = self.range.context("empty model")?;
        Ok(high - low)
    }
}

fn golden(path: &Path) -> Result<Bounds> {
    let mut bounds = Bounds::default();
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        if let Some(coords) = line.strip_prefix("v ") {
            bounds.vertex(
                coords
                    .split_whitespace()
                    .nth(1)
                    .context("OBJ vertex missing Y")?
                    .parse()?,
            )?;
        }
    }
    Ok(bounds)
}

#[test]
fn golden_sims_1_9_76_351() -> Result<()> {
    let game_dir = std::env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default();
    if !game_dir.is_dir() {
        return Ok(());
    }
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let sims = ts4_sim::read_save(&fixtures.join("saves-newgame.save"))?;
    let index = ts4_dbpf::ContentIndex::build(&ts4_dbpf::ContentConfig {
        game_dir,
        ..Default::default()
    })?;
    let gpu = ts4_gpu::Gpu::new()?;
    let morph = ts4_morph::MorphEngine::new(&gpu)?;
    let catalog = ts4_cas::Catalog::build(&index, 0)?;
    let assembler = Assembler::new(&index, &catalog, &morph)?;
    let mut failures = Vec::new();
    for (number, file) in [
        (1, "0001_Eric_Lewis"),
        (9, "0009_Mortimer_Goth"),
        (76, "0076_Evie_Delgato"),
        (351, "0351_Doc_"),
    ] {
        let check = || -> Result<()> {
            let sim = &sims
                .iter()
                .find(|s| s.index == number)
                .context("missing Sim")?
                .sim;
            let expected = golden(&fixtures.join(format!("golden/simripper/out/{file}.obj")))?;
            let actual = assembler.assemble(sim, &AssembleOptions::default())?;
            ensure!(
                !actual.parts.is_empty()
                    && actual.parts.iter().any(|p| p.body_type == BodyType::HEAD
                        && p.meshes.iter().any(|m| !m.vertices.is_empty())),
                "missing head or geometry: {:?}",
                actual.warnings
            );
            let mut measured = Bounds::default();
            for mesh in actual.parts.iter().flat_map(|p| &p.meshes) {
                for vertex in &mesh.vertices {
                    measured.vertex(vertex.position.y)?;
                }
            }
            ensure!(
                measured.count.abs_diff(expected.count) * 100 <= expected.count * 2
                    && (measured.height()? - expected.height()?).abs() <= 0.02,
                "got {} vertices, height {:.5} m; expected {} vertices, height {:.5} m. Warnings: {:?}",
                measured.count,
                measured.height()?,
                expected.count,
                expected.height()?,
                actual.warnings
            );
            Ok(())
        };
        if let Err(error) = check() {
            failures.push(format!("{file}: {error:#}"));
        }
    }
    ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
