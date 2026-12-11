//! Checked reads shared by the CAS resource layouts in TS4SimRipper.
use crate::Result;
use anyhow::{Context, ensure};
use ts4_types::ResourceKey;

pub(crate) struct Reader<'a>(pub &'a [u8]);
impl<'a> Reader<'a> {
    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let (v, rest) = self
            .0
            .split_at_checked(len)
            .context("truncated CAS resource")?;
        self.0 = rest;
        Ok(v)
    }
    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }
    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into()?))
    }
    pub fn float(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    pub fn count(&mut self, width: usize) -> Result<usize> {
        let n = self.u32()? as usize;
        ensure!(
            n <= self.0.len() / width,
            "record count {n} exceeds available data"
        );
        Ok(n)
    }
    pub fn tags(&mut self, wide: bool) -> Result<Vec<(u16, u32)>> {
        (0..self.count(if wide { 6 } else { 4 })?)
            .map(|_| {
                Ok((
                    self.u16()?,
                    if wide {
                        self.u32()?
                    } else {
                        self.u16()? as u32
                    },
                ))
            })
            .collect()
    }
    pub fn colors(&mut self) -> Result<Vec<u32>> {
        (0..self.byte()?).map(|_| self.u32()).collect()
    }
    pub fn itg(&mut self) -> Result<ResourceKey> {
        let instance = self.u64()?;
        Ok(ResourceKey::new(self.u32()?, self.u32()?, instance))
    }
    pub fn optional_itg(&mut self) -> Result<Option<ResourceKey>> {
        let key = self.itg()?;
        Ok((key.instance != 0).then_some(key))
    }
    pub fn utf16_name(&mut self) -> Result<String> {
        let mut len = 0u32;
        for shift in (0..=28).step_by(7) {
            let b = self.byte()?;
            ensure!(shift != 28 || b <= 7, "invalid 7-bit string length");
            len |= u32::from(b & 127) << shift;
            if b < 128 {
                ensure!(len % 2 == 0, "odd UTF-16 byte count");
                let units = self
                    .take(len as usize)?
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]));
                return Ok(char::decode_utf16(units).collect::<std::result::Result<String, _>>()?);
            }
        }
        anyhow::bail!("unterminated string length")
    }
}
