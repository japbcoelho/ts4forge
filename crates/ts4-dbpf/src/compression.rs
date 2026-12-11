//! RefPack commands follow the existing sims4-strings reader (src/main.rs).
use crate::Result;
use anyhow::{Context, bail, ensure};
use flate2::{Decompress, FlushDecompress, Status};

pub(crate) fn decode(codec: u16, input: &[u8], expected: usize) -> Result<Vec<u8>> {
    match codec {
        // thumbnails2.package (game 1.124) has a RefPack resource indexed as uncompressed.
        0 if input.len() != expected && input.get(1) == Some(&0xfb) => refpack(input, expected),
        0 => {
            ensure!(
                input.len() == expected,
                "uncompressed resource size mismatch"
            );
            Ok(input.to_vec())
        }
        0x5a42 => inflate(input, expected),
        0xffff | 0xfffe => refpack(input, expected),
        _ => bail!("unknown DBPF compression {codec:#06x}"),
    }
}

fn inflate(input: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut decoder = Decompress::new(true);
    let mut output = Vec::with_capacity(expected.min(65536));
    let mut chunk = [0u8; 32768];
    loop {
        let start = decoder.total_in() as usize;
        let before = decoder.total_out();
        let status = decoder.decompress(&input[start..], &mut chunk, FlushDecompress::None)?;
        let produced = (decoder.total_out() - before) as usize;
        ensure!(
            produced <= expected - output.len(),
            "zlib output exceeds resource size"
        );
        output.extend_from_slice(&chunk[..produced]);
        if status == Status::StreamEnd {
            break;
        }
        ensure!(
            produced > 0 || decoder.total_in() as usize > start,
            "incomplete zlib stream"
        );
    }
    ensure!(output.len() == expected, "zlib size mismatch");
    Ok(output)
}

fn refpack(mut input: &[u8], expected: usize) -> Result<Vec<u8>> {
    fn byte(input: &mut &[u8]) -> Result<usize> {
        Ok(usize::from(
            *input.split_off_first().context("short RefPack command")?,
        ))
    }
    let flags = byte(&mut input)?;
    ensure!(byte(&mut input)? == 0xfb, "bad RefPack header");
    let width = if flags & 0x80 == 0 { 3 } else { 4 };
    if flags & 1 != 0 {
        input
            .split_off(..width)
            .context("short RefPack compressed size")?;
    }
    let mut declared = 0;
    for _ in 0..width {
        declared = (declared << 8) | byte(&mut input)?;
    }
    ensure!(
        declared == expected,
        "RefPack header and index sizes disagree"
    );
    let mut out = Vec::with_capacity(expected.min(65536));
    loop {
        let cmd = byte(&mut input)?;
        let (plain, count, distance) = match cmd {
            0..=0x7f => (
                cmd & 3,
                ((cmd & 0x1c) >> 2) + 3,
                ((cmd & 0x60) << 3) + byte(&mut input)? + 1,
            ),
            0x80..=0xbf => {
                let a = byte(&mut input)?;
                (
                    a >> 6,
                    (cmd & 63) + 4,
                    ((a & 63) << 8) + byte(&mut input)? + 1,
                )
            }
            0xc0..=0xdf => {
                let distance =
                    ((cmd & 0x10) << 12) + (byte(&mut input)? << 8) + byte(&mut input)? + 1;
                (cmd & 3, ((cmd & 12) << 6) + byte(&mut input)? + 5, distance)
            }
            0xe0..=0xfb => (((cmd & 31) << 2) + 4, 0, 0),
            _ => (cmd & 3, 0, 0),
        };
        ensure!(
            plain + count <= expected - out.len(),
            "RefPack output exceeds resource size"
        );
        out.extend_from_slice(input.split_off(..plain).context("short RefPack literal")?);
        ensure!(distance <= out.len(), "RefPack copy before start");
        for _ in 0..count {
            out.push(out[out.len() - distance]);
        }
        if cmd >= 0xfc || out.len() == expected {
            break;
        }
    }
    ensure!(out.len() == expected, "short RefPack output");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn zlib_round_trip_and_size_checks() {
        for plain in [Vec::new(), b"test data".repeat(10000)] {
            let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(&plain).unwrap();
            let compressed = enc.finish().unwrap();
            assert_eq!(decode(0x5a42, &compressed, plain.len()).unwrap(), plain);
            assert!(decode(0x5a42, &compressed, plain.len() + 1).is_err());
            assert!(decode(0x5a42, &compressed[..compressed.len() - 2], plain.len()).is_err());
            if !plain.is_empty() {
                assert!(decode(0x5a42, &compressed, plain.len() - 1).is_err());
            }
        }
    }

    #[test]
    fn refpack_round_trip_all_header_and_command_forms() {
        // Four literals, then short/medium/long copies all overlapping at distance one.
        // The final 0xff command supplies three trailing literals.
        let commands = [
            0xe0, b'a', b'b', b'c', b'd', 0x01, 0, b'x', 0x80, 0x40, 0, b'y', 0xc1, 0, 0, 0, b'z',
            0xff, b'E', b'N', b'D',
        ];
        let plain = b"abcdxxxxyyyyyzzzzzzEND";
        for flags in [0x10u8, 0x11, 0x90, 0x91] {
            let width = if flags & 0x80 == 0 { 3 } else { 4 };
            let mut bytes = vec![flags, 0xfb];
            if flags & 1 != 0 {
                let size = (2 + width * 2 + commands.len()) as u32;
                bytes.extend_from_slice(&size.to_be_bytes()[4 - width..]);
            }
            bytes.extend_from_slice(&(plain.len() as u32).to_be_bytes()[4 - width..]);
            bytes.extend_from_slice(&commands);
            for codec in [0xffff, 0xfffe] {
                assert_eq!(decode(codec, &bytes, plain.len()).unwrap(), plain);
            }
        }
    }

    #[test]
    fn refpack_indexed_as_uncompressed() {
        // 0x50 flags as in thumbnails2.package B93A9915; four literals "abcd" and the end command.
        let packed = [0x50, 0xfb, 0, 0, 4, 0xe0, b'a', b'b', b'c', b'd', 0xfc];
        assert_eq!(decode(0, &packed, 4).unwrap(), b"abcd");
        assert!(decode(0, &packed, 5).is_err());
    }

    #[test]
    fn rejects_bad_compression_and_refpack_bounds() {
        assert!(decode(7, &[], 0).is_err());
        assert_eq!(decode(0, b"hi", 2).unwrap(), b"hi");
        assert!(decode(0, b"hi", 3).is_err());
        for (bytes, size) in [
            (&[0x10, 0xfa][..], 0),
            (&[0x11, 0xfb, 0], 0),
            (&[0x10, 0xfb, 0, 0, 4, 0, 0], 4), // back-reference before start
            (&[0x10, 0xfb, 0, 0, 4, 0xe0, 1], 4), // missing literals
            (&[0x10, 0xfb, 0, 0, 2, 0xe0], 2), // output overrun
            (&[0x10, 0xfb, 0, 0, 3, 0xfc], 3), // early stop
            (&[0x10, 0xfb, 0, 0, 3, 0xfc], 0), // index size mismatch
            (&[0x10, 0xfb, 0, 0, 3, 0xc0], 3), // short command
        ] {
            assert!(decode(0xffff, bytes, size).is_err());
        }
    }
}
