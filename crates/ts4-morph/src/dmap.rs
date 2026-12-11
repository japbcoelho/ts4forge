//! Based on TS4SimRipper's DMAP.cs. In the installed ClientDeltaBuild0.package,
//! frame shape 73290F92433C9DCC has extra header bytes 04 00 02. At byte 17320
//! (absolute row 159), 04 0A 00 00 starts a raw row of 2564 bytes: four header
//! bytes and 320 interleaved pairs of little-endian 32-bit skin/robe vectors.
//! The first RLE row at byte 389 uses the same pairs after each one-byte count.
//! Neutral is 00 04 20 80. Its set bits and a comparison with the bundled v7
//! yfBody_Male_Shape at row 350 indicate unsigned X11:Y11:Z10, X in the low
//! bits. The companion normal map BD2A4BDE5C973977 uses 03 00 02 and RGB8.
//! Both resources end exactly after 633 size-prefixed rows. Older full-build
//! map CBEBC98862F0FACC also uses RGB8, without the three-byte format field.

use crate::{Dmap, MorphMap, Result, RobeChannel, ShapeOrNormals};
use anyhow::{Context, bail, ensure};

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n).context("truncated DMAP")?;
        self.0 = tail;
        Ok(head)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn float(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }

    fn robe(&mut self) -> Result<RobeChannel> {
        match self.byte()? {
            0 => Ok(RobeChannel::Present),
            1 => Ok(RobeChannel::Dropped),
            2 => Ok(RobeChannel::IsCopy),
            n => bail!("unknown DMAP robe channel {n}"),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ScanLine {
    compression: u8,
    robe: RobeChannel,
    pixels: Vec<u8>,
}

impl ScanLine {
    fn read(r: &mut Reader<'_>, width: usize, vector_bytes: usize) -> Result<Self> {
        let size = usize::from(r.u16()?);
        ensure!(size >= 3, "scan-line size {size} is below 3");
        let mut line = Reader(r.take(size - 2)?);
        let compression = line.byte()?;
        if compression == 2 {
            ensure!(line.0.is_empty(), "unexpected payload in no-data row");
            return Ok(Self {
                compression,
                robe: RobeChannel::Dropped,
                pixels: Vec::new(),
            });
        }

        let robe = line.robe()?;
        let stride = vector_bytes * if robe == RobeChannel::Present { 2 } else { 1 };
        match compression {
            0 => ensure!(line.0.len() == width * stride, "wrong raw row size"),
            1 => {
                // The two u16 seek tables accelerate random lookup. Dense decoding
                // visits the entire sequence once, starting at the first run.
                let indexes = usize::from(line.byte()?);
                line.take(indexes * 4)?;
                ensure!(line.0.len().is_multiple_of(stride + 1), "partial DMAP run");
                let mut count = 0;
                for run in line.0.chunks_exact(stride + 1) {
                    ensure!(run[0] != 0, "zero-length DMAP run");
                    count += usize::from(run[0]);
                }
                ensure!(count == width, "runs span {count} pixels, expected {width}");
            }
            n => bail!("unknown DMAP compression {n}"),
        }
        Ok(Self {
            compression,
            robe,
            pixels: line.0.to_vec(),
        })
    }
}

impl Dmap {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader(bytes);
        let version = r.u32()?;
        ensure!(version >= 5, "unsupported DMAP version {version}");
        let width = r.u32()? / 2; // The resource stores the width across both sides.
        let height = r.u32()?;
        let age_gender = r.u32()?;
        let species = if version > 5 { r.u32()? } else { 0 };
        let physique = r.byte()?;
        let kind = match r.byte()? {
            0 => ShapeOrNormals::Shape,
            1 => ShapeOrNormals::Normals,
            n => bail!("unknown DMAP kind {n}"),
        };
        let vector_bytes = if version >= 9 {
            usize::from(r.take(3)?[0])
        } else {
            3
        };
        let min_col = r.u32()?;
        let max_col = r.u32()?;
        let min_row = r.u32()?;
        let max_row = r.u32()?;
        let robe = r.robe()?;
        let (skin_min, skin_delta) = if version >= 7 {
            (r.float()?, r.float()?)
        } else if kind == ShapeOrNormals::Shape {
            (-0.2, 0.4)
        } else {
            (-0.75, 1.5)
        };
        let (robe_min, robe_delta) = if version >= 7 && robe == RobeChannel::Present {
            (r.float()?, r.float()?)
        } else {
            (skin_min, skin_delta)
        };
        let total_bytes = r.u32()? as usize;
        ensure!(
            total_bytes == r.0.len(),
            "DMAP declares {total_bytes} row bytes, found {}",
            r.0.len()
        );
        let mut lines = Vec::new();
        if total_bytes != 0 {
            ensure!(
                matches!(vector_bytes, 3 | 4),
                "unsupported DMAP vector size {vector_bytes}"
            );
            ensure!(
                min_col <= max_col && max_col < width && min_row <= max_row && max_row < height,
                "invalid DMAP bounds"
            );
            let columns = (max_col - min_col + 1) as usize;
            let rows = (max_row - min_row + 1) as usize;
            ensure!(rows <= total_bytes / 3, "not enough bytes for {rows} rows");
            for row in min_row..=max_row {
                lines.push(
                    ScanLine::read(&mut r, columns, vector_bytes)
                        .with_context(|| format!("DMAP v{version}, row {row}"))?,
                );
            }
            ensure!(r.0.is_empty(), "bytes remain after the last scan line");
        }
        Ok(Self {
            version,
            width,
            height,
            age_gender,
            species,
            physique,
            kind,
            min_col,
            max_col,
            min_row,
            max_row,
            robe,
            skin_min,
            skin_delta,
            robe_min,
            robe_delta,
            lines,
            vector_bytes,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// On-disk compression mode of each row: raw (0), run-length (1), or no data (2).
    pub fn scan_line_compressions(&self) -> impl ExactSizeIterator<Item = u8> + '_ {
        self.lines.iter().map(|row| row.compression)
    }

    pub fn to_morph_map(&self) -> Result<MorphMap> {
        let mut map = MorphMap {
            map_width: self.width,
            map_height: self.height,
            min_col: self.min_col,
            max_col: self.max_col,
            min_row: self.min_row,
            max_row: self.max_row,
            kind: self.kind,
            skin: Vec::new(),
            robe: Vec::new(),
            robe_rows: Vec::new(),
        };
        if self.is_empty() {
            return Ok(map);
        }
        let width = self
            .max_col
            .checked_sub(self.min_col)
            .context("invalid column bounds")? as usize
            + 1;
        let pixels = width
            .checked_mul(self.lines.len())
            .context("dense DMAP too large")?;
        map.skin.try_reserve_exact(pixels)?;
        map.robe.try_reserve_exact(pixels)?;
        for line in &self.lines {
            let has_robe = line.robe == RobeChannel::Present;
            map.robe_rows.push(has_robe);
            if line.compression == 2 {
                map.skin.resize(map.skin.len() + width, [0.; 3]);
                map.robe.resize(map.robe.len() + width, [0.; 3]);
                continue;
            }
            let rle = usize::from(line.compression == 1);
            let stride = self.vector_bytes * if has_robe { 2 } else { 1 };
            for run in line.pixels.chunks_exact(stride + rle) {
                let repeat = if rle == 0 { 1 } else { usize::from(run[0]) };
                let skin_bytes = &run[rle..rle + self.vector_bytes];
                let skin = vector(skin_bytes, self.skin_min, self.skin_delta);
                let robe = match line.robe {
                    RobeChannel::Present => vector(
                        &run[rle + self.vector_bytes..],
                        self.robe_min,
                        self.robe_delta,
                    ),
                    RobeChannel::IsCopy => vector(skin_bytes, self.robe_min, self.robe_delta),
                    RobeChannel::Dropped => [0.; 3],
                };
                map.skin.extend(std::iter::repeat_n(skin, repeat));
                map.robe.extend(std::iter::repeat_n(robe, repeat));
            }
        }
        Ok(map)
    }
}

fn vector(data: &[u8], min: f32, delta: f32) -> [f32; 3] {
    let scale = |v: u32, max: u32| {
        if v == max.div_ceil(2) {
            0.0
        } else {
            (f64::from(v) * f64::from(delta) / f64::from(max) + f64::from(min)) as f32
        }
    };
    if let [a, b, c, d] = *data {
        let v = u32::from_le_bytes([a, b, c, d]);
        [
            scale(v & 2047, 2047),
            scale((v >> 11) & 2047, 2047),
            scale(v >> 22, 1023),
        ]
    } else {
        [0, 1, 2].map(|i| scale(u32::from(data[i]), 255))
    }
}
