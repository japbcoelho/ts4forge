//! Streaming glTF 2.0 binary animation writer. Existing buffer offsets are
//! preserved. Each new JSON array and the BIN payload have their own spool,
//! so the memory needed by new animations is bounded by one clip.
use crate::{AnimSampler, Clip, ClipInfo, Result, SampledClip, parse_clip};
use anyhow::{Context, ensure};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use tempfile::{NamedTempFile, tempfile_in};
use ts4_mesh::Rig;

pub(crate) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
fn word(r: &mut impl Read) -> Result<u32> {
    let mut data = [0; 4];
    r.read_exact(&mut data)?;
    Ok(u32::from_le_bytes(data))
}
const JSON: u32 = 0x4e4f534a;
const BIN: u32 = 0x004e4942;

struct Array {
    data: BufWriter<File>,
    count: usize,
}
impl Array {
    fn new(dir: &Path, existing: Option<Value>) -> Result<Self> {
        let mut a = Self {
            data: BufWriter::new(tempfile_in(dir)?),
            count: 0,
        };
        if let Some(value) = existing {
            for item in value.as_array().context("invalid glTF array")? {
                a.push(item)?;
            }
        }
        Ok(a)
    }
    fn push(&mut self, v: &Value) -> Result<usize> {
        let idx = self.count;
        if idx > 0 {
            self.data.write_all(b",")?;
        }
        serde_json::to_writer(&mut self.data, v)?;
        self.count += 1;
        Ok(idx)
    }
    fn write(&mut self, w: &mut impl Write, key: &str) -> Result<()> {
        if self.count > 0 {
            write!(w, ",\"{key}\":[")?;
            self.data.flush()?;
            self.data.get_mut().rewind()?;
            io::copy(self.data.get_mut(), w)?;
            w.write_all(b"]")?;
        }
        Ok(())
    }
}

/// Open once per export, push batches, then atomically replace the destination
/// on finish. An error during push invalidates this writer.
pub struct AnimationWriter {
    path: PathBuf,
    doc: Value,
    nodes: Vec<usize>,
    bin: BufWriter<File>,
    length: u64,
    acc: Array,
    views: Array,
    animations: Array,
    times: HashMap<(u32, u32, bool), usize>,
    constants: HashMap<([u32; 4], usize, usize), usize>,
    failed: bool,
}

impl AnimationWriter {
    fn new(path: &Path, mut doc: Value, nodes: Vec<usize>) -> Result<Self> {
        let dir = parent(path);
        let obj = doc.as_object_mut().context("invalid glTF document")?;
        let acc = Array::new(dir, obj.remove("accessors"))?;
        let views = Array::new(dir, obj.remove("bufferViews"))?;
        let animations = Array::new(dir, obj.remove("animations"))?;
        Ok(Self {
            path: path.into(),
            doc,
            nodes,
            bin: BufWriter::new(tempfile_in(dir)?),
            length: 0,
            acc,
            views,
            animations,
            times: HashMap::new(),
            constants: HashMap::new(),
            failed: false,
        })
    }
    /// Use ts4-export's skin joint palette, which follows rig bone order.
    pub fn append(path: &Path) -> Result<Self> {
        Self::open(path, None)
    }
    /// Resolve the supplied rig's bone names among skin joints. Use this when
    /// another producer may reorder its joints relative to the source rig.
    pub fn append_with_rig(path: &Path, rig: &Rig) -> Result<Self> {
        Self::open(path, Some(rig))
    }
    fn open(path: &Path, rig: Option<&Rig>) -> Result<Self> {
        let mut r = BufReader::new(File::open(path)?);
        let length = r.get_ref().metadata()?.len();
        ensure!(
            word(&mut r)? == 0x46546c67 && word(&mut r)? == 2 && u64::from(word(&mut r)?) == length,
            "invalid GLB header"
        );
        let json_len = word(&mut r)? as u64;
        ensure!(
            word(&mut r)? == JSON && json_len % 4 == 0 && 20 + json_len <= length,
            "invalid GLB JSON"
        );
        let doc: Value = serde_json::from_reader((&mut r).take(json_len))?;
        let buffers = doc["buffers"].as_array();
        ensure!(
            buffers.is_none_or(|b| b.is_empty() || (b.len() == 1 && b[0].get("uri").is_none())),
            "expected an embedded GLB buffer"
        );
        let declared = doc
            .pointer("/buffers/0/byteLength")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let scene_nodes = doc["nodes"].as_array().context("missing GLB nodes")?;
        let joints = doc
            .pointer("/skins/0/joints")
            .and_then(Value::as_array)
            .context("missing GLB skeleton")?;
        let mut nodes = Vec::with_capacity(joints.len());
        let mut names = HashMap::new();
        for j in joints {
            let idx = usize::try_from(j.as_u64().context("invalid joint index")?)?;
            let node = scene_nodes.get(idx).context("missing joint node")?;
            let name = node["name"].as_str().context("unnamed joint")?;
            ensure!(
                node.get("matrix").is_none(),
                "animated joint {name} needs local TRS"
            );
            ensure!(names.insert(name, idx).is_none(), "duplicate joint {name}");
            nodes.push(idx);
        }
        if let Some(rig) = rig {
            nodes = rig
                .bones
                .iter()
                .map(|b| {
                    names
                        .get(b.name.as_str())
                        .copied()
                        .with_context(|| format!("missing GLB bone {}", b.name))
                })
                .collect::<Result<_>>()?;
        }
        let mut out = Self::new(path, doc, nodes)?;
        if 20 + json_len < length {
            let size = word(&mut r)? as u64;
            ensure!(
                word(&mut r)? == BIN
                    && size % 4 == 0
                    && 28 + json_len + size == length
                    && (declared..=declared.saturating_add(3)).contains(&size),
                "invalid GLB BIN length"
            );
            ensure!(
                io::copy(&mut r.take(size), &mut out.bin)? == size,
                "truncated GLB BIN"
            );
            out.length = size;
        } else {
            ensure!(declared == 0, "missing GLB BIN");
        }
        Ok(out)
    }
    pub fn armature(path: &Path, rig: &Rig) -> Result<Self> {
        ensure!(!rig.bones.is_empty(), "empty armature");
        let mut nodes = Vec::new();
        let mut roots = Vec::new();
        let mut children = vec![vec![]; rig.bones.len()];
        for (i, b) in rig.bones.iter().enumerate() {
            if let Some(p) = b.parent {
                children.get_mut(p).context("invalid bone parent")?.push(i);
            } else {
                roots.push(i);
            }
            ensure!(
                b.position.is_finite()
                    && b.scale.is_finite()
                    && b.rotation.is_finite()
                    && b.rotation.length_squared() > 0.,
                "invalid rest pose"
            );
            nodes.push(json!({"name":b.name,"translation":b.position.to_array(),"rotation":b.rotation.normalize().to_array(),"scale":b.scale.to_array()}));
        }
        let mut stack = roots.clone();
        let mut count = 0;
        while let Some(i) = stack.pop() {
            count += 1;
            stack.extend_from_slice(&children[i]);
        }
        ensure!(count == nodes.len(), "cycle in rig");
        for (i, kids) in children
            .into_iter()
            .enumerate()
            .filter(|(_, c)| !c.is_empty())
        {
            nodes[i]["children"] = json!(kids);
        }
        let joints: Vec<usize> = (0..nodes.len()).collect();
        let root = if roots.len() == 1 {
            roots[0]
        } else {
            nodes.push(json!({"name":"Armature","children":roots}));
            nodes.len() - 1
        };
        Self::new(
            path,
            json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[root]}],
            "nodes":nodes,"skins":[{"name":"Rig","skeleton":root,"joints":joints}]}),
            joints,
        )
    }
    fn accessor(
        &mut self,
        offset: u64,
        count: usize,
        format: &str,
        range: Option<f32>,
    ) -> Result<usize> {
        let view = self
            .views
            .push(&json!({"buffer":0,"byteOffset":offset,"byteLength":self.length-offset}))?;
        let mut a = json!({"bufferView":view,"componentType":5126,"count":count,"type":format});
        if let Some(end) = range {
            a["min"] = json!([0.]);
            a["max"] = json!([end]);
        }
        self.acc.push(&a)
    }
    fn write_floats<const N: usize>(&mut self, values: &[[f32; N]]) -> Result<()> {
        let bytes = (values.len() as u64) * 4 * (N as u64);
        ensure!(
            self.length + bytes <= u32::MAX as u64,
            "GLB exceeds 32-bit BIN length"
        );
        #[cfg(target_endian = "little")]
        self.bin
            .write_all(bytemuck::cast_slice(values.as_flattened()))?;
        #[cfg(target_endian = "big")]
        for v in values.as_flattened() {
            self.bin.write_all(&v.to_le_bytes())?;
        }
        self.length += bytes;
        Ok(())
    }
    fn timeline(&mut self, clip: &SampledClip, constant: bool) -> Result<usize> {
        let n = clip.frame_count;
        let k = (n, clip.fps.to_bits(), constant);
        if let Some(&i) = self.times.get(&k) {
            return Ok(i);
        }
        let p = self.length;
        let end = (n - 1) as f32 / clip.fps;
        ensure!(end.is_finite(), "invalid sample times");
        let count = if constant && n > 1 {
            self.write_floats(&[[0.], [end]])?;
            2
        } else {
            for i in 0..n {
                self.write_floats(&[[i as f32 / clip.fps]])?;
            }
            n as usize
        };
        let idx = self.accessor(p, count, "SCALAR", Some(end))?;
        self.times.insert(k, idx);
        Ok(idx)
    }
    fn curve<const N: usize>(
        &mut self,
        clip: &SampledClip,
        values: &[[f32; N]],
    ) -> Result<(usize, usize)> {
        ensure!(
            values.len() == clip.frame_count as usize
                && values.iter().flatten().all(|v| v.is_finite()),
            "invalid curve length or value"
        );
        let constant = values.iter().all(|v| *v == values[0]);
        let input = self.timeline(clip, constant)?;
        let format = if N == 3 { "VEC3" } else { "VEC4" };
        let start = self.length;
        let output = if constant {
            let count = values.len().min(2);
            let mut bits = [0; 4];
            for (i, v) in values[0].iter().enumerate() {
                bits[i] = v.to_bits();
            }
            let k = (bits, N, count);
            if let Some(&i) = self.constants.get(&k) {
                i
            } else {
                self.write_floats(&values[..count])?;
                let i = self.accessor(start, count, format, None)?;
                self.constants.insert(k, i);
                i
            }
        } else {
            self.write_floats(values)?;
            self.accessor(start, values.len(), format, None)?
        };
        Ok((input, output))
    }
    pub fn push(&mut self, clip: &SampledClip) -> Result<()> {
        self.push_curves(clip, None)
    }

    fn keyed_curve<const N: usize>(
        &mut self,
        clip: &SampledClip,
        values: &[[f32; N]],
        keys: Option<&[(f32, [f32; N])]>,
    ) -> Result<Option<(usize, usize)>> {
        let Some(keys) = keys else {
            return self.curve(clip, values).map(Some);
        };
        if keys.is_empty() {
            return Ok(None);
        }
        if keys.len() + 2 >= values.len() || values.iter().all(|v| *v == values[0]) {
            return self.curve(clip, values).map(Some);
        }
        // For a source curve on the sample grid, glTF's LINEAR mode
        // reconstructs intermediate samples (slerp for rotation). Retain the
        // end poses even if a source curve starts late or ends early.
        let last = clip.frame_count - 1;
        let mut frames = vec![0];
        for &(time, _) in keys {
            let tick = time * clip.fps;
            let nearest = tick.round();
            if (tick - nearest).abs() > 4. * f32::EPSILON * tick.max(1.) || nearest > last as f32 {
                return self.curve(clip, values).map(Some);
            }
            let frame = nearest as u32;
            if frame != *frames.last().unwrap() {
                frames.push(frame);
            }
        }
        if frames.last() != Some(&last) {
            frames.push(last);
        }
        let start = self.length;
        let times: Vec<_> = frames.iter().map(|&f| [f as f32 / clip.fps]).collect();
        self.write_floats(&times)?;
        let input = self.accessor(start, times.len(), "SCALAR", Some(last as f32 / clip.fps))?;
        let start = self.length;
        let knots: Vec<_> = frames.iter().map(|&f| values[f as usize]).collect();
        self.write_floats(&knots)?;
        let output = self.accessor(
            start,
            knots.len(),
            if N == 3 { "VEC3" } else { "VEC4" },
            None,
        )?;
        Ok(Some((input, output)))
    }
    fn push_curves(&mut self, clip: &SampledClip, source: Option<(&Clip, &Rig)>) -> Result<()> {
        ensure!(!self.failed, "writer previously failed");
        self.failed = true;
        ensure!(
            clip.frame_count > 0
                && clip.fps.is_finite()
                && clip.fps > 0.
                && !clip.channels.is_empty(),
            "empty or invalid animation {}",
            clip.name
        );
        let mut channels = vec![];
        let mut samplers = vec![];
        let mut seen = HashSet::new();
        let tracks: HashMap<_, _> = source
            .into_iter()
            .flat_map(|(c, _)| &c.tracks)
            .map(|t| (t.bone_hash, t))
            .collect();
        for (joint, t, r, s) in &clip.channels {
            let node = *self
                .nodes
                .get(*joint)
                .context("animation bone outside rig")?;
            ensure!(seen.insert(node), "duplicate animated bone");
            let src = source.and_then(|(_, rig)| {
                tracks
                    .get(&rig.bones[*joint].hash)
                    .or_else(|| tracks.get(&crate::sampler::LOCOMOTION))
            });
            for (path, pair) in [
                (
                    "translation",
                    self.keyed_curve(clip, t, src.map(|v| v.translations.as_slice()))?,
                ),
                (
                    "rotation",
                    self.keyed_curve(clip, r, src.map(|v| v.rotations.as_slice()))?,
                ),
                (
                    "scale",
                    self.keyed_curve(clip, s, src.map(|v| v.scales.as_slice()))?,
                ),
            ] {
                let Some((input, output)) = pair else {
                    continue;
                };
                channels.push(json!({"sampler":samplers.len(),"target":{"node":node,"path":path}}));
                samplers.push(json!({"input":input,"output":output,"interpolation":"LINEAR"}));
            }
        }
        self.animations
            .push(&json!({"name":clip.name,"channels":channels,"samplers":samplers}))?;
        self.failed = false;
        Ok(())
    }
    /// Decode the selection in catalog order, sample batches on the RTX and
    /// publish once. Consumes the writer so a failing clip cannot publish a
    /// partial selection.
    pub fn write_catalog(
        self,
        index: &ts4_dbpf::ContentIndex,
        selection: &[&ClipInfo],
        rig: &Rig,
        sampler: &AnimSampler,
        fps: f32,
    ) -> Result<usize> {
        let requests: Vec<ClipRequest> = selection
            .iter()
            .map(|info| ClipRequest::whole(info))
            .collect();
        self.write_requests(index, &requests, rig, sampler, fps)
    }
    /// Like `write_catalog`, but each request may rename the clip and keep only some bones
    /// (e.g. a face-only copy of a full-body expression).
    pub fn write_requests(
        mut self,
        index: &ts4_dbpf::ContentIndex,
        selection: &[ClipRequest],
        rig: &Rig,
        sampler: &AnimSampler,
        fps: f32,
    ) -> Result<usize> {
        ensure!(fps.is_finite() && fps > 0., "invalid sampling rate");
        let mut batch = Vec::new();
        let mut cost = 0usize;
        let flush = |writer: &mut Self, batch: &mut Vec<Clip>| -> Result<()> {
            for (sample, source) in sampler
                .sample(batch, rig, fps)?
                .into_iter()
                .zip(batch.iter())
            {
                writer
                    .push_curves(&sample, Some((source, rig)))
                    .with_context(|| {
                        format!("export {} ({})", source.info.name, source.info.key)
                    })?;
            }
            batch.clear();
            Ok(())
        };
        for request in selection {
            let info = request.info;
            let bytes = index
                .get(&info.key)?
                .with_context(|| format!("missing CLIP {}", info.key))?;
            let mut clip = parse_clip(info.key, &bytes)
                .with_context(|| format!("decode {} ({})", info.name, info.key))?;
            if let Some(bones) = &request.bones {
                clip.tracks.retain(|t| bones.contains(&t.bone_hash));
            }
            if let Some(name) = &request.name {
                clip.info.name = name.clone();
            }
            let frames = (clip.info.duration * fps).ceil() as usize;
            let estimate = frames
                .saturating_add(1)
                .saturating_mul(clip.tracks.len())
                .saturating_mul(40)
                .saturating_add(bytes.len().saturating_mul(4));
            if !batch.is_empty()
                && (cost.saturating_add(estimate) > 32 * 1024 * 1024 || batch.len() >= 32)
            {
                flush(&mut self, &mut batch)?;
                cost = 0;
            }
            batch.push(clip);
            cost = cost.saturating_add(estimate);
        }
        flush(&mut self, &mut batch)?;
        self.finish()?;
        Ok(selection.len())
    }
    pub fn finish(mut self) -> Result<()> {
        ensure!(!self.failed, "cannot finish failed animation writer");
        if self.length > 0 {
            if self.doc.pointer("/buffers/0").is_some() {
                self.doc["buffers"][0]["byteLength"] = json!(self.length);
            } else {
                self.doc["buffers"] = json!([{"byteLength":self.length}]);
            }
        }
        let mut file = NamedTempFile::new_in(parent(&self.path))?;
        let mut w = BufWriter::new(file.as_file_mut());
        w.write_all(b"glTF")?;
        w.write_all(&2u32.to_le_bytes())?;
        w.write_all(&[0; 8])?;
        w.write_all(&JSON.to_le_bytes())?;
        w.write_all(b"{")?;
        let body = self.doc.as_object().context("invalid glTF JSON")?;
        ensure!(body.contains_key("asset"), "missing asset declaration");
        for (i, (k, v)) in body.iter().enumerate() {
            if i > 0 {
                w.write_all(b",")?;
            }
            serde_json::to_writer(&mut w, k)?;
            w.write_all(b":")?;
            serde_json::to_writer(&mut w, v)?;
        }
        self.views.write(&mut w, "bufferViews")?;
        self.acc.write(&mut w, "accessors")?;
        self.animations.write(&mut w, "animations")?;
        w.write_all(b"}")?;
        let end = w.stream_position()?;
        let pad = (4 - end % 4) % 4;
        w.write_all(&b"   "[..pad as usize])?;
        let json_len = u32::try_from(end + pad - 20)?;
        let total = u32::try_from(end + pad + if self.length == 0 { 0 } else { 8 + self.length })
            .context("animations exceed the GLB 32-bit file length")?;
        if self.length > 0 {
            w.write_all(&u32::try_from(self.length)?.to_le_bytes())?;
            w.write_all(&BIN.to_le_bytes())?;
            self.bin.flush()?;
            self.bin.get_mut().rewind()?;
            ensure!(
                io::copy(self.bin.get_mut(), &mut w)? == self.length,
                "incomplete animation spool"
            );
        }
        w.seek(SeekFrom::Start(8))?;
        w.write_all(&total.to_le_bytes())?;
        w.write_all(&json_len.to_le_bytes())?;
        w.flush()?;
        drop(w);
        file.persist(&self.path)?;
        Ok(())
    }
}

pub fn append_to_glb(glb: &Path, clips: &[SampledClip]) -> Result<()> {
    if clips.is_empty() {
        return Ok(());
    }
    let mut w = AnimationWriter::append(glb)?;
    for c in clips {
        w.push(c)?;
    }
    w.finish()
}
pub fn write_animation_glb(path: &Path, rig: &Rig, clips: &[SampledClip]) -> Result<()> {
    let mut w = AnimationWriter::armature(path, rig)?;
    for c in clips {
        w.push(c)?;
    }
    w.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};
    use ts4_mesh::Bone;

    #[test]
    fn native_grid_keeps_knots_and_off_grid_keeps_samples() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("knots.glb");
        let rig = Rig {
            bones: vec![Bone {
                name: "joint".into(),
                hash: 42,
                parent: None,
                position: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            }],
        };
        let mut w = AnimationWriter::armature(&path, &rig)?;
        let clip = SampledClip {
            name: "knots".into(),
            fps: 10.,
            frame_count: 11,
            channels: vec![],
        };
        let values: Vec<_> = (0..11).map(|i| [i as f32; 3]).collect();
        let on_grid = [(0., [0.; 3]), (0.5, [5.; 3]), (1., [10.; 3])];
        let off_grid = [(0., [0.; 3]), (0.55, [5.; 3]), (1., [10.; 3])];
        let (a, b) = w.keyed_curve(&clip, &values, Some(&on_grid))?.unwrap();
        let (c, d) = w.keyed_curve(&clip, &values, Some(&off_grid))?.unwrap();
        w.finish()?;
        let data = std::fs::read(path)?;
        let n = u32::from_le_bytes(data[12..16].try_into()?) as usize;
        let doc: Value = serde_json::from_slice(&data[20..20 + n])?;
        for idx in [a, b] {
            assert_eq!(doc["accessors"][idx]["count"], 3);
        }
        for idx in [c, d] {
            assert_eq!(doc["accessors"][idx]["count"], 11);
        }
        let bin = &data[28 + n..];
        let read = |index: usize, key: usize| {
            let view = doc["accessors"][index]["bufferView"].as_u64().unwrap() as usize;
            let pos = doc["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize + key * 4;
            f32::from_le_bytes(bin[pos..pos + 4].try_into().unwrap())
        };
        assert_eq!(read(a, 1), 0.5);
        assert_eq!(read(b, 3), 5.);
        Ok(())
    }
}

/// One clip to write: the catalog entry, an optional new animation name and an optional set of
/// bone hashes to keep (all bones when `None`).
#[derive(Clone, Debug)]
pub struct ClipRequest<'a> {
    pub info: &'a ClipInfo,
    pub name: Option<String>,
    pub bones: Option<std::collections::HashSet<u32>>,
}

impl<'a> ClipRequest<'a> {
    pub fn whole(info: &'a ClipInfo) -> Self {
        Self {
            info,
            name: None,
            bones: None,
        }
    }
}

/// Hashes of `bone` and every bone below it in the rig (e.g. `b__Head__` for face-only clips).
pub fn subtree_hashes(rig: &Rig, bone: &str) -> std::collections::HashSet<u32> {
    let mut keep = std::collections::HashSet::new();
    let Some(root) = rig
        .bones
        .iter()
        .position(|b| b.name.eq_ignore_ascii_case(bone))
    else {
        return keep;
    };
    for (i, b) in rig.bones.iter().enumerate() {
        let mut at = Some(i);
        while let Some(j) = at {
            if j == root {
                keep.insert(b.hash);
                break;
            }
            at = rig.bones[j].parent;
        }
    }
    keep
}
