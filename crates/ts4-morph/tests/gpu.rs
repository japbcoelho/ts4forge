//! The CPU expectations in these tests do not call the production morph code.
use anyhow::Result;
use glam::{Quat, Vec2, Vec3};
use std::sync::OnceLock;
use ts4_mesh::{Bgeo, BgeoLod, Bond, Bone, BoneAdjust, Geom, Rig, UvStitch, Vertex};
use ts4_morph::{Morph, MorphEngine, MorphMap, ShapeOrNormals};

fn engine() -> &'static MorphEngine {
    static ENGINE: OnceLock<MorphEngine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let gpu = ts4_gpu::Gpu::new().expect("NVIDIA Vulkan device for the morph tests");
        MorphEngine::new(&gpu).unwrap()
    })
}

fn near(actual: Vec3, expected: Vec3) {
    assert!(
        (actual - expected).abs().max_element() <= 1e-5,
        "actual {actual:?}, expected {expected:?}"
    );
}

fn mesh(vertices: Vec<Vertex>) -> Geom {
    Geom {
        vertices,
        ..Default::default()
    }
}

fn map(kind: ShapeOrNormals) -> MorphMap {
    let (w, h) = if kind == ShapeOrNormals::Shape {
        (2, 3)
    } else {
        (3, 2)
    };
    MorphMap {
        map_width: 8,
        map_height: 8,
        min_col: 2,
        max_col: 2 + w - 1,
        min_row: 1,
        max_row: 1 + h - 1,
        kind,
        skin: (0..w * h).map(|i| [i as f32 + 0.1, 0.3, 0.2]).collect(),
        robe: (0..w * h).map(|i| [0.2, i as f32 + 0.1, 0.4]).collect(),
        robe_rows: vec![true; h as usize],
    }
}

fn expected_delta(map: &MorphMap, x: usize, y: usize, blend: u8, mirror: f32) -> Vec3 {
    let idx = y * (map.max_col - map.min_col + 1) as usize + x;
    let robe = blend as f32 / 63.;
    let s = Vec3::from_array(map.skin[idx]);
    let r = Vec3::from_array(map.robe[idx]);
    (s * (1. - robe) + r * robe) * Vec3::new(mirror, 1., 1.)
}

#[test]
fn dmap_matches_nearest_sampling_tags_and_reference_side() -> Result<()> {
    let shape = map(ShapeOrNormals::Shape);
    let normal = map(ShapeOrNormals::Normals);
    let base = Vertex {
        position: Vec3::new(-0.1, 0.4, 0.2),
        normal: Vec3::Y,
        color: Some([31, 32, 0, 0]),
        uv: vec![Vec2::ZERO, Vec2::ZERO],
        id: Some(7),
        ..Default::default()
    };
    let mut right = base.clone();
    right.position.x = 1.;
    right.color = Some([63, 200, 0, 0]);
    right.id = None;
    // The oversized Y falls onto crop-relative row 1 in TS4SimRipper.
    right.uv[1] = Vec2::new(3.5 / 8., 1.3);
    let mut no_uv = base.clone();
    no_uv.uv.truncate(1);
    no_uv.id = None;
    let mut no_tag = right.clone();
    no_tag.color = None;
    let mut outside = right.clone();
    outside.uv[1].x = 0.;
    let mut zero_weight = right.clone();
    zero_weight.color = Some([63, 0, 0, 255]);
    let mut skin = right.clone();
    skin.uv[1] = Vec2::new(2.25 / 8., 1.25 / 8.);
    skin.color = Some([0, 64, 0, 0]);
    let mut geom = mesh(vec![
        base.clone(),
        right.clone(),
        no_uv,
        no_tag,
        outside,
        zero_weight,
        skin,
    ]);
    let original = geom.clone();
    geom.uv_stitches.push(UvStitch {
        index: 0,
        coords: vec![Vec2::new(-3.5 / 8., 2.5 / 8.), Vec2::ZERO],
    });
    // BGEO crosses the midline before DMAP. The mirror still uses the original side.
    let bgeo = Bgeo {
        lods: vec![BgeoLod {
            deltas: vec![(7, Vec3::X, Vec3::ZERO)],
        }],
    };
    engine().apply(
        &mut geom,
        &[
            Morph::Bgeo {
                bgeo: &bgeo,
                lod: 0,
                weight: 1.,
            },
            Morph::Dmap {
                shape: &shape,
                normals: Some(&normal),
                weight: 0.5,
            },
        ],
    )?;
    for (i, x, y, start, blend, mirror, weight) in [
        (0, 1, 1, base.position + Vec3::X, 31, -1., 0.25),
        (1, 1, 1, right.position, 63, 1., 0.5),
        (6, 0, 0, right.position, 0, 1., 0.5),
    ] {
        near(
            geom.vertices[i].position,
            start - expected_delta(&shape, x, y, blend, mirror) * weight,
        );
        near(
            geom.vertices[i].normal,
            (Vec3::Y - expected_delta(&normal, x, y, blend, mirror) * weight).normalize(),
        );
    }
    for i in 2..6 {
        near(geom.vertices[i].position, original.vertices[i].position);
        near(geom.vertices[i].normal, original.vertices[i].normal);
    }
    Ok(())
}

#[test]
fn bgeo_matches_sparse_ids_and_copied_face_weights() -> Result<()> {
    let bgeo = Bgeo {
        lods: vec![
            BgeoLod::default(),
            BgeoLod {
                deltas: vec![
                    (u32::MAX, Vec3::X, Vec3::Y),
                    (3, Vec3::Y, Vec3::Z),
                    (99, Vec3::Z, Vec3::X),
                ],
            },
        ],
    };
    let v = Vertex {
        position: Vec3::splat(1.),
        normal: Vec3::X,
        color: Some([0, 0, 21, 0]),
        ..Default::default()
    };
    let vertices = [Some(99), None, Some(5), Some(u32::MAX), Some(3), Some(99)]
        .map(|id| Vertex { id, ..v.clone() });
    let mut native = mesh(vertices.to_vec());
    let mut copied = native.clone();
    engine().apply_many_with_copied_face_ids(
        &mut [&mut native, &mut copied],
        &[Morph::Bgeo {
            bgeo: &bgeo,
            lod: 1,
            weight: -0.75,
        }],
        &[false, true],
    )?;
    for (mesh, weight) in [(&native, -0.75), (&copied, -0.25)] {
        for (after, before) in mesh.vertices.iter().zip(&vertices) {
            let delta = bgeo.lods[1]
                .deltas
                .iter()
                .find(|(id, _, _)| Some(*id) == before.id);
            let (p, n) = delta.map_or((Vec3::ZERO, Vec3::ZERO), |(_, p, n)| (*p, *n));
            near(after.position, before.position + weight * p);
            near(after.normal, before.normal + weight * n);
        }
    }
    Ok(())
}

#[test]
fn bond_matches_weighted_skinning_in_each_mesh_palette() -> Result<()> {
    let pivot = Vec3::new(0.25, 0.7, -0.1);
    let root = Bone {
        name: "root".into(),
        hash: 1,
        parent: None,
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let rig = Rig {
        bones: vec![
            root.clone(),
            Bone {
                name: "pivot".into(),
                hash: 2,
                parent: Some(0),
                position: pivot,
                ..root.clone()
            },
            Bone {
                name: "child".into(),
                hash: 3,
                parent: Some(1),
                position: Vec3::Y,
                ..root
            },
        ],
    };
    let q = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let scale = Vec3::new(1., 0.5, 0.);
    let offset = Vec3::new(0.4, 0.1, 0.2);
    let bond = Bond {
        adjustments: vec![BoneAdjust {
            bone_hash: 2,
            offset,
            scale,
            rotation: q,
        }],
    };
    let v = Vertex {
        position: Vec3::new(1., 2., 0.),
        normal: Vec3::new(1., 1., 0.).normalize(),
        bone_indices: [0, 1, 0, 0],
        bone_weights: [0.25, 0.75, 0., 0.],
        ..Default::default()
    };
    let mut a = mesh(vec![v.clone()]);
    a.bone_hashes = vec![1, 3];
    let mut b = mesh(vec![v.clone()]);
    b.bone_hashes = vec![3, 1];
    let mut no_match = mesh(vec![v.clone()]);
    no_match.bone_hashes = vec![0xdeadbeef, 1];
    let weight = 0.65;
    engine().apply_many(
        &mut [&mut a, &mut b, &mut no_match],
        &[Morph::Bond {
            bond: &bond,
            rig: &rig,
            weight,
        }],
    )?;
    let rotation = Quat::from_xyzw(0., 0., q.z * weight, q.w).normalize();
    // Geometry.cs adds scale deltas to the diagonal of the rotation matrix.
    // Here the rotation is in XY, so solve the 2x2 normal transform directly.
    let relative = v.position - pivot;
    let p = pivot + offset * weight + rotation * relative + scale * weight * relative;
    let axis = rotation * Vec3::X;
    let ma = axis.x + scale.x * weight;
    let md = axis.x + scale.y * weight;
    let det = ma * md + axis.y * axis.y;
    let n = Vec3::new(
        (md * v.normal.x - axis.y * v.normal.y) / det,
        (axis.y * v.normal.x + ma * v.normal.y) / det,
        0.,
    );
    for (mesh, influence) in [(&a, 0.75), (&b, 0.25), (&no_match, 0.)] {
        near(
            mesh.vertices[0].position,
            v.position + (p - v.position) * influence,
        );
        near(
            mesh.vertices[0].normal,
            (v.normal + (n - v.normal) * influence).normalize(),
        );
    }
    Ok(())
}

#[test]
fn later_bond_uses_updated_parent_frame() -> Result<()> {
    let root = Bone {
        name: "root".into(),
        hash: 1,
        parent: None,
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let rig = Rig {
        bones: vec![
            root.clone(),
            Bone {
                name: "child".into(),
                hash: 2,
                parent: Some(0),
                position: Vec3::X,
                ..root
            },
        ],
    };
    let q = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let parent = Bond {
        adjustments: vec![BoneAdjust {
            bone_hash: 1,
            offset: Vec3::ZERO,
            scale: Vec3::ZERO,
            rotation: q,
        }],
    };
    let child = Bond {
        adjustments: vec![BoneAdjust {
            bone_hash: 2,
            offset: Vec3::X,
            scale: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        }],
    };
    let mut m = mesh(vec![Vertex {
        position: Vec3::X,
        normal: Vec3::X,
        bone_weights: [1., 0., 0., 0.],
        ..Default::default()
    }]);
    m.bone_hashes = vec![2];
    engine().apply(
        &mut m,
        &[
            Morph::Bond {
                bond: &parent,
                rig: &rig,
                weight: 1.,
            },
            Morph::Bond {
                bond: &child,
                rig: &rig,
                weight: 1.,
            },
        ],
    )?;
    near(m.vertices[0].position, 2. * Vec3::Y);
    near(m.vertices[0].normal, Vec3::Y);
    Ok(())
}
