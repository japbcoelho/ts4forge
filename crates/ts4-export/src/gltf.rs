//! Khronos glTF 2.0 and KHR_materials_specular. TS4 and glTF both use
//! Y-up metres and top-left texture coordinates. See TS4SimRipper ColladaDAE.cs.
use crate::{
    GltfOptions, OutputFiles, Result, encode_png, maps, part_name, skin::Skin, stem, texture_name,
    validate_scene,
};
use anyhow::Context;
use glam::{Vec2, Vec3};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};
use ts4_assemble::AssembledSim;
use ts4_mesh::Geom;
use ts4_texture::SimTextures;

const ARRAY: u32 = 34962;
const ELEMENTS: u32 = 34963;
const FLOAT: u32 = 5126;

#[derive(Default)]
struct Buffer {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Buffer {
    fn view(&mut self, bytes: impl IntoIterator<Item = u8>, target: Option<u32>) -> usize {
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        let start = self.bytes.len();
        self.bytes.extend(bytes);
        let mut view = json!({"buffer":0, "byteOffset":start, "byteLength":self.bytes.len()-start});
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.views.push(view);
        self.views.len() - 1
    }

    fn accessor(&mut self, view: usize, component: u32, count: usize, kind: &str) -> usize {
        self.accessors
            .push(json!({"bufferView":view, "componentType":component,"count":count,"type":kind}));
        self.accessors.len() - 1
    }

    fn floats<const N: usize>(
        &mut self,
        values: impl ExactSizeIterator<Item = [f32; N]>,
        kind: &str,
        target: Option<u32>,
    ) -> usize {
        let count = values.len();
        let view = self.view(values.flatten().flat_map(f32::to_le_bytes), target);
        self.accessor(view, FLOAT, count, kind)
    }

    fn primitive(&mut self, geom: &Geom, material: usize, skin: Option<&Skin>) -> Result<Value> {
        let vertices = &geom.vertices;
        let position = self.floats(
            vertices.iter().map(|v| v.position.to_array()),
            "VEC3",
            Some(ARRAY),
        );
        let mut min = vertices[0].position;
        let mut max = min;
        for v in vertices {
            min = min.min(v.position);
            max = max.max(v.position);
        }
        self.accessors[position]["min"] = json!(min.to_array());
        self.accessors[position]["max"] = json!(max.to_array());
        let normal = self.floats(
            vertices
                .iter()
                .map(|v| v.normal.normalize_or(Vec3::Y).to_array()),
            "VEC3",
            Some(ARRAY),
        );
        let mut attrs = json!({"POSITION":position,"NORMAL":normal});
        for set in 0..=1 {
            if set == 1 && vertices.iter().all(|v| v.uv.len() < 2) {
                continue;
            }
            let uv = self.floats(
                vertices
                    .iter()
                    .map(|v| v.uv.get(set).copied().unwrap_or(Vec2::ZERO).to_array()),
                "VEC2",
                Some(ARRAY),
            );
            attrs[format!("TEXCOORD_{set}")] = json!(uv);
        }
        if let Some(skin) = skin {
            let palette = skin.palette(geom);
            let influences: Vec<_> = vertices
                .iter()
                .map(|v| skin.influences(v, &palette))
                .collect::<Result<_>>()?;
            let view = self.view(
                influences
                    .iter()
                    .flat_map(|(j, _)| *j)
                    .flat_map(u16::to_le_bytes),
                Some(ARRAY),
            );
            attrs["JOINTS_0"] = json!(self.accessor(view, 5123, vertices.len(), "VEC4"));
            attrs["WEIGHTS_0"] =
                json!(self.floats(influences.iter().map(|(_, w)| *w), "VEC4", Some(ARRAY)));
        }
        let view = self.view(
            geom.faces
                .iter()
                .flatten()
                .copied()
                .flat_map(u32::to_le_bytes),
            Some(ELEMENTS),
        );
        let indices = self.accessor(view, 5125, geom.faces.len() * 3, "SCALAR");
        Ok(json!({"attributes":attrs,"indices":indices,"material":material,"mode":4}))
    }
}

fn uri(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            write!(&mut out, "%{b:02X}").unwrap();
        }
    }
    out
}

fn materials(
    doc: &mut Value,
    buffer: &mut Buffer,
    files: &mut OutputFiles,
    tex: &SimTextures,
    path: &Path,
    binary: bool,
) -> Result<()> {
    let base = stem(path)?;
    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut materials = Vec::new();
    let mut specular = false;
    for (i, mat) in tex.materials.iter().enumerate() {
        let mut value = json!({"name":mat.name, "pbrMetallicRoughness":{"metallicFactor":0.0,"roughnessFactor":0.8}});
        if mat.alpha {
            // Depth-writing cutouts keep overlapping hair cards stable in Blender.
            value["alphaMode"] = json!("MASK");
            value["alphaCutoff"] = json!(0.5);
            value["doubleSided"] = json!(true);
        }
        for (kind, img) in maps(mat) {
            let name = texture_name(base, i, kind);
            let mut image = json!({"name":name,"mimeType":"image/png"});
            if binary {
                let mut png = Vec::new();
                encode_png(img, &mut png)?;
                image["bufferView"] = json!(buffer.view(png, None));
            } else {
                encode_png(img, files.stage(&path.with_file_name(&name))?)?;
                image["uri"] = json!(uri(&name));
            }
            let info = json!({"index":textures.len()});
            textures.push(json!({"source":images.len()}));
            images.push(image);
            match kind {
                "diffuse" => value["pbrMetallicRoughness"]["baseColorTexture"] = info,
                "normalmap" => value["normalTexture"] = info,
                "specular" => {
                    // SimRipper DisplayableSpecular carries reflectance strength in alpha.
                    specular = true;
                    value["extensions"] =
                        json!({"KHR_materials_specular":{"specularTexture":info}});
                }
                "emission" => {
                    value["emissiveTexture"] = info;
                    value["emissiveFactor"] = json!([1, 1, 1]);
                }
                _ => unreachable!(),
            }
        }
        materials.push(value);
    }
    doc["images"] = json!(images);
    doc["textures"] = json!(textures);
    doc["materials"] = json!(materials);
    if specular {
        doc["extensionsUsed"] = json!(["KHR_materials_specular"]);
    }
    Ok(())
}

/// Export the model at the supplied file path. The primary file is first in
/// the returned list, followed by any external textures and binary buffer.
pub fn write_gltf(
    sim: &AssembledSim,
    tex: &SimTextures,
    path: &Path,
    opts: &GltfOptions,
) -> Result<Vec<PathBuf>> {
    validate_scene(sim, tex)?;
    let mut files = OutputFiles::default();
    let mut buffer = Buffer::default();
    let mut doc = json!({"asset":{"version":"2.0","generator":"ts4forge"},"scene":0});
    let mut skin = if opts.skeleton {
        Some(Skin::new(&sim.rig)?)
    } else {
        None
    };
    let mut roots = Vec::new();
    let mut nodes = Vec::new();
    if let Some(s) = &mut skin {
        nodes = std::mem::take(&mut s.nodes);
        roots.push(s.root);
        let inverse = buffer.floats(s.inverse_bind.iter().copied(), "MAT4", None);
        doc["skins"] = json!([{"name":"Rig","skeleton":s.root,"joints":(0..s.inverse_bind.len()).collect::<Vec<_>>(),
                             "inverseBindMatrices":inverse}]);
    }
    let mut groups: Vec<(String, Vec<Value>)> = if opts.split_parts {
        sim.parts.iter().map(|p| (part_name(p), vec![])).collect()
    } else {
        tex.materials
            .iter()
            .map(|m| (m.name.clone(), vec![]))
            .collect()
    };
    for (i, part) in sim.parts.iter().enumerate() {
        let mat = tex.part_material[i];
        let group = if opts.split_parts { i } else { mat };
        for geom in part.meshes.iter().filter(|g| !g.faces.is_empty()) {
            groups[group].1.push(
                buffer
                    .primitive(geom, mat, skin.as_ref())
                    .with_context(|| part_name(part))?,
            );
        }
    }
    let mut meshes = Vec::new();
    for (name, primitives) in groups.into_iter().filter(|(_, p)| !p.is_empty()) {
        let mut node = json!({"name":name,"mesh":meshes.len()});
        if opts.skeleton {
            node["skin"] = json!(0);
        }
        roots.push(nodes.len());
        nodes.push(node);
        meshes.push(json!({"name":name,"primitives":primitives}));
    }
    doc["scenes"] = json!([{"nodes":roots}]);
    doc["nodes"] = json!(nodes);
    doc["meshes"] = json!(meshes);
    materials(&mut doc, &mut buffer, &mut files, tex, path, opts.binary)?;
    doc["bufferViews"] = json!(buffer.views);
    doc["accessors"] = json!(buffer.accessors);
    let mut descriptor = json!({"byteLength":buffer.bytes.len()});
    if !opts.binary {
        let name = format!("{}.bin", stem(path)?);
        descriptor["uri"] = json!(uri(&name));
        files
            .stage(&path.with_file_name(name))?
            .write_all(&buffer.bytes)?;
    }
    doc["buffers"] = json!([descriptor]);
    let mut out = BufWriter::new(files.stage(path)?);
    if opts.binary {
        write_glb(&mut out, &doc, buffer.bytes)?;
    } else {
        serde_json::to_writer_pretty(&mut out, &doc)?;
    }
    out.flush()?;
    drop(out);
    files.publish()
}

fn write_glb(out: &mut impl Write, doc: &Value, mut bin: Vec<u8>) -> Result<()> {
    let mut json = serde_json::to_vec(doc)?;
    json.resize(json.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    let length =
        u32::try_from(28u64 + json.len() as u64 + bin.len() as u64).context("GLB exceeds 4 GiB")?;
    out.write_all(b"glTF")?;
    out.write_all(&2u32.to_le_bytes())?;
    out.write_all(&length.to_le_bytes())?;
    for (kind, data) in [(b"JSON", &json), (b"BIN\0", &bin)] {
        out.write_all(&(data.len() as u32).to_le_bytes())?;
        out.write_all(kind)?;
        out.write_all(data)?;
    }
    Ok(())
}
