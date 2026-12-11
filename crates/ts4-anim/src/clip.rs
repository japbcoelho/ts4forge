//! TS4 CLIP, based on EA's Clip_0x6b20c4f3.bt and observations of base, delta
//! and EP04 resources, with additional actor names from EP11 and EP14.
//! TS4SimRipper's Proto/Animation.cs describes simulation
//! messages; the resource codec is a separate format.
//!
//! In wrappers 14 and 18 the duration is at byte 8, then the name and actor
//! namespace are length-prefixed strings starting at 56. Interaction metadata
//! and events precede a u32 byte length and the final "_pilC3S_" block.
//! Relative to that token: version 2 at 8, seconds/tick at 16, u16 tick count
//! at 20, channel and palette counts at 24/28 and offsets at 32/36.
//! Each 20-byte channel holds a relative frame offset, bone hash, float bias
//! and amplitude, u16 key count, encoding and subtarget. All numbers are LE.
//! Actual frame strides in these packages are 6 for F1 normalized, 10 for
//! palette XYZ, 8 for packed XYZ and 12 for 12-bit XYZW. In particular EA's
//! template adds padding to F1 and palette XYZ that is absent in these files.
//! Frame headers hold the u16 tick and flags (low four bits sign X/Y/Z/W).
//! Ordinary TRS channels carry parent-local transforms; IK slots and weights
//! are separate subtargets. They must never overwrite a local bone channel.

use super::{Clip, ClipInfo, Result, Track};
use anyhow::{Context, bail, ensure};
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;
use ts4_types::{Age, ResourceKey, Species, fnv::fnv32};

fn block(data: &[u8], pos: usize, len: usize) -> Result<&[u8]> {
    data.get(pos..)
        .and_then(|rest| rest.get(..len))
        .context("CLIP range outside resource")
}
fn u16_at(data: &[u8], pos: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(block(data, pos, 2)?.try_into()?))
}
fn u32_at(data: &[u8], pos: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(block(data, pos, 4)?.try_into()?))
}
fn float(data: &[u8], pos: usize) -> Result<f32> {
    let v = f32::from_bits(u32_at(data, pos)?);
    ensure!(v.is_finite(), "non-finite CLIP float at {pos}");
    Ok(v)
}
fn string<'a>(b: &'a [u8], pos: &mut usize) -> Result<&'a str> {
    let len = u32_at(b, *pos)? as usize;
    *pos += 4;
    let s = std::str::from_utf8(block(b, *pos, len)?)?.trim_end_matches('\0');
    *pos += len;
    Ok(s)
}

fn actor(prefix: &str, namespace: &str) -> (Species, Vec<Age>) {
    use Age::*;
    use Species::*;
    let actors: Vec<_> = prefix.split('2').collect();
    let slot = match namespace.to_ascii_lowercase().as_str() {
        "x" | "" => Some(0),
        "y" if actors.len() == 1 => Some(0),
        "y" => Some(1),
        "z" => Some(2),
        "w" => Some(3),
        _ => None,
    };
    let id = slot.and_then(|n| actors.get(n)).copied().unwrap_or("");
    match id {
        "a" | "au" | "af" | "am" => (Human, vec![Teen, YoungAdult, Adult, Elder]),
        "t" | "tf" | "tm" => (Human, vec![Teen]),
        "ya" | "yf" | "ym" => (Human, vec![YoungAdult]),
        "e" | "ef" | "em" => (Human, vec![Elder]),
        "c" | "cf" | "cm" | "cu" => (Human, vec![Child]),
        "p" | "pu" => (Human, vec![Toddler]),
        "i" | "iu" => (Human, vec![Infant]),
        "b" | "bu" => (Human, vec![Baby]),
        "ad" => (Dog, vec![Adult, Elder]),
        "ed" => (Dog, vec![Elder]),
        "cd" => (Dog, vec![Child]),
        "ac" => (Cat, vec![Adult, Elder]),
        "ec" => (Cat, vec![Elder]),
        "cc" => (Cat, vec![Child]),
        "al" => (LittleDog, vec![Adult, Elder]),
        "el" => (LittleDog, vec![Elder]),
        "cl" => (LittleDog, vec![Child]),
        "ax" => (Fox, vec![Adult, Elder]),
        "ah" => (Horse, vec![Adult, Elder]),
        "ch" => (Horse, vec![Child]),
        "eh" => (Horse, vec![Elder]),
        _ => (Human, vec![]),
    }
}

static FACE: LazyLock<HashSet<u32>> = LazyLock::new(|| {
    let mut hashes = HashSet::new();
    for part in [
        "Jaw",
        "JawComp",
        "Tongue0",
        "Tongue1",
        "Tongue2",
        "LowFrontLip",
        "L_LowMidLip",
        "R_LowMidLip",
        "L_LowBackLip",
        "R_LowBackLip",
        "L_LowLid",
        "R_LowLid",
        "LoLip",
        "UpLip",
        "L_Eye",
        "R_Eye",
        "L_Cheek",
        "R_Cheek",
        "L_Squint",
        "R_Squint",
        "L_LoLid",
        "R_LoLid",
        "L_UpLid",
        "R_UpLid",
        "L_InBrow",
        "R_InBrow",
        "L_MidBrow",
        "R_MidBrow",
        "L_OutBrow",
        "R_OutBrow",
        "L_Mouth",
        "R_Mouth",
        "L_UpLip",
        "R_UpLip",
        "L_LoLip",
        "R_LoLip",
    ] {
        hashes.insert(fnv32(&format!("b__{part}__")));
    }
    hashes
});

/// One decoded curve. Components outside the encoding's width are zero.
/// Subtargets 1 through 3 are local TRS, 14 through 46 are IK controls.
#[derive(Debug, Clone)]
pub struct DecodedChannel {
    pub target: u32,
    pub subtarget: u8,
    pub encoding: u8,
    /// Seconds, original frame flags, XYZW components.
    pub keys: Vec<(f32, u16, [f32; 4])>,
}

struct Resource<'a> {
    info: ClipInfo,
    dt: f32,
    codec: &'a [u8],
    table: &'a [u8],
    palette: &'a [u8],
}
impl<'a> Resource<'a> {
    fn read(key: ResourceKey, b: &'a [u8]) -> Result<Self> {
        let version = u32_at(b, 0)?;
        ensure!(
            (14..=18).contains(&version),
            "unsupported CLIP wrapper {version}"
        );
        let duration = float(b, 8)?;
        ensure!(duration >= 0.0, "negative clip duration");
        let mut pos = 56;
        let name = string(b, &mut pos)?;
        let namespace = string(b, &mut pos)?;
        // Versions differ in the opaque events/metadata. Only accept a token
        // when its preceding length accounts for the entire rest of the file.
        let start = b[pos..]
            .windows(8)
            .enumerate()
            .find_map(|(n, w)| {
                let i = pos + n;
                (w == b"_pilC3S_" && n >= 4 && u32_at(b, i - 4).ok()? as usize == b.len() - i)
                    .then_some(i)
            })
            .context("missing length-delimited S3 clip")?;
        let codec = &b[start..];
        ensure!(u32_at(codec, 8)? == 2, "unsupported S3 clip version");
        let dt = float(codec, 16)?;
        ensure!(dt > 0.0 && dt.recip().is_finite(), "invalid tick interval");
        let count = u16_at(codec, 20)? as u32;
        let region = |n, off, stride| -> Result<&'a [u8]> {
            let len = (u32_at(codec, n)? as usize)
                .checked_mul(stride)
                .context("table overflow")?;
            if len == 0 {
                return Ok(&[]);
            }
            block(codec, u32_at(codec, off)? as usize, len)
        };
        let table = region(24, 32, 20)?;
        let palette = region(28, 36, 4)?;
        let prefix = name.split('_').next().unwrap_or("").to_ascii_lowercase();
        let (species, ages) = actor(&prefix, namespace);
        let mut facial = false;
        for h in table.chunks_exact(20) {
            let c = Channel::read(h, codec)?;
            facial |= c.sub <= 3 && FACE.contains(&c.hash);
        }
        Ok(Self {
            info: ClipInfo {
                key,
                name: name.to_owned(),
                prefix,
                species,
                ages,
                frame_count: count,
                fps: dt.recip(),
                duration,
                facial,
                source: String::new(),
            },
            dt,
            codec,
            table,
            palette,
        })
    }
}

struct Channel<'a> {
    hash: u32,
    sub: u8,
    kind: u8,
    dims: usize,
    bias: f32,
    scale: f32,
    stride: usize,
    data: &'a [u8],
}
impl<'a> Channel<'a> {
    fn read(h: &[u8], codec: &'a [u8]) -> Result<Self> {
        let kind = h[18];
        let sub = h[19];
        ensure!(
            matches!(sub,1..=3|14..=46),
            "unsupported channel subtarget {sub}"
        );
        let (dims, stride) = match kind {
            1..=4 => (kind as usize, 4 + 2 * kind as usize),
            5..=8 => {
                let d = (kind - 4) as usize;
                (d, 4 + d.next_multiple_of(2))
            }
            9..=16 => (((kind - 9) % 4 + 1) as usize, 0),
            17 => (4, 0),
            18 => (3, 8),
            19 | 21 => (4, 8),
            20 => (4, 12),
            _ => bail!("unknown CLIP encoding {kind}"),
        };
        let expected = match sub {
            1 | 3 => 3,
            2 => 4,
            14..=24 => 1,
            s if s % 2 == 1 => 3,
            _ => 4,
        };
        ensure!(
            expected == dims,
            "encoding {kind} has {dims} components for subtarget {sub}"
        );
        let n = u16_at(h, 16)? as usize;
        let data = if stride == 0 {
            &[][..]
        } else {
            block(codec, u32_at(h, 0)? as usize, n * stride)?
        };
        Ok(Self {
            hash: u32_at(h, 4)?,
            sub,
            kind,
            dims,
            bias: float(h, 8)?,
            scale: float(h, 12)?,
            stride,
            data,
        })
    }
    fn value(&self, frame: &[u8], flags: u16, palette: &[u8]) -> Result<[f32; 4]> {
        let mut v = [0.; 4];
        let packed = if matches!(self.kind, 18 | 19 | 21) {
            u32_at(frame, 4)?
        } else {
            0
        };
        let width = if matches!(self.kind, 19 | 21) {
            3
        } else {
            self.dims
        };
        for (axis, out) in v.iter_mut().enumerate().take(width) {
            let magnitude = match self.kind {
                1..=4 => float(palette, u16_at(frame, 4 + 2 * axis)? as usize * 4)?,
                5..=8 => frame[4 + axis] as f32 / 255.,
                9..=12 => 0.,
                13..=16 => 1.,
                17 => return Ok([0., 0., 0., 1.]),
                18 | 19 | 21 => ((packed >> (10 * axis)) & 1023) as f32 / 1023.,
                20 => u16_at(frame, 4 + 2 * axis)? as f32 / 4095.,
                _ => unreachable!(),
            };
            let signed = if flags & (1 << axis) != 0 {
                -magnitude
            } else {
                magnitude
            };
            *out = if self.kind == 21 {
                signed
            } else {
                self.bias + self.scale * signed
            };
        }
        if matches!(self.kind, 19 | 21) {
            let w = (1. - v[..3].iter().map(|x| x * x).sum::<f32>())
                .max(0.)
                .sqrt();
            v[3] = if flags & 8 != 0 { -w } else { w };
        }
        ensure!(v.iter().all(|x| x.is_finite()), "non-finite decoded key");
        Ok(v)
    }
    fn decode(&self, res: &Resource<'_>) -> Result<DecodedChannel> {
        let mut keys = Vec::new();
        if self.stride == 0 {
            keys.push((0., 0, self.value(&[], 0, res.palette)?));
        } else {
            keys.reserve(self.data.len() / self.stride);
            let mut prev = None;
            for frame in self.data.chunks_exact(self.stride) {
                let tick = u16_at(frame, 0)?;
                ensure!(
                    prev.is_none_or(|t| tick > t) && (tick as u32) < res.info.frame_count,
                    "invalid key tick {tick} on {:08X}",
                    self.hash
                );
                prev = Some(tick);
                let flags = u16_at(frame, 2)?;
                keys.push((
                    tick as f32 * res.dt,
                    flags,
                    self.value(frame, flags, res.palette)?,
                ));
            }
        }
        Ok(DecodedChannel {
            target: self.hash,
            subtarget: self.sub,
            encoding: self.kind,
            keys,
        })
    }
}

pub fn parse_clip_info(key: ResourceKey, bytes: &[u8]) -> Result<ClipInfo> {
    Ok(Resource::read(key, bytes)?.info)
}

/// Decode local TRS and all auxiliary IK weight/offset channels, including their frame flags.
pub fn decode_channels(key: ResourceKey, bytes: &[u8]) -> Result<(ClipInfo, Vec<DecodedChannel>)> {
    let res = Resource::read(key, bytes)?;
    let channels = res
        .table
        .chunks_exact(20)
        .map(|h| Channel::read(h, res.codec)?.decode(&res))
        .collect::<Result<_>>()?;
    Ok((res.info, channels))
}

pub fn parse_clip(key: ResourceKey, bytes: &[u8]) -> Result<Clip> {
    let (info, channels) = decode_channels(key, bytes)?;
    let mut tracks = BTreeMap::new();
    for c in channels
        .into_iter()
        .filter(|c| c.subtarget <= 3 && !c.keys.is_empty())
    {
        let track = tracks.entry(c.target).or_insert_with(|| Track {
            bone_hash: c.target,
            ..Track::default()
        });
        if c.subtarget == 2 {
            ensure!(track.rotations.is_empty(), "duplicate rotation channel");
            track.rotations = c.keys.into_iter().map(|(t, _, v)| (t, v)).collect();
        } else {
            let dst = if c.subtarget == 1 {
                &mut track.translations
            } else {
                &mut track.scales
            };
            ensure!(dst.is_empty(), "duplicate translation/scale channel");
            dst.extend(c.keys.into_iter().map(|(t, _, v)| (t, [v[0], v[1], v[2]])));
        }
    }
    Ok(Clip {
        info,
        tracks: tracks.into_values().collect(),
    })
}
