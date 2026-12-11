//! Vertex packing and model-space concatenation, based on GEOM.cs AppendMesh.
use crate::{Geom, GpuVertex};
use glam::{Vec2, Vec3};
use std::collections::HashMap;

impl Geom {
    /// Joint indices in this mesh's bone-hash palette, including wide merged palettes.
    pub fn joint_indices(&self, vertex: usize) -> [u32; 4] {
        self.wide_bone_indices
            .get(vertex)
            .copied()
            .unwrap_or_else(|| self.vertices[vertex].bone_indices.map(u32::from))
    }

    pub fn to_gpu_vertices(&self) -> Vec<GpuVertex> {
        self.vertices
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let uv0 = v.uv.first().copied().unwrap_or(Vec2::ZERO);
                let uv1 = v.uv.get(1).copied().unwrap_or(Vec2::ZERO);
                let positive = v
                    .bone_weights
                    .map(|w| if w.is_finite() { w.max(0.0) } else { 0.0 });
                let total: f64 = positive.iter().map(|&w| f64::from(w)).sum();
                let mut bone_indices = self.joint_indices(i);
                let bone_weights = if total > 0.0 {
                    positive.map(|w| (f64::from(w) / total) as f32)
                } else {
                    bone_indices = [0; 4];
                    [1.0, 0.0, 0.0, 0.0]
                };
                GpuVertex {
                    position: v.position.extend(1.0).to_array(),
                    normal: v.normal.extend(0.0).to_array(),
                    uv: [uv0.x, uv0.y, uv1.x, uv1.y],
                    bone_weights,
                    bone_indices,
                }
            })
            .collect()
    }

    /// Replace positions and normals after a GPU stage. The input must contain one record per vertex.
    pub fn apply_gpu_vertices(&mut self, v: &[GpuVertex]) {
        assert_eq!(
            self.vertices.len(),
            v.len(),
            "GPU output vertex count changed"
        );
        for (dst, src) in self.vertices.iter_mut().zip(v) {
            let [x, y, z, _] = src.position;
            dst.position = Vec3::new(x, y, z);
            let [x, y, z, _] = src.normal;
            dst.normal = Vec3::new(x, y, z);
        }
    }
}

/// Concatenate vertex and triangle streams in input order. The first mesh supplies the shader.
/// Joint indices, stitches, slot triangles and geometry-state ranges are relative to the result.
pub fn merge(meshes: &[Geom]) -> Geom {
    let Some(first) = meshes.first() else {
        return Geom::default();
    };
    if meshes.len() == 1 {
        return first.clone();
    }
    let mut merged = Geom {
        version: meshes
            .iter()
            .map(|m| m.version)
            .max()
            .unwrap_or(first.version),
        shader: first.shader,
        shader_params: first.shader_params.clone(),
        merge_group: first.merge_group,
        sort_order: first.sort_order,
        tgi_list: first.tgi_list.clone(),
        ..Geom::default()
    };
    if merged.version == 5 {
        merged.skin_controller_index = first.skin_controller_index;
    }
    let mut palette = HashMap::new();
    for mesh in meshes {
        for &hash in &mesh.bone_hashes {
            palette.entry(hash).or_insert_with(|| {
                let index = merged.bone_hashes.len() as u32;
                merged.bone_hashes.push(hash);
                index
            });
        }
    }
    let wide = merged.bone_hashes.len() > 256;
    for mesh in meshes {
        let base = merged.vertices.len() as u32;
        let start_index = merged.faces.len() as u32 * 3;
        let remap: Vec<_> = mesh.bone_hashes.iter().map(|hash| palette[hash]).collect();
        for (i, v) in mesh.vertices.iter().enumerate() {
            let mut v = v.clone();
            let indices = mesh
                .joint_indices(i)
                .map(|j| remap.get(j as usize).copied().unwrap_or(0));
            v.bone_indices = indices.map(|j| u8::try_from(j).unwrap_or(0));
            if wide {
                merged.wide_bone_indices.push(indices);
            }
            merged.vertices.push(v);
        }
        merged
            .faces
            .extend(mesh.faces.iter().map(|face| face.map(|j| j + base)));
        for s in &mesh.uv_stitches {
            let mut s = s.clone();
            s.index += base;
            merged.uv_stitches.push(s);
        }
        for s in &mesh.seam_stitches {
            let mut s = s.clone();
            s.index += base;
            merged.seam_stitches.push(s);
        }
        for ray in &mesh.slot_rays {
            let mut r = ray.clone();
            for j in &mut r.vertex_indices {
                if *j >= 0 {
                    *j += base as i32;
                }
            }
            merged.slot_rays.push(r);
        }
        for state in &mesh.geometry_states {
            let mut s = state.clone();
            s.start_index += start_index;
            s.min_vertex_index += base;
            merged.geometry_states.push(s);
        }
        for key in &mesh.tgi_list {
            if !merged.tgi_list.contains(key) {
                merged.tgi_list.push(*key);
            }
        }
    }
    merged
}
