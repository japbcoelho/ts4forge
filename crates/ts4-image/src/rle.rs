//! Split BC3 streams as described by s4pi RLEResource.cs. The sixth RLES
//! stream holds one specular-mask byte per texel (S4MT RleTextureCodec.cs).
use crate::{Result, Rgba8Image, dds::Codec, half, image_bytes, take, word};
use anyhow::{Context, ensure};

pub(super) fn decode(bytes: &[u8], want_mask: bool) -> Result<(Rgba8Image, Option<Rgba8Image>)> {
    let rles = bytes.get(4..8) == Some(b"RLES");
    let w = u32::from(half(bytes, 8)?);
    let h = u32::from(half(bytes, 10)?);
    image_bytes(w, h)?;
    let mips = usize::from(half(bytes, 12)?);
    ensure!(mips > 0, "missing RLE mip");
    let fields = if rles { 6 } else { 5 };
    let table_end = 16 + mips * fields * 4;
    ensure!(table_end <= bytes.len(), "short RLE mip table");
    let mut streams: [&[u8]; 6] = [&[]; 6];
    for (i, stream) in streams.iter_mut().enumerate().take(fields) {
        let start = word(bytes, 16 + i * 4)? as usize;
        let plane_end = if i + 1 == fields {
            bytes.len()
        } else {
            word(bytes, 20 + i * 4)? as usize
        };
        let end = if mips == 1 {
            plane_end
        } else {
            word(bytes, 16 + (fields + i) * 4)? as usize
        };
        ensure!(
            table_end <= start && start <= end && end <= plane_end && plane_end <= bytes.len(),
            "invalid RLE stream {i} offsets"
        );
        *stream = &bytes[start..end];
    }

    let [
        commands,
        mut colors,
        mut selectors,
        mut alpha,
        mut alpha_indices,
        mut masks,
    ] = streams;
    ensure!(commands.len() % 2 == 0, "odd RLE command length");
    let across = w.div_ceil(4) as usize;
    let blocks = across * h.div_ceil(4) as usize;
    let mut totals = [0usize; 3];
    for pair in commands.chunks_exact(2) {
        let cmd = u16::from_le_bytes([pair[0], pair[1]]);
        let count = usize::from(cmd >> 2);
        let total = totals
            .get_mut((cmd & 3) as usize)
            .context("unknown RLE opcode")?;
        *total = total.checked_add(count).context("RLE count overflow")?;
        ensure!(*total <= blocks, "RLE block overrun");
    }
    ensure!(
        totals.iter().sum::<usize>() == blocks,
        "wrong RLE mip block count"
    );
    let textured = totals[1] + totals[2];
    let alpha_blocks = if rles { textured } else { totals[1] };
    ensure!(
        colors.len() == 4 * textured
            && selectors.len() == 4 * textured
            && alpha.len() == 2 * alpha_blocks
            && alpha_indices.len() == 6 * alpha_blocks,
        "RLE commands disagree with stream lengths"
    );
    ensure!(
        !rles || masks.len() == 16 * totals[1],
        "wrong RLES mask stream length"
    );

    let mut image = Rgba8Image::new(w, h, [0; 4]);
    let mut mask = (rles && want_mask).then(|| Rgba8Image::new(w, h, [0, 0, 0, 255]));
    let mut i = 0usize;
    for pair in commands.chunks_exact(2) {
        let cmd = u16::from_le_bytes([pair[0], pair[1]]);
        let op = cmd & 3;
        let count = usize::from(cmd >> 2);
        if op == 0 {
            i += count;
            continue;
        }
        for _ in 0..count {
            let mut block = [0; 16];
            if op == 1 || rles {
                block[..2].copy_from_slice(take(&mut alpha, 2)?);
                block[2..8].copy_from_slice(take(&mut alpha_indices, 6)?);
            } else {
                block[0] = 255;
            }
            block[8..12].copy_from_slice(take(&mut colors, 4)?);
            block[12..].copy_from_slice(take(&mut selectors, 4)?);
            Codec::Bc3.put_block(&mut image, i, &block);
            let samples = if rles && op == 1 {
                take(&mut masks, 16)?
            } else {
                &[255u8; 16]
            };
            if let Some(ref mut m) = mask {
                let left = (i % across) as u32 * 4;
                let top = (i / across) as u32 * 4;
                for y in 0..4.min(h - top) {
                    for x in 0..4.min(w - left) {
                        let s = samples[(4 * y + x) as usize];
                        m.put(left + x, top + y, [s, s, s, 255]);
                    }
                }
            }
            i += 1;
        }
    }
    Ok((image, mask))
}

/// L8 variant of RLE2 (fourcc "L8  ", e.g. pet pelt masks in EP04): per-mip table of (commands, data)
/// offsets; per 4x4 block, op 0 = all 0, op 1 = 16 literal luminance bytes, op 2 = all 255.
/// Layout confirmed on 3453CF95:1DAFA537C05DB1C7 (2048x1024, 9 mips; opcode block totals match
/// every mip's block count and op-1 totals x 16 match the data lengths), 2026-12-07.
pub(super) fn decode_l8(bytes: &[u8]) -> Result<Rgba8Image> {
    let w = u32::from(half(bytes, 8)?);
    let h = u32::from(half(bytes, 10)?);
    image_bytes(w, h)?;
    let mips = usize::from(half(bytes, 12)?);
    ensure!(mips > 0, "missing L8 RLE mip");
    ensure!(16 + mips * 8 <= bytes.len(), "short L8 RLE mip table");
    let cmd_start = word(bytes, 16)? as usize;
    let data_start = word(bytes, 20)? as usize;
    let (cmd_end, data_end) = if mips > 1 {
        (word(bytes, 24)? as usize, word(bytes, 28)? as usize)
    } else {
        (data_start, bytes.len())
    };
    ensure!(
        cmd_start <= cmd_end && cmd_end <= bytes.len() && data_start <= data_end && data_end <= bytes.len(),
        "invalid L8 RLE offsets"
    );
    let commands = &bytes[cmd_start..cmd_end];
    let mut data = &bytes[data_start..data_end];
    let across = w.div_ceil(4) as usize;
    let blocks = across * h.div_ceil(4) as usize;
    let mut image = Rgba8Image::new(w, h, [0, 0, 0, 255]);
    let mut block = 0usize;
    for pair in commands.chunks_exact(2) {
        let cmd = u16::from_le_bytes([pair[0], pair[1]]);
        let (op, count) = (cmd & 3, usize::from(cmd >> 2));
        ensure!(block + count <= blocks, "L8 RLE block overrun");
        for _ in 0..count {
            let lum: [u8; 16] = match op {
                0 => [0; 16],
                2 => [255; 16],
                1 => {
                    ensure!(data.len() >= 16, "short L8 RLE data");
                    let (b, rest) = data.split_at(16);
                    data = rest;
                    b.try_into().unwrap()
                }
                _ => anyhow::bail!("unknown L8 RLE opcode {op}"),
            };
            let (bx, by) = ((block % across) as u32 * 4, (block / across) as u32 * 4);
            for (k, l) in lum.iter().enumerate() {
                let (x, y) = (bx + (k % 4) as u32, by + (k / 4) as u32);
                if x < w && y < h {
                    image.put(x, y, [*l, *l, *l, 255]);
                }
            }
            block += 1;
        }
    }
    ensure!(block == blocks, "wrong L8 RLE block count");
    Ok(image)
}
