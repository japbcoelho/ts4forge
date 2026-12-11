mod common;
use anyhow::Result;
use std::{fs, path::PathBuf};
use ts4_export::{GltfOptions, write_gltf};
use ts4_mesh::Rig;
use ts4_types::{Age, Species};

#[test]
fn exports_bundled_human_and_pet_skeletons() -> Result<()> {
    let game = std::env::var_os("TS4_GAME_DIR")
        .map(PathBuf::from)
        .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default();
    if !game.is_dir() {
        return Ok(());
    }
    let (mut sim, tex) = common::quad();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bind.gltf");
    for species in [Species::Human, Species::Cat, Species::Dog] {
        sim.rig = Rig::bundled(species, Age::Adult)?;
        let bones = &sim.rig.bones;
        sim.parts[0].meshes[0].bone_hashes = vec![bones[0].hash, bones[1].hash];
        write_gltf(
            &sim,
            &tex,
            &path,
            &GltfOptions {
                binary: false,
                ..Default::default()
            },
        )?;
        let doc: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(
            doc["skins"][0]["joints"].as_array().unwrap().len(),
            bones.len()
        );
        for (i, bone) in bones.iter().enumerate() {
            assert_eq!(doc["nodes"][i]["name"].as_str(), Some(bone.name.as_str()));
        }
    }
    Ok(())
}
