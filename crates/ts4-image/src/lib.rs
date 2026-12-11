//! TS4 texture decoding. The public image layout is straight-alpha RGBA, top row first.
//! See TS4SimRipper LRLE.cs, ColorShift.cs, SkinBlender.cs and s4pi.ImageResource.

use anyhow::{Context, ensure};
use std::io::{BufReader, BufWriter, Cursor, Write};
use std::path::Path;

mod dds;
mod lrle;
pub mod ops;
mod rle;

/// WGSL functions for inclusion in the texture compositor's shader module.
pub mod gpu {
    pub const BLEND_WGSL: &str = include_str!("blend.wgsl");
    pub const COLORSHIFT_WGSL: &str = include_str!("colorshift.wgsl");
}

pub type Result<T> = anyhow::Result<T>;

/// Straight-alpha RGBA8, tightly packed, with the top row first.
#[derive(Clone, Debug, PartialEq)]
pub struct Rgba8Image {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Rgba8Image {
    pub fn new(width: u32, height: u32, fill: [u8; 4]) -> Self {
        let count = (width as usize)
            .checked_mul(height as usize)
            .expect("image dimensions overflow");
        Self {
            width,
            height,
            data: if fill == [0; 4] {
                vec![0; count.checked_mul(4).expect("RGBA size overflow")]
            } else {
                fill.repeat(count)
            },
        }
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        assert!(x < self.width && y < self.height, "pixel outside image");
        (y as usize * self.width as usize + x as usize) * 4
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = self.offset(x, y);
        self.data[i..i + 4].try_into().unwrap()
    }

    pub fn put(&mut self, x: u32, y: u32, p: [u8; 4]) {
        let i = self.offset(x, y);
        self.data[i..i + 4].copy_from_slice(&p);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFormat {
    Dds,
    Dst,
    Rle2,
    Rles,
    Lrle,
    Png,
}

/// Identify the container from its signature and format-specific header fields.
pub fn detect(bytes: &[u8]) -> Option<TextureFormat> {
    use TextureFormat::*;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(Png);
    }
    match bytes.get(..4)? {
        b"DDS " => Some(match bytes.get(84..88) {
            Some(b"DST1" | b"DST3" | b"DST5") => Dst,
            _ => Dds,
        }),
        b"LRLE" if matches!(bytes.get(4..8), Some(b"V002" | b"\0\0\0\0")) => Some(Lrle),
        b"L8  " if bytes.get(4..8) == Some(b"RLE2") => Some(Rle2),
        b"DXT5" => match bytes.get(4..8)? {
            b"RLE2" => Some(Rle2),
            b"RLES" => Some(Rles),
            _ => None,
        },
        _ => None,
    }
}

/// Decode the largest mip level (the full-resolution image).
pub fn decode(bytes: &[u8]) -> Result<Rgba8Image> {
    use TextureFormat::*;
    match detect(bytes).context("unknown TS4 texture format or version")? {
        Dds | Dst => dds::decode(bytes),
        Rle2 if bytes.starts_with(b"L8  ") => rle::decode_l8(bytes),
        Rle2 | Rles => Ok(rle::decode(bytes, false)?.0),
        Lrle => lrle::decode(bytes),
        Png => png_image(Cursor::new(bytes)),
    }
}

/// Decode the main image and, for RLES, the opaque grayscale specular mask.
pub fn decode_rles_planes(bytes: &[u8]) -> Result<(Rgba8Image, Option<Rgba8Image>)> {
    if bytes.starts_with(b"L8  ") {
        return Ok((rle::decode_l8(bytes)?, None));
    }
    ensure!(
        matches!(
            detect(bytes),
            Some(TextureFormat::Rle2 | TextureFormat::Rles)
        ),
        "expected RLE2 or RLES"
    );
    rle::decode(bytes, true)
}

pub fn write_png(img: &Rgba8Image, path: &Path) -> Result<()> {
    ensure!(
        image_bytes(img.width, img.height)? == img.data.len(),
        "invalid RGBA buffer"
    );
    let mut output = BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(&mut output, img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(&img.data)?;
    writer.finish()?;
    output.flush()?;
    Ok(())
}

pub fn read_png(path: &Path) -> Result<Rgba8Image> {
    png_image(BufReader::new(std::fs::File::open(path)?))
}

fn png_image<R: std::io::BufRead + std::io::Seek>(source: R) -> Result<Rgba8Image> {
    let mut decoder = png::Decoder::new(source);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let mut buffer = vec![
        0;
        reader
            .output_buffer_size()
            .context("PNG dimensions overflow")?
    ];
    let info = reader.next_frame(&mut buffer)?;
    buffer.truncate(info.buffer_size());
    use png::ColorType::*;
    let data = if info.color_type == Rgba {
        buffer
    } else {
        let mut rgba = Vec::with_capacity(image_bytes(info.width, info.height)?);
        for p in buffer.chunks_exact(info.color_type.samples()) {
            rgba.extend_from_slice(&match info.color_type {
                Rgb => [p[0], p[1], p[2], 255],
                Grayscale => [p[0], p[0], p[0], 255],
                GrayscaleAlpha => [p[0], p[0], p[0], p[1]],
                _ => anyhow::bail!("unexpected expanded PNG color type"),
            });
        }
        rgba
    };
    Ok(Rgba8Image {
        width: info.width,
        height: info.height,
        data,
    })
}

fn image_bytes(w: u32, h: u32) -> Result<usize> {
    ensure!(w > 0 && h > 0, "empty texture");
    let n = usize::try_from(u64::from(w) * u64::from(h))?
        .checked_mul(4)
        .context("RGBA size overflow")?;
    ensure!(n <= isize::MAX as usize, "RGBA buffer too large");
    Ok(n)
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (head, rest) = input
        .split_at_checked(n)
        .context("truncated texture stream")?;
    *input = rest;
    Ok(head)
}

fn word(bytes: &[u8], at: usize) -> Result<u32> {
    let mut rest = bytes.get(at..).context("missing texture header")?;
    Ok(u32::from_le_bytes(take(&mut rest, 4)?.try_into()?))
}

fn half(bytes: &[u8], at: usize) -> Result<u16> {
    let mut rest = bytes.get(at..).context("missing texture header")?;
    Ok(u16::from_le_bytes(take(&mut rest, 2)?.try_into()?))
}

#[cfg(test)]
mod tests {
    mod dds;
    mod operations;
    mod runs;
}
