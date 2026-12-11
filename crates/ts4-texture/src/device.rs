//! GPU passes for the image stack in TS4SimRipper PreviewControl.cs.
use crate::Result;
use anyhow::ensure;
use ts4_gpu::Gpu;
use ts4_image::Rgba8Image;
use wgpu::{BindingResource, Texture};

pub(super) const FULL: [f32; 4] = [0., 0., 1., 1.];

#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum Op {
    Over,
    Shadow,
    Normal,
    Specular,
    Emission,
    Skin,
    Tint,
    Fur,
    CropSkin,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Params {
    mode: u32,
    pub mask_kind: u32,
    pub shift: [u32; 2],
    pub rect: [f32; 4],
    pub factors: [f32; 4],
    pub color: [f32; 4],
}

impl Params {
    pub fn new(op: Op) -> Self {
        Self {
            mode: op as u32,
            mask_kind: 0,
            shift: [0; 2],
            rect: FULL,
            factors: [1., 0., 0., 0.],
            color: [0.; 4],
        }
    }
    pub fn layer(shift: u64, opacity: f32) -> Self {
        let mut p = Self::new(Op::Over);
        // A zero word is the SimDescription sentinel for an unmodified part.
        if shift == 0 {
            p.factors[0] = opacity;
        } else {
            p.shift = [shift as u32, (shift >> 32) as u32 & 0xffff];
            p.factors[0] = ((shift >> 48) as i16 as f32 / 16384.) * opacity;
        }
        p
    }
}

pub(super) struct Canvas {
    pub image: Texture,
    scratch: Texture,
}

pub(super) struct Painter {
    pub gpu: Gpu,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pub blank: Texture,
}

impl Painter {
    pub fn new(gpu: &Gpu) -> Self {
        let code = [
            ts4_image::gpu::BLEND_WGSL,
            ts4_image::gpu::COLORSHIFT_WGSL,
            include_str!("composite.wgsl"),
        ]
        .join("\n");
        let module = gpu.shader("TS4 texture compositor", &code);
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("TS4 texture compositor"),
                layout: None,
                module: &module,
                entry_point: Some("draw"),
                compilation_options: Default::default(),
                cache: None,
            });
        let layout = pipeline.get_bind_group_layout(0);
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blank = gpu.upload_rgba("transparent", 1, 1, &[0; 4]);
        Self {
            gpu: gpu.clone(),
            pipeline,
            layout,
            sampler,
            blank,
        }
    }

    pub fn canvas(&self, (w, h): (u32, u32)) -> Canvas {
        Canvas {
            image: self.gpu.rgba_texture("atlas", w, h),
            scratch: self.gpu.rgba_texture("next atlas", w, h),
        }
    }

    pub fn upload(&self, bytes: &[u8]) -> Result<Texture> {
        let img = ts4_image::decode(bytes)?;
        let max = self.gpu.device.limits().max_texture_dimension_2d;
        ensure!(
            img.width > 0 && img.height > 0 && img.width <= max && img.height <= max,
            "texture {}x{} exceeds device dimensions",
            img.width,
            img.height
        );
        ensure!(
            u64::from(img.width) * u64::from(img.height) * 4 == img.data.len() as u64,
            "invalid decoded texture length"
        );
        Ok(self
            .gpu
            .upload_rgba("TS4 resource", img.width, img.height, &img.data))
    }

    pub fn draw(&self, canvas: &mut Canvas, src: &Texture, mask: Option<&Texture>, p: Params) {
        let prev = canvas.image.create_view(&Default::default());
        let layer = src.create_view(&Default::default());
        let coverage = mask.unwrap_or(&self.blank).create_view(&Default::default());
        let out = canvas.scratch.create_view(&Default::default());
        let uniform = self.gpu.uniform_buffer("layer parameters", &p);
        let resources = [
            BindingResource::TextureView(&prev),
            BindingResource::TextureView(&layer),
            BindingResource::TextureView(&coverage),
            BindingResource::Sampler(&self.sampler),
            BindingResource::TextureView(&out),
            uniform.as_entire_binding(),
        ];
        let entries: Vec<_> = resources
            .into_iter()
            .enumerate()
            .map(|(i, resource)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource,
            })
            .collect();
        let group = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("atlas layer"),
                layout: &self.layout,
                entries: &entries,
            });
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(
                canvas.image.width().div_ceil(8),
                canvas.image.height().div_ceil(8),
                1,
            );
        }
        self.gpu.queue.submit([encoder.finish()]);
        std::mem::swap(&mut canvas.image, &mut canvas.scratch);
    }

    pub fn read(&self, canvas: &Canvas) -> Result<Rgba8Image> {
        let tex = &canvas.image;
        Ok(Rgba8Image {
            width: tex.width(),
            height: tex.height(),
            data: self.gpu.download_rgba(tex)?,
        })
    }
}
