//! `cargo xtask fetch-data`: downloads the base meshes, skins, rigs and modifier tuning that
//! ts4forge embeds at build time from TS4SimRipper (CmarNYC-Tools, GPLv3) at a pinned commit, and
//! checks each file's SHA-256. Files already present with the right hash are kept.
use sha2::{Digest, Sha256};
use std::{env, fs, path::Path, process::ExitCode};

const UPSTREAM: &str = "https://raw.githubusercontent.com/CmarNYC-Tools/TS4SimRipper/862a32949e5156b371e2d2f83de4e37e0bb1afcc";

/// (destination in this repository, path in TS4SimRipper, SHA-256)
const FILES: &[(&str, &str, &str)] = &[
    ("crates/ts4-assemble/data/CatSkin.png", "src/Resources/CatSkin.png", "87dc95582e4156609defd7743e9af4978aedca1680e4896a125508c7b698e701"),
    ("crates/ts4-assemble/data/cuBodyComplete_lod0.simgeom", "src/Resources/cuBodyComplete_lod0.simgeom", "67223692da90d2619cb09af49d317389d3f13d7199837f3f1464c161dc343592"),
    ("crates/ts4-assemble/data/cuHead_lod0.simgeom", "src/Resources/cuHead_lod0.simgeom", "ab68076e86a6e4569cc796156b0070bb66d9dc6b5491b00b07fe96387d368c39"),
    ("crates/ts4-assemble/data/DogSkin.png", "src/Resources/DogSkin.png", "a015cb3df1e2eb8c9e8dac098b24019fb988a598656448674574721e5e454dd6"),
    ("crates/ts4-assemble/data/FairySkin.png", "src/Resources/FairySkin.png", "36bafda7cd5494b098cfc619361dfd58db403aeb05a597e0dcb7f894627b072a"),
    ("crates/ts4-assemble/data/HeadMouthColor.png", "src/Resources/HeadMouthColor.png", "fce86a08d4c54d0b2466ef30cabc48c0b3dfed9db6f4e72b5ed57281b26426e8"),
    ("crates/ts4-assemble/data/HorseSkin.png", "src/Resources/HorseSkin.png", "bacb67278b012b752116b0e086e329c94a47a5a258282c2a38a71981d56b3b76"),
    ("crates/ts4-assemble/data/puBodyComplete_lod0.simgeom", "src/Resources/puBodyComplete_lod0.simgeom", "78a5f18381dec2e4e0e5ff61e16354d423b04e943d52016cf4db5c9c31e0cd6e"),
    ("crates/ts4-assemble/data/puHead_lod0.simgeom", "src/Resources/puHead_lod0.simgeom", "d4d760b82da00774a728ae9f1ccda6971790a1793b9ce98b699cbafc1c312ad0"),
    ("crates/ts4-assemble/data/Starter.png", "src/Resources/Starter.png", "8a31e56044f3f5201631ade0390e50d6f71c4b0990127afdae8d766fffb1007a"),
    ("crates/ts4-assemble/data/WaistFiller.simgeom", "src/Resources/WaistFiller.simgeom", "c34db0789334005f0c216b79eac4baa04fc661e367af8c88c264da701911dbf8"),
    ("crates/ts4-assemble/data/WerewolfSkin.png", "src/Resources/WerewolfSkin.png", "a5a375733192bb9080223379be11b4505d6aeda95b35e6e9f71f636ec8f70607"),
    ("crates/ts4-assemble/data/yfBodyComplete_lod0.simgeom", "src/Resources/yfBodyComplete_lod0.simgeom", "2bd8a1a617f7e1dc5335da08e23481d5054fb7df595ea4ed0102791c644f56b0"),
    ("crates/ts4-assemble/data/yfBody_Male_Normals.deformermap", "src/Resources/yfBody_Male_Normals.deformermap", "cbea71bfdd1890250b4098e2b86a99335878f033e0aa203db37d183aac76d30c"),
    ("crates/ts4-assemble/data/yfBody_Male_Shape.deformermap", "src/Resources/yfBody_Male_Shape.deformermap", "7ff3fd824aa2c97bdb70adbc37c59124ce19b8cb773ea33fb5eda237947ebeb2"),
    ("crates/ts4-assemble/data/yfHead_lod0.simgeom", "src/Resources/yfHead_lod0.simgeom", "0fd1f314a0a9922e2b60f66e7da8656c1595fa3fc8c2d68b85af494f460adb8b"),
    ("crates/ts4-assemble/data/ymBodyComplete_lod0.simgeom", "src/Resources/ymBodyComplete_lod0.simgeom", "418f432b019553931222c181fd50b97883eec76c0c56c65849adce473b33db90"),
    ("crates/ts4-assemble/data/ymBody_Female_Normals.deformermap", "src/Resources/ymBody_Female_Normals.deformermap", "7d414c804415f609b018f7f89a0e369c4475e8ca728ece6fe70e650abeb9033e"),
    ("crates/ts4-assemble/data/ymBody_Female_Shape.deformermap", "src/Resources/ymBody_Female_Shape.deformermap", "80f6873b951fc67de9c4cc2dffe85a7a8a35b9c9bc9229057fa4d86c43da9334"),
    ("crates/ts4-assemble/data/ymHead_lod0.simgeom", "src/Resources/ymHead_lod0.simgeom", "96c3be71eae0fdee6464dc72531df765823426c6c5c29d95405dedb8d10fa8aa"),
    ("crates/ts4-cas/data/CASModifierTuning.package", "src/CASModifierTuning.package", "73bd9c71c0d213f1810814eaa65e2a54da0e0fb7074d2fac92a19e86f5e27160"),
    ("crates/ts4-mesh/data/S4_AdultCat_RIG.grannyrig", "src/S4_AdultCat_RIG.grannyrig", "533c888a0ee712c7c2836f1c3020169837612d2840a1f6ada8aa2b19aca39198"),
    ("crates/ts4-mesh/data/S4_AdultDog_RIG.grannyrig", "src/S4_AdultDog_RIG.grannyrig", "baef51149f55313e0513d16651cab127c7010cb5996cff4e52e8506be517d65d"),
    ("crates/ts4-mesh/data/S4_AdultFox_RIG.grannyrig", "src/S4_AdultFox_RIG.grannyrig", "474c713e5027f80ceec3f80781162030ee498b9973a17a45244e219ca58af31c"),
    ("crates/ts4-mesh/data/S4_AdultHorse_RIG.grannyrig", "src/S4_AdultHorse_RIG.grannyrig", "e7bb2480cef226ee1cde07e1905c0154511ce72c1889800eb5a9e57d1309627a"),
    ("crates/ts4-mesh/data/S4_AdultLittleDog_RIG.grannyrig", "src/S4_AdultLittleDog_RIG.grannyrig", "cd39c5c712b0e6bdaebb46f10219b38765fadca3f56728d0b7f1700f72cf29e0"),
    ("crates/ts4-mesh/data/S4_Adult_RIG.grannyrig", "src/S4_Adult_RIG.grannyrig", "616ae121718f2ad1676a008bea6dd8900e40eb741a98d099b6b17712266fe2dc"),
    ("crates/ts4-mesh/data/S4_ChildCat_RIG.grannyrig", "src/S4_ChildCat_RIG.grannyrig", "2be5431d145bf714e92a930f8221ebd2ada4dc7541f622a114115d76f566632a"),
    ("crates/ts4-mesh/data/S4_ChildDog_RIG.grannyrig", "src/S4_ChildDog_RIG.grannyrig", "40b8be285e37f23002ca3a5ea8db9c908d129eea68aa9fa924df8f5a314e543b"),
    ("crates/ts4-mesh/data/S4_ChildHorse_RIG.grannyrig", "src/S4_ChildHorse_RIG.grannyrig", "63503f85b46d48c1094a64626bf1465d207189d6af954abf47820a16ba03431b"),
    ("crates/ts4-mesh/data/S4_Child_RIG.grannyrig", "src/S4_Child_RIG.grannyrig", "df26bbd50abdabfc03985f9b53dfd0bfaad35b3a3ccd72e3ace1e3d2e384905d"),
    ("crates/ts4-mesh/data/S4_Toddler_RIG.grannyrig", "src/S4_Toddler_RIG.grannyrig", "e8b7f9c2079b647f36c5bff02cabaedfe6d9e07c4750a298cfefa8aa9aa6a9b1"),
    ("crates/ts4-texture/data/CatSkin.png", "src/Resources/CatSkin.png", "87dc95582e4156609defd7743e9af4978aedca1680e4896a125508c7b698e701"),
    ("crates/ts4-texture/data/DogSkin.png", "src/Resources/DogSkin.png", "a015cb3df1e2eb8c9e8dac098b24019fb988a598656448674574721e5e454dd6"),
    ("crates/ts4-texture/data/FairySkin.png", "src/Resources/FairySkin.png", "36bafda7cd5494b098cfc619361dfd58db403aeb05a597e0dcb7f894627b072a"),
    ("crates/ts4-texture/data/HeadMouthColor.png", "src/Resources/HeadMouthColor.png", "fce86a08d4c54d0b2466ef30cabc48c0b3dfed9db6f4e72b5ed57281b26426e8"),
    ("crates/ts4-texture/data/HorseSkin.png", "src/Resources/HorseSkin.png", "bacb67278b012b752116b0e086e329c94a47a5a258282c2a38a71981d56b3b76"),
    ("crates/ts4-texture/data/WerewolfSkin.png", "src/Resources/WerewolfSkin.png", "a5a375733192bb9080223379be11b4505d6aeda95b35e6e9f71f636ec8f70607"),
];

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn fetch_data(root: &Path) -> Result<(), String> {
    let mut fetched = 0;
    for (dest, source, hash) in FILES {
        let path = root.join(dest);
        if fs::read(&path).is_ok_and(|b| sha256(&b) == *hash) {
            continue;
        }
        let url = format!("{UPSTREAM}/{source}");
        let bytes = ureq::get(&url)
            .call()
            .and_then(|mut r| r.body_mut().with_config().limit(64 << 20).read_to_vec())
            .map_err(|e| format!("{url}: {e}"))?;
        let got = sha256(&bytes);
        if got != *hash {
            return Err(format!("{url}: SHA-256 {got}, expected {hash}"));
        }
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("fetched {dest}");
        fetched += 1;
    }
    println!("build data ready: {} files, {fetched} downloaded", FILES.len());
    Ok(())
}

fn main() -> ExitCode {
    // ureq is built without a TLS crypto provider; use ring.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let result = match env::args().nth(1).as_deref() {
        Some("fetch-data") => fetch_data(&root),
        _ => Err("usage: cargo xtask fetch-data".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
