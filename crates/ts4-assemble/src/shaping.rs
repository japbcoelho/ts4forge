//! Resource lists and frame corrections from TS4SimRipper Form1.cs and PreviewControl.cs.
//! Geometry.cs supplies the weighted-quaternion convention used by BOND.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use ts4_cas::{Sculpt, Smod};
use ts4_mesh::{Bgeo, Bond};
use ts4_morph::{Dmap, Morph, MorphMap, ShapeOrNormals};

const HUMAN_PHYSIQUE: [&str; 9] = [
    "Body_Heavy",
    "Body_Fit",
    "Body_Lean",
    "Body_Bony",
    "Body_Pregnant",
    "Hips_Wide",
    "Hips_Narrow",
    "Waist_Wide",
    "Waist_Narrow",
];
const ANIMAL_PHYSIQUE: [&str; 9] = [
    "Body_Fat",
    "Body_Fit",
    "Body_Skinny",
    "Body_Bony",
    "Body_Pregnant",
    "Hips_Wide",
    "Hips_Narrow",
    "Waist_Wide",
    "Waist_Narrow",
];

#[derive(Default)]
struct Recipe {
    geometry: Vec<(ResourceKey, f32)>,
    maps: Vec<MapStep>,
    bones: Vec<(ResourceKey, f32)>,
}

struct MapStep {
    shape: Option<ResourceKey>,
    normals: Option<ResourceKey>,
    weight: f32,
    region: u32,
}

impl Recipe {
    fn add(
        &mut self,
        geometry: &[ResourceKey],
        shape: Option<ResourceKey>,
        normals: Option<ResourceKey>,
        bone: Option<ResourceKey>,
        region: u32,
        weight: f32,
    ) {
        self.geometry.extend(
            geometry
                .iter()
                .filter(|k| k.instance != 0)
                .map(|k| (*k, weight)),
        );
        if shape.is_some() || normals.is_some() {
            self.maps.push(MapStep {
                shape,
                normals,
                region,
                weight,
            });
        }
        if let Some(key) = bone.filter(|k| k.instance != 0) {
            self.bones.push((key, weight));
        }
    }
}

fn physique_prefix(sim: &SimDescription) -> String {
    let age = match (sim.species, sim.age) {
        (Species::Human, Age::Teen | Age::YoungAdult | Age::Adult) => 'y',
        (Species::Human, Age::Elder) => 'e',
        (Species::Human, Age::Toddler) => 'p',
        (_, Age::Baby) => 'b',
        (_, Age::Infant) => 'i',
        (_, Age::Child | Age::Toddler) => 'c',
        _ => 'a',
    };
    let gender = if sim.species == Species::Human && (adult_frame(sim) || sim.age == Age::Infant) {
        gender_letter(sim.frame)
    } else {
        species_letter(sim.species, sim.age)
    };
    format!("{age}{gender}")
}

fn decode_map(bytes: &[u8], kind: ShapeOrNormals) -> Result<MorphMap> {
    let dmap = Dmap::parse(bytes)?;
    anyhow::ensure!(dmap.kind == kind, "expected {kind:?}, got {:?}", dmap.kind);
    anyhow::ensure!(!dmap.is_empty(), "empty {kind:?} deformer map");
    dmap.to_morph_map()
}

fn shape_for_normals(normals: &MorphMap) -> MorphMap {
    MorphMap {
        map_width: normals.map_width,
        map_height: normals.map_height,
        min_col: normals.min_col,
        max_col: normals.max_col,
        min_row: normals.min_row,
        max_row: normals.max_row,
        kind: ShapeOrNormals::Shape,
        skin: vec![[0.; 3]; normals.skin.len()],
        robe: vec![[0.; 3]; normals.robe.len()],
        robe_rows: normals.robe_rows.clone(),
    }
}

fn map_domain(map: &MorphMap) -> [u32; 6] {
    [
        map.map_width,
        map.map_height,
        map.min_col,
        map.max_col,
        map.min_row,
        map.max_row,
    ]
}

fn matches_region(slot: BodyType, region: u32) -> bool {
    match region {
        9 => slot == BodyType::EARS,
        31 => slot == BodyType::TAIL,
        _ => true,
    }
}

// Geometry.cs Balance reconstructs W on compressed, non-unit quaternions.
fn balanced(mut q: glam::Quat) -> glam::Quat {
    if (q.length_squared() - 1.).abs() > 1e-6 {
        let m = q.x * q.x - q.y * q.y - q.z * q.z;
        if m <= 1. {
            q.w = (1. - m).sqrt();
        }
    }
    q.normalize()
}

fn meshes_for(parts: &mut [BuildPart], select: impl Fn(&BuildPart) -> bool) -> Vec<&mut Geom> {
    parts
        .iter_mut()
        .filter(|p| select(p))
        .flat_map(|p| p.part.meshes.iter_mut())
        .collect()
}

fn torso(part: &BuildPart) -> bool {
    matches!(part.part.body_type, BodyType::BODY | BodyType::TOP)
}

impl Assembler<'_> {
    fn named_maps(&self, name: &str, weight: f32) -> MapStep {
        MapStep {
            shape: Some(self.key(rtype::DEFORMER_MAP, fnv64(&format!("{name}_Shape")))),
            normals: Some(self.key(rtype::DEFORMER_MAP, fnv64(&format!("{name}_Normals")))),
            weight,
            region: 99,
        }
    }

    fn modifier(
        &self,
        recipe: &mut Recipe,
        sim: &SimDescription,
        id: u64,
        amount: f32,
        use_scale: bool,
        warnings: &mut Vec<String>,
    ) {
        if amount == 0. {
            return;
        }
        let key = self.key(rtype::SIM_MODIFIER, id);
        if let Some(smod) = warned(self.read(key, Smod::parse), warnings) {
            let scale = if use_scale {
                self.tuning
                    .scale(id, sim.age.flag() | sim.gender.flag(), sim.species as u32)
            } else {
                1.
            };
            let weight = amount * scale;
            if !weight.is_finite() {
                warnings.push(format!("non-finite weight for modifier {key}"));
                return;
            }
            if weight != 0. {
                recipe.add(
                    &smod.bgeo,
                    smod.dmap_shape,
                    smod.dmap_normal,
                    smod.bone_pose,
                    if use_scale { smod.region } else { 99 },
                    weight,
                );
            }
        }
    }

    fn recipe(&self, sim: &SimDescription, warnings: &mut Vec<String>) -> Recipe {
        let mut recipe = Recipe::default();
        let prefix = physique_prefix(sim);
        for (i, &weight) in sim.physique.iter().enumerate() {
            if weight == 0. {
                continue;
            }
            if !weight.is_finite() {
                warnings.push(format!("non-finite physique weight at {i}"));
                continue;
            }
            if sim.species == Species::Human {
                let name = format!("{prefix}{}", HUMAN_PHYSIQUE[i]);
                recipe.maps.push(self.named_maps(&name, weight));
            } else {
                let id = fnv64(&format!("{prefix}headModifier_{}", ANIMAL_PHYSIQUE[i]));
                self.modifier(&mut recipe, sim, id, weight, false, warnings);
            }
        }
        if sim.species == Species::Human {
            if sim.age == Age::Elder {
                recipe
                    .maps
                    .push(self.named_maps(&format!("{prefix}Body_Average"), 1.));
            }
            if sim.occult & 32 != 0 {
                recipe.maps.push(
                    self.named_maps(&format!("y{}Body_Werewolf", gender_letter(sim.frame)), 1.),
                );
            }
        }
        // Form1.cs order: physique, sculpts, face modifiers, body modifiers. Bone poses update the
        // rig as they apply, so the order changes the result.
        // The last sculpt in each region wins, including when presets overlay one another.
        let mut sculpts = BTreeMap::new();
        for &id in &sim.sculpts {
            if let Some(sculpt) = warned(
                self.read(self.key(rtype::SCULPT, id), Sculpt::parse),
                warnings,
            ) {
                sculpts.insert(sculpt.region, sculpt);
            }
        }
        for (region, sculpt) in sculpts {
            recipe.add(
                &sculpt.bgeo,
                sculpt.dmap_shape,
                sculpt.dmap_normal,
                sculpt.bone_delta,
                region,
                1.,
            );
        }
        for &(id, amount) in sim.face_modifiers.iter().chain(&sim.body_modifiers) {
            self.modifier(&mut recipe, sim, id, amount, true, warnings);
        }
        recipe
    }

    fn load_map(
        &self,
        key: Option<ResourceKey>,
        bundled: Option<&str>,
        kind: ShapeOrNormals,
        warnings: &mut Vec<String>,
    ) -> Option<MorphMap> {
        key.filter(|k| k.instance != 0)
            .and_then(|k| warned(self.read(k, |b| decode_map(b, kind)), warnings))
            .or_else(|| {
                let name = bundled?;
                warned(
                    asset(name)
                        .and_then(|b| decode_map(b, kind))
                        .with_context(|| format!("bundled {name}")),
                    warnings,
                )
            })
    }

    fn maps(
        &self,
        meshes: &mut [&mut Geom],
        step: &MapStep,
        fallback: Option<&str>,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        if meshes.is_empty() {
            return Ok(());
        }
        let shape_file = fallback.map(|name| format!("{name}_Shape.deformermap"));
        let normal_file = fallback.map(|name| format!("{name}_Normals.deformermap"));
        let shape = self.load_map(
            step.shape,
            shape_file.as_deref(),
            ShapeOrNormals::Shape,
            warnings,
        );
        let normals = self.load_map(
            step.normals,
            normal_file.as_deref(),
            ShapeOrNormals::Normals,
            warnings,
        );
        let mut stages = Vec::new();
        let neutral;
        // Some modifiers have normals only. Normal and position crops can also
        // differ. A zero position map in the normal crop keeps UV sampling correct.
        let same = shape
            .as_ref()
            .zip(normals.as_ref())
            .is_some_and(|(s, n)| map_domain(s) == map_domain(n));
        if let Some(s) = &shape {
            stages.push(Morph::Dmap {
                shape: s,
                normals: normals.as_ref().filter(|_| same),
                weight: step.weight,
            });
        }
        if let Some(n) = normals.as_ref().filter(|_| !same) {
            neutral = shape_for_normals(n);
            stages.push(Morph::Dmap {
                shape: &neutral,
                normals: Some(n),
                weight: step.weight,
            });
        }
        if !stages.is_empty() {
            self.morph.apply_many(meshes, &stages).with_context(|| {
                format!(
                    "applying shape {:?}, normals {:?}",
                    step.shape, step.normals
                )
            })?;
        }
        Ok(())
    }

    fn bone(
        &self,
        key: ResourceKey,
        weight: f32,
        meshes: &mut [&mut Geom],
        rig: &mut Rig,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        if meshes.is_empty() {
            return Ok(());
        }
        let Some(bond) = warned(self.read(key, Bond::parse), warnings) else {
            return Ok(());
        };
        if rig.bones.is_empty() {
            warnings.push(format!("no skeleton for BOND {key}"));
            return Ok(());
        }
        self.morph
            .apply_many(
                meshes,
                &[Morph::Bond {
                    bond: &bond,
                    rig,
                    weight,
                }],
            )
            .with_context(|| format!("applying bone delta {key}"))?;
        // Keep the exported bind pose synchronized with the pose used by the
        // GPU skinning palette. Only joint metadata is updated here.
        let mut children = vec![Vec::new(); rig.bones.len()];
        for (i, bone) in rig.bones.iter().enumerate() {
            if let Some(group) = bone.parent.and_then(|parent| children.get_mut(parent)) {
                group.push(i);
            }
        }
        for adjust in &bond.adjustments {
            let Some(index) = rig.bone_by_hash(adjust.bone_hash) else {
                warnings.push(format!("BOND {key}: missing bone {:08X}", adjust.bone_hash));
                continue;
            };
            let bone = &mut rig.bones[index];
            let [x, y, z, w] = balanced(adjust.rotation).to_array();
            let weighted = glam::Quat::from_xyzw(x * weight, y * weight, z * weight, w);
            let rotation = if weighted.length_squared() > 0. {
                weighted.normalize()
            } else {
                glam::Quat::IDENTITY
            };
            bone.position += adjust.offset * weight;
            bone.rotation = (balanced(bone.rotation) * rotation).normalize();
            if adjust.scale != glam::Vec3::ZERO {
                // RIG.cs scales descendant offsets, including grandchildren.
                let mut descendants = children[index].clone();
                let factor = glam::Vec3::ONE + adjust.scale * weight;
                while let Some(child) = descendants.pop() {
                    rig.bones[child].position *= factor;
                    descendants.extend(children[child].iter().copied());
                }
            }
        }
        Ok(())
    }

    fn frame(
        &self,
        sim: &SimDescription,
        parts: &mut [BuildPart],
        rig: &mut Rig,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        if !adult_frame(sim) {
            return Ok(());
        }
        if sim.gender == Gender::Female && sim.frame == Gender::Male {
            let mut chests = meshes_for(parts, |p| torso(p) && p.gender == AgeGender::MALE);
            let step = MapStep {
                shape: None,
                normals: None,
                weight: 1.,
                region: 99,
            };
            self.maps(&mut chests, &step, Some("ymBody_Female"), warnings)?;
            for p in parts
                .iter_mut()
                .filter(|p| torso(p) && p.gender == AgeGender::MALE)
            {
                p.gender = AgeGender::FEMALE;
            }
        }
        let (shape, normals, fallback) = match (sim.frame, sim.gender) {
            (Gender::Male, _) => (0x73290F92433C9DCC, 0xBD2A4BDE5C973977, "yfBody_Male"),
            (Gender::Female, Gender::Male) => {
                (0x27FE2BD7D11FDE65, 0x7A9D44AB67D00802, "ymBody_Female")
            }
            (Gender::Female, Gender::Female) => {
                (0xA1A3F64ED26BCED8, 0x8ABEBBC4544AAE5B, "ymBody_Female")
            }
        };
        let step = MapStep {
            shape: Some(self.key(rtype::DEFORMER_MAP, shape)),
            normals: Some(self.key(rtype::DEFORMER_MAP, normals)),
            weight: 1.,
            region: 99,
        };
        let mut meshes = meshes_for(parts, |p| {
            p.gender != AgeGender::NONE && !p.gender.intersects(sim.frame.flag())
        });
        self.maps(&mut meshes, &step, Some(fallback), warnings)?;
        if sim.gender == Gender::Male {
            let mut chests = meshes_for(parts, |p| torso(p) && p.gender == AgeGender::FEMALE);
            self.bone(
                self.key(rtype::BONE_DELTA, fnv64("yfheadChest_Small")),
                0.8,
                &mut chests,
                rig,
                warnings,
            )?;
        }
        Ok(())
    }

    pub(super) fn shape(
        &self,
        sim: &SimDescription,
        parts: &mut [BuildPart],
        rig: &mut Rig,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        let recipe = self.recipe(sim, warnings);
        // Resolve one dense map at a time so a full export does not retain the
        // grids of every slider. Each dispatch covers all matching outfit meshes.
        let levels: BTreeSet<_> = parts.iter().map(|p| p.lod).collect();
        for (key, weight) in recipe.geometry {
            if let Some(bgeo) = warned(self.read(key, Bgeo::parse), warnings) {
                for &level in &levels {
                    let lod = usize::from(level);
                    if lod >= bgeo.lods.len() {
                        warnings.push(format!("BGEO {key} has no LOD {level}"));
                        continue;
                    }
                    let mut meshes = meshes_for(parts, |p| p.lod == level);
                    self.morph
                        .apply_many(
                            &mut meshes,
                            &[Morph::Bgeo {
                                bgeo: &bgeo,
                                lod,
                                weight,
                            }],
                        )
                        .with_context(|| format!("applying blend geometry {key}"))?;
                }
            }
        }
        self.frame(sim, parts, rig, warnings)?;
        for step in &recipe.maps {
            let mut meshes = meshes_for(parts, |p| matches_region(p.part.body_type, step.region));
            self.maps(&mut meshes, step, None, warnings)?;
        }
        for (key, weight) in recipe.bones {
            let mut meshes = meshes_for(parts, |_| true);
            self.bone(key, weight, &mut meshes, rig, warnings)?;
        }
        Ok(())
    }
}
