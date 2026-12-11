//! Joint palette remapping follows TS4SimRipper's ColladaDAE.cs and MS3D.cs.
use crate::Result;
use anyhow::{Context, ensure};
use glam::Mat4;
use serde_json::{Value, json};
use std::collections::HashMap;
use ts4_mesh::{Geom, Rig, Vertex};

pub(crate) struct Skin {
    pub nodes: Vec<Value>,
    pub root: usize,
    pub inverse_bind: Vec<[f32; 16]>,
    hash_to_joint: HashMap<u32, u16>,
    fallback: u16,
}

impl Skin {
    pub fn new(rig: &Rig) -> Result<Self> {
        let count = rig.bones.len();
        ensure!(
            (1..=65536).contains(&count),
            "expected 1 to 65536 skin joints"
        );
        let mut children = vec![Vec::new(); count];
        let mut roots = Vec::new();
        let mut locals = Vec::with_capacity(count);
        let mut nodes = Vec::with_capacity(count);
        let mut hash_to_joint = HashMap::new();
        for (i, b) in rig.bones.iter().enumerate() {
            if let Some(parent) = b.parent {
                children
                    .get_mut(parent)
                    .context("invalid bone parent")?
                    .push(i);
            } else {
                roots.push(i);
            }
            ensure!(
                b.position.is_finite()
                    && b.scale.is_finite()
                    && b.rotation.is_finite()
                    && b.rotation.length_squared() > 0.0,
                "invalid bind transform for {}",
                b.name
            );
            let q = b.rotation.normalize();
            locals.push(Mat4::from_scale_rotation_translation(
                b.scale, q, b.position,
            ));
            nodes.push(json!({"name":b.name,"translation":b.position.to_array(),
                              "rotation":q.to_array(),"scale":b.scale.to_array()}));
            hash_to_joint.entry(b.hash).or_insert(i as u16);
        }
        let fallback = *roots.first().context("rig has no root")? as u16;
        let root = if roots.len() == 1 {
            roots[0]
        } else {
            nodes.push(json!({"name":"Armature","children":roots}));
            count
        };
        // Compute inverses from the very same TRS emitted to glTF, even for
        // scaled joints. The rest pose must leave model-space vertices intact.
        let mut stack: Vec<_> = roots.iter().map(|&i| (i, Mat4::IDENTITY)).collect();
        let mut inverse_bind = vec![[0.0; 16]; count];
        let mut visited = 0;
        while let Some((i, parent)) = stack.pop() {
            let world = parent * locals[i];
            let inverse = world
                .try_inverse()
                .with_context(|| format!("invalid inverse bind for {}", rig.bones[i].name))?;
            // glTF requires the homogeneous row to be exactly (0, 0, 0, 1).
            let mut columns = inverse.to_cols_array();
            for index in [3, 7, 11] {
                columns[index] = 0.0;
            }
            columns[15] = 1.0;
            inverse_bind[i] = columns;
            visited += 1;
            if !children[i].is_empty() {
                nodes[i]["children"] = json!(children[i]);
                stack.extend(children[i].iter().map(|&child| (child, world)));
            }
        }
        ensure!(visited == count, "cycle in bone hierarchy");
        Ok(Self {
            nodes,
            root,
            inverse_bind,
            hash_to_joint,
            fallback,
        })
    }

    pub fn palette(&self, geom: &Geom) -> Vec<Option<u16>> {
        geom.bone_hashes
            .iter()
            .map(|hash| self.hash_to_joint.get(hash).copied())
            .collect()
    }

    pub fn influences(&self, v: &Vertex, palette: &[Option<u16>]) -> Result<([u16; 4], [f32; 4])> {
        let mut joints = [0; 4];
        let mut weights = [0.0; 4];
        let mut used = 0;
        for (index, weight) in v.bone_indices.into_iter().zip(v.bone_weights) {
            ensure!(weight.is_finite() && weight >= 0.0, "invalid joint weight");
            if weight == 0.0 {
                continue;
            }
            let joint = palette
                .get(index as usize)
                .copied()
                .flatten()
                .unwrap_or(self.fallback);
            let slot = joints[..used]
                .iter()
                .position(|&j| j == joint)
                .unwrap_or(used);
            joints[slot] = joint;
            weights[slot] += weight;
            if slot == used {
                used += 1;
            }
        }
        if used == 0 {
            joints[0] = self.fallback;
            weights[0] = 1.0;
        } else {
            let total: f32 = weights.iter().sum();
            ensure!(total.is_finite(), "joint weights overflow");
            for weight in &mut weights[..used] {
                *weight /= total;
            }
        }
        Ok((joints, weights))
    }
}
