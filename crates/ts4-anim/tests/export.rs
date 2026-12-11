use anyhow::Result;
use glam::{Quat, Vec3};
use serde_json::{Value, json};
use ts4_anim::{
    AnimSampler, AnimationWriter, CLIP_TYPE, Clip, ClipInfo, SampledClip, Track, append_to_glb,
    write_animation_glb,
};
use ts4_mesh::{Bone, Rig};
use ts4_types::{ResourceKey, Species, fnv::fnv32};

fn rig() -> Rig {
    let bone = |name: &str, parent| Bone {
        name: name.into(),
        hash: fnv32(name),
        parent,
        position: Vec3::new(0., 1., 0.),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    Rig {
        bones: vec![bone("root", None), bone("jaw", Some(0))],
    }
}
#[test]
fn rtx_batch_matches_cpu_oracle() -> Result<()> {
    let gpu = ts4_gpu::Gpu::new()?;
    let sampler = AnimSampler::new(&gpu)?;
    let mut rig = rig();
    rig.bones[0].name = "b__ROOT__".into();
    rig.bones[0].hash = fnv32("b__ROOT__");
    let a = [0., 0., 0., 1.];
    let b = [0., 0., -0.6, -0.8];
    let clip = Clip {
        info: ClipInfo {
            key: ResourceKey::new(CLIP_TYPE, 0, 1),
            name: "jaw".into(),
            prefix: "a".into(),
            species: Species::Human,
            ages: vec![],
            frame_count: 3,
            fps: 2.,
            duration: 1.,
            facial: true,
            source: "base".into(),
        },
        tracks: vec![
            Track {
                bone_hash: rig.bones[1].hash,
                translations: vec![(0., [1., 2., 3.]), (0.5, [3., 4., 5.]), (1., [3., 2., 1.])],
                rotations: vec![(0., a), (1., b)],
                scales: vec![],
            },
            Track {
                bone_hash: 0x2af0_a8ae,
                translations: vec![(0., [0., 0., 0.]), (1., [0., 0., 1.])],
                ..Default::default()
            },
            Track {
                bone_hash: 0,
                translations: vec![(0., [9.; 3])],
                ..Default::default()
            },
        ],
    };
    let sample = sampler.sample(&[clip.clone(), clip], &rig, 100.)?;
    assert_eq!(sample.len(), 2);
    for c in sample {
        assert_eq!(c.channels.len(), 2);
        assert_eq!(c.channels[0].0, 0);
        assert!((c.channels[0].1[25][2] - 0.25).abs() < 1e-4);
        let (joint, tr, rot, scale) = &c.channels[1];
        assert_eq!(*joint, 1);
        assert_eq!(c.frame_count, 101);
        for frame in 0..101 {
            let t = frame as f32 / 100.;
            let pos = if t <= 0.5 {
                Vec3::new(1., 2., 3.) + Vec3::splat(4. * t)
            } else {
                Vec3::new(3., 4., 5.) + Vec3::new(0., -4., -8.) * (t - 0.5)
            };
            assert!((Vec3::from_array(tr[frame]) - pos).length() < 1e-4);
            let angle = 0.8_f32.acos() * t;
            let q = [0., 0., angle.sin(), angle.cos()];
            for j in 0..4 {
                assert!((rot[frame][j] - q[j]).abs() < 1e-4);
            }
            assert_eq!(scale[frame], [1.; 3]);
        }
    }
    Ok(())
}
fn sampled() -> SampledClip {
    SampledClip {
        name: "walk".into(),
        fps: 2.,
        frame_count: 3,
        channels: vec![(
            1,
            vec![[0.; 3], [1.; 3], [2.; 3]],
            vec![[0., 0., 0., 1.]; 3],
            vec![[1.; 3]; 3],
        )],
    }
}
fn word(b: &[u8], p: usize) -> usize {
    u32::from_le_bytes(b[p..p + 4].try_into().unwrap()) as usize
}
fn chunks(b: &[u8]) -> (Value, &[u8]) {
    assert_eq!(&b[..4], b"glTF");
    assert_eq!(word(b, 4), 2);
    assert_eq!(word(b, 8), b.len());
    let json_size = word(b, 12);
    assert_eq!(json_size % 4, 0);
    assert_eq!(&b[16..20], b"JSON");
    let end = 20 + json_size;
    let doc = serde_json::from_slice(&b[20..end]).unwrap();
    assert_eq!(word(b, end), b.len() - end - 8);
    assert_eq!(&b[end + 4..end + 8], b"BIN\0");
    (doc, &b[end + 8..])
}
#[test]
fn append_preserves_mesh_and_resolves_named_joints() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("named.glb");
    let doc = json!({"asset":{"version":"2.0"},"nodes":[{"name":"mesh"},{"name":"jaw"},{"name":"root"}],
        "skins":[{"joints":[1,2]}],"buffers":[{"byteLength":4}],"bufferViews":[{"buffer":0,"byteLength":4}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"SCALAR"}]});
    let mut json = serde_json::to_vec(&doc)?;
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut original = b"glTF".to_vec();
    for n in [2, (32 + json.len()) as u32, json.len() as u32, 0x4e4f534a] {
        original.extend(n.to_le_bytes());
    }
    original.extend(json);
    original.extend(4u32.to_le_bytes());
    original.extend(b"BIN\0");
    original.extend([1, 2, 3, 4]);
    std::fs::write(&path, &original)?;
    let mut writer = AnimationWriter::append_with_rig(&path, &rig())?;
    writer.push(&sampled())?;
    writer.finish()?;
    let bytes = std::fs::read(&path)?;
    let (doc, bin) = chunks(&bytes);
    assert_eq!(&bin[..4], [1, 2, 3, 4]);
    assert_eq!(doc["buffers"][0]["byteLength"], bin.len());
    let a = &doc["animations"][0];
    assert_eq!(a["name"], "walk");
    for ch in a["channels"].as_array().unwrap() {
        assert_eq!(ch["target"]["node"], 1);
        let sampler = &a["samplers"][ch["sampler"].as_u64().unwrap() as usize];
        let acc = |k: &str| &doc["accessors"][sampler[k].as_u64().unwrap() as usize];
        assert_eq!(acc("input")["count"], acc("output")["count"]);
        assert_eq!(acc("input")["min"], json!([0.]));
        assert_eq!(acc("input")["max"], json!([1.]));
        if ch["target"]["path"] == "translation" {
            assert_eq!(acc("output")["count"], 3);
        } else {
            assert_eq!(acc("output")["count"], 2);
        }
    }
    for view in doc["bufferViews"].as_array().unwrap() {
        let pos = view["byteOffset"].as_u64().unwrap_or(0) as usize;
        assert_eq!(pos % 4, 0);
        assert!(pos + view["byteLength"].as_u64().unwrap() as usize <= bin.len());
    }
    let mut bad = sampled();
    bad.channels[0].0 = 99;
    assert!(append_to_glb(&path, &[bad]).is_err());
    assert_eq!(std::fs::read(&path)?, bytes);
    Ok(())
}
#[test]
fn standalone_armature_and_repeated_append() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("rig.glb");
    write_animation_glb(&path, &rig(), &[sampled()])?;
    let mut second = sampled();
    second.name = "run".into();
    append_to_glb(&path, &[second])?;
    let data = std::fs::read(path)?;
    let (doc, _) = chunks(&data);
    assert_eq!(doc["scenes"][0]["nodes"], json!([0]));
    assert_eq!(doc["nodes"][0]["children"], json!([1]));
    assert_eq!(doc["skins"][0]["joints"], json!([0, 1]));
    assert_eq!(doc["animations"][1]["name"], "run");
    assert_eq!(doc["animations"][0]["name"], "walk");
    Ok(())
}
