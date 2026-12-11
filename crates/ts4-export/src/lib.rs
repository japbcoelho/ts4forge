//! TS4SimRipper's OBJ.cs, ColladaDAE.cs and MS3D.cs provide the reference for
//! model-space metres, vertex order, texture coordinates and joint assignments.

use anyhow::{Context, ensure};
use std::path::Path;
use ts4_assemble::{AssembledPart, AssembledSim};
use ts4_image::Rgba8Image;
use ts4_texture::{MaterialTextures, SimTextures};

mod gltf;
mod obj;
mod preview;
mod skin;

pub use gltf::write_gltf;
pub use obj::write_obj;
pub use preview::Previewer;

pub type Result<T> = anyhow::Result<T>;

#[derive(Clone, Debug)]
pub struct GltfOptions {
    /// Write one GLB or a glTF document with external assets.
    pub binary: bool,
    /// Include the armature and skin weights.
    pub skeleton: bool,
    /// Group primitives by part. When false, group them by material.
    pub split_parts: bool,
}

impl Default for GltfOptions {
    fn default() -> Self {
        Self {
            binary: true,
            skeleton: true,
            split_parts: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Front,
    ThreeQuarter,
    Side,
    Back,
    Face,
}

fn part_name(part: &AssembledPart) -> String {
    let slot = part
        .body_type
        .name()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("BodyType{}", part.body_type.0));
    format!("{slot}_{}", part.casp_name)
}

fn validate_scene(sim: &AssembledSim, tex: &SimTextures) -> Result<()> {
    ensure!(
        sim.parts.len() == tex.part_material.len(),
        "expected one material assignment per part"
    );
    let mut triangles = false;
    for (part, &material) in sim.parts.iter().zip(&tex.part_material) {
        ensure!(
            material < tex.materials.len(),
            "missing material {material} for {}",
            part.casp_name
        );
        for geom in &part.meshes {
            if geom.faces.is_empty() {
                continue;
            }
            triangles = true;
            ensure!(
                geom.faces
                    .iter()
                    .flatten()
                    .all(|&i| (i as usize) < geom.vertices.len()),
                "face outside vertex array in {}",
                part.casp_name
            );
            ensure!(
                geom.vertices.iter().all(|v| v.position.is_finite()
                    && v.normal.is_finite()
                    && v.uv.iter().all(|uv| uv.is_finite())),
                "non-finite vertex in {}",
                part.casp_name
            );
        }
    }
    ensure!(triangles, "Sim contains no triangles");
    Ok(())
}

fn check_image(image: &Rgba8Image) -> Result<()> {
    let pixels = u64::from(image.width) * u64::from(image.height);
    ensure!(
        pixels > 0 && pixels.checked_mul(4) == Some(image.data.len() as u64),
        "invalid RGBA image size {} x {}",
        image.width,
        image.height
    );
    Ok(())
}

fn maps(material: &MaterialTextures) -> impl Iterator<Item = (&'static str, &Rgba8Image)> {
    [
        ("diffuse", Some(&material.diffuse)),
        ("normalmap", material.normal.as_ref()),
        ("specular", material.specular.as_ref()),
        ("emission", material.emission.as_ref()),
    ]
    .into_iter()
    .filter_map(|(name, image)| image.map(|image| (name, image)))
}

fn stem(path: &Path) -> Result<&str> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .context("expected a UTF-8 output filename")?;
    ensure!(
        !name.chars().any(char::is_control),
        "control character in output filename"
    );
    Ok(name)
}

fn texture_name(base: &str, material: usize, map: &str) -> String {
    if material == 0 {
        format!("{base}_{map}.png")
    } else {
        format!("{base}_mat{material}_{map}.png")
    }
}

fn prepare_parent(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

/// Stage complete files beside their destinations so a failed encode can be
/// retried without leaving truncated assets. Publish the model last.
#[derive(Default)]
struct OutputFiles(Vec<(std::path::PathBuf, tempfile::NamedTempFile)>);

impl OutputFiles {
    fn stage(&mut self, path: &Path) -> Result<&mut std::fs::File> {
        ensure!(
            !self.0.iter().any(|(p, _)| p == path),
            "duplicate export path {}",
            path.display()
        );
        prepare_parent(path)?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        self.0
            .push((path.to_owned(), tempfile::NamedTempFile::new_in(parent)?));
        Ok(self.0.last_mut().unwrap().1.as_file_mut())
    }
    fn publish(self) -> Result<Vec<std::path::PathBuf>> {
        let mut files = Vec::with_capacity(self.0.len());
        for (path, temp) in self.0 {
            temp.persist(&path)
                .with_context(|| format!("publishing {}", path.display()))?;
            files.push(path);
        }
        files.rotate_right(1);
        Ok(files)
    }
}

fn encode_png(image: &Rgba8Image, out: impl std::io::Write) -> Result<()> {
    check_image(image)?;
    let mut encoder = png::Encoder::new(out, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&image.data)?;
    writer.finish()?;
    Ok(())
}
