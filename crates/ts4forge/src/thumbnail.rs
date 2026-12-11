//! The game stores thumbnail opacity in a grayscale PNG in a JPEG APP0 ALFA segment.
use anyhow::{Context, Result, ensure};
use ts4_image::Rgba8Image;

fn alpha(bytes: &[u8]) -> Result<Option<&[u8]>> {
    let mut rest = bytes.get(2..).context("truncated JPEG signature")?;
    while !rest.is_empty() {
        ensure!(rest[0] == 0xff, "invalid JPEG marker");
        while rest.first() == Some(&0xff) {
            rest = &rest[1..];
        }
        let (&kind, next) = rest.split_first().context("truncated JPEG marker")?;
        rest = next;
        match kind {
            0xda | 0xd9 => break,
            0x01 | 0xd0..=0xd7 => continue,
            _ => {}
        }
        let length = u16::from_be_bytes(
            rest.get(..2)
                .context("missing JPEG segment length")?
                .try_into()?,
        ) as usize;
        let segment = rest.get(2..length).context("invalid JPEG segment length")?;
        rest = &rest[length..];
        if kind == 0xe0 && segment.starts_with(b"ALFA") {
            let size =
                u32::from_be_bytes(segment.get(4..8).context("missing ALFA size")?.try_into()?)
                    as usize;
            let data = segment.get(8..).context("missing ALFA PNG")?;
            ensure!(data.len() == size, "incorrect ALFA payload length");
            return Ok(Some(data));
        }
    }
    Ok(None)
}

pub fn decode(bytes: &[u8]) -> Result<Rgba8Image> {
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return ts4_image::decode(bytes);
    }
    let mask = alpha(bytes)?;
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)?.into_rgba8();
    let (width, height) = image.dimensions();
    let mut data = image.into_raw();
    if let Some(mask) = mask {
        let opacity = ts4_image::decode(mask)?;
        ensure!(
            (opacity.width, opacity.height) == (width, height),
            "thumbnail mask dimensions do not match JPEG"
        );
        for (pixel, mask) in data.chunks_exact_mut(4).zip(opacity.data.chunks_exact(4)) {
            pixel[3] = mask[0];
        }
    }
    Ok(Rgba8Image {
        width,
        height,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jpeg_segments_bound_alpha() {
        let jpeg = b"\xff\xd8\xff\xe0\x00\x06JFIF\xff\xe0\x00\x0dALFA\x00\x00\x00\x03png\xff\xda";
        assert_eq!(alpha(jpeg).unwrap(), Some(&b"png"[..]));
        assert_eq!(
            alpha(b"\xff\xd8\xff\xff\x01\xff\xd0\xff\xd9").unwrap(),
            None
        );
        for bad in [
            &b"\xff\xd8\xff"[..],
            b"\xff\xd8\xff\xe0\x00\x01",
            b"\xff\xd8\xff\xe0\x00\x06ALFA",
            b"\xff\xd8\xff\xe0\x00\x0aALFA\0\0\0\x09",
        ] {
            assert!(alpha(bad).is_err());
        }
    }
}
