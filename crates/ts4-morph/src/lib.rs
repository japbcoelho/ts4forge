//! Sims 4 deformer maps and RTX vertex morphs based on TS4SimRipper's DMAP.cs
//! and PreviewControl.cs. Sculpt.cs and SMOD.cs associate maps, blend geometry,
//! and bone adjustments with a sculpt or modifier.

use ts4_mesh::{Bgeo, Bond, Rig};

pub type Result<T> = anyhow::Result<T>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeOrNormals {
    Shape,
    Normals,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RobeChannel {
    Present,
    Dropped,
    IsCopy,
}

/// Parsed deformer map (DMAP), versions 5..9+.
#[derive(Clone, Debug)]
pub struct Dmap {
    pub version: u32,
    /// Width of the sampled half-map (the resource stores twice this number).
    pub width: u32,
    pub height: u32,
    pub age_gender: u32,
    pub species: u32,
    pub physique: u8,
    pub kind: ShapeOrNormals,
    pub min_col: u32,
    pub max_col: u32,
    pub min_row: u32,
    pub max_row: u32,
    pub robe: RobeChannel,
    pub skin_min: f32,
    pub skin_delta: f32,
    pub robe_min: f32,
    pub robe_delta: f32,
    lines: Vec<dmap::ScanLine>,
    vector_bytes: usize,
}

/// Dense delta grid covering cols min..=max, rows min..=max of a width x height map.
#[derive(Clone, Debug)]
pub struct MorphMap {
    pub map_width: u32,
    pub map_height: u32,
    pub min_col: u32,
    pub max_col: u32,
    pub min_row: u32,
    pub max_row: u32,
    pub kind: ShapeOrNormals,
    /// Row-major (max_row-min_row+1) x (max_col-min_col+1) deltas.
    pub skin: Vec<[f32; 3]>,
    pub robe: Vec<[f32; 3]>,
    pub robe_rows: Vec<bool>,
}

/// One weighted morph to apply to a mesh.
pub enum Morph<'a> {
    /// Shape DMAP (+ optional normals DMAP), sampled at each vertex's UV1.
    Dmap {
        shape: &'a MorphMap,
        normals: Option<&'a MorphMap>,
        weight: f32,
    },
    /// BGEO deltas by vertex id, for the given LOD.
    Bgeo {
        bgeo: &'a Bgeo,
        lod: usize,
        weight: f32,
    },
    /// Bone deltas: skin the mesh with the adjusted rig.
    Bond {
        bond: &'a Bond,
        rig: &'a Rig,
        weight: f32,
    },
}

pub use engine::MorphEngine;

mod dmap;
mod engine;
