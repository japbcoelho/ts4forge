//! DDS mip-zero decoding and the s4pi DSTResource.cs whole-payload shuffle.
use crate::{Result, Rgba8Image, image_bytes, word};
use anyhow::{Context, bail, ensure};
use bcdec_rs as bc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Codec {
    Bc1,
    Bc2,
    Bc3,
    Bc4,
    Bc5,
    Bc7,
}

impl Codec {
    fn size(self) -> usize {
        match self {
            Self::Bc1 | Self::Bc4 => 8,
            _ => 16,
        }
    }

    /// Decodes one 4x4 block to RGBA8 rows. BC4 fills red and BC5 red and green;
    /// the other channels stay 0 and alpha stays opaque.
    fn decode_block(self, block: &[u8]) -> [u8; 64] {
        let mut rgba = [0u8; 64];
        match self {
            Self::Bc1 => bc::bc1(block, &mut rgba, 16),
            Self::Bc2 => bc::bc2(block, &mut rgba, 16),
            Self::Bc3 => bc::bc3(block, &mut rgba, 16),
            Self::Bc7 => bc::bc7(block, &mut rgba, 16),
            Self::Bc4 | Self::Bc5 => {
                let channels = if self == Self::Bc4 { 1 } else { 2 };
                let mut plain = [0u8; 32];
                if self == Self::Bc4 {
                    bc::bc4(block, &mut plain, 4, false);
                } else {
                    bc::bc5(block, &mut plain, 8, false);
                }
                for (dst, src) in rgba.chunks_exact_mut(4).zip(plain.chunks_exact(channels)) {
                    dst[..channels].copy_from_slice(src);
                    dst[3] = 255;
                }
            }
        }
        rgba
    }

    pub(super) fn put_block(self, image: &mut Rgba8Image, index: usize, block: &[u8]) {
        let pixels = self.decode_block(block);
        let across = image.width.div_ceil(4) as usize;
        let x = (index % across) * 4;
        let y = (index / across) * 4;
        let width = image.width as usize;
        for row in 0..4.min(image.height as usize - y) {
            let offset = ((y + row) * width + x) * 4;
            let len = 4 * 4.min(width - x);
            image.data[offset..offset + len].copy_from_slice(&pixels[row * 16..row * 16 + len]);
        }
    }
}

pub(super) fn decode(bytes: &[u8]) -> Result<Rgba8Image> {
    ensure!(
        word(bytes, 4)? == 124 && word(bytes, 76)? == 32,
        "invalid DDS header size"
    );
    let w = word(bytes, 16)?;
    let h = word(bytes, 12)?;
    image_bytes(w, h)?;
    let flags = word(bytes, 80)?;
    let code = bytes.get(84..88).context("missing DDS pixel format")?;
    let mut data = bytes.get(128..).context("short DDS header")?;
    if flags & 4 == 0 {
        return unpack(bytes, data, w, h, flags);
    }
    use Codec::*;
    let codec = match code {
        b"DXT1" | b"DST1" => Bc1,
        b"DXT3" => Bc2,
        b"DXT5" | b"DST5" => Bc3,
        b"ATI1" | b"BC4U" => Bc4,
        b"ATI2" | b"BC5U" => Bc5,
        b"DX10" => {
            let format = word(data, 0)?;
            data = data.get(20..).context("truncated DX10 header")?;
            match format {
                71 | 72 => Bc1,
                74 | 75 => Bc2,
                77 | 78 => Bc3,
                80 => Bc4,
                83 => Bc5,
                97..=99 => Bc7,
                _ => bail!("unsupported DXGI format {format}"),
            }
        }
        _ => bail!("unsupported DDS FourCC {:?}", String::from_utf8_lossy(code)),
    };
    let blocks = (w.div_ceil(4) as usize) * (h.div_ceil(4) as usize);
    let size = codec.size();
    ensure!(blocks <= data.len() / size, "short DDS mip zero");
    let mut image = Rgba8Image::new(w, h, [0; 4]);
    if code == b"DST1" || code == b"DST5" {
        ensure!(data.len() % size == 0, "unaligned DST payload");
        // The planes span all mip levels. Only reconstruct blocks from mip zero.
        let total = data.len() / size;
        let groups: &[(usize, usize)] = if code == b"DST1" {
            &[(0, 4), (4, 4)]
        } else {
            &[(0, 2), (8, 4), (2, 6), (12, 4)]
        };
        for i in 0..blocks {
            let mut block = [0; 16];
            let mut start = 0;
            for &(dst, n) in groups {
                let offset = start + i * n;
                block[dst..dst + n].copy_from_slice(&data[offset..offset + n]);
                start += total * n;
            }
            codec.put_block(&mut image, i, &block[..size]);
        }
    } else {
        for (i, block) in data.chunks_exact(size).take(blocks).enumerate() {
            codec.put_block(&mut image, i, block);
        }
    }
    Ok(image)
}

fn unpack(header: &[u8], data: &[u8], w: u32, h: u32, flags: u32) -> Result<Rgba8Image> {
    let bits = word(header, 88)?;
    let luma = bits == 8 && flags & 0x20000 != 0;
    ensure!(
        luma || (matches!(bits, 24 | 32) && flags & 0x40 != 0),
        "unsupported DDS pixel layout ({bits} bits, flags {flags:#x})"
    );
    let bpp = bits as usize / 8;
    let row = w as usize * bpp;
    let pitch = if word(header, 8)? & 8 != 0 {
        word(header, 20)? as usize
    } else {
        row
    };
    ensure!(
        pitch >= row && h as usize <= data.len() / pitch,
        "bad DDS row pitch or truncated pixels"
    );
    let masks = [
        word(header, 92)?,
        word(header, 96)?,
        word(header, 100)?,
        word(header, 104)?,
    ];
    if !luma {
        ensure!(masks[..3].iter().all(|&m| m != 0), "missing DDS color mask");
        let mut used = 0;
        for &m in &masks {
            if m == 0 {
                continue;
            }
            let value = m >> m.trailing_zeros();
            ensure!(
                m & used == 0
                    && value & value.wrapping_add(1) == 0
                    && u64::from(m) < (1u64 << bits),
                "invalid DDS channel masks"
            );
            used |= m;
        }
    }
    let mut out = Vec::with_capacity(image_bytes(w, h)?);
    for scan in data.chunks_exact(pitch).take(h as usize) {
        for p in scan[..row].chunks_exact(bpp) {
            if luma {
                out.extend_from_slice(&[p[0], p[0], p[0], 255]);
                continue;
            }
            let mut raw = [0; 4];
            raw[..bpp].copy_from_slice(p);
            let value = u32::from_le_bytes(raw);
            for mask in masks {
                let component = if mask == 0 {
                    255
                } else {
                    let shift = mask.trailing_zeros();
                    let max = u64::from(mask >> shift);
                    ((u64::from((value & mask) >> shift) * 255 + max / 2) / max) as u8
                };
                out.push(component);
            }
        }
    }
    Ok(Rgba8Image {
        width: w,
        height: h,
        data: out,
    })
}
