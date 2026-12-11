//! Offscreen RTX rasterization of the assembled, already posed GEOM meshes.
use crate::{Result, View, check_image, validate_scene};
use anyhow::{Context, ensure};
use glam::{Mat4, Vec2, Vec3};
use std::mem::size_of_val;
use ts4_assemble::AssembledSim;
use ts4_gpu::Gpu;
use ts4_image::Rgba8Image;
use ts4_texture::SimTextures;
use wgpu::{self as w, util::DeviceExt};

const COLOR: w::TextureFormat = w::TextureFormat::Rgba8Unorm;
const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct PreviewVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

pub struct Previewer {
    gpu: Gpu,
    pipeline: w::RenderPipeline,
    sampler: w::Sampler,
}

impl Previewer {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let module = gpu.shader("ts4 preview", include_str!("preview.wgsl"));
        let attributes = w::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
        let pipeline = gpu
            .device
            .create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some("preview"),
                layout: None,
                vertex: w::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(w::VertexBufferLayout {
                        array_stride: size_of::<PreviewVertex>() as u64,
                        step_mode: w::VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                primitive: Default::default(),
                multisample: w::MultisampleState {
                    count: SAMPLES,
                    ..Default::default()
                },
                depth_stencil: Some(w::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(w::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                fragment: Some(w::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(w::ColorTargetState {
                        format: COLOR,
                        blend: None,
                        write_mask: w::ColorWrites::ALL,
                    })],
                }),
                cache: None,
                multiview_mask: None,
            });
        let sampler = gpu.device.create_sampler(&w::SamplerDescriptor {
            label: Some("diffuse"),
            address_mode_u: w::AddressMode::Repeat,
            address_mode_v: w::AddressMode::Repeat,
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        Ok(Self {
            gpu: gpu.clone(),
            pipeline,
            sampler,
        })
    }

    fn attachment(&self, width: u32, height: u32, format: w::TextureFormat) -> w::TextureView {
        self.gpu
            .device
            .create_texture(&w::TextureDescriptor {
                label: Some("preview multisample attachment"),
                size: w::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: SAMPLES,
                dimension: w::TextureDimension::D2,
                format,
                usage: w::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default())
    }

    pub fn render(
        &self,
        sim: &AssembledSim,
        tex: &SimTextures,
        view: View,
        width: u32,
        height: u32,
    ) -> Result<Rgba8Image> {
        validate_scene(sim, tex)?;
        let gpu = &self.gpu;
        let limits = gpu.device.limits();
        let fits = |w: u32, h: u32| w > 0 && h > 0 && w.max(h) <= limits.max_texture_dimension_2d;
        ensure!(
            fits(width, height),
            "unsupported preview size {width} x {height}"
        );
        let readback = (u64::from(width) * 4).next_multiple_of(256) * u64::from(height);
        ensure!(
            readback <= limits.max_buffer_size && readback <= u64::from(u32::MAX),
            "preview exceeds readback limit"
        );

        let transform = camera(sim, view, width as f32 / height as f32)?;
        let matrix = gpu.uniform_buffer("camera", &transform.to_cols_array());
        let camera_group = gpu.device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("camera"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: matrix.as_entire_binding(),
            }],
        });
        let layout = self.pipeline.get_bind_group_layout(1);
        let mut materials = Vec::with_capacity(tex.materials.len());
        for mat in &tex.materials {
            let img = &mat.diffuse;
            check_image(img)?;
            ensure!(
                fits(img.width, img.height),
                "unsupported diffuse texture size for {}",
                mat.name
            );
            let texture = gpu.upload_rgba(&mat.name, img.width, img.height, &img.data);
            let diffuse = texture.create_view(&Default::default());
            let cutoff =
                gpu.uniform_buffer("alpha cutoff", &(if mat.alpha { 0.5f32 } else { 0.0 }));
            materials.push(gpu.device.create_bind_group(&w::BindGroupDescriptor {
                label: Some(&mat.name),
                layout: &layout,
                entries: &[
                    w::BindGroupEntry {
                        binding: 0,
                        resource: w::BindingResource::TextureView(&diffuse),
                    },
                    w::BindGroupEntry {
                        binding: 1,
                        resource: w::BindingResource::Sampler(&self.sampler),
                    },
                    w::BindGroupEntry {
                        binding: 2,
                        resource: cutoff.as_entire_binding(),
                    },
                ],
            }));
        }
        let mut draws = Vec::new();
        for (part, &mat) in sim.parts.iter().zip(&tex.part_material) {
            for g in part.meshes.iter().filter(|g| !g.faces.is_empty()) {
                let indices = u32::try_from(g.faces.len() * 3)?;
                ensure!(
                    size_of_val(g.faces.as_slice()) as u64 <= limits.max_buffer_size
                        && g.vertices.len() as u64 * size_of::<PreviewVertex>() as u64
                            <= limits.max_buffer_size,
                    "preview mesh exceeds buffer limit"
                );
                let verts: Vec<_> = g
                    .vertices
                    .iter()
                    .map(|v| PreviewVertex {
                        position: v.position.to_array(),
                        normal: v.normal.to_array(),
                        uv: v.uv.first().copied().unwrap_or(Vec2::ZERO).to_array(),
                    })
                    .collect();
                let vertex = gpu
                    .device
                    .create_buffer_init(&w::util::BufferInitDescriptor {
                        label: Some("vertices"),
                        contents: bytemuck::cast_slice(&verts),
                        usage: w::BufferUsages::VERTEX,
                    });
                let index = gpu
                    .device
                    .create_buffer_init(&w::util::BufferInitDescriptor {
                        label: Some("triangles"),
                        contents: bytemuck::cast_slice(&g.faces),
                        usage: w::BufferUsages::INDEX,
                    });
                draws.push((mat, vertex, index, indices));
            }
        }

        let target = gpu.rgba_texture("preview", width, height);
        let resolve = target.create_view(&Default::default());
        let color = self.attachment(width, height, COLOR);
        let depth = self.attachment(width, height, DEPTH);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("draw Sim"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &color,
                    resolve_target: Some(&resolve),
                    depth_slice: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color {
                            r: 0.30,
                            g: 0.30,
                            b: 0.30,
                            a: 1.0,
                        }),
                        store: w::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(1.0),
                        store: w::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &camera_group, &[]);
            for (mat, vertex, index, count) in &draws {
                pass.set_bind_group(1, &materials[*mat], &[]);
                pass.set_vertex_buffer(0, vertex.slice(..));
                pass.set_index_buffer(index.slice(..), w::IndexFormat::Uint32);
                pass.draw_indexed(0..*count, 0, 0..1);
            }
        }
        gpu.queue.submit([encoder.finish()]);
        Ok(Rgba8Image {
            width,
            height,
            data: gpu.download_rgba(&target)?,
        })
    }
}

fn camera(sim: &AssembledSim, view: View, aspect: f32) -> Result<Mat4> {
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for v in sim
        .parts
        .iter()
        .flat_map(|p| &p.meshes)
        .filter(|g| !g.faces.is_empty())
        .flat_map(|g| &g.vertices)
    {
        lo = lo.min(v.position);
        hi = hi.max(v.position);
    }
    let mut center = (hi + lo) * 0.5;
    let half = (hi - lo) * 0.5;
    let direction = match view {
        View::ThreeQuarter => Vec3::new(1.0, 0.0, 1.0).normalize(),
        View::Side => Vec3::X,
        View::Back => Vec3::NEG_Z,
        _ => Vec3::Z,
    };
    let right = Vec3::Y.cross(direction);
    let mut half_height = half.y.max(half.dot(right.abs()) / aspect).max(0.01);
    if view == View::Face {
        let head = sim
            .rig
            .bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("b__Head__"));
        let mut radius = (half.y * 0.23).max(0.025);
        center = if let Some(i) = head {
            let matrices = sim.rig.world_matrices();
            let eye = |name: &str| {
                let i = sim
                    .rig
                    .bones
                    .iter()
                    .position(|b| b.name.eq_ignore_ascii_case(name))?;
                Some(matrices.get(i)?.transform_point3(Vec3::ZERO))
            };
            let head = matrices
                .get(i)
                .context("head missing from world transforms")?
                .transform_point3(Vec3::ZERO);
            if let (Some(left), Some(right)) = (eye("b__L_Eye__"), eye("b__R_Eye__")) {
                // Eye spacing keeps broad pet heads inside a portrait crop.
                radius = radius.max(left.distance(right) * 1.8);
                head.lerp((left + right) * 0.5, 0.75)
            } else {
                head + Vec3::Y * (radius * 0.30)
            }
        } else {
            Vec3::new(center.x, hi.y - radius, center.z)
        };
        half_height = radius.max(radius / aspect);
    }
    half_height *= 1.07;
    let distance = (hi - lo).length() + (center - (hi + lo) * 0.5).length() + 1.0;
    let view_matrix = glam::camera::rh::view::look_at_mat4(center + direction * distance, center, Vec3::Y);
    let projection = glam::camera::rh::proj::directx::orthographic(
        -half_height * aspect,
        half_height * aspect,
        -half_height,
        half_height,
        0.001,
        distance * 2.0 + 1.0,
    );
    let matrix = projection * view_matrix;
    ensure!(matrix.is_finite(), "invalid preview camera");
    Ok(matrix)
}
