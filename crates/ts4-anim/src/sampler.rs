use crate::{Clip, Result, SampledClip};
use anyhow::ensure;
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use ts4_gpu::Gpu;
use ts4_mesh::Rig;
use ts4_types::fnv::fnv32;

// The game stores root travel under this special target (different from
// FNV32("loco")). The bundled rigs have b__ROOT__ and no locomotion joint.
pub(crate) const LOCOMOTION: u32 = 0x2af0_a8ae;

pub struct AnimSampler {
    gpu: Gpu,
    pipeline: wgpu::ComputePipeline,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Tile {
    first_key: u32,
    keys: u32,
    frame: u32,
    output: u32,
    frames: u32,
    rotation: u32,
    fps: f32,
    pad: u32,
}
struct Destination {
    clip: usize,
    channel: usize,
    kind: usize,
    offset: usize,
    len: usize,
}
#[derive(Default)]
struct Batch {
    keys: Vec<[f32; 8]>,
    tiles: Vec<Tile>,
    destinations: Vec<Destination>,
    samples: usize,
}

impl Batch {
    fn flush(&mut self, sampler: &AnimSampler, out: &mut [SampledClip]) -> Result<()> {
        if self.tiles.is_empty() {
            return Ok(());
        }
        let gpu = &sampler.gpu;
        let keys = gpu.storage_buffer("clip keys", &self.keys);
        let tiles = gpu.storage_buffer("curve tiles", &self.tiles);
        let result = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sampled curves"),
            size: self.samples as u64 * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let buffers = [&keys, &tiles, &result];
        let entries: Vec<_> = buffers
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("clip batch"),
            layout: &sampler.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut commands = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = commands.begin_compute_pass(&Default::default());
            pass.set_pipeline(&sampler.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(self.tiles.len() as u32, 1, 1);
        }
        gpu.queue.submit([commands.finish()]);
        let values = gpu.read_buffer::<[f32; 4]>(&result)?;
        for dest in self.destinations.drain(..) {
            let channel = &mut out[dest.clip].channels[dest.channel];
            let slice = &values[dest.offset..dest.offset + dest.len];
            match dest.kind {
                1 => channel.2.extend_from_slice(slice),
                k => {
                    let dst = if k == 0 {
                        &mut channel.1
                    } else {
                        &mut channel.3
                    };
                    dst.extend(slice.iter().map(|v| [v[0], v[1], v[2]]));
                }
            }
        }
        self.keys.clear();
        self.tiles.clear();
        self.samples = 0;
        Ok(())
    }
    fn curve<const N: usize>(
        &mut self,
        keys: &[(f32, [f32; N])],
        dest: Destination,
        sampler: &AnimSampler,
        out: &mut [SampledClip],
    ) -> Result<()> {
        let len = dest.len;
        let tiles = len.div_ceil(64);
        ensure!(
            len <= 1_048_576 && keys.len() <= 262_144,
            "single curve exceeds RTX batch capacity"
        );
        if self.samples + len > 1_048_576
            || self.keys.len() + keys.len() > 262_144
            || self.tiles.len() + tiles > 32768
        {
            self.flush(sampler, out)?;
        }
        let first = self.keys.len() as u32;
        let mut previous = None;
        for &(time, value) in keys {
            ensure!(
                time.is_finite()
                    && previous.is_none_or(|p| time > p)
                    && value.iter().all(|v| v.is_finite()),
                "invalid input key"
            );
            let mut key = [0.; 8];
            key[..N].copy_from_slice(&value);
            key[4] = time;
            self.keys.push(key);
            previous = Some(time);
        }
        let fps = out[dest.clip].fps;
        for frame in (0..len).step_by(64) {
            self.tiles.push(Tile {
                first_key: first,
                keys: keys.len() as u32,
                frame: frame as u32,
                output: self.samples as u32,
                frames: len as u32,
                rotation: (N == 4) as u32,
                fps,
                pad: 0,
            });
        }
        self.destinations.push(Destination {
            offset: self.samples,
            ..dest
        });
        self.samples += len;
        Ok(())
    }
}
impl AnimSampler {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let shader = gpu.shader("TS4 local curves", include_str!("sample.wgsl"));
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("TS4 curve sampling"),
                layout: None,
                module: &shader,
                entry_point: Some("sample_tile"),
                compilation_options: Default::default(),
                cache: None,
            });
        Ok(Self {
            gpu: gpu.clone(),
            pipeline,
        })
    }
    pub fn sample(&self, clips: &[Clip], rig: &Rig, fps: f32) -> Result<Vec<SampledClip>> {
        ensure!(fps.is_finite() && fps > 0., "invalid sampling rate");
        let bones: HashMap<_, _> = rig
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| (b.hash, i))
            .collect();
        let motion_joint = bones
            .get(&fnv32("loco"))
            .or_else(|| bones.get(&fnv32("b__ROOT__")))
            .copied();
        let mut out = Vec::with_capacity(clips.len());
        let mut batch = Batch::default();
        for (ci, clip) in clips.iter().enumerate() {
            let end = clip.info.duration * fps;
            ensure!((0.0..1_048_576.).contains(&end), "invalid sample duration");
            // Suppress floating-point noise at an integral tick. For other
            // rates include the first grid point reaching the final pose.
            let near = end.round();
            let last = if (end - near).abs() <= 4. * f32::EPSILON * end.max(1.) {
                near
            } else {
                end.ceil()
            };
            let len = last as usize + 1;
            out.push(SampledClip {
                name: clip.info.name.clone(),
                fps,
                frame_count: len as u32,
                channels: vec![],
            });
            let motion_joint = motion_joint
                .filter(|&i| !clip.tracks.iter().any(|t| t.bone_hash == rig.bones[i].hash));
            for track in &clip.tracks {
                let direct = bones.get(&track.bone_hash).copied();
                let Some(idx) = direct.or(if track.bone_hash == LOCOMOTION {
                    motion_joint
                } else {
                    None
                }) else {
                    continue;
                };
                let bone = &rig.bones[idx];
                let channel = out[ci].channels.len();
                // Untouched components retain the local rest transform.
                let rest = |absent: bool, v: [f32; 3]| {
                    if absent {
                        vec![v; len]
                    } else {
                        Vec::with_capacity(len)
                    }
                };
                out[ci].channels.push((
                    idx,
                    rest(track.translations.is_empty(), bone.position.to_array()),
                    if track.rotations.is_empty() {
                        vec![bone.rotation.to_array(); len]
                    } else {
                        Vec::with_capacity(len)
                    },
                    rest(track.scales.is_empty(), bone.scale.to_array()),
                ));
                let dest = |kind| Destination {
                    clip: ci,
                    channel,
                    kind,
                    offset: 0,
                    len,
                };
                if !track.translations.is_empty() {
                    batch.curve(&track.translations, dest(0), self, &mut out)?;
                }
                if !track.rotations.is_empty() {
                    batch.curve(&track.rotations, dest(1), self, &mut out)?;
                }
                if !track.scales.is_empty() {
                    batch.curve(&track.scales, dest(2), self, &mut out)?;
                }
            }
        }
        batch.flush(self, &mut out)?;
        for clip in &mut out {
            clip.channels.sort_unstable_by_key(|c| c.0);
        }
        Ok(out)
    }
}
