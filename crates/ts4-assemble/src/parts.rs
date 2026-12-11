//! Outfit and mesh selection from TS4SimRipper PreviewControl.cs, CASP.cs and RegionMap.cs.
use super::*;
use std::collections::HashSet;
use ts4_cas::ItemKind;
use ts4_mesh::RegionMap;
use ts4_sim::PartRef;

struct Selected {
    key: ResourceKey,
    casp: Arc<Casp>,
    shift: u64,
}

struct Candidate {
    selected: Selected,
    source: Arc<Casp>,
    lod: u8,
    meshes: Vec<(Geom, Vec<(u32, f32)>)>,
    had_mesh: bool,
    map: RegionMap,
}

fn outfit_parts(
    sim: &SimDescription,
    opts: &AssembleOptions,
    warnings: &mut Vec<String>,
) -> Result<Vec<PartRef>> {
    let index = opts.outfit.unwrap_or(sim.current_outfit);
    let mut refs = match sim.outfits.get(index) {
        Some(outfit) => outfit.parts.clone(),
        None if opts.outfit.is_some() => {
            anyhow::bail!("outfit {index} outside {} outfits", sim.outfits.len())
        }
        None => {
            warnings.push(format!(
                "current outfit {index} unavailable among {} outfits",
                sim.outfits.len()
            ));
            sim.outfits
                .first()
                .map(|outfit| outfit.parts.clone())
                .unwrap_or_default()
        }
    };
    for &(slot, instance) in &opts.overrides {
        refs.retain(|p| p.body_type != slot);
        if instance != 0 {
            refs.push(PartRef {
                instance,
                body_type: slot,
                color_shift: 0,
            });
        }
    }
    Ok(refs)
}

fn incompatible(part: &Casp, sim: &SimDescription) -> bool {
    let allowed = part.age_gender.gender();
    allowed != AgeGender::NONE
        && ((part.param_flags & 128 != 0 && !allowed.intersects(sim.gender.flag()))
            || (part.param_flags2 & 1 != 0 && !allowed.intersects(sim.frame.flag())))
}

fn geometry_slot(slot: BodyType) -> bool {
    matches!(
        slot,
        BodyType::HEAD
            | BodyType::BODY
            | BodyType::TOP
            | BodyType::BOTTOM
            | BodyType::SHOES
            | BodyType::TAIL
            | BodyType::EARS
            | BodyType::HAIR
    )
}

fn base_prefix(sim: &SimDescription) -> String {
    let age = match sim.age {
        Age::Baby => 'b',
        Age::Infant if sim.species == Species::Human => 'i',
        Age::Toddler if sim.species == Species::Human => 'p',
        Age::Infant | Age::Toddler | Age::Child => 'c',
        _ if sim.species == Species::Human => 'y',
        _ => 'a',
    };
    let kind = if adult_frame(sim) {
        gender_letter(sim.frame)
    } else {
        species_letter(sim.species, sim.age)
    };
    format!("{age}{kind}")
}

fn own_space(casp: &Casp, mesh: &Geom) -> bool {
    let uv_slot = if casp.uv_override == 0 {
        casp.body_type
    } else {
        BodyType(casp.uv_override)
    };
    casp.texture_space != 0
        || matches!(
            uv_slot,
            BodyType::HAIR
                | BodyType::HAT
                | BodyType::WINGS
                | BodyType::ACCESSORIES
                | BodyType::GLASSES
                | BodyType::NECKLACE
                | BodyType::EARRINGS
                | BodyType::EYECOLOR
                | BodyType::SECONDARY_EYE_COLOR
        )
        || (BodyType::BRACELET_LEFT.0..=BodyType::RING_MID_RIGHT.0).contains(&uv_slot.0)
        || matches!(mesh.shader, 0x5eda_9cde | 0x9416_95ae)
}

impl Assembler<'_> {
    fn select(
        &self,
        part: &PartRef,
        sim: &SimDescription,
        warnings: &mut Vec<String>,
    ) -> Option<Selected> {
        let key = self.key(rtype::CASP, part.instance);
        let casp = warned(self.casp(key), warnings)?;
        if incompatible(&casp, sim) {
            for id in [casp.opposite_gender_part, casp.fallback_part] {
                if id == 0 || id == part.instance {
                    continue;
                }
                let alt = self.key(rtype::CASP, id);
                if let Some(replacement) = warned(self.casp(alt), warnings)
                    && !incompatible(&replacement, sim)
                {
                    return Some(Selected {
                        key: alt,
                        casp: replacement,
                        shift: part.color_shift,
                    });
                }
            }
            warnings.push(format!(
                "no compatible replacement for {}; retaining {key}",
                casp.name
            ));
        }
        Some(Selected {
            key,
            casp,
            shift: part.color_shift,
        })
    }

    // A recolor can point at its parent's geometry. A naked link can supply the
    // underlying body mesh. Walk only as far as the first usable mesh source.
    fn candidate(&self, selected: Selected, wanted: u8, warnings: &mut Vec<String>) -> Candidate {
        let mut pending = vec![selected.key];
        let mut seen = HashSet::new();
        let mut had_mesh = false;
        while let Some(key) = pending.pop() {
            if !seen.insert(key) {
                continue;
            }
            let Some(source) = warned(self.casp(key), warnings) else {
                continue;
            };
            let mut choices: Vec<_> = source
                .lods
                .iter()
                .filter(|lod| !lod.geoms.is_empty())
                .collect();
            choices.sort_by_key(|lod| (lod.level.abs_diff(wanted), lod.level < wanted));
            for choice in choices {
                had_mesh = true;
                let map = selected
                    .casp
                    .region_map
                    .or(source.region_map)
                    .and_then(|k| warned(self.read(k, RegionMap::parse), warnings))
                    .unwrap_or_default();
                let meshes: Vec<_> = choice
                    .geoms
                    .iter()
                    .filter_map(|&k| {
                        let mesh = warned(
                            self.read(k, Geom::parse).and_then(|mesh| {
                                anyhow::ensure!(!mesh.vertices.is_empty(), "empty GEOM {k}");
                                Ok(mesh)
                            }),
                            warnings,
                        )?;
                        let layers = regions::regions(k, &map, &selected.casp.overrides);
                        Some((mesh, layers))
                    })
                    .collect();
                if !meshes.is_empty() {
                    let level = choice.level;
                    return Candidate {
                        selected,
                        source: Arc::clone(&source),
                        lod: level,
                        meshes,
                        had_mesh,
                        map,
                    };
                }
            }
            let naked = source
                .naked_key
                .filter(|_| geometry_slot(selected.casp.body_type) || had_mesh);
            pending.extend(
                [naked, source.parent_key]
                    .into_iter()
                    .flatten()
                    .filter(|k| k.rtype == rtype::CASP),
            );
        }
        let source = Arc::clone(&selected.casp);
        Candidate {
            selected,
            source,
            lod: wanted,
            meshes: Vec::new(),
            had_mesh,
            map: RegionMap::default(),
        }
    }

    fn textures(
        &self,
        casp: &Casp,
        parent: &Casp,
        meshes: &[Geom],
        shift: u64,
        warnings: &mut Vec<String>,
    ) -> PartTextures {
        let mut texture = |key: Option<ResourceKey>,
                           inherited: Option<ResourceKey>,
                           param: u32,
                           diffuse: bool| {
            for k in key
                .into_iter()
                .chain(inherited)
                .chain(meshes.iter().filter_map(|m| m.param_texture(param)))
            {
                if k.instance == 0 {
                    continue;
                }
                if self.index.source(&k).is_some() {
                    return Some(k);
                }
                if diffuse {
                    for kind in [
                        rtype::LRLE,
                        rtype::RLE2,
                        rtype::DDS,
                        rtype::DDS_UNCOMPRESSED,
                    ] {
                        let alt = ResourceKey::new(kind, k.group, k.instance);
                        if self.index.source(&alt).is_some() {
                            return Some(alt);
                        }
                    }
                }
                let message = format!("{} missing texture {k}", casp.name);
                if !warnings.contains(&message) {
                    warnings.push(message);
                }
            }
            None
        };
        PartTextures {
            diffuse: texture(casp.diffuse, parent.diffuse, 0x6cc0_fd85, true),
            shadow: texture(casp.shadow, parent.shadow, 0x22ad_8507, false),
            normal: texture(casp.normal_map, parent.normal_map, 0x6e56_548a, false),
            specular: texture(casp.specular, parent.specular, 0xad52_8a60, false),
            emission: texture(casp.emission, parent.emission, 0xf303_d152, false),
            color_shift: shift,
            sort_layer: casp.sort_layer,
            composition_method: casp.composition_method,
        }
    }

    pub(super) fn parts(
        &self,
        sim: &SimDescription,
        opts: &AssembleOptions,
        overlays: &mut Vec<(BodyType, ResourceKey, PartTextures)>,
        warnings: &mut Vec<String>,
    ) -> Result<Vec<BuildPart>> {
        let refs = outfit_parts(sim, opts, warnings)?;
        let mut selected: Vec<_> = refs
            .iter()
            .filter_map(|r| self.select(r, sim, warnings))
            .collect();
        let prefix = base_prefix(sim);
        let has = |slot| selected.iter().any(|s| s.casp.body_type == slot);
        let full = has(BodyType::BODY);
        let partial = has(BodyType::TOP) || has(BodyType::BOTTOM);
        let mut base_slots = Vec::new();
        if !has(BodyType::HEAD) {
            base_slots.push((BodyType::HEAD, "Head"));
        }
        if !full && !partial {
            if sim.species == Species::Human {
                base_slots.push((BodyType::BODY, "BodyComplete"));
            } else {
                base_slots.push((BodyType::BODY, "Body_Nude"));
            }
        }
        if partial && !full {
            if !has(BodyType::TOP) {
                base_slots.push((BodyType::TOP, "Top_Nude"));
            }
            if !has(BodyType::BOTTOM) {
                base_slots.push((BodyType::BOTTOM, "Bottom_Nude"));
            }
        }

        for (slot, suffix) in base_slots {
            let name = format!("{prefix}{suffix}");
            if let Some(item) = self.catalog.items.iter().find(|i| {
                i.kind == ItemKind::Part
                    && i.body_type == Some(slot)
                    && i.name.eq_ignore_ascii_case(&name)
            }) {
                if let Some(casp) = warned(self.casp(item.key), warnings) {
                    selected.push(Selected {
                        key: item.key,
                        casp,
                        shift: 0,
                    });
                }
            } else if matches!(slot, BodyType::TOP | BodyType::BOTTOM) {
                warnings.push(format!("missing base part {name}"));
            }
        }

        let flags: Vec<_> = selected
            .iter()
            .map(|s| [s.casp.exclude_part_flags, s.casp.exclude_part_flags2])
            .collect();
        let mut candidates: Vec<_> = selected
            .into_iter()
            .enumerate()
            .filter(|(i, s)| !regions::excluded_by_other(s.casp.body_type, *i, &flags))
            .map(|(_, s)| self.candidate(s, opts.lod, warnings))
            .collect();
        // A region map can deliberately hide an entire slot. Only missing or
        // unreadable geometry qualifies for a base mesh after this point.
        let available: HashSet<_> = candidates
            .iter()
            .filter(|c| !c.meshes.is_empty())
            .map(|c| c.selected.casp.body_type)
            .collect();
        let shoes = candidates
            .iter()
            .find(|c| c.selected.casp.body_type == BodyType::SHOES && !c.map.entries.is_empty())
            .map(|c| (regions::layer(&c.map, 3), regions::layer(&c.map, 2)));
        let mut boots_on_top = false;
        let mut max = regions::Layers::default();
        for c in &mut candidates {
            if matches!(c.selected.casp.body_type, BodyType::BOTTOM | BodyType::BODY)
                && let Some((shoe_knee, shoe_calf)) = shoes
                && !c.map.entries.is_empty()
            {
                let knee = regions::layer(&c.map, 3) < shoe_knee;
                let calf = regions::layer(&c.map, 2) < shoe_calf;
                boots_on_top |= knee || calf;
                c.meshes
                    .retain(|(_, r)| !regions::covered_by_shoes(r, knee, calf));
            }
            for (_, r) in &c.meshes {
                max.insert(r);
            }
        }
        let mut result = Vec::new();
        for c in candidates {
            let s = c.selected;
            let slot = s.casp.body_type;
            let meshes: Vec<_> = c
                .meshes
                .into_iter()
                .filter(|(_, r)| !max.hides(r))
                .map(|(m, _)| m)
                .collect();
            if meshes.is_empty() && c.had_mesh && slot != BodyType::HAIR {
                continue;
            }
            let mut textures_for = |meshes: &[Geom]| {
                let mut textures = self.textures(&s.casp, &c.source, meshes, s.shift, warnings);
                if slot == BodyType::SHOES && boots_on_top {
                    textures.sort_layer = 17000;
                }
                textures
            };
            if meshes.is_empty() {
                overlays.push((slot, s.key, textures_for(&[])));
                continue;
            }
            // A CASP can mix an opaque outfit mesh and a SimGlass mesh.
            let (own, shared): (Vec<_>, Vec<_>) =
                meshes.into_iter().partition(|m| own_space(&s.casp, m));
            for (meshes, own_texture_space) in [(shared, false), (own, true)] {
                if meshes.is_empty() {
                    continue;
                }
                let textures = textures_for(&meshes);
                result.push(BuildPart {
                    gender: c.source.age_gender.gender(),
                    lod: c.lod,
                    part: AssembledPart {
                        body_type: slot,
                        casp: s.key,
                        casp_name: s.casp.name.clone(),
                        own_texture_space,
                        textures,
                        meshes,
                    },
                });
            }
        }
        for (slot, suffix) in [(BodyType::HEAD, "Head"), (BodyType::BODY, "BodyComplete")] {
            if flags.iter().any(|&f| regions::excluded(slot, f)) {
                continue;
            }
            if available.contains(&slot)
                || (slot == BodyType::BODY
                    && (available.contains(&BodyType::TOP)
                        || available.contains(&BodyType::BOTTOM)))
            {
                continue;
            }
            let stem = format!("{prefix}{suffix}");
            let mut levels = vec![opts.lod];
            if opts.lod != 0 {
                levels.push(0);
            }
            let mut added = false;
            for level in levels {
                let name = format!("{stem}_lod{level}");
                let key = self.key(rtype::GEOM, fnv64(&name));
                let mesh = warned(self.read(key, Geom::parse), warnings).or_else(|| {
                    if level != 0 || !matches!(prefix.as_str(), "ym" | "yf" | "cu" | "pu") {
                        return None;
                    }
                    warned(
                        asset(&format!("{name}.simgeom"))
                            .and_then(Geom::parse)
                            .with_context(|| format!("bundled mesh {name}")),
                        warnings,
                    )
                });
                if let Some(mesh) = mesh {
                    result.push(BuildPart {
                        gender: sim.frame.flag(),
                        lod: level,
                        part: AssembledPart {
                            body_type: slot,
                            casp: ResourceKey::new(rtype::CASP, 0, 0),
                            casp_name: name,
                            meshes: vec![mesh],
                            textures: PartTextures::default(),
                            own_texture_space: false,
                        },
                    });
                    added = true;
                    break;
                }
            }
            if !added {
                warnings.push(format!("no usable {stem} base mesh"));
            }
        }
        if adult_frame(sim)
            && result
                .iter()
                .any(|p| p.part.body_type == BodyType::BOTTOM && p.gender == AgeGender::MALE)
            && let Some(top) = result
                .iter_mut()
                .find(|p| p.part.body_type == BodyType::TOP && p.gender == AgeGender::FEMALE)
            && let Some(mesh) = warned(
                asset("WaistFiller.simgeom")
                    .and_then(Geom::parse)
                    .context("waist filler"),
                warnings,
            )
        {
            top.part.meshes.push(mesh);
        }
        Ok(result)
    }
}
