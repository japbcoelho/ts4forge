//! LRLE version zero and V002, from cmarNYC and tau534's TS4SimRipper LRLE.cs.
use crate::{Result, Rgba8Image, half, image_bytes, take, word};
use anyhow::{Context, bail, ensure};

fn byte(input: &mut &[u8]) -> Result<u8> {
    Ok(take(input, 1)?[0])
}

/// The low bits of the first byte select the instruction. Continuation
/// bytes carry seven more count (or palette-index) bits, least significant first.
fn varint(mut first: u8, tag_bits: u32, input: &mut &[u8]) -> Result<usize> {
    let mut n = u64::from((first & 127) >> tag_bits);
    let mut shift = 7 - tag_bits;
    while first & 128 != 0 {
        ensure!(shift < 32, "oversized LRLE integer");
        first = byte(input)?;
        n |= u64::from(first & 127) << shift;
        shift += 7;
    }
    Ok(usize::try_from(u32::try_from(n)?)?)
}

struct Tiles {
    image: Rgba8Image,
    x: u32,
    y: u32,
    left: u32,
    top: u32,
    remaining: usize,
}

impl Tiles {
    fn repeat(&mut self, pixel: [u8; 4], count: usize) {
        // CAS layers often begin with hundreds of thousands of clear pixels.
        // For whole tiles, seek straight to the next texel in the zeroed image.
        if pixel == [0; 4] && self.image.width % 4 == 0 && self.image.height % 4 == 0 {
            self.remaining -= count;
            let next = self.image.data.len() / 4 - self.remaining;
            let tile = next / 16;
            let across = (self.image.width / 4) as usize;
            self.left = (tile % across * 4) as u32;
            self.top = (tile / across * 4) as u32;
            self.x = self.left + (next % 4) as u32;
            self.y = self.top + (next % 16 / 4) as u32;
        } else {
            for _ in 0..count {
                self.emit(pixel);
            }
        }
    }

    fn emit(&mut self, bgra: [u8; 4]) {
        self.image
            .put(self.x, self.y, [bgra[2], bgra[1], bgra[0], bgra[3]]);
        self.remaining -= 1;
        self.x += 1;
        if self.x == self.image.width.min(self.left + 4) {
            self.x = self.left;
            self.y += 1;
            if self.y == self.image.height.min(self.top + 4) {
                self.left += 4;
                if self.left >= self.image.width {
                    self.left = 0;
                    self.top += 4;
                }
                self.x = self.left;
                self.y = self.top;
            }
        }
    }
}

fn color(input: &mut &[u8]) -> Result<[u8; 4]> {
    Ok(take(input, 4)?.try_into()?)
}

fn palette_color(palette: &[u8], index: usize) -> Result<[u8; 4]> {
    ensure!(
        index < palette.len() / 4,
        "LRLE palette index {index} out of range"
    );
    Ok(palette[4 * index..4 * index + 4].try_into()?)
}

fn embedded(input: &mut &[u8], count: usize, out: &mut Tiles) -> Result<()> {
    // This v1 opcode carries four consecutive byte planes with a second RLE
    // grammar. Its pixel count is only six bits.
    let mut channels = [0u8; 4 * 63];
    let mut pos = 0;
    while pos < count * 4 {
        let tag = byte(input)?;
        let literal = tag & 1 != 0;
        let bits = if literal { 1 } else { 2 };
        let mut n = usize::from((tag & 127) >> bits);
        if tag & 128 != 0 {
            n += usize::from(byte(input)?) << (7 - bits);
        }
        ensure!(pos + n <= count * 4, "embedded LRLE run exceeds planes");
        let dst = &mut channels[pos..pos + n];
        if literal {
            dst.copy_from_slice(take(input, n)?);
        } else if tag & 2 != 0 {
            dst.fill(byte(input)?);
        }
        pos += n;
    }
    for i in 0..count {
        out.emit(std::array::from_fn(|c| channels[c * count + i]));
    }
    Ok(())
}

fn run_v1(input: &mut &[u8], tag: u8, out: &mut Tiles) -> Result<()> {
    let op = tag & 3;
    let n = if op & 1 != 0 {
        usize::from(tag >> 2)
    } else {
        varint(tag, 2, input)?
    };
    ensure!(n <= out.remaining, "LRLE run exceeds mip");
    match op {
        0 => out.repeat([0; 4], n),
        1 => {
            for _ in 0..n {
                out.emit(color(input)?);
            }
        }
        2 => {
            let pixel = color(input)?;
            out.repeat(pixel, n);
        }
        _ => embedded(input, n, out)?,
    }
    Ok(())
}

fn run_v2(input: &mut &[u8], tag: u8, palette: &[u8], out: &mut Tiles) -> Result<()> {
    let list = tag & 1 != 0;
    let n = varint(tag, if list { 2 } else { 3 }, input)?;
    ensure!(n <= out.remaining, "LRLE run exceeds mip");
    if list {
        for _ in 0..n {
            let pixel = if tag & 2 != 0 {
                color(input)?
            } else {
                let first = byte(input)?;
                palette_color(palette, varint(first, 0, input)?)?
            };
            out.emit(pixel);
        }
    } else {
        let pixel = match tag & 7 {
            2 => palette_color(palette, usize::from(byte(input)?))?,
            4 => palette_color(
                palette,
                usize::from(u16::from_le_bytes(take(input, 2)?.try_into()?)),
            )?,
            6 => color(input)?,
            _ => bail!("unknown LRLE V002 instruction {tag:#x}"),
        };
        out.repeat(pixel, n);
    }
    Ok(())
}

pub(super) fn decode(bytes: &[u8]) -> Result<Rgba8Image> {
    let v2 = bytes.get(4..8) == Some(b"V002");
    let w = u32::from(half(bytes, 8)?);
    let h = u32::from(half(bytes, 10)?);
    let size = image_bytes(w, h)?;
    let mips = word(bytes, 12)? as usize;
    let mut input = bytes.get(16..).context("short LRLE header")?;
    ensure!(
        mips > 0 && mips <= input.len() / 4,
        "invalid LRLE mip count"
    );
    let offsets = take(&mut input, mips * 4)?;
    let palette = if v2 {
        let entries = u32::from_le_bytes(take(&mut input, 4)?.try_into()?) as usize;
        ensure!(entries <= input.len() / 4, "short LRLE palette");
        take(&mut input, 4 * entries)?
    } else {
        &[]
    };
    let start = word(offsets, 0)? as usize;
    let end = if mips == 1 {
        input.len()
    } else {
        word(offsets, 4)? as usize
    };
    let mut mip = input.get(start..end).context("invalid LRLE mip range")?;
    ensure!(!mip.is_empty(), "empty LRLE mip");
    let mut out = Tiles {
        image: Rgba8Image::new(w, h, [0; 4]),
        x: 0,
        y: 0,
        left: 0,
        top: 0,
        remaining: size / 4,
    };
    while !mip.is_empty() {
        let tag = byte(&mut mip)?;
        if v2 {
            run_v2(&mut mip, tag, palette, &mut out)?;
        } else {
            run_v1(&mut mip, tag, &mut out)?;
        }
    }
    ensure!(
        out.remaining == 0,
        "LRLE mip is missing {} pixels",
        out.remaining
    );
    Ok(out.image)
}
