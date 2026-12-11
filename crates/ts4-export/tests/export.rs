mod common;

use anyhow::Result;
use glam::Vec3;
use serde_json::{Value, json};
use std::fs;
use ts4_export::{GltfOptions, Previewer, View, write_gltf, write_obj};

fn word(bytes: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}

fn number(v: &Value) -> usize {
    v.as_u64().unwrap() as usize
}

fn view<'a>(doc: &Value, bin: &'a [u8], index: usize) -> &'a [u8] {
    let view = &doc["bufferViews"][index];
    assert_eq!(view["buffer"], 0);
    let start = number(&view["byteOffset"]);
    assert_eq!(start % 4, 0);
    &bin[start..start + number(&view["byteLength"])]
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

#[test]
fn glb_chunks_skin_geometry_and_pngs() -> Result<()> {
    let (sim, tex) = common::quad();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("model.glb");
    assert_eq!(
        write_gltf(&sim, &tex, &path, &GltfOptions::default())?,
        vec![path.clone()]
    );
    let bytes = fs::read(path)?;
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(word(&bytes, 4), 2);
    assert_eq!(word(&bytes, 8), bytes.len());
    let json_len = word(&bytes, 12);
    assert_eq!(json_len % 4, 0);
    assert_eq!(&bytes[16..20], b"JSON");
    let end = 20 + json_len;
    let doc: Value = serde_json::from_slice(&bytes[20..end])?;
    let bin = &bytes[end + 8..];
    assert_eq!(&bytes[end + 4..end + 8], b"BIN\0");
    assert_eq!(word(&bytes, end), bin.len());
    assert_eq!(bin.len() % 4, 0);
    let logical = number(&doc["buffers"][0]["byteLength"]);
    assert_eq!(bin.len(), logical.next_multiple_of(4));
    assert!(bin[logical..].iter().all(|&b| b == 0));
    let bin = &bin[..logical];
    for accessor in doc["accessors"].as_array().unwrap() {
        let size = match number(&accessor["componentType"]) {
            5123 => 2,
            5125 | 5126 => 4,
            n => panic!("component {n}"),
        };
        let dim = match accessor["type"].as_str().unwrap() {
            "MAT4" => 16,
            "VEC4" => 4,
            "VEC3" => 3,
            "VEC2" => 2,
            "SCALAR" => 1,
            t => panic!("{t}"),
        };
        assert_eq!(
            view(&doc, bin, number(&accessor["bufferView"])).len(),
            number(&accessor["count"]) * dim * size
        );
    }
    let get = |id: &Value| {
        view(
            &doc,
            bin,
            number(&doc["accessors"][number(id)]["bufferView"]),
        )
    };
    let skin = &doc["skins"][0];
    assert_eq!(skin["joints"], json!([0, 1]));
    assert_eq!(doc["nodes"][0]["children"], json!([1]));
    assert_eq!(doc["nodes"][1]["name"], "b__Head__");
    assert_eq!(doc["nodes"][2]["skin"], 0);
    assert_eq!(doc["nodes"][2]["mesh"], 0);
    assert_eq!(doc["scenes"][0]["nodes"], json!([0, 2]));
    let inverse = &skin["inverseBindMatrices"];
    assert_eq!(doc["accessors"][number(inverse)]["count"], 2);
    let matrices = floats(get(inverse));
    assert_eq!(&matrices[12..16], &[-1.0, 0.0, 0.0, 1.0]);
    assert_eq!(&matrices[28..32], &[-1.0, -1.0, 0.0, 1.0]);
    let mesh = &doc["meshes"][0];
    assert_eq!(mesh["name"], "Hair_Quad");
    let primitive = &mesh["primitives"][0];
    let attrs = &primitive["attributes"];
    let position = &doc["accessors"][number(&attrs["POSITION"])];
    assert_eq!(position["min"], json!([-1.0, -1.0, 0.0]));
    assert_eq!(position["max"], json!([1.0, 1.0, 0.0]));
    for id in attrs.as_object().unwrap().values() {
        let accessor = &doc["accessors"][number(id)];
        assert_eq!(accessor["count"], 4);
        assert_eq!(
            doc["bufferViews"][number(&accessor["bufferView"])]["target"],
            34962
        );
    }
    let index = &doc["accessors"][number(&primitive["indices"])];
    assert_eq!(
        doc["bufferViews"][number(&index["bufferView"])]["target"],
        34963
    );
    assert_eq!(index["componentType"], 5125);
    let indices: Vec<_> = get(&primitive["indices"])
        .chunks_exact(4)
        .map(|c| word(c, 0))
        .collect();
    assert_eq!(indices, [0, 1, 2, 0, 2, 3]);
    assert_eq!(&floats(get(&attrs["TEXCOORD_0"]))[..2], &[0.0, 1.0]);
    assert_eq!(&floats(get(&attrs["TEXCOORD_1"]))[..2], &[0.25, 0.75]);
    assert_eq!(&get(&attrs["JOINTS_0"])[..8], &[1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        &floats(get(&attrs["WEIGHTS_0"]))[..4],
        &[0.75, 0.25, 0.0, 0.0]
    );
    assert_eq!(doc["images"].as_array().unwrap().len(), 3);
    for (i, image) in doc["images"].as_array().unwrap().iter().enumerate() {
        assert_eq!(doc["textures"][i]["source"], json!(i));
        assert_eq!(image["mimeType"], "image/png");
        let data = view(&doc, bin, number(&image["bufferView"]));
        assert_eq!(ts4_image::decode(data)?.width, 2);
    }
    let mat = &doc["materials"][0];
    assert_eq!(mat["pbrMetallicRoughness"]["baseColorTexture"]["index"], 0);
    assert_eq!(mat["normalTexture"]["index"], 1);
    assert_eq!(
        mat["extensions"]["KHR_materials_specular"]["specularTexture"]["index"],
        2
    );
    assert_eq!(mat["alphaMode"], "MASK");
    assert_eq!(mat["alphaCutoff"], 0.5);
    Ok(())
}

#[test]
fn external_gltf_groups_shared_material_and_escapes_uris() -> Result<()> {
    let (mut sim, mut tex) = common::quad();
    sim.parts.push(sim.parts[0].clone());
    tex.part_material.push(0);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test #1.gltf");
    let options = GltfOptions {
        binary: false,
        skeleton: false,
        split_parts: false,
    };
    let files = write_gltf(&sim, &tex, &path, &options)?;
    assert_eq!(files.len(), 5);
    assert!(files.iter().all(|p| p.is_file()));
    let doc: Value = serde_json::from_slice(&fs::read(path)?)?;
    assert_eq!(doc["meshes"].as_array().unwrap().len(), 1);
    assert_eq!(doc["meshes"][0]["primitives"].as_array().unwrap().len(), 2);
    assert!(doc.get("skins").is_none());
    assert!(
        doc["meshes"][0]["primitives"][0]["attributes"]
            .get("JOINTS_0")
            .is_none()
    );
    assert_eq!(doc["buffers"][0]["uri"], "test%20%231.bin");
    assert_eq!(
        fs::metadata(dir.path().join("test #1.bin"))?.len(),
        doc["buffers"][0]["byteLength"].as_u64().unwrap()
    );
    assert_eq!(doc["images"][0]["uri"], "test%20%231_diffuse.png");
    assert_eq!(
        ts4_image::read_png(&dir.path().join("test #1_diffuse.png"))?,
        tex.materials[0].diffuse
    );
    Ok(())
}

#[test]
fn obj_groups_indices_uvs_and_material_maps() -> Result<()> {
    let (mut sim, mut tex) = common::quad();
    let mut other = sim.parts[0].clone();
    other.casp_name = "Second".into();
    sim.parts.push(other);
    tex.materials.push(tex.materials[0].clone());
    tex.part_material.push(1);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Ada.obj");
    let files = write_obj(&sim, &tex, &path)?;
    assert_eq!(files[0], path);
    assert_eq!(files.len(), 8);
    let text = fs::read_to_string(path)?;
    assert_eq!(text.lines().filter(|l| l.starts_with("v ")).count(), 8);
    assert_eq!(text.lines().find(|l| l.starts_with("vt ")), Some("vt 0 0"));
    assert!(text.contains("g Hair_Quad\nusemtl mat0\nf 1/1/1 2/2/2 3/3/3"));
    assert!(text.contains("g Hair_Second\nusemtl mat1\nf 5/5/5 6/6/6 7/7/7\nf 5/5/5 7/7/7 8/8/8"));
    let lib = fs::read_to_string(dir.path().join("Ada.mtl"))?;
    for base in ["Ada", "Ada_mat1"] {
        for (cmd, map) in [
            ("map_Kd", "diffuse"),
            ("map_bump", "normalmap"),
            ("map_Ks", "specular"),
        ] {
            let name = format!("{base}_{map}.png");
            assert!(lib.lines().any(|line| line == format!("{cmd} {name}")));
            assert!(dir.path().join(name).is_file());
        }
    }
    Ok(())
}

#[test]
fn invalid_face_and_cyclic_rig_leave_existing_model_intact() -> Result<()> {
    let (mut sim, tex) = common::quad();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("keep.glb");
    fs::write(&path, b"existing")?;
    sim.rig.bones[0].parent = Some(1);
    assert!(write_gltf(&sim, &tex, &path, &GltfOptions::default()).is_err());
    sim.parts[0].meshes[0].faces[0][0] = 40;
    assert!(write_obj(&sim, &tex, &path).is_err());
    assert_eq!(fs::read(path)?, b"existing");
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn preview_quad_matches_light_depth_and_alpha() -> Result<()> {
    let (mut sim, mut tex) = common::quad();
    let preview = Previewer::new(&ts4_gpu::Gpu::new()?)?;
    let light = Vec3::new(-0.35, 0.55, 1.0).normalize();
    let expected = |rgba: [u8; 4], normal: Vec3| {
        let factor = 0.4 + 0.6 * light.dot(normal).max(0.0);
        [0, 1, 2].map(|c| (f32::from(rgba[c]) * factor).round() as u8)
    };
    let near = [180, 78, 12, 255];
    let far = tex.materials[0].diffuse.pixel(0, 0);
    let mut front = sim.parts[0].clone();
    for v in &mut front.meshes[0].vertices {
        v.position.z += 0.2;
        v.normal = light;
    }
    sim.parts.insert(0, front);
    tex.part_material.insert(0, 1);
    tex.materials.push(tex.materials[0].clone());
    tex.materials[1].diffuse = ts4_image::Rgba8Image::new(2, 2, near);
    // Non-aligned readback width also exercises the resolve and row padding.
    for (alpha, want) in [(255, expected(near, light)), (0, expected(far, Vec3::Z))] {
        for p in tex.materials[1].diffuse.data.chunks_exact_mut(4) {
            p[3] = alpha;
        }
        let img = preview.render(&sim, &tex, View::Front, 67, 65)?;
        let actual = img.pixel(33, 32);
        for c in 0..3 {
            assert!(
                actual[c].abs_diff(want[c]) <= 1,
                "actual {actual:?} expected {want:?}"
            );
        }
        assert_eq!(actual[3], 255);
        let bg = img.pixel(0, 0);
        assert!(bg[0].abs_diff(77) <= 1 && bg[0] == bg[1] && bg[1] == bg[2]);
    }
    Ok(())
}

#[test]
fn forest_root_and_incomplete_joint_palettes() -> Result<()> {
    let (mut sim, tex) = common::quad();
    sim.rig.bones[1].parent = None;
    let geom = &mut sim.parts[0].meshes[0];
    geom.bone_hashes = vec![20, 20, 9999];
    geom.vertices[0].bone_indices = [0, 1, 2, 255];
    geom.vertices[0].bone_weights = [1.0, 2.0, 1.0, 0.0];
    geom.vertices[1].bone_weights = [0.0; 4];
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("forest.gltf");
    write_gltf(
        &sim,
        &tex,
        &path,
        &GltfOptions {
            binary: false,
            ..Default::default()
        },
    )?;
    let doc: Value = serde_json::from_slice(&fs::read(path)?)?;
    let bin = fs::read(dir.path().join("forest.bin"))?;
    assert_eq!(doc["nodes"][2]["children"], json!([0, 1]));
    assert_eq!(doc["skins"][0]["skeleton"], 2);
    assert_eq!(doc["skins"][0]["joints"], json!([0, 1]));
    let attrs = &doc["meshes"][0]["primitives"][0]["attributes"];
    let data = |key: &str| {
        view(
            &doc,
            &bin,
            number(&doc["accessors"][number(&attrs[key])]["bufferView"]),
        )
    };
    assert_eq!(
        &data("JOINTS_0")[..16],
        &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(
        &floats(data("WEIGHTS_0"))[..8],
        &[0.75, 0.25, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]
    );
    Ok(())
}
