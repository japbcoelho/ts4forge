//! GPU port of PreviewControl.cs, with batched command recording and readback.
//! Bone adjustments use the rig's local frames, then skin in model space.

use crate::{Morph, MorphMap, Result};
use anyhow::{Context, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Quat, Vec3};
use std::collections::HashMap;
use ts4_gpu::Gpu;
use ts4_mesh::{Bond, Geom, GpuVertex, Rig};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    mesh: GpuVertex,
    tags: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Params {
    grid: [u32; 4],
    extents: [u32; 4],
    factors: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Pixel {
    skin: [f32; 4],
    robe: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Blend {
    key: [u32; 4],
    position: [f32; 4],
    normal: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct BoneMatrix {
    position: [[f32; 4]; 4],
    normal: [[f32; 4]; 4],
}

/// Applies morphs on the RTX. Create once and reuse its three pipelines.
pub struct MorphEngine {
    gpu: Gpu,
    dmap: wgpu::ComputePipeline,
    bgeo: wgpu::ComputePipeline,
    bond: wgpu::ComputePipeline,
}

impl MorphEngine {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let module = gpu.shader("Sim morphs", include_str!("morph.wgsl"));
        let pipeline = |entry: &str| {
            gpu.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
        };
        Ok(Self {
            gpu: gpu.clone(),
            dmap: pipeline("dmap"),
            bgeo: pipeline("bgeo"),
            bond: pipeline("bond"),
        })
    }

    pub fn apply(&self, mesh: &mut Geom, morphs: &[Morph<'_>]) -> Result<()> {
        self.apply_many(&mut [mesh], morphs)
    }

    /// Record all ordered compute passes and the readback copy in one submission.
    /// The meshes are updated together after successful mapping.
    pub fn apply_many(&self, meshes: &mut [&mut Geom], morphs: &[Morph<'_>]) -> Result<()> {
        self.apply_many_with_copied_face_ids(meshes, morphs, &[])
    }

    /// Supply one flag per mesh when assembly assigned vertex IDs from the head.
    /// Those meshes use the six-bit face weight in their color tag for BGEO.
    /// An empty flag list means every mesh carries native IDs.
    pub fn apply_many_with_copied_face_ids(
        &self,
        meshes: &mut [&mut Geom],
        morphs: &[Morph<'_>],
        copied: &[bool],
    ) -> Result<()> {
        ensure!(
            copied.is_empty() || copied.len() == meshes.len(),
            "expected one copied-ID flag per mesh"
        );
        if morphs.is_empty() || meshes.iter().all(|mesh| mesh.vertices.is_empty()) {
            return Ok(());
        }
        let mut bone_indices = HashMap::new();
        let mut data = Vec::new();
        for (index, mesh) in meshes.iter().enumerate() {
            pack_mesh(
                mesh,
                copied.get(index).copied().unwrap_or(false),
                &mut bone_indices,
                &mut data,
            )?;
        }
        let vertices = self.storage("morph vertices", &data)?;
        let count = u32::try_from(data.len())?;
        drop(data);
        let limit = self
            .gpu
            .device
            .limits()
            .max_compute_workgroups_per_dimension;
        let blocks = count.div_ceil(64);
        let groups = (blocks.min(limit), blocks.div_ceil(limit));
        ensure!(groups.1 <= limit, "vertex dispatch exceeds device limits");
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let mut poses = HashMap::<*const Rig, Rig>::new();
        let mut dispatched = false;
        for morph in morphs {
            let mut params = Params::default();
            let (pipeline, buffers) = match *morph {
                Morph::Dmap {
                    shape,
                    normals,
                    weight,
                } => {
                    if weight == 0. || shape.skin.is_empty() {
                        continue;
                    }
                    let (pixels, sw, sh) = self.map_buffer(Some(shape))?;
                    let (normals, nw, nh) = self.map_buffer(normals)?;
                    params.grid = [
                        shape.map_width,
                        shape.map_height,
                        shape.min_col,
                        shape.min_row,
                    ];
                    params.extents = [sw, sh, nw, nh];
                    params.factors[0] = weight;
                    (&self.dmap, vec![(2, pixels), (3, normals)])
                }
                Morph::Bgeo { bgeo, lod, weight } => {
                    if weight == 0. {
                        continue;
                    }
                    let lod = bgeo
                        .lods
                        .get(lod)
                        .context("BGEO level of detail is missing")?;
                    if lod.deltas.is_empty() {
                        continue;
                    }
                    let mut deltas: Vec<_> = lod
                        .deltas
                        .iter()
                        .map(|(id, p, n)| Blend {
                            key: [*id, 0, 0, 0],
                            position: p.extend(0.).to_array(),
                            normal: n.extend(0.).to_array(),
                        })
                        .collect();
                    deltas.sort_unstable_by_key(|d| d.key[0]);
                    params.factors[0] = weight;
                    (&self.bgeo, vec![(4, self.storage("BGEO deltas", &deltas)?)])
                }
                Morph::Bond { bond, rig, weight } => {
                    if weight == 0. || bond.adjustments.is_empty() || bone_indices.is_empty() {
                        continue;
                    }
                    let pose = poses
                        .entry(std::ptr::from_ref(rig))
                        .or_insert_with(|| rig.clone());
                    let palette = bone_palette(pose, bond, weight, &bone_indices)?;
                    (
                        &self.bond,
                        vec![(5, self.storage("BOND matrices", &palette)?)],
                    )
                }
            };
            // BOND incorporates the slider weight into the matrix palette.
            let uniform = (!matches!(morph, Morph::Bond { .. }))
                .then(|| self.gpu.uniform_buffer("morph parameters", &params));
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: vertices.as_entire_binding(),
            }];
            if let Some(uniform) = &uniform {
                entries.push(wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform.as_entire_binding(),
                });
            }
            entries.extend(buffers.iter().map(|(binding, buf)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: buf.as_entire_binding(),
            }));
            let bindings = self
                .gpu
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("morph bindings"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &entries,
                });
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(groups.0, groups.1, 1);
            dispatched = true;
        }
        if !dispatched {
            return Ok(());
        }
        let size = u64::from(count) * size_of::<Vertex>() as u64;
        let staging = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("morphed Sim readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(&vertices, 0, &staging, 0, size);
        self.gpu.queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let mapped = slice.get_mapped_range()?;
        let result = bytemuck::cast_slice::<u8, Vertex>(&mapped);
        let mut cursor = 0;
        for mesh in meshes {
            for vert in &mut mesh.vertices {
                let v = &result[cursor].mesh;
                vert.position = Vec3::from_array([v.position[0], v.position[1], v.position[2]]);
                vert.normal = Vec3::from_array([v.normal[0], v.normal[1], v.normal[2]]);
                cursor += 1;
            }
        }
        drop(mapped);
        staging.unmap();
        Ok(())
    }

    fn storage<T: Pod>(&self, label: &str, data: &[T]) -> Result<wgpu::Buffer> {
        let size = size_of_val(data) as u64;
        let limits = self.gpu.device.limits();
        ensure!(
            size <= limits.max_storage_buffer_binding_size && size <= limits.max_buffer_size,
            "{label} needs {size} bytes, exceeds RTX storage limit"
        );
        Ok(self.gpu.storage_buffer(label, data))
    }

    fn map_buffer(&self, map: Option<&MorphMap>) -> Result<(wgpu::Buffer, u32, u32)> {
        let Some(map) = map.filter(|m| !m.skin.is_empty()) else {
            return Ok((self.storage("empty DMAP", &[Pixel::default()])?, 0, 0));
        };
        let w = map
            .max_col
            .checked_sub(map.min_col)
            .and_then(|n| n.checked_add(1))
            .context("invalid DMAP columns")?;
        let h = map
            .max_row
            .checked_sub(map.min_row)
            .and_then(|n| n.checked_add(1))
            .context("invalid DMAP rows")?;
        ensure!(
            u64::from(w) * u64::from(h) == map.skin.len() as u64
                && map.robe.len() == map.skin.len(),
            "inconsistent dense DMAP grid"
        );
        let pixels: Vec<_> = map
            .skin
            .iter()
            .zip(&map.robe)
            .map(|(s, r)| Pixel {
                skin: [s[0], s[1], s[2], 0.],
                robe: [r[0], r[1], r[2], 0.],
            })
            .collect();
        Ok((self.storage("DMAP grid", &pixels)?, w, h))
    }
}

fn pack_mesh(
    mesh: &Geom,
    copied: bool,
    bones: &mut HashMap<u32, u32>,
    out: &mut Vec<Vertex>,
) -> Result<()> {
    let mut remap = Vec::with_capacity(mesh.bone_hashes.len());
    for hash in &mesh.bone_hashes {
        // Slot zero is the identity for missing and unassigned bones.
        let next = u32::try_from(bones.len() + 1)?;
        remap.push(*bones.entry(*hash).or_insert(next));
    }
    let mut stitches = HashMap::new();
    for stitch in &mesh.uv_stitches {
        stitches
            .entry(stitch.index as usize)
            .or_insert(stitch.coords.first());
    }
    let gpu_vertices = mesh.to_gpu_vertices();
    ensure!(
        gpu_vertices.len() == mesh.vertices.len(),
        "GEOM vertex packing length mismatch"
    );
    for (i, (vert, mut v)) in mesh.vertices.iter().zip(gpu_vertices).enumerate() {
        v.position[3] = if vert.position.x < 0. { -1. } else { 1. };
        if let Some(Some(uv)) = stitches.get(&i) {
            v.uv[2] = uv.x;
            v.uv[3] = uv.y;
        }
        v.bone_indices = v
            .bone_indices
            .map(|local| remap.get(local as usize).copied().unwrap_or(0));
        // A renderer can assign unweighted vertices to a default joint.
        // BoneMorpher leaves those vertices at their original positions.
        if !vert.bone_weights.iter().any(|&w| w.is_finite() && w > 0.) {
            v.bone_weights = [0.; 4];
        }
        out.push(Vertex {
            mesh: v,
            tags: [
                u32::from_le_bytes(vert.color.unwrap_or_default()),
                u32::from(vert.color.is_some() && vert.uv.len() > 1),
                u32::from(vert.id.is_some()) * (1 + u32::from(copied)),
                vert.id.unwrap_or(0),
            ],
        });
    }
    Ok(())
}

// Geometry.cs Balance repairs short on-disk quaternions by reconstructing W.
// Its signed expression for m is also used by TS4SimRipper on old BONDs.
fn balanced(mut q: Quat) -> Quat {
    if (q.length_squared() - 1.).abs() > 1e-6 {
        let m = q.x * q.x - q.y * q.y - q.z * q.z;
        if m <= 1. {
            q.w = (1. - m).sqrt();
        }
    }
    q.normalize()
}

fn weighted_rotation(q: Quat, weight: f32) -> Quat {
    let weighted = Quat::from_xyzw(q.x * weight, q.y * weight, q.z * weight, q.w);
    if weighted.length_squared() > 0. {
        weighted.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn normal_transform(linear: Mat3) -> Mat3 {
    if linear.determinant() != 0. {
        linear.inverse().transpose()
    } else {
        // The cofactor still maps surface normals if a slider collapses an axis.
        Mat3::from_cols(
            linear.y_axis.cross(linear.z_axis),
            linear.z_axis.cross(linear.x_axis),
            linear.x_axis.cross(linear.y_axis),
        )
    }
}

fn bone_palette(
    pose: &mut Rig,
    bond: &Bond,
    weight: f32,
    slots: &HashMap<u32, u32>,
) -> Result<Vec<BoneMatrix>> {
    let world = pose.world_matrices();
    let mut children = vec![Vec::new(); pose.bones.len()];
    let mut frames = Vec::with_capacity(pose.bones.len());
    for (i, bone) in pose.bones.iter().enumerate() {
        if let Some(parent) = bone.parent {
            children
                .get_mut(parent)
                .context("invalid BOND rig parent")?
                .push(i);
        }
        // RIG.Bone.MorphRotation is the parent's global rotation, or the
        // root's own global rotation when the adjusted bone is the root.
        let mut next = Some(bone.parent.unwrap_or(i));
        let mut frame = Quat::IDENTITY;
        let mut depth = 0;
        while let Some(j) = next {
            ensure!(depth < pose.bones.len(), "cycle in BOND rig");
            let ancestor = pose.bones.get(j).context("invalid BOND rig parent")?;
            frame = balanced(ancestor.rotation) * frame;
            next = ancestor.parent;
            depth += 1;
        }
        frames.push(frame.normalize());
    }
    let mut transforms = vec![(Mat4::IDENTITY, Mat3::IDENTITY); slots.len() + 1];
    for delta in &bond.adjustments {
        let Some(i) = pose.bone_by_hash(delta.bone_hash) else {
            continue;
        };
        let frame = frames[i];
        let local = balanced(delta.rotation);
        let rotation = weighted_rotation(frame * local * frame.conjugate(), weight);
        // PreviewControl obtains world scale from the lengths of the rows
        // of the rotated scale matrix. Geometry.cs adds it to the diagonal.
        let axes = Mat3::from_quat(frame) * Mat3::from_diagonal(Vec3::ONE + delta.scale);
        let world_scale = Vec3::new(
            axes.row(0).length(),
            axes.row(1).length(),
            axes.row(2).length(),
        ) - Vec3::ONE;
        let linear = Mat3::from_quat(rotation) + Mat3::from_diagonal(world_scale * weight);
        let pivot = world[i].w_axis.truncate();
        let offset = frame * (delta.offset * weight);
        let matrix = Mat4::from_mat3_translation(linear, pivot + offset - linear * pivot);
        let normal = normal_transform(linear);
        ensure!(
            matrix.is_finite() && normal.is_finite(),
            "nonfinite BOND adjustment on {}",
            pose.bones[i].name
        );

        // The new local pose supplies pivots for the *next* BOND. Within
        // this one the mesh uses the original pivots and additive deltas.
        let bone = &mut pose.bones[i];
        bone.position += delta.offset * weight;
        bone.rotation = (balanced(bone.rotation) * weighted_rotation(local, weight)).normalize();
        let mut descendants = vec![i];
        while let Some(j) = descendants.pop() {
            let child = &mut pose.bones[j];
            if j != i {
                child.position *= Vec3::ONE + delta.scale * weight;
            }
            if let Some(&slot) = slots.get(&child.hash) {
                let (p, n) = &mut transforms[slot as usize];
                *p += matrix - Mat4::IDENTITY;
                *n = normal * *n;
            }
            descendants.extend(children[j].iter().copied());
        }
    }
    Ok(transforms
        .into_iter()
        .map(|(position, normal)| {
            if position == Mat4::IDENTITY && normal == Mat3::IDENTITY {
                return BoneMatrix::default();
            }
            BoneMatrix {
                position: position.to_cols_array_2d(),
                normal: Mat4::from_mat3(normal).to_cols_array_2d(),
            }
        })
        .collect())
}
