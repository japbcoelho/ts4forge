//! Extract the mask reference in PeltLayer.cs. Bounds-check the remaining
//! thumbnail, count and six-byte CAS tags before accepting the resource.
use anyhow::{Context, Result, ensure};

pub fn mask_instance(bytes: &[u8]) -> Result<u64> {
    let version = u32::from_le_bytes(bytes.get(..4).context("missing pelt version")?.try_into()?);
    let offset = 17 + if version > 5 { 8 } else { 0 } + if version >= 8 { 5 } else { 0 };
    let header = bytes.get(..offset + 20).context("truncated pelt header")?;
    let count = u32::from_le_bytes(header[offset + 16..].try_into()?) as usize;
    ensure!(
        count <= (bytes.len() - header.len()) / 6,
        "truncated pelt tags"
    );
    Ok(u64::from_le_bytes(header[offset..offset + 8].try_into()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versioned_texture_reference_and_truncations() {
        for (version, offset) in [(5u32, 17usize), (6, 25), (7, 25), (8, 30), (9, 30)] {
            let mut bytes = vec![0x55; offset + 26];
            bytes[..4].copy_from_slice(&version.to_le_bytes());
            bytes[offset..offset + 8].copy_from_slice(&123456789u64.to_le_bytes());
            bytes[offset + 16..offset + 20].copy_from_slice(&1u32.to_le_bytes());
            assert_eq!(mask_instance(&bytes).unwrap(), 123456789);
            for end in 0..bytes.len() {
                assert!(mask_instance(&bytes[..end]).is_err());
            }
        }
    }
}
