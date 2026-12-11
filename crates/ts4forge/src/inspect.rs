use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::{Value, json};
use ts4_cas::{Casp, Sculpt, Smod, Tone};
use ts4_dbpf::ContentIndex;
use ts4_types::{ResourceKey, rtype::*};

const TYPES: &[(&str, u32)] = &[
    ("casp", CASP),
    ("tone", TONE),
    ("smod", SIM_MODIFIER),
    ("sculpt", SCULPT),
    ("geom", GEOM),
    ("rig", RIG),
    ("bond", BONE_DELTA),
    ("bgeo", BLEND_GEOMETRY),
    ("rmap", REGION_MAP),
    ("dmap", DEFORMER_MAP),
    ("stbl", STBL),
    ("dds", DDS),
    ("dds-uncompressed", DDS_UNCOMPRESSED),
    ("rle2", RLE2),
    ("rles", RLES),
    ("lrle", LRLE),
    ("png", PNG_IMAGE),
    ("thumbnail", THUMBNAIL),
    ("cas-thumbnail", CAS_THUMBNAIL),
];
#[derive(Args)]
pub struct Options {
    key: String,
    #[arg(long = "type", value_name = "TYPE")]
    kind: Option<String>,
}
fn type_id(s: &str) -> Result<u32> {
    if let Some((_, id)) = TYPES.iter().find(|(name, _)| name.eq_ignore_ascii_case(s)) {
        return Ok(*id);
    }
    u32::from_str_radix(s.trim_start_matches("0x"), 16)
        .with_context(|| format!("unknown resource type {s}"))
}
fn instance(s: &str) -> Result<u64> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return Ok(u64::from_str_radix(hex, 16)?);
    }
    if s.len() == 16
        || s.bytes()
            .any(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_digit())
    {
        return Ok(u64::from_str_radix(s, 16)?);
    }
    Ok(s.parse()?)
}
pub fn run(opts: &Options, index: &ContentIndex) -> Result<Value> {
    let kind = opts.kind.as_deref().map(type_id).transpose()?;
    let key = if let Ok(key) = opts.key.parse::<ResourceKey>() {
        ensure!(
            kind.is_none_or(|ty| ty == key.rtype),
            "--type conflicts with full key"
        );
        key
    } else {
        let n = instance(&opts.key).context("expected a full resource key or numeric instance")?;
        let keys: Vec<_> = kind
            .into_iter()
            .chain(TYPES.iter().map(|(_, ty)| *ty).filter(|_| kind.is_none()))
            .filter_map(|ty| index.find_instance(ty, n))
            .collect();
        match keys.as_slice() {
            [key] => *key,
            [] => bail!("no supported resource with instance {:016X}", n),
            _ => bail!("instance matches several resource types; provide --type or a full key"),
        }
    };
    resource(index, key)
}

pub fn resource(index: &ContentIndex, key: ResourceKey) -> Result<Value> {
    let bytes = index
        .get(&key)?
        .with_context(|| format!("resource {key} missing"))?;
    let data = match key.rtype {
        CASP => serde_json::to_value(Casp::parse(&bytes)?)?,
        TONE => serde_json::to_value(Tone::parse(&bytes)?)?,
        SIM_MODIFIER => serde_json::to_value(Smod::parse(&bytes)?)?,
        SCULPT => serde_json::to_value(Sculpt::parse(&bytes)?)?,
        STBL => json!(ts4_cas::parse_stbl(&bytes)?),
        RIG => json!(ts4_mesh::Rig::parse(&bytes)?),
        REGION_MAP => json!({"entries":ts4_mesh::RegionMap::parse(&bytes)?.entries}),
        BONE_DELTA => {
            let bond = ts4_mesh::Bond::parse(&bytes)?;
            json!({"adjustments":bond.adjustments.iter().map(|a|json!({"bone_hash":a.bone_hash,"offset":a.offset,"scale":a.scale,"rotation":a.rotation})).collect::<Vec<_>>()})
        }
        BLEND_GEOMETRY => {
            let b = ts4_mesh::Bgeo::parse(&bytes)?;
            json!({"lods":b.lods.iter().map(|lod|&lod.deltas).collect::<Vec<_>>()})
        }
        GEOM => {
            let g = ts4_mesh::Geom::parse(&bytes)?;
            json!({"version":g.version,"shader":g.shader,"merge_group":g.merge_group,"sort_order":g.sort_order,
                "vertices":g.vertices.iter().map(|v|json!({"position":v.position,"normal":v.normal,"uv":v.uv,
                "bone_indices":v.bone_indices,"bone_weights":v.bone_weights,"tangent":v.tangent,"color":v.color,"id":v.id})).collect::<Vec<_>>(),
                "faces":g.faces,"bone_hashes":g.bone_hashes,"skin_controller_index":g.skin_controller_index,
                "refs":g.tgi_list,"shader_params":g.shader_params.iter().map(|p|json!({"hash":p.hash,"kind":p.kind,"floats":p.floats,"texture":p.texture})).collect::<Vec<_>>()})
        }
        DEFORMER_MAP => {
            let d = ts4_morph::Dmap::parse(&bytes)?;
            json!({"version":d.version,"width":d.width,"height":d.height,"age_gender":d.age_gender,
                "species":d.species,"physique":d.physique,"kind":format!("{:?}",d.kind),"robe":format!("{:?}",d.robe),
                "bounds":[d.min_col,d.min_row,d.max_col,d.max_row],"skin_min":d.skin_min,"skin_delta":d.skin_delta,
                "robe_min":d.robe_min,"robe_delta":d.robe_delta,"empty":d.is_empty()})
        }
        THUMBNAIL | CAS_THUMBNAIL => {
            let image = crate::thumbnail::decode(&bytes)?;
            json!({"width":image.width,"height":image.height})
        }
        _ if ts4_image::detect(&bytes).is_some() => {
            let image = ts4_image::decode(&bytes)?;
            json!({"format":format!("{:?}",ts4_image::detect(&bytes).unwrap()),"width":image.width,"height":image.height})
        }
        _ => bail!("no decoder for resource {key}"),
    };
    let src = index
        .source(&key)
        .with_context(|| format!("missing source of {key}"))?;
    Ok(
        json!({"id":key.to_string(),"key":key,"package":src.package,"origin":src.origin,"bytes":bytes.len(),"data":data}),
    )
}
