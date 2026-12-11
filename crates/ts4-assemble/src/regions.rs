//! Mesh visibility rules from TS4SimRipper PreviewControl.cs and RegionMap.cs.
use std::collections::HashMap;
use ts4_mesh::RegionMap;
use ts4_types::{BodyType, ResourceKey};

pub(super) fn excluded(slot: BodyType, flags: [u64; 2]) -> bool {
    flags
        .get((slot.0 / 64) as usize)
        .is_some_and(|word| word & (1 << (slot.0 % 64)) != 0)
}

pub(super) fn excluded_by_other(slot: BodyType, index: usize, masks: &[[u64; 2]]) -> bool {
    masks
        .iter()
        .enumerate()
        .any(|(i, &flags)| i != index && excluded(slot, flags))
}

pub(super) fn regions(
    key: ResourceKey,
    map: &RegionMap,
    overrides: &[(u8, f32)],
) -> Vec<(u32, f32)> {
    let mut layers = std::collections::BTreeMap::<u32, f32>::new();
    for (region, layer, _, keys) in &map.entries {
        if !keys.contains(&key) {
            continue;
        }
        if *region == 0 {
            return Vec::new();
        }
        let priority = overrides
            .iter()
            .find(|(r, _)| u32::from(*r) == *region)
            .map_or(*layer, |(_, layer)| *layer);
        layers
            .entry(*region)
            .and_modify(|old| *old = old.max(priority))
            .or_insert(priority);
    }
    layers.into_iter().collect()
}

pub(super) fn layer(map: &RegionMap, region: u32) -> f32 {
    map.entries
        .iter()
        .filter(|(id, ..)| *id == region)
        .map(|(_, layer, ..)| *layer)
        .fold(-1.0, f32::max)
}

pub(super) fn covered_by_shoes(regions: &[(u32, f32)], knee: bool, calf: bool) -> bool {
    regions
        .iter()
        .any(|&(r, _)| (knee && r == 2) || ((knee || calf) && r == 1))
}

#[derive(Default)]
pub(super) struct Layers(HashMap<u32, f32>);

impl Layers {
    pub(super) fn insert(&mut self, regions: &[(u32, f32)]) {
        for &(id, layer) in regions {
            self.0
                .entry(id)
                .and_modify(|v| *v = v.max(layer))
                .or_insert(layer);
        }
    }

    pub(super) fn hides(&self, regions: &[(u32, f32)]) -> bool {
        regions
            .iter()
            .any(|(id, layer)| self.0.get(id).is_some_and(|highest| highest > layer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ts4_types::rtype;

    #[test]
    fn excludes_slots_across_both_flag_words() {
        let flags = [1 << 7, 1 << 9];
        assert!(excluded(BodyType::BOTTOM, flags));
        assert!(excluded(BodyType::FINGERNAILS, flags));
        assert!(!excluded(BodyType::TOP, flags));
        assert!(!excluded(BodyType(137), flags));
        let masks = [flags, [0, 0]];
        assert!(!excluded_by_other(BodyType::BOTTOM, 0, &masks));
        assert!(excluded_by_other(BodyType::FINGERNAILS, 1, &masks));
    }

    #[test]
    fn highest_layer_hides_only_competing_meshes() {
        let key = ResourceKey::new(rtype::GEOM, 0, 1);
        let base = ResourceKey::new(rtype::GEOM, 0, 2);
        let map = RegionMap {
            entries: vec![
                (7, 2., false, vec![key, base]),
                (7, 1., false, vec![key]),
                (0, 0., false, vec![base]),
            ],
        };
        let low = regions(key, &map, &[]);
        assert_eq!(low, vec![(7, 2.)]);
        let high = regions(key, &map, &[(7, 4.)]);
        let mut max = Layers::default();
        max.insert(&high);
        max.insert(&low);
        assert!(max.hides(&low));
        assert!(!max.hides(&high));
        assert!(!max.hides(&regions(base, &map, &[])));
        assert!(!max.hides(&[(8, 1.)]));
    }

    #[test]
    fn boots_cover_trouser_regions_below_their_height() {
        assert!(covered_by_shoes(&[(2, 1.)], true, false));
        assert!(!covered_by_shoes(&[(2, 1.)], false, true));
        assert!(covered_by_shoes(&[(1, 1.)], false, true));
        assert!(!covered_by_shoes(&[(3, 1.)], true, true));
    }
}
