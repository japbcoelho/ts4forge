use glam::{Quat, Vec2, Vec3};
use ts4_assemble::{AssembledPart, AssembledSim};
use ts4_image::Rgba8Image;
use ts4_mesh::{Bone, Geom, Rig, Vertex};
use ts4_sim::SimDescription;
use ts4_texture::{MaterialTextures, SimTextures};
use ts4_types::{Age, BodyType, Gender, ResourceKey, Species};

pub fn quad() -> (AssembledSim, SimTextures) {
    let mut vertices = Vec::new();
    for (x, y, u, v) in [
        (-1.0, -1.0, 0.0, 1.0),
        (1.0, -1.0, 1.0, 1.0),
        (1.0, 1.0, 1.0, 0.0),
        (-1.0, 1.0, 0.0, 0.0),
    ] {
        vertices.push(Vertex {
            position: Vec3::new(x, y, 0.0),
            normal: Vec3::Z,
            uv: vec![Vec2::new(u, v), Vec2::new(0.25, 0.75)],
            bone_indices: [0, 1, 255, 255],
            bone_weights: [3.0, 1.0, 0.0, 0.0],
            ..Default::default()
        });
    }
    let root = Bone {
        name: "root".into(),
        hash: 10,
        parent: None,
        position: Vec3::X,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let head = Bone {
        name: "b__Head__".into(),
        hash: 20,
        parent: Some(0),
        position: Vec3::Y,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let part = AssembledPart {
        body_type: BodyType::HAIR,
        casp: ResourceKey::new(0, 0, 1),
        casp_name: "Quad".into(),
        meshes: vec![Geom {
            vertices,
            faces: vec![[0, 1, 2], [0, 2, 3]],
            bone_hashes: vec![20, 10],
            ..Default::default()
        }],
        textures: Default::default(),
        own_texture_space: false,
    };
    let description = SimDescription {
        first_name: "Test".into(),
        last_name: "Quad".into(),
        sim_id: 1,
        household: None,
        age: Age::Adult,
        gender: Gender::Female,
        frame: Gender::Female,
        species: Species::Human,
        skin_tone: 0,
        skin_tone_shift: 0.0,
        physique: [0.0; 9],
        outfits: vec![],
        current_outfit: 0,
        face_modifiers: vec![],
        body_modifiers: vec![],
        sculpts: vec![],
        pelt_layers: vec![],
        occult: 0,
        source: None,
    };
    let sim = AssembledSim {
        description,
        rig: Rig {
            bones: vec![root, head],
        },
        parts: vec![part],
        overlay_parts: vec![],
        warnings: vec![],
    };
    let mat = MaterialTextures {
        name: "Body".into(),
        diffuse: Rgba8Image::new(2, 2, [230, 56, 115, 255]),
        normal: Some(Rgba8Image::new(2, 2, [128, 128, 255, 255])),
        specular: Some(Rgba8Image::new(2, 2, [255, 255, 255, 91])),
        emission: None,
        alpha: true,
    };
    (
        sim,
        SimTextures {
            materials: vec![mat],
            part_material: vec![0],
        },
    )
}
