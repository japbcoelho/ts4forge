//! Game mesh reader and writer. Field order and version gates follow TS4SimRipper GEOM.cs.
use crate::binary::Reader;
use crate::{Geom, Result, SeamStitch, ShaderParam, SlotRay, UvStitch, Vertex};
use anyhow::{Context, bail, ensure};
use glam::Vec3;
use ts4_types::ResourceKey;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeometryState {
    pub state: u32,
    /// Offset into the flat array of face indices (three per triangle).
    pub start_index: u32,
    pub min_vertex_index: u32,
    pub vertex_count: u32,
    pub primitive_count: u32,
}

/// Encoding details retained across edits, including unknown vertex streams.
#[derive(Clone, Debug, PartialEq)]
pub struct GeomLayout {
    prefix: Vec<u8>,
    size_field: usize,
    elements: Vec<Element>,
    submeshes: u32,
    face_width: u8,
    material: Vec<u8>,
    has_key_table: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Element {
    usage: u32,
    kind: u32,
    width: u8,
    raw: Option<Vec<u8>>,
}

impl Element {
    fn new(usage: u32, kind: u32, width: u8) -> Self {
        Self {
            usage,
            kind,
            width,
            raw: None,
        }
    }

    fn read_vertex(&mut self, r: &mut Reader<'_>, v: &mut Vertex) -> Result<()> {
        let mut field = Reader::new(r.take(usize::from(self.width))?);
        if let Some(raw) = &mut self.raw {
            raw.extend_from_slice(field.rest);
            return Ok(());
        }
        match self.usage {
            1 => v.position = field.v3()?,
            2 => v.normal = field.v3()?,
            3 => v.uv.push(field.v2()?),
            4 => v.bone_indices = field.array()?,
            5 if self.kind == 1 => {
                for w in &mut v.bone_weights {
                    *w = field.f32()?;
                }
            }
            5 if self.kind == 2 => {
                v.bone_weights = field.array::<4>()?.map(|w| f32::from(w) / 255.0)
            }
            6 => v.tangent = Some(field.v3()?),
            7 => v.color = Some(field.array()?),
            10 => v.id = Some(field.u32()?),
            _ => bail!("unsupported vertex encoding {}:{}", self.usage, self.kind),
        }
        ensure!(
            field.rest.is_empty(),
            "unexpected width {} for GEOM element {}",
            self.width,
            self.usage
        );
        Ok(())
    }

    fn write_vertex(
        &self,
        out: &mut Vec<u8>,
        index: usize,
        v: &Vertex,
        uv: &mut usize,
    ) -> Result<()> {
        if let Some(raw) = &self.raw {
            let w = self.width as usize;
            out.extend_from_slice(
                raw.get(index * w..index * w + w)
                    .context("missing opaque vertex field")?,
            );
            return Ok(());
        }
        match self.usage {
            1 => floats(out, v.position.to_array()),
            2 => floats(out, v.normal.to_array()),
            3 => {
                floats(
                    out,
                    v.uv.get(*uv).context("missing GEOM UV set")?.to_array(),
                );
                *uv += 1;
            }
            4 => out.extend(v.bone_indices),
            5 if self.kind == 1 => floats(out, v.bone_weights),
            5 => {
                for w in v.bone_weights {
                    let byte = (w * 255.0).round() as u8;
                    ensure!(
                        f32::from(byte) / 255.0 == w,
                        "weight {w} needs a floating-point vertex stream"
                    );
                    out.push(byte);
                }
            }
            6 => floats(out, v.tangent.context("missing GEOM tangent")?.to_array()),
            7 => out.extend(v.color.context("missing GEOM vertex color")?),
            10 => word(out, v.id.context("missing GEOM vertex ID")?),
            _ => bail!("cannot write GEOM element {}", self.usage),
        }
        Ok(())
    }
}

fn floats<const N: usize>(buf: &mut Vec<u8>, values: [f32; N]) {
    for v in values {
        buf.extend(v.to_le_bytes());
    }
}
fn word(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_le_bytes());
}
fn count(out: &mut Vec<u8>, n: usize) -> Result<()> {
    word(out, n.try_into()?);
    Ok(())
}
fn patch(out: &mut [u8], pos: usize, n: usize) -> Result<()> {
    out[pos..pos + 4].copy_from_slice(&u32::try_from(n)?.to_le_bytes());
    Ok(())
}
fn is_texture(kind: u32) -> bool {
    matches!(kind, 4 | 0x10004)
}

fn material_value(kind: u32, word: u32) -> f32 {
    match kind {
        1 => f32::from_bits(word),
        2 => word as i32 as f32,
        _ => word as f32,
    }
}

struct Parameter<'a> {
    hash: u32,
    kind: u32,
    data: &'a [u8],
}

fn material_fields(chunk: &[u8]) -> Result<Vec<Parameter<'_>>> {
    let mut r = Reader::new(chunk);
    ensure!(r.take(4)? == b"MTNF", "missing MTNF material tag");
    let _reserved = r.u32()?;
    let _size = r.u32()?;
    r.list(16, |r| {
        let hash = r.u32()?;
        let kind = r.u32()?;
        let count = r.u32()? as usize;
        let offset = r.u32()? as usize;
        let mut data = Reader::new(chunk.get(offset..).context("MTNF offset out of range")?);
        data.check_count(count, 4)?;
        Ok(Parameter {
            hash,
            kind,
            data: data.take(count * 4)?,
        })
    })
}

fn values(p: &Parameter<'_>, keys: &[ResourceKey]) -> ShaderParam {
    let words = p
        .data
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let texture = if is_texture(p.kind) {
        words
            .clone()
            .next()
            .and_then(|i| keys.get(i as usize))
            .copied()
    } else {
        None
    };
    ShaderParam {
        hash: p.hash,
        kind: p.kind,
        floats: if texture.is_some() {
            Vec::new()
        } else {
            words.map(|w| material_value(p.kind, w)).collect()
        },
        texture,
    }
}

fn encode_material(
    params: &[ShaderParam],
    keys: &[ResourceKey],
    original: &[u8],
) -> Result<Vec<u8>> {
    let old = if original.is_empty() {
        Vec::new()
    } else {
        material_fields(original)?
    };
    if !original.is_empty()
        && old.len() == params.len()
        && old.iter().zip(params).all(|(a, b)| {
            let p = values(a, keys);
            p.hash == b.hash
                && p.kind == b.kind
                && p.texture == b.texture
                && p.floats.len() == b.floats.len()
                && p.floats
                    .iter()
                    .zip(&b.floats)
                    .all(|(x, y)| x.to_bits() == y.to_bits())
        })
    {
        return Ok(original.to_vec());
    }
    let mut out = b"MTNF".to_vec();
    out.extend_from_slice(original.get(4..8).unwrap_or(&[0; 4]));
    word(&mut out, 0);
    count(&mut out, params.len())?;
    let mut data = Vec::new();
    let data_start = 16 + params.len() * 16;
    for (i, p) in params.iter().enumerate() {
        word(&mut out, p.hash);
        word(&mut out, p.kind);
        let source = old.get(i).filter(|o| o.hash == p.hash && o.kind == p.kind);
        let n = if p.texture.is_some() {
            ensure!(
                p.floats.is_empty() && is_texture(p.kind),
                "conflicting MTNF parameter values"
            );
            source.map_or(4, |o| o.data.len() / 4).max(1)
        } else {
            p.floats.len()
        };
        count(&mut out, n)?;
        count(&mut out, data_start + data.len())?;
        for j in 0..n {
            let v = p.floats.get(j).copied().unwrap_or(0.0);
            let raw = source
                .and_then(|s| s.data.get(j * 4..j * 4 + 4))
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()));
            let mut w = raw
                .filter(|w| {
                    p.texture.is_some() || material_value(p.kind, *w).to_bits() == v.to_bits()
                })
                .unwrap_or_else(|| match p.kind {
                    1 => v.to_bits(),
                    2 => v as i32 as u32,
                    _ => v as u32,
                });
            if j == 0
                && let Some(key) = p.texture
            {
                ensure!(
                    is_texture(p.kind),
                    "texture supplied for numeric MTNF field"
                );
                if keys.get(w as usize) != Some(&key) {
                    w = keys
                        .iter()
                        .position(|&k| k == key)
                        .context("texture missing from GEOM TGI table")?
                        .try_into()?;
                }
            }
            word(&mut data, w);
        }
    }
    patch(&mut out, 8, data.len())?;
    out.extend(data);
    Ok(out)
}

impl Geom {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut header = Reader::new(bytes);
        let _context = header.u32()?;
        let _public = header.u32()?;
        let _reserved = header.u32()?;
        let external = header.u32()? as usize;
        let objects = header.u32()?;
        ensure!(
            objects == 1,
            "expected one object in GEOM envelope, found {objects}"
        );
        header.check_count(external + 1, 16)?;
        header.take((1 + external) * 16)?;
        let start = header.u32()? as usize;
        let size_field = bytes.len() - header.rest.len();
        let _size = header.u32()?;
        ensure!(start >= size_field + 4, "GEOM overlaps container header");
        let mut r = Reader::new(bytes.get(start..).context("invalid GEOM offset")?);
        ensure!(r.take(4)? == b"GEOM", "invalid GEOM tag");
        let version = r.u32()?;
        ensure!(
            version == 5 || version >= 12,
            "unsupported GEOM version {version}"
        );
        let _key_offset = r.u32()?;
        let _key_size = r.u32()?;
        let shader = r.u32()?;
        let material = if shader == 0 {
            &[][..]
        } else {
            let n = r.u32()? as usize;
            r.take(n)?
        };
        let merge_group = r.u32()?;
        let sort_order = r.u32()?;
        let vertex_count = r.u32()? as usize;
        let mut seen = [false; 11];
        let mut elements = r.list(9, |r| {
            let mut e = Element::new(r.u32()?, r.u32()?, r.byte()?);
            let unknown = !matches!(e.usage, 1..=7 | 10);
            if unknown || (e.usage != 3 && seen[e.usage as usize]) {
                e.raw = Some(Vec::new());
            }
            if !unknown {
                seen[e.usage as usize] = true;
            }
            Ok(e)
        })?;
        if vertex_count != 0 {
            r.check_count(
                vertex_count,
                elements.iter().map(|e| usize::from(e.width)).sum(),
            )?;
        }
        let mut vertices = Vec::with_capacity(vertex_count);
        for _ in 0..vertex_count {
            let mut v = Vertex::default();
            for e in &mut elements {
                e.read_vertex(&mut r, &mut v)?;
            }
            vertices.push(v);
        }
        let submeshes = r.u32()?;
        let face_width = r.byte()?;
        ensure!(
            matches!(face_width, 1 | 2 | 4),
            "unsupported face index width {face_width}"
        );
        let points = r.count(face_width as usize)?;
        ensure!(points % 3 == 0, "incomplete GEOM triangle");
        let mut index = || -> Result<u32> {
            let i = match face_width {
                1 => u32::from(r.byte()?),
                2 => u32::from(r.u16()?),
                _ => r.u32()?,
            };
            ensure!(
                (i as usize) < vertex_count,
                "GEOM face references missing vertex {i}"
            );
            Ok(i)
        };
        let faces = (0..points / 3)
            .map(|_| Ok([index()?, index()?, index()?]))
            .collect::<Result<_>>()?;
        let mut mesh = Geom {
            version,
            shader,
            merge_group,
            sort_order,
            vertices,
            faces,
            ..Geom::default()
        };
        if version == 5 {
            mesh.skin_controller_index = r.u32()?;
        }
        if version >= 12 {
            mesh.uv_stitches = r.list(8, |r| {
                Ok(UvStitch {
                    index: r.u32()?,
                    coords: r.list(8, Reader::v2)?,
                })
            })?;
            if version >= 13 {
                mesh.seam_stitches = r.list(6, |r| {
                    Ok(SeamStitch {
                        index: r.u32()?,
                        vertex_id: r.u16()?,
                    })
                })?;
            }
            mesh.slot_rays = r.list(if version >= 14 { 66 } else { 63 }, |r| {
                let slot_bone = r.u32()?;
                let vertex_indices = [r.u16()?, r.u16()?, r.u16()?].map(|i| i32::from(i as i16));
                Ok(SlotRay {
                    slot_bone,
                    vertex_indices,
                    coordinates: r.v2()?,
                    distance: r.f32()?,
                    offset: r.v3()?,
                    average_position: r.v3()?,
                    orientation: r.quat()?,
                    pivot_bone: if version >= 14 {
                        r.u32()?
                    } else {
                        u32::from(r.byte()?)
                    },
                })
            })?;
        }
        mesh.bone_hashes = r.list(4, Reader::u32)?;
        if version >= 15 {
            mesh.geometry_states = r.list(20, |r| {
                Ok(GeometryState {
                    state: r.u32()?,
                    start_index: r.u32()?,
                    min_vertex_index: r.u32()?,
                    vertex_count: r.u32()?,
                    primitive_count: r.u32()?,
                })
            })?;
        }
        let has_key_table = !r.rest.is_empty();
        if has_key_table {
            mesh.tgi_list = r.list(16, Reader::tgi)?;
        }
        ensure!(r.rest.is_empty(), "unrecognized GEOM trailing data");
        if shader != 0 {
            mesh.shader_params = material_fields(material)?
                .iter()
                .map(|p| values(p, &mesh.tgi_list))
                .collect();
        }
        mesh.layout = Some(GeomLayout {
            prefix: bytes[..start].to_vec(),
            size_field,
            elements,
            submeshes,
            face_width,
            material: material.to_vec(),
            has_key_table,
        });
        Ok(mesh)
    }

    pub fn param_texture(&self, hash: u32) -> Option<ResourceKey> {
        self.shader_params.iter().find(|p| p.hash == hash)?.texture
    }

    pub fn write(&self) -> Result<Vec<u8>> {
        let version = self.version;
        ensure!(
            version == 5 || version >= 12,
            "unsupported GEOM version {version}"
        );
        ensure!(
            self.wide_bone_indices.is_empty(),
            "a merged palette with wide indices cannot be stored in one GEOM"
        );
        ensure!(
            version == 5 || self.skin_controller_index == 0,
            "skin controller index requires GEOM 5"
        );
        ensure!(
            version >= 12 || (self.slot_rays.is_empty() && self.uv_stitches.is_empty()),
            "stitches and slot rays require GEOM 12"
        );
        ensure!(
            version >= 13 || self.seam_stitches.is_empty(),
            "seam stitches require GEOM 13"
        );
        ensure!(
            version >= 15 || self.geometry_states.is_empty(),
            "geometry states require GEOM 15"
        );
        ensure!(
            self.shader != 0 || self.shader_params.is_empty(),
            "MTNF requires a shader"
        );

        let prior = self.layout.as_ref();
        let (mut out, size_field) = if let Some(layout) = prior {
            (layout.prefix.clone(), layout.size_field)
        } else {
            let mut header = Vec::new();
            for n in [3, 0, 0, 0, 1, 0, 0, 0, 0, 44, 0] {
                word(&mut header, n);
            }
            (header, 40)
        };
        let start = out.len();
        out.extend(b"GEOM");
        word(&mut out, version);
        word(&mut out, 0); // TGI offset, relative to the end of this field
        word(&mut out, 0); // TGI byte length
        word(&mut out, self.shader);
        if self.shader != 0 {
            let shader = encode_material(
                &self.shader_params,
                &self.tgi_list,
                prior.map_or(&[], |p| p.material.as_slice()),
            )?;
            count(&mut out, shader.len())?;
            out.extend(shader);
        }
        word(&mut out, self.merge_group);
        word(&mut out, self.sort_order);
        count(&mut out, self.vertices.len())?;
        let elements = self.encoding()?;
        count(&mut out, elements.len())?;
        for e in &elements {
            word(&mut out, e.usage);
            word(&mut out, e.kind);
            out.push(e.width);
        }
        for (i, v) in self.vertices.iter().enumerate() {
            let mut uv = 0;
            for e in &elements {
                e.write_vertex(&mut out, i, v, &mut uv)?;
            }
        }
        let max_index = self.faces.iter().flatten().max().copied().unwrap_or(0);
        let min_width = if max_index > u16::MAX as u32 {
            4
        } else if max_index > 255 {
            2
        } else {
            1
        };
        let face_width = prior.map_or(2, |p| p.face_width).max(min_width);
        word(&mut out, prior.map_or(1, |p| p.submeshes));
        out.push(face_width);
        count(&mut out, self.faces.len() * 3)?;
        for &i in self.faces.iter().flatten() {
            ensure!(
                (i as usize) < self.vertices.len(),
                "face index {i} out of bounds"
            );
            out.extend_from_slice(&i.to_le_bytes()[..usize::from(face_width)]);
        }
        if version == 5 {
            word(&mut out, self.skin_controller_index);
        }
        if version >= 12 {
            count(&mut out, self.uv_stitches.len())?;
            for stitch in &self.uv_stitches {
                word(&mut out, stitch.index);
                count(&mut out, stitch.coords.len())?;
                for c in &stitch.coords {
                    floats(&mut out, c.to_array());
                }
            }
            if version >= 13 {
                count(&mut out, self.seam_stitches.len())?;
                for s in &self.seam_stitches {
                    word(&mut out, s.index);
                    out.extend(s.vertex_id.to_le_bytes());
                }
            }
            count(&mut out, self.slot_rays.len())?;
            for s in &self.slot_rays {
                word(&mut out, s.slot_bone);
                for i in s.vertex_indices {
                    out.extend(i16::try_from(i)?.to_le_bytes());
                }
                floats(&mut out, s.coordinates.to_array());
                floats(&mut out, [s.distance]);
                floats(&mut out, s.offset.to_array());
                floats(&mut out, s.average_position.to_array());
                floats(&mut out, s.orientation.to_array());
                if version >= 14 {
                    word(&mut out, s.pivot_bone);
                } else {
                    out.push(u8::try_from(s.pivot_bone)?);
                }
            }
        }
        count(&mut out, self.bone_hashes.len())?;
        for &hash in &self.bone_hashes {
            word(&mut out, hash);
        }
        if version >= 15 {
            count(&mut out, self.geometry_states.len())?;
            for gs in &self.geometry_states {
                for n in [
                    gs.state,
                    gs.start_index,
                    gs.min_vertex_index,
                    gs.vertex_count,
                    gs.primitive_count,
                ] {
                    word(&mut out, n);
                }
            }
        }
        let table_start = out.len();
        if prior.is_none_or(|p| p.has_key_table) || !self.tgi_list.is_empty() {
            count(&mut out, self.tgi_list.len())?;
            for key in &self.tgi_list {
                word(&mut out, key.rtype);
                word(&mut out, key.group);
                out.extend(key.instance.to_le_bytes());
            }
        }
        let end = out.len();
        patch(&mut out, start + 8, table_start - (start + 12))?;
        patch(&mut out, start + 12, end - table_start)?;
        patch(&mut out, size_field, end - start)?;
        Ok(out)
    }

    fn encoding(&self) -> Result<Vec<Element>> {
        let mut elements = self
            .layout
            .as_ref()
            .map(|p| p.elements.clone())
            .unwrap_or_default();
        let Some(first) = self.vertices.first() else {
            return Ok(elements);
        };
        let uv_count = first.uv.len();
        let optional = (
            first.tangent.is_some(),
            first.color.is_some(),
            first.id.is_some(),
        );
        ensure!(
            self.vertices.iter().all(|v| v.uv.len() == uv_count
                && (v.tangent.is_some(), v.color.is_some(), v.id.is_some()) == optional),
            "vertices in one GEOM need the same UV, tangent, color and ID channels"
        );
        let mut existing_uv = 0;
        elements.retain(|e| match e.usage {
            3 => {
                existing_uv += 1;
                existing_uv <= uv_count
            }
            6 => optional.0,
            7 => optional.1,
            10 => optional.2,
            _ => true,
        });
        let needs_float = self
            .vertices
            .iter()
            .flat_map(|v| v.bone_weights)
            .any(|w| f32::from((w * 255.0).round() as u8) / 255.0 != w);
        let indices =
            self.layout.is_none() || self.vertices.iter().any(|v| v.bone_indices != [0; 4]);
        let weights =
            self.layout.is_none() || self.vertices.iter().any(|v| v.bone_weights != [0.0; 4]);
        let pos = self.layout.is_none() || self.vertices.iter().any(|v| v.position != Vec3::ZERO);
        let normals = self.layout.is_none() || self.vertices.iter().any(|v| v.normal != Vec3::ZERO);
        for (include, usage, kind, width) in [
            (pos, 1, 1, 12),
            (normals, 2, 1, 12),
            (indices, 4, 2, 4),
            (weights, 5, 2, 4),
            (optional.0, 6, 1, 12),
            (optional.1, 7, 3, 4),
            (optional.2, 10, 4, 4),
        ] {
            if include && !elements.iter().any(|e| e.usage == usage) {
                elements.push(Element::new(usage, kind, width));
            }
        }
        for _ in existing_uv..uv_count {
            elements.push(Element::new(3, 1, 8));
        }
        if needs_float {
            if let Some(e) = elements.iter_mut().find(|e| e.usage == 5) {
                e.kind = 1;
                e.width = 16;
            }
        }
        Ok(elements)
    }
}
