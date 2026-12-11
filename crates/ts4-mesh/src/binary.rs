//! Little-endian fields and resource envelopes shared by the TS4SimRipper formats.
use crate::Result;
use anyhow::{Context, ensure};
use glam::{Quat, Vec2, Vec3};
use ts4_types::ResourceKey;

pub(crate) struct Reader<'a> {
    pub rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let (head, tail) = self
            .rest
            .split_at_checked(len)
            .context("truncated binary field")?;
        self.rest = tail;
        Ok(head)
    }
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into()?)
    }
    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    pub fn v2(&mut self) -> Result<Vec2> {
        Ok(Vec2::new(self.f32()?, self.f32()?))
    }
    pub fn v3(&mut self) -> Result<Vec3> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
    pub fn quat(&mut self) -> Result<Quat> {
        Ok(Quat::from_xyzw(
            self.f32()?,
            self.f32()?,
            self.f32()?,
            self.f32()?,
        ))
    }
    pub fn tgi(&mut self) -> Result<ResourceKey> {
        Ok(ResourceKey::new(self.u32()?, self.u32()?, self.u64()?))
    }
    pub fn itg(&mut self) -> Result<ResourceKey> {
        let instance = self.u64()?;
        Ok(ResourceKey::new(self.u32()?, self.u32()?, instance))
    }
    pub fn check_count(&self, count: usize, stride: usize) -> Result<()> {
        ensure!(
            stride > 0 && count <= self.rest.len() / stride,
            "count {count} exceeds available records of {stride} bytes"
        );
        Ok(())
    }
    pub fn count(&mut self, stride: usize) -> Result<usize> {
        let n = self.u32()? as usize;
        self.check_count(n, stride)?;
        Ok(n)
    }
    pub fn list<T>(
        &mut self,
        stride: usize,
        mut read: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let n = self.count(stride)?;
        (0..n).map(|_| read(self)).collect()
    }
}

/// The first object is the primary payload in the BOND, BGEO and region-map resource wrappers.
pub(crate) fn payload(bytes: &[u8]) -> Result<Reader<'_>> {
    let mut r = Reader::new(bytes);
    let _context = r.u32()?;
    let keys = [r.u32()?, r.u32()?, r.u32()?]
        .into_iter()
        .map(u64::from)
        .sum::<u64>();
    let objects = r.u32()? as usize;
    r.take(usize::try_from(keys * 16)?)?;
    r.check_count(objects, 8)?;
    ensure!(objects > 0, "resource contains no object");
    let offset = r.u32()? as usize;
    let size = r.u32()? as usize;
    ensure!(
        offset >= bytes.len() - r.rest.len() + (objects - 1) * 8,
        "object overlaps its header"
    );
    Ok(Reader::new(
        bytes
            .get(offset..)
            .and_then(|s| s.get(..size))
            .context("invalid object bounds")?,
    ))
}
