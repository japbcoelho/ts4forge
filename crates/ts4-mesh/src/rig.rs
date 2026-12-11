//! Skeleton records from TS4SimRipper RIG.cs, Geometry.cs and Form1.GetTS4Rig.
use crate::{Bone, Result, Rig, binary::Reader};
use anyhow::{Context, bail, ensure};
use glam::{Mat4, Quat};
use ts4_types::{Age, Species};

fn bind_matrix(bone: &Bone) -> Mat4 {
    let mut q = bone.rotation.as_dquat();
    if q.length_squared() == 0.0 {
        q = Quat::IDENTITY.as_dquat();
    } else if (q.length_squared() - 1.0).abs() > 1e-6 {
        // Geometry.cs Quaternion.Balance reconstructs W with this signed expression.
        let m = q.x * q.x - q.y * q.y - q.z * q.z;
        if m <= 1.0 {
            q.w = (1.0 - m).sqrt();
        } else {
            q = q.normalize();
        }
    }
    let [x, y, z, w] = q.to_array();
    let s = bone.scale.as_dvec3();
    let t = bone.position.as_dvec3();
    // Geometry.cs places scale directly on the diagonal of its rotation matrix.
    Mat4::from_cols_array(
        &[
            s.x - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
            0.0,
            2.0 * (x * y - z * w),
            s.y - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
            0.0,
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            s.z - 2.0 * (x * x + y * y),
            0.0,
            t.x,
            t.y,
            t.z,
            1.0,
        ]
        .map(|v| v as f32),
    )
}

// BinaryReader.ReadChars uses a UTF-16 character count with UTF-8 bytes on disk.
fn bone_name(r: &mut Reader<'_>) -> Result<String> {
    let units = r.u32()? as usize;
    let prefix = r.rest.get(..units).context("truncated RIG bone name")?;
    let mut len = units;
    if !prefix.is_ascii() {
        let mut left = units;
        len = 0;
        while left > 0 {
            let first = *r.rest.get(len).context("truncated RIG character")?;
            let width = match first {
                0..=0x7f => 1,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => bail!("invalid UTF-8 in RIG bone name"),
            };
            left = left
                .checked_sub(if width == 4 { 2 } else { 1 })
                .context("split UTF-16 surrogate pair")?;
            len += width;
        }
    }
    Ok(std::str::from_utf8(r.take(len)?)?.to_owned())
}

impl Rig {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let _major = r.u32()?;
        let _minor = r.u32()?;
        let bones = r.list(60, |r| {
            let position = r.v3()?;
            let rotation = r.quat()?;
            let scale = r.v3()?;
            let name = bone_name(r)?;
            let _opposing = r.u32()?;
            let parent = r.u32()? as i32;
            let hash = r.u32()?;
            let _flags = r.u32()?;
            Ok(Bone {
                name,
                hash,
                parent: usize::try_from(parent).ok(),
                position,
                rotation,
                scale,
            })
        })?;
        let chains = r.count(16)?;
        for _ in 0..chains {
            let n = r.count(4)?;
            r.take(n * 4)?;
            r.take(12)?; // pole vector, slot offset, root
        }
        let rig = Self { bones };
        let mut visited = vec![0u8; rig.bones.len()];
        for i in 0..rig.bones.len() {
            let mut next = Some(i);
            while let Some(j) = next {
                ensure!(j < visited.len(), "RIG bone parent {j} out of range");
                if visited[j] == 2 {
                    break;
                }
                ensure!(visited[j] == 0, "cycle in RIG at bone {j}");
                visited[j] = 1;
                next = rig.bones[j].parent;
            }
            next = Some(i);
            while let Some(j) = next {
                if visited[j] == 2 {
                    break;
                }
                visited[j] = 2;
                next = rig.bones[j].parent;
            }
        }
        Ok(rig)
    }

    /// Compose local bind transforms in parent order, including rigs with forward references.
    pub fn world_matrices(&self) -> Vec<Mat4> {
        let mut world = vec![Mat4::IDENTITY; self.bones.len()];
        let mut seen = vec![false; self.bones.len()];
        let mut path = Vec::new();
        for i in 0..self.bones.len() {
            let mut current = Some(i);
            while let Some(j) = current.filter(|&j| j < self.bones.len() && !seen[j]) {
                seen[j] = true;
                path.push(j);
                current = self.bones[j].parent;
            }
            let mut transform = current
                .and_then(|j| world.get(j))
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            while let Some(j) = path.pop() {
                transform *= bind_matrix(&self.bones[j]);
                world[j] = transform;
            }
        }
        world
    }

    pub fn bone_by_hash(&self, hash: u32) -> Option<usize> {
        self.bones.iter().position(|b| b.hash == hash)
    }

    pub fn bundled(species: Species, age: Age) -> Result<Self> {
        macro_rules! rig {
            ($name:literal) => {
                include_bytes!(concat!("../data/S4_", $name, "_RIG.grannyrig")).as_slice()
            };
        }
        use Age::*;
        use Species::*;
        // DisplaySim normalizes Teen through Elder before calling GetTS4Rig.
        let age = match age {
            Teen | YoungAdult | Elder => Adult,
            age => age,
        };
        // Form1's fallback compares the numeric age flag with Teen. Infant (0x80)
        // therefore uses Adult when an in-game iuRig could not be found.
        let bytes = match (species, age) {
            (Human, Adult | Infant) => rig!("Adult"),
            (Human, Child) => rig!("Child"),
            (Human, Toddler) => rig!("Toddler"),
            (Dog, Child) => rig!("ChildDog"),
            (Cat, Child) => rig!("ChildCat"),
            (Horse, Child) => rig!("ChildHorse"),
            (Dog, Adult) => rig!("AdultDog"),
            (Cat, Adult) => rig!("AdultCat"),
            (LittleDog, Adult) => rig!("AdultLittleDog"),
            (Fox, Adult) => rig!("AdultFox"),
            (Horse, Adult) => rig!("AdultHorse"),
            _ => bail!("no bundled RIG for {species:?} {age:?}"),
        };
        Self::parse(bytes)
    }
}
