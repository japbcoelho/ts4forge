//! TrayMetadata and FamilyData follow TS4SimRipper Proto/Exchange.cs and Proto/Sims.cs.
//! The length-framed household payload has a trailer outside the protobuf.

use crate::{
    Result, SimListing,
    proto::{FamilyAccount, FamilyData, TrayMetadata},
    save,
};
use anyhow::{Context, bail, ensure};
use prost::Message;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn extension(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|v| v.to_str())
        .is_some_and(|v| v.eq_ignore_ascii_case(expected))
}

fn identifier(path: &Path) -> Option<&str> {
    let stem = path.file_stem()?.to_str()?;
    Some(stem.rsplit('!').next().unwrap_or(stem))
}

fn sibling(path: &Path, ext: &str) -> Result<PathBuf> {
    let id = identifier(path).context("invalid tray filename")?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut matched = None;
    for entry in fs::read_dir(parent)? {
        let candidate = entry?.path();
        if extension(&candidate, ext)
            && identifier(&candidate).is_some_and(|v| v.eq_ignore_ascii_case(id))
        {
            ensure!(
                matched.is_none(),
                "multiple .{ext} files for tray instance {id}"
            );
            matched = Some(candidate);
        }
    }
    matched.with_context(|| {
        format!(
            "missing .{ext} for tray instance {id} in {}",
            parent.display()
        )
    })
}

fn payload(bytes: &[u8], start: usize) -> Result<&[u8]> {
    let len = u32::from_le_bytes(
        bytes
            .get(start - 4..start)
            .context("truncated tray header")?
            .try_into()?,
    ) as usize;
    bytes
        .get(start..)
        .and_then(|b| b.get(..len))
        .context("truncated tray payload")
}

fn family(bytes: &[u8]) -> Result<FamilyAccount> {
    ensure!(
        bytes.starts_with(&2_u32.to_le_bytes()),
        "invalid householdbinary type"
    );
    // Current files have a reserved word, a second length, and a trailer.
    // Earlier households have a single length directly before FamilyData.
    let start = if bytes.get(8..12) == Some(&[0; 4]) {
        let outer = u32::from_le_bytes(bytes[4..8].try_into()?) as usize;
        ensure!(
            outer == bytes.len() - 4,
            "incorrect householdbinary outer length"
        );
        16
    } else {
        8
    };
    let family = FamilyData::decode(payload(bytes, start)?)?;
    let account = family
        .account
        .context("householdbinary is missing its family account")?;
    ensure!(!account.sims.is_empty(), "empty householdbinary family");
    Ok(account)
}

pub(crate) fn read(path: &Path) -> Result<Vec<SimListing>> {
    let (file, metadata) = if extension(path, "trayitem") {
        let bytes = fs::read(path)?;
        ensure!(
            bytes.starts_with(&0_u32.to_le_bytes()),
            "invalid trayitem type"
        );
        let meta = TrayMetadata::decode(payload(&bytes, 8)?)?;
        ensure!(
            meta.kind == 1,
            "tray item is not a household (type {})",
            meta.kind
        );
        (sibling(path, "householdbinary")?, Some(meta.name))
    } else if extension(path, "householdbinary") {
        (path.to_owned(), None)
    } else {
        bail!(
            "expected .trayitem or .householdbinary, got {}",
            path.display()
        );
    };
    let family =
        family(&fs::read(&file)?).with_context(|| format!("decoding {}", file.display()))?;
    let name = if family.name.is_empty() {
        metadata.as_deref()
    } else {
        Some(family.name.as_str())
    };
    family
        .sims
        .into_iter()
        .enumerate()
        .map(|(i, s)| save::listing(s, i, path, name, None))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn family_payload() -> Vec<u8> {
        // FamilyData.account -> name "A", SimData: fixed64 ID 7,
        // first name "J", female young adult. Encoded independently of prost.
        vec![
            10, 22, 26, 1, b'A', 50, 17, 9, 7, 0, 0, 0, 0, 0, 0, 0, 42, 1, b'J', 56, 128, 64, 64,
            16,
        ]
    }
    fn framed(kind: u32, data: &[u8]) -> Vec<u8> {
        [
            kind.to_le_bytes().as_slice(),
            &(data.len() as u32).to_le_bytes(),
            data,
        ]
        .concat()
    }
    #[test]
    fn nested_and_classic_tray_pair_and_base_edits() {
        let dir = tempfile::tempdir().unwrap();
        let item = dir.path().join("0x00000001!0x00AB.trayitem");
        let binary = dir.path().join("0x00000000!0x00ab.householdbinary");
        fs::write(&item, framed(0, &[16, 1, 34, 1, b'X'])).unwrap();
        let payload = family_payload();
        let classic = framed(2, &payload);
        let mut nested = framed(2, &[framed(0, &payload), vec![0xff; 5]].concat());
        let outer = (nested.len() - 4) as u32;
        nested[4..8].copy_from_slice(&outer.to_le_bytes());
        for bytes in [classic, nested] {
            fs::write(&binary, bytes).unwrap();
            let rows = read(&item).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].sim.sim_id, 7);
            assert_eq!(rows[0].sim.household.as_deref(), Some("A"));
            assert_eq!(rows[0].sim.first_name, "J");
            assert_eq!(read(&binary).unwrap()[0].sim.first_name, "J");
        }
        let spec = dir.path().join("edits.toml");
        fs::write(
            &spec,
            "base='tray:0x00000001!0x00AB.trayitem#0'\nlast_name='Edited'",
        )
        .unwrap();
        let sim = crate::SimSpec::from_path(&spec)
            .unwrap()
            .resolve(&ts4_cas::Catalog::default())
            .unwrap();
        assert_eq!(
            (sim.sim_id, sim.first_name.as_str(), sim.last_name.as_str()),
            (7, "J", "Edited")
        );
    }
    #[test]
    fn missing_duplicate_truncated_and_non_household_tray() {
        let dir = tempfile::tempdir().unwrap();
        let item = dir.path().join("1!0001.trayitem");
        fs::write(&item, framed(0, &[16, 1])).unwrap();
        assert!(read(&item).is_err());
        let binary = dir.path().join("2!0001.householdbinary");
        fs::write(&binary, framed(2, &family_payload())).unwrap();
        fs::write(dir.path().join("3!0001.householdbinary"), []).unwrap();
        assert!(read(&item).unwrap_err().to_string().contains("multiple"));
        let valid = framed(2, &family_payload());
        for n in 0..valid.len() {
            assert!(family(&valid[..n]).is_err());
        }
        fs::write(&item, framed(0, &[16, 2])).unwrap();
        assert!(
            read(&item)
                .unwrap_err()
                .to_string()
                .contains("not a household")
        );
    }
}
