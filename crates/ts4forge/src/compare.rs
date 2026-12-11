//! Geometry in metres. The OBJ vertex/face conventions follow TS4SimRipper's OBJ.cs.
use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};
use ts4_gpu::Gpu;
use ts4_image::Rgba8Image;
use ts4_mesh::glam::{Mat4, Vec3};

#[derive(Args)]
pub struct Options {
    ours: PathBuf,
    reference: PathBuf,
    #[arg(long,num_args=2,value_names=["OURS.png","REFERENCE.png"])]
    textures: Vec<PathBuf>,
    /// Own-material atlas layers (hair, accessories) composited over OURS.png before the
    /// texture comparison, in order; TS4SimRipper bakes them into one atlas.
    #[arg(long, value_name = "LAYER.png")]
    over: Vec<PathBuf>,
}

#[derive(Default)]
struct Geometry {
    points: Vec<[f32; 4]>,
    faces: usize,
}
impl Geometry {
    fn push(&mut self, p: Vec3) -> Result<()> {
        ensure!(p.is_finite(), "non-finite vertex position");
        self.points.push(p.extend(0.0).to_array());
        Ok(())
    }
    fn bounds(&self) -> Result<[[f32; 3]; 2]> {
        ensure!(!self.points.is_empty(), "mesh contains no vertices");
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in &self.points {
            for axis in 0..3 {
                lo[axis] = lo[axis].min(p[axis]);
                hi[axis] = hi[axis].max(p[axis]);
            }
        }
        Ok([lo, hi])
    }
}

fn obj(reader: impl BufRead) -> Result<Geometry> {
    let mut g = Geometry::default();
    let mut highest = 0usize;
    for (i, line) in reader.lines().enumerate() {
        let line = line?;
        let mut fields = line.split('#').next().unwrap_or("").split_whitespace();
        match fields.next() {
            Some("v") => {
                let mut p = [0.0; 3];
                for v in &mut p {
                    *v = fields
                        .next()
                        .context("incomplete OBJ vertex")?
                        .parse()
                        .with_context(|| format!("invalid position on line {}", i + 1))?;
                }
                g.push(Vec3::from_array(p))?;
            }
            Some("f") => {
                let mut count = 0;
                for field in fields {
                    let n: i64 = field
                        .split('/')
                        .next()
                        .context("missing face index")?
                        .parse()?;
                    ensure!(
                        n != 0 && (n > 0 || n.unsigned_abs() <= g.points.len() as u64),
                        "invalid vertex index on line {}",
                        i + 1
                    );
                    if n > 0 {
                        highest = highest.max(usize::try_from(n)?);
                    }
                    count += 1;
                }
                ensure!(
                    count >= 3,
                    "face on line {} has fewer than three vertices",
                    i + 1
                );
                g.faces += count - 2;
            }
            _ => {}
        }
    }
    ensure!(
        highest <= g.points.len(),
        "OBJ face references a missing vertex"
    );
    Ok(g)
}

fn glb(path: &Path) -> Result<Geometry> {
    let file = gltf::Gltf::open(path)?;
    let blob = file.blob.as_deref().context("GLB has no binary buffer")?;
    let scene = file
        .default_scene()
        .or_else(|| file.scenes().next())
        .context("GLB has no scene")?;
    let mut stack: Vec<_> = scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
    let mut visited = std::collections::HashSet::new();
    let mut g = Geometry::default();
    while let Some((node, parent)) = stack.pop() {
        ensure!(
            visited.insert(node.index()),
            "GLB scene contains a repeated node"
        );
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|n| (n, world)));
        let Some(mesh) = node.mesh() else {
            continue;
        };
        for p in mesh.primitives() {
            ensure!(
                p.mode() == gltf::mesh::Mode::Triangles,
                "expected GLB triangle primitives"
            );
            let reader = p.reader(|buf| match buf.source() {
                gltf::buffer::Source::Bin => Some(blob),
                _ => None,
            });
            let positions = reader
                .read_positions()
                .context("GLB primitive has no readable POSITION")?;
            let start = g.points.len();
            for pos in positions {
                g.push(world.transform_point3(Vec3::from_array(pos)))?;
            }
            let n = g.points.len() - start;
            let corners = if p.indices().is_some() {
                let indices = reader
                    .read_indices()
                    .context("unreadable GLB indices")?
                    .into_u32();
                let mut count = 0;
                for idx in indices {
                    ensure!((idx as usize) < n, "GLB index outside POSITION");
                    count += 1;
                }
                count
            } else {
                n
            };
            ensure!(
                corners % 3 == 0,
                "GLB triangle index count is not divisible by three"
            );
            g.faces += corners / 3;
        }
    }
    Ok(g)
}

fn geometry(path: &Path) -> Result<Geometry> {
    match crate::sims::extension(path).as_str() {
        "obj" => obj(BufReader::new(File::open(path)?)),
        "glb" => glb(path),
        _ => bail!("expected .obj or .glb"),
    }
    .with_context(|| format!("read geometry from {}", path.display()))
}

fn nearest(
    gpu: &Gpu,
    ours: &Geometry,
    reference: &Geometry,
    bounds: [[f32; 3]; 2],
) -> Result<Vec<f32>> {
    let [lo, hi] = bounds;
    let span = (0..3).map(|i| hi[i] - lo[i]).fold(0.0, f32::max);
    let n = ((reference.points.len() as f64 / 4.0).cbrt().ceil() as usize).clamp(1, 64);
    let width = (span / n as f32).max(1.0e-6);
    let cell = |p: &[f32; 4]| {
        let axis = |i: usize| (((p[i] - lo[i]) / width).floor() as usize).min(n - 1);
        axis(0) + n * (axis(1) + n * axis(2))
    };
    let limit = u64::from(gpu.device.limits().max_storage_buffer_binding_size);
    ensure!(
        (reference.points.len() as u64) * 16 <= limit,
        "reference vertices exceed the adapter storage limit"
    );
    let mut sorted = reference.points.clone();
    sorted.sort_unstable_by_key(&cell);
    let mut offsets = vec![0u32; n * n * n + 1];
    for p in &sorted {
        offsets[cell(p) + 1] += 1;
    }
    for i in 1..offsets.len() {
        let previous = offsets[i - 1];
        offsets[i] += previous;
    }
    let points = gpu.storage_buffer("reference vertices", &sorted);
    let buckets = gpu.storage_buffer("grid offsets", &offsets);
    let params = gpu.uniform_buffer(
        "grid dimensions",
        &[[lo[0], lo[1], lo[2], width], [n as f32, 0.0, 0.0, 0.0]],
    );
    let shader = gpu.shader("nearest vertex", include_str!("nearest.wgsl"));
    let batch = (limit as usize / 16)
        .min(gpu.device.limits().max_compute_workgroups_per_dimension as usize * 64);
    let mut distances = Vec::with_capacity(ours.points.len());
    for chunk in ours.points.chunks(batch) {
        let queries = gpu.storage_buffer("query vertices", chunk);
        let output = gpu.storage_buffer("nearest distances", &vec![0f32; chunk.len()]);
        gpu.dispatch(
            &shader,
            "nearest",
            &[
                queries.as_entire_binding(),
                points.as_entire_binding(),
                buckets.as_entire_binding(),
                params.as_entire_binding(),
                output.as_entire_binding(),
            ],
            ((chunk.len() as u32).div_ceil(64), 1, 1),
        );
        distances.extend(gpu.read_buffer::<f32>(&output)?);
    }
    Ok(distances)
}

fn texture_difference(gpu: &Gpu, a: &Rgba8Image, b: &Rgba8Image) -> Result<(Value, bool)> {
    let dims = ([a.width, a.height], [b.width, b.height]);
    if dims.0 != dims.1 {
        return Ok((
            json!({"dimensions":dims,"mean_absolute_rgba":null,"passed":false}),
            false,
        ));
    }
    ensure!(
        a.width > 0 && a.height > 0 && a.data.len() == b.data.len(),
        "invalid image dimensions"
    );
    let shader = gpu.shader("diffuse difference", include_str!("pixels.wgsl"));
    let mut sums = [0u64; 4];
    for (left, right) in a
        .data
        .chunks(4 * 1024 * 1024)
        .zip(b.data.chunks(4 * 1024 * 1024))
    {
        let blocks = (left.len() / 4).div_ceil(128);
        let left = gpu.storage_buffer("ours RGBA8", left);
        let right = gpu.storage_buffer("reference RGBA8", right);
        let output = gpu.storage_buffer("channel block sums", &vec![[0u32; 4]; blocks]);
        gpu.dispatch(
            &shader,
            "difference",
            &[
                left.as_entire_binding(),
                right.as_entire_binding(),
                output.as_entire_binding(),
            ],
            ((blocks as u32).div_ceil(64), 1, 1),
        );
        for block in gpu.read_buffer::<[u32; 4]>(&output)? {
            for i in 0..4 {
                sums[i] += u64::from(block[i]);
            }
        }
    }
    let pixels = f64::from(a.width) * f64::from(a.height);
    let channels = sums.map(|x| x as f64 / (255.0 * pixels));
    let mean = channels.iter().sum::<f64>() / 4.0;
    let passed = mean < 8.0 / 255.0;
    Ok((
        json!({"dimensions":dims,"mean_absolute_rgba":channels,"mean_absolute":mean,"passed":passed}),
        passed,
    ))
}

/// Composites `layer` over `base` on the RTX (straight alpha).
fn over(gpu: &Gpu, base: &mut Rgba8Image, layer: &Rgba8Image) -> Result<()> {
    ensure!(
        (base.width, base.height) == (layer.width, layer.height),
        "layer size {}x{} differs from {}x{}",
        layer.width,
        layer.height,
        base.width,
        base.height
    );
    let shader = gpu.shader("alpha over", include_str!("over.wgsl"));
    let pixels: Vec<u32> = bytemuck::pod_collect_to_vec(&base.data);
    let top: Vec<u32> = bytemuck::pod_collect_to_vec(&layer.data);
    let dst = gpu.storage_buffer("base RGBA8", &pixels);
    let src = gpu.storage_buffer("layer RGBA8", &top);
    let groups = (pixels.len() as u32).div_ceil(64);
    gpu.dispatch(
        &shader,
        "over",
        &[dst.as_entire_binding(), src.as_entire_binding()],
        (groups.min(65535), groups.div_ceil(65535), 1),
    );
    let out = gpu.read_buffer::<u32>(&dst)?;
    base.data = bytemuck::cast_slice(&out).to_vec();
    Ok(())
}

pub fn run(opts: &Options) -> Result<Value> {
    ensure!(
        crate::sims::extension(&opts.reference) == "obj",
        "reference must be an OBJ"
    );
    let a = geometry(&opts.ours)?;
    let b = geometry(&opts.reference)?;
    let ab = a.bounds()?;
    let bb = b.bounds()?;
    let gpu = crate::gpu()?;
    let distances = nearest(&gpu, &a, &b, bb)?;
    let mean = distances.iter().map(|&v| f64::from(v)).sum::<f64>() / distances.len() as f64;
    let max = distances.into_iter().fold(0.0, f32::max);
    let bbox_delta = ab
        .iter()
        .flatten()
        .zip(bb.iter().flatten())
        .map(|(&x, &y)| (x - y).abs())
        .fold(0.0, f32::max);
    let (textures, texture_ok) = match opts.textures.as_slice() {
        [] => (Value::Null, true),
        [a, b] => {
            let mut ours = ts4_image::read_png(a)?;
            for layer in &opts.over {
                over(&gpu, &mut ours, &ts4_image::read_png(layer)?)
                    .with_context(|| format!("layer {}", layer.display()))?;
            }
            texture_difference(&gpu, &ours, &ts4_image::read_png(b)?)?
        }
        _ => bail!("--textures needs two PNG files"),
    };
    let passed = a.points.len() == b.points.len()
        && a.faces == b.faces
        && bbox_delta <= 0.001
        && mean < 0.001
        && texture_ok;
    Ok(
        json!({"ours":{"vertices":a.points.len(),"faces":a.faces,"bounds_m":ab},
        "reference":{"vertices":b.points.len(),"faces":b.faces,"bounds_m":bb},"max_bounds_delta_m":bbox_delta,
        "mean_nearest_m":mean,"max_nearest_m":max,"textures":textures,"passed":passed}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glb_strided_positions_and_node_transforms() {
        let doc = json!({
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"children":[1],"translation":[2,0,0]},{"mesh":0,"translation":[0,1,0]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
            "buffers":[{"byteLength":48}],
            "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":48,"byteStride":16,"target":34962}],
            "accessors":[{"bufferView":0,"byteOffset":4,"componentType":5126,"count":3,"type":"VEC3",
                "min":[0,0,0],"max":[1,1,0]}]
        });
        let mut json = serde_json::to_vec(&doc).unwrap();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let coords = [[99f32, 0., 0., 0.], [99., 1., 0., 0.], [99., 0., 1., 0.]];
        let data: Vec<_> = coords
            .into_iter()
            .flatten()
            .flat_map(f32::to_le_bytes)
            .collect();
        let mut bytes = b"glTF".to_vec();
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(((28 + json.len() + data.len()) as u32).to_le_bytes());
        bytes.extend((json.len() as u32).to_le_bytes());
        bytes.extend(b"JSON");
        bytes.extend(json);
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(b"BIN\0");
        bytes.extend(data);
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("triangle.glb");
        std::fs::write(&file, bytes).unwrap();
        let geo = glb(&file).unwrap();
        assert_eq!(geo.faces, 1);
        assert_eq!(geo.bounds().unwrap(), [[2., 1., 0.], [3., 2., 0.]]);
    }
    #[test]
    fn obj_indices_comments_and_quads() {
        let input = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf -4/1/1 -3//1 -2 -1 # quad\n";
        let mesh = obj(&input[..]).unwrap();
        assert_eq!((mesh.points.len(), mesh.faces), (4, 2));
        for bad in [
            "v NaN 0 0",
            "v 0 0",
            "v 0 0 0\nf 1 2 3",
            "f 0 -1 -2",
            "f 1 2",
        ] {
            assert!(obj(bad.as_bytes()).is_err(), "{bad}");
        }
    }
    #[test]
    fn gpu_grid_and_pixels_match_cpu() {
        let gpu = crate::gpu().unwrap();
        let mut reference = Geometry::default();
        for i in 0..80 {
            reference
                .push(Vec3::new(i as f32 * 0.01, (i % 3) as f32 * 0.2, 0.0))
                .unwrap();
        }
        let mut q = Geometry::default();
        for x in [-1.0, 0.0, 0.215, 0.31, 0.99, 3.0] {
            q.push(Vec3::new(x, 0.35, 0.1)).unwrap();
        }
        let distances = nearest(&gpu, &q, &reference, reference.bounds().unwrap()).unwrap();
        for (p, d) in q.points.iter().zip(distances) {
            let expected = reference
                .points
                .iter()
                .map(|r| (0..3).map(|i| (p[i] - r[i]).powi(2)).sum::<f32>().sqrt())
                .fold(f32::INFINITY, f32::min);
            assert!((d - expected).abs() < 1e-5);
        }
        let a = Rgba8Image::new(129, 1, [255, 20, 0, 0]);
        let b = Rgba8Image::new(129, 1, [0, 19, 0, 8]);
        let (diff, passed) = texture_difference(&gpu, &a, &b).unwrap();
        assert!(!passed);
        for (i, expected) in [1.0, 1.0 / 255.0, 0.0, 8.0 / 255.0].into_iter().enumerate() {
            assert!((diff["mean_absolute_rgba"][i].as_f64().unwrap() - expected).abs() < 1e-9);
        }
    }
}
