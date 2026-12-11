use super::*;
use glam::{Vec2, Vec3};
use ts4_types::{Age, Species, fnv::fnv32};

fn words(dst: &mut Vec<u8>, fields: &[u32]) {
    for field in fields {
        dst.extend(field.to_le_bytes());
    }
}

fn numbers(dst: &mut Vec<u8>, fields: &[f32]) {
    for field in fields {
        dst.extend(field.to_le_bytes());
    }
}

fn object(body: Vec<u8>) -> Vec<u8> {
    // Include external and delayed-load keys plus padding before the object.
    let mut out = Vec::new();
    words(&mut out, &[3, 1, 1, 1, 1]);
    out.resize(68, 0xbc);
    words(&mut out, &[80, body.len() as u32]);
    out.resize(80, 0);
    out.extend(body);
    out
}

fn hand_mesh(version: u32, width: usize, material: &[u8], table: bool) -> Vec<u8> {
    let mut out = Vec::new();
    words(&mut out, &[3, 0, 0, 0, 1, 0, 0, 0, 0, 44, 0]);
    out.extend(b"GEOM");
    words(&mut out, &[version, 0, 0, u32::from(!material.is_empty())]);
    if !material.is_empty() {
        words(&mut out, &[material.len() as u32]);
        out.extend(material);
    }
    let float_weights = version == 5;
    let fields = [
        (1, 1, 12),
        (2, 1, 12),
        (3, 1, 8),
        (3, 1, 8),
        (4, 2, 4),
        if float_weights { (5, 1, 16) } else { (5, 2, 4) },
        (6, 1, 12),
        (7, 3, 4),
        (10, 4, 4),
        (71, 2, 3),
        (7, 3, 4),
    ];
    words(&mut out, &[77, 11, 3, fields.len() as u32]);
    for (usage, kind, width) in fields {
        words(&mut out, &[usage, kind]);
        out.push(width);
    }
    for i in 0..3u8 {
        numbers(
            &mut out,
            &[i as f32, 1., 2., 0., 0., 1., 0.25, 0.5, -0.5, 1.],
        );
        out.extend([0, 1, 0, 0]);
        if float_weights {
            numbers(&mut out, &[0.8, 0.2, 0., 0.]);
        } else {
            out.extend([200, 55, 0, 0]);
        }
        numbers(&mut out, &[1., 0., 0.]);
        out.extend([1, 2, 3, 4]);
        words(&mut out, &[100 + u32::from(i)]);
        out.extend([9, i, 8]); // New/uninterpreted stream.
        out.extend([i, 7, 8, 9]); // A second tag channel.
    }
    words(&mut out, &[1]);
    out.push(width as u8);
    words(&mut out, &[3]);
    for i in [2u32, 0, 1] {
        out.extend_from_slice(&i.to_le_bytes()[..width]);
    }
    if version == 5 {
        words(&mut out, &[1]);
    } else {
        words(&mut out, &[1, 2, 2]);
        numbers(&mut out, &[0.2, 0.3, -1., 0.5]);
        if version >= 13 {
            words(&mut out, &[1, 1]);
            out.extend(0x1234u16.to_le_bytes());
        }
        words(&mut out, &[1, 0x1324]);
        for n in [0i16, 2, 1] {
            out.extend(n.to_le_bytes());
        }
        numbers(
            &mut out,
            &[0.25, 0.5, 0.75, 1., 2., 3., 4., 5., 6., 0., 0., 0., 1.],
        );
        if version >= 14 {
            words(&mut out, &[0xf001_2345]);
        } else {
            out.push(0xab);
        }
    }
    words(&mut out, &[2, 0x111, 0x222]);
    if version >= 15 {
        words(&mut out, &[1, 0x1234, 0, 0, 3, 1]);
    }
    let keys = out.len();
    if table {
        words(
            &mut out,
            &[2, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88],
        );
    }
    let end = out.len();
    out[40..44].copy_from_slice(&((end - 44) as u32).to_le_bytes());
    out[52..56].copy_from_slice(&((keys - 56) as u32).to_le_bytes());
    out[56..60].copy_from_slice(&((end - keys) as u32).to_le_bytes());
    out
}

#[test]
fn hand_built_geom_versions_and_face_widths() {
    for version in [5, 12, 13, 14, 15, 16] {
        for width in [1, 2, 4] {
            let raw = hand_mesh(version, width, &[], version != 5);
            let g = Geom::parse(&raw).unwrap();
            let v = &g.vertices[2];
            assert_eq!(v.position, Vec3::new(2., 1., 2.));
            assert_eq!(v.normal, Vec3::Z);
            assert_eq!(v.uv, [Vec2::new(0.25, 0.5), Vec2::new(-0.5, 1.)]);
            assert_eq!(v.tangent, Some(Vec3::X));
            assert_eq!(v.color, Some([1, 2, 3, 4]));
            assert_eq!(v.id, Some(102));
            assert_eq!(
                v.bone_weights[0],
                if version == 5 { 0.8 } else { 200. / 255. }
            );
            assert_eq!(g.faces, [[2, 0, 1]]);
            assert_eq!(g.bone_hashes, [0x111, 0x222]);
            if version == 5 {
                assert_eq!(g.skin_controller_index, 1);
            } else {
                assert_eq!(g.uv_stitches[0].coords.len(), 2);
                assert_eq!(g.slot_rays[0].vertex_indices, [0, 2, 1]);
                assert_eq!(
                    g.slot_rays[0].pivot_bone,
                    if version >= 14 { 0xf001_2345 } else { 0xab }
                );
                assert_eq!(g.tgi_list[1], ResourceKey::new(0x55, 0x66, 0x88_0000_0077));
            }
            assert_eq!(g.seam_stitches.len(), usize::from(version >= 13));
            assert_eq!(g.geometry_states.len(), usize::from(version >= 15));
            assert_eq!(g.write().unwrap(), raw);
        }
    }
}

#[test]
fn minimal_geom_and_invalid_record_bounds() {
    let mut raw = Vec::new();
    words(&mut raw, &[3, 0, 0, 0, 1, 0, 0, 0, 0, 44, 61]);
    raw.extend(b"GEOM");
    words(&mut raw, &[12, 45, 4, 0, 0, 0, 0, 0, 1]);
    raw.push(2);
    words(&mut raw, &[0, 0, 0, 0, 0]);
    let g = Geom::parse(&raw).unwrap();
    assert!(g.vertices.is_empty() && g.faces.is_empty());
    assert_eq!(g.write().unwrap(), raw);
    assert!(Geom::parse(&raw[..45]).is_err());
    let mut bad = raw.clone();
    bad[44] = 0;
    assert!(Geom::parse(&bad).is_err());
    bad = raw.clone();
    bad[48] = 7;
    assert!(Geom::parse(&bad).is_err());
    bad = raw.clone();
    bad[72..76].fill(255);
    assert!(Geom::parse(&bad).is_err());
    bad = raw;
    bad[84] = 3;
    assert!(Geom::parse(&bad).is_err());
}

#[test]
fn material_offsets_raw_words_and_texture_rebinding() {
    let mut chunk = b"MTNF".to_vec();
    words(
        &mut chunk,
        &[
            0,
            28,
            3,
            10,
            1,
            2,
            84,
            11,
            2,
            1,
            64,
            12,
            0x10004,
            4,
            68,
            0x8100_0001,
            1,
            0,
            0,
            0,
            0.5f32.to_bits(),
            (-2.0f32).to_bits(),
        ],
    );
    let raw = hand_mesh(15, 2, &chunk, true);
    let mut g = Geom::parse(&raw).unwrap();
    assert_eq!(g.param_texture(12), Some(g.tgi_list[1]));
    assert_eq!(g.shader_params[0].floats, [0.5, -2.]);
    assert_eq!(g.write().unwrap(), raw);
    g.shader_params[2].texture = Some(g.tgi_list[0]);
    g.shader_params[0].floats[1] = 1.5;
    let out = g.write().unwrap();
    assert!(out.windows(4).any(|b| b == 0x8100_0001u32.to_le_bytes()));
    assert_eq!(Geom::parse(&out).unwrap(), g);
    chunk[28..32].fill(255);
    assert!(Geom::parse(&hand_mesh(15, 2, &chunk, true)).is_err());
}

#[test]
fn authored_mesh_and_edited_weights_round_trip() {
    let key = ResourceKey::new(42, 9, 33);
    let mut g = Geom {
        version: 15,
        shader: 7,
        shader_params: vec![ShaderParam {
            hash: 8,
            kind: 4,
            floats: vec![],
            texture: Some(key),
        }],
        tgi_list: vec![key],
        vertices: vec![Vertex {
            bone_weights: [0.111, 0.889, 0., 0.],
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(Geom::parse(&g.write().unwrap()).unwrap(), g);
    g = Geom::parse(&hand_mesh(14, 2, &[], true)).unwrap();
    g.vertices[0].bone_weights = [0.12345, 0.87655, 0., 0.];
    g.vertices.iter_mut().for_each(|v| v.uv.push(Vec2::ONE));
    assert_eq!(Geom::parse(&g.write().unwrap()).unwrap(), g);
}

#[test]
fn bond_adjustment_components_and_region_itg_order() {
    let mut b = Vec::new();
    words(&mut b, &[1, 1, 0xf47b]);
    numbers(&mut b, &[1., 2., 3., 4., 5., 6., 7., 8., 9., 10.]);
    let adj = Bond::parse(&object(b)).unwrap().adjustments.remove(0);
    assert_eq!(adj.bone_hash, 0xf47b);
    assert_eq!(adj.offset, Vec3::new(1., 2., 3.));
    assert_eq!(adj.scale, Vec3::new(4., 5., 6.));
    assert_eq!(adj.rotation.to_array(), [7., 8., 9., 10.]);
    let mut r = Vec::new();
    words(&mut r, &[1, 2, 4, 0.5f32.to_bits()]);
    r.push(0);
    words(&mut r, &[0, 6, 0.75f32.to_bits()]);
    r.push(1);
    words(&mut r, &[1, 0x1111, 0x2222, 0x3333, 0x4444]);
    let region = RegionMap::parse(&object(r)).unwrap();
    assert_eq!(
        region.entries,
        [
            (4, 0.5, false, vec![]),
            (
                6,
                0.75,
                true,
                vec![ResourceKey::new(0x3333, 0x4444, 0x2222_0000_1111)]
            )
        ]
    );
    let mut bad = object(vec![0; 8]);
    bad[68..72].fill(255);
    assert!(Bond::parse(&bad).is_err());
    assert!(RegionMap::parse(&bad).is_err());
}

#[test]
fn bgeo_signed_offsets_sparse_vertices_and_empty_lods() {
    let mut b = b"BGEO".to_vec();
    words(&mut b, &[0x600, 3, 5, 5, 100, 3, 3, 400, 0, 0, 500, 2, 2]);
    for word in [3i16, 9, 0, -6, 5] {
        b.extend(word.to_le_bytes());
    }
    for n in [8000i16, -8000, 4000, -4000, 2000] {
        for c in [n, 0, 0] {
            b.extend(((c as u16) ^ 0x8000).to_le_bytes());
        }
    }
    let g = Bgeo::parse(&object(b.clone())).unwrap();
    assert_eq!(g.lods.len(), 3);
    assert_eq!(
        g.lods[0].deltas,
        [(100, Vec3::X, -Vec3::X), (101, Vec3::X * 0.5, Vec3::ZERO)]
    );
    assert!(g.lods[1].deltas.is_empty());
    assert_eq!(
        g.lods[2].deltas,
        [
            (500, Vec3::ZERO, -Vec3::X * 0.5),
            (501, Vec3::X * 0.25, Vec3::ZERO)
        ]
    );
    let mut bad = b.clone();
    bad[4] = 1;
    assert!(Bgeo::parse(&object(bad)).is_err());
    let mut bad = b.clone();
    bad[12] = 6;
    assert!(Bgeo::parse(&object(bad)).is_err());
    b[56..58].copy_from_slice(&(-3i16).to_le_bytes());
    assert!(Bgeo::parse(&object(b)).is_err());
}

fn rig_bytes(parents: [i32; 2]) -> Vec<u8> {
    let mut b = Vec::new();
    words(&mut b, &[3, 1, 2]);
    for (parent, name, pos) in [(parents[0], "é🐈", Vec3::X), (parents[1], "root", Vec3::Y)] {
        numbers(&mut b, &pos.to_array());
        numbers(&mut b, &[0., 0., 0., 0., 1., 1., 1.]);
        words(&mut b, &[name.encode_utf16().count() as u32]);
        b.extend(name.as_bytes());
        words(&mut b, &[0, parent as u32, fnv32(name), 0]);
    }
    words(&mut b, &[1, 2, 0, 1, u32::MAX, 0, 1]);
    b
}

#[test]
fn rig_forward_parent_unicode_and_bad_hierarchy() {
    let r = Rig::parse(&rig_bytes([1, -1])).unwrap();
    assert_eq!(r.bones[0].name, "é🐈");
    assert_eq!(
        r.world_matrices()[0].transform_point3(Vec3::ZERO),
        Vec3::X + Vec3::Y
    );
    assert!(Rig::parse(&rig_bytes([1, 0])).is_err());
    assert!(Rig::parse(&rig_bytes([4, -1])).is_err());
    let mut bad = rig_bytes([1, -1]);
    bad.pop();
    assert!(Rig::parse(&bad).is_err());
}

#[test]
fn bundled_rigs_and_adult_bind_height() {
    use Age::*;
    use Species::*;
    for (species, age) in [
        (Human, Toddler),
        (Human, Child),
        (Human, Teen),
        (Cat, Child),
        (Cat, Adult),
        (Dog, Child),
        (Dog, Adult),
        (Dog, Elder),
        (LittleDog, Adult),
        (Fox, Adult),
        (Horse, Child),
        (Horse, Adult),
    ] {
        assert!(Rig::bundled(species, age).unwrap().bones.len() > 100);
    }
    assert!(Rig::bundled(Human, Baby).is_err());
    assert!(Rig::bundled(Fox, Child).is_err());
    let rig = Rig::bundled(Human, Adult).unwrap();
    assert_eq!(rig.bones.len(), 165);
    for name in ["b__ROOT__", "b__Pelvis__", "b__Head__"] {
        assert_eq!(rig.bones[rig.bone_by_hash(fnv32(name)).unwrap()].name, name);
    }
    assert!(rig.bone_by_hash(0).is_none());
    let head = rig.bone_by_hash(fnv32("b__Head__")).unwrap();
    let y = rig.world_matrices()[head].transform_point3(Vec3::ZERO).y;
    assert!(
        (1.5..1.9).contains(&y) && (y - 1.67405).abs() < 1e-4,
        "head height {y}"
    );
}

#[test]
fn vertex_pack_normalization_and_writeback() {
    let v = Vertex {
        position: Vec3::X,
        normal: Vec3::Y,
        uv: vec![Vec2::X, Vec2::Y, Vec2::ONE],
        bone_weights: [1., 3., 0., 0.],
        bone_indices: [7, 2, 0, 0],
        id: Some(20),
        ..Default::default()
    };
    let mut g = Geom {
        vertices: vec![v.clone(), Vertex::default()],
        ..Default::default()
    };
    let mut gpu = g.to_gpu_vertices();
    assert_eq!(std::mem::size_of::<GpuVertex>(), 80);
    assert_eq!(gpu[0].position, [1., 0., 0., 1.]);
    assert_eq!(gpu[0].normal, [0., 1., 0., 0.]);
    assert_eq!(gpu[0].uv, [1., 0., 0., 1.]);
    assert_eq!(gpu[0].bone_weights, [0.25, 0.75, 0., 0.]);
    assert_eq!(gpu[0].bone_indices, [7, 2, 0, 0]);
    assert_eq!(gpu[1].bone_weights, [1., 0., 0., 0.]);
    gpu[0].position = [4., 5., 6., 100.];
    gpu[0].normal = [0., 0., 1., 10.];
    gpu[0].uv = [10.; 4];
    g.apply_gpu_vertices(&gpu);
    assert_eq!(
        g.vertices[0],
        Vertex {
            position: Vec3::new(4., 5., 6.),
            normal: Vec3::Z,
            ..v
        }
    );
}

#[test]
fn merge_remaps_bones_faces_stitches_slots_and_states() {
    let a = Geom::parse(&hand_mesh(15, 2, &[], true)).unwrap();
    let mut b = a.clone();
    b.bone_hashes = vec![0x222, 0x333];
    b.slot_rays[0].vertex_indices[0] = -1;
    let result = merge(&[a, b]);
    assert_eq!(result.bone_hashes, [0x111, 0x222, 0x333]);
    assert_eq!(result.vertices[3].bone_indices, [1, 2, 1, 1]);
    assert_eq!(result.faces, [[2, 0, 1], [5, 3, 4]]);
    assert_eq!(result.seam_stitches[1].index, 4);
    assert_eq!(result.uv_stitches[1].index, 5);
    assert_eq!(result.slot_rays[1].vertex_indices, [-1, 5, 4]);
    assert_eq!(result.geometry_states[1].start_index, 3);
    assert_eq!(result.geometry_states[1].min_vertex_index, 3);
    assert_eq!(Geom::parse(&result.write().unwrap()).unwrap(), result);
}

#[test]
fn merge_wide_palette_survives_gpu_packing() {
    let first = Geom {
        bone_hashes: (0..256).collect(),
        ..Default::default()
    };
    let next = Geom {
        bone_hashes: vec![1000],
        vertices: vec![Vertex {
            bone_weights: [1., 0., 0., 0.],
            ..Default::default()
        }],
        ..Default::default()
    };
    let g = merge(&[first, next]);
    assert_eq!(g.joint_indices(0)[0], 256);
    assert_eq!(g.to_gpu_vertices()[0].bone_indices[0], 256);
}
