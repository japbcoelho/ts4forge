//! DDS mip-zero decoding and the s4pi DSTResource.cs whole-payload shuffle.
use crate::{Result, Rgba8Image, image_bytes, word};
use anyhow::{Context, bail, ensure};
use texture2ddecoder as bc;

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

    /// BC2/3 always use four RGB colors. texture2ddecoder 0.1.2 routes them
    /// through its three-color BC1 path when the endpoints are ascending.
    fn color_block(self, input: &[u8], pixels: &mut [u32; 16]) {
        let mut block: [u8; 16] = input.try_into().unwrap();
        let a = u16::from_le_bytes([block[8], block[9]]);
        let b = u16::from_le_bytes([block[10], block[11]]);
        if a < b {
            block.swap(8, 10);
            block.swap(9, 11);
            for indices in &mut block[12..16] {
                *indices ^= 0x55;
            }
        } else if a == b {
            block[12..].fill(0);
        }
        if self == Self::Bc2 {
            bc::decode_bc2_block(&block, pixels)
        } else {
            bc::decode_bc3_block(&block, pixels)
        }
    }

    pub(super) fn put_block(self, image: &mut Rgba8Image, index: usize, block: &[u8]) {
        let mut pixels = [0xff00_0000; 16];
        match self {
            Self::Bc1 => bc::decode_bc1a_block(block, &mut pixels),
            Self::Bc2 | Self::Bc3 => self.color_block(block, &mut pixels),
            Self::Bc4 => bc::decode_bc4_block(block, &mut pixels),
            Self::Bc5 => bc::decode_bc5_block(block, &mut pixels),
            Self::Bc7 => bc::decode_bc7_block(block, &mut pixels),
        }
        let across = image.width.div_ceil(4) as usize;
        let x = (index % across) * 4;
        let y = (index / across) * 4;
        let width = image.width as usize;
        for row in 0..4.min(image.height as usize - y) {
            let offset = ((y + row) * width + x) * 4;
            let end = offset + 4 * 4.min(width - x);
            for (dst, src) in image.data[offset..end]
                .chunks_exact_mut(4)
                .zip(&pixels[row * 4..])
            {
                let [b, g, r, a] = src.to_le_bytes();
                dst.copy_from_slice(&[r, g, b, a]);
            }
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
