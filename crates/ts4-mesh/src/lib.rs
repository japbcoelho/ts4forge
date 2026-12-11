//! Meshes and skeletons.
//! References: TS4SimRipper GEOM.cs (all GEOM versions, vertex formats, UV stitch/seam data, slot rays),
//! RIG.cs (+ the bundled S4_*_RIG.grannyrig files), BOND.cs, BGEO.cs, RegionMap.cs, Geometry.cs.

use glam::{Quat, Vec2, Vec3};

mod binary;
mod geom;
mod resources;
mod rig;
mod vertices;
pub use geom::{GeomLayout, GeometryState};
use serde::{Deserialize, Serialize};
use ts4_types::ResourceKey;
pub use vertices::merge;

pub type Result<T> = anyhow::Result<T>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    /// Texture-coordinate sets in file order. UV1 is the morph/DMAP space.
    pub uv: Vec<Vec2>,
    /// Indices into `Geom::bone_hashes`.
    pub bone_indices: [u8; 4],
    pub bone_weights: [f32; 4],
    pub tangent: Option<Vec3>,
    /// Four tag bytes in disk order. Use u32::from_le_bytes for SimRipper's tag masks.
    pub color: Option<[u8; 4]>,
    /// GEOM vertex ID (used by BGEO and seam stitching).
    pub id: Option<u32>,
}

/// A GEOM mesh (one CAS part LOD, or a base head/body).
#[derive(Clone, Debug, Default)]
pub struct Geom {
    pub version: u32,
    pub shader: u32,
    /// Raw shader parameters (MTNF): (param hash, type, values or texture key).
    pub shader_params: Vec<ShaderParam>,
    pub merge_group: u32,
    pub sort_order: u32,
    pub vertices: Vec<Vertex>,
    pub faces: Vec<[u32; 3]>,
    pub skin_controller_index: u32,
    pub bone_hashes: Vec<u32>,
    pub tgi_list: Vec<ResourceKey>,
    pub uv_stitches: Vec<UvStitch>,
    pub seam_stitches: Vec<SeamStitch>,
    pub slot_rays: Vec<SlotRay>,
    pub geometry_states: Vec<GeometryState>,
    /// Original on-disk encoding for lossless editing. New meshes infer their vertex format.
    pub layout: Option<GeomLayout>,
    /// Full indices for a merged palette with more than 256 bones. Used by to_gpu_vertices.
    pub wide_bone_indices: Vec<[u32; 4]>,
}

// Compare mesh data independently of its source encoding. A hand-built mesh has no
// source layout, and writing an edited mesh can change widths and table offsets.
impl PartialEq for Geom {
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
            && self.shader == other.shader
            && self.shader_params == other.shader_params
            && self.merge_group == other.merge_group
            && self.sort_order == other.sort_order
            && self.vertices == other.vertices
            && self.faces == other.faces
            && self.skin_controller_index == other.skin_controller_index
            && self.bone_hashes == other.bone_hashes
            && self.tgi_list == other.tgi_list
            && self.uv_stitches == other.uv_stitches
            && self.seam_stitches == other.seam_stitches
            && self.slot_rays == other.slot_rays
            && self.geometry_states == other.geometry_states
            && self.wide_bone_indices == other.wide_bone_indices
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShaderParam {
    pub hash: u32,
    pub kind: u32,
    pub floats: Vec<f32>,
    pub texture: Option<ResourceKey>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UvStitch {
    pub index: u32,
    pub coords: Vec<Vec2>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeamStitch {
    pub index: u32,
    pub vertex_id: u16,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlotRay {
    /// Triangle indices (a negative value can mark an unused intersection).
    pub vertex_indices: [i32; 3],
    pub coordinates: Vec2,
    pub distance: f32,
    pub average_position: Vec3,
    pub pivot_bone: u32,
    pub slot_bone: u32,
    pub offset: Vec3,
    pub orientation: Quat,
}

/// One bone of a rig.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bone {
    pub name: String,
    /// FNV32 of the name (as GEOM bone_hashes use).
    pub hash: u32,
    pub parent: Option<usize>,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Rig {
    pub bones: Vec<Bone>,
}

/// Bone delta (BOND): per-bone offset/scale/rotation used by sliders and sculpts.
#[derive(Clone, Debug, Default)]
pub struct Bond {
    pub adjustments: Vec<BoneAdjust>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoneAdjust {
    pub bone_hash: u32,
    pub offset: Vec3,
    pub scale: Vec3,
    pub rotation: Quat,
}

/// Blend geometry (BGEO): per-LOD vertex deltas keyed by vertex ID.
#[derive(Clone, Debug, Default)]
pub struct Bgeo {
    pub lods: Vec<BgeoLod>,
}

#[derive(Clone, Debug, Default)]
pub struct BgeoLod {
    /// vertex id -> (position delta, normal delta)
    pub deltas: Vec<(u32, Vec3, Vec3)>,
}

/// Region map (RMAP): which parts/layers hide which regions.
#[derive(Clone, Debug, Default)]
pub struct RegionMap {
    /// (region id, layer, replacement GEOM keys)
    pub entries: Vec<(u32, f32, bool, Vec<ResourceKey>)>,
}

/// GPU-friendly flat vertex used by ts4-morph and the preview renderer (std430-compatible).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuVertex {
    pub position: [f32; 4],
    pub normal: [f32; 4],
    /// uv0.xy, uv1.xy
    pub uv: [f32; 4],
    pub bone_weights: [f32; 4],
    pub bone_indices: [u32; 4],
}

pub use glam;

#[cfg(test)]
mod tests;
