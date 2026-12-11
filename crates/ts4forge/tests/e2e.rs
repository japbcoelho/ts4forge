use assert_cmd::Command;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Fixture {
    game: PathBuf,
    save: PathBuf,
    root: tempfile::TempDir,
}
impl Fixture {
    fn open() -> Option<Self> {
        let game = std::env::var_os("TS4_GAME_DIR")
            .map(PathBuf::from)
            .or_else(ts4_dbpf::locate::game_dir).unwrap_or_default();
        let save = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/saves-newgame.save");
        if !game.is_dir() || !save.is_file() {
            eprintln!("skipping: game directory or test save missing");
            return None;
        }
        Some(Self {
            game,
            save,
            root: tempfile::tempdir().unwrap(),
        })
    }
    fn cmd(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ts4forge"));
        cmd.arg("--game")
            .arg(&self.game)
            .arg("--cache")
            .arg(self.root.path().join("cache"))
            .arg("--no-mods")
            .arg("--json");
        cmd
    }
    fn out(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }
    fn sim(&self, n: usize) -> String {
        format!("{}#{n}", self.save.display())
    }
}
fn success(cmd: &mut Command) -> Value {
    let result = cmd.assert().success();
    serde_json::from_slice(&result.get_output().stdout).unwrap()
}
fn png_size(file: &Path) -> (u32, u32) {
    let head = std::fs::read(file).unwrap();
    let be = |o: usize| u32::from_be_bytes(head[o..o + 4].try_into().unwrap());
    (be(16), be(20))
}
fn path(v: &Value) -> &Path {
    Path::new(v.as_str().unwrap())
}
fn glb_vertices(file: &Path) -> usize {
    let glb = gltf::Gltf::open(file).unwrap();
    let mut total = 0;
    for mesh in glb.meshes() {
        for primitive in mesh.primitives() {
            total += primitive.get(&gltf::Semantic::Positions).unwrap().count();
        }
    }
    total
}

#[test]
fn compare_exit_codes() {
    let Some(f) = Fixture::open() else {
        return;
    };
    let ours = f.out("ours.obj");
    let reference = f.out("ref.obj");
    let triangle = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    fs::write(&ours, triangle).unwrap();
    fs::write(&reference, triangle).unwrap();
    let result = success(f.cmd().arg("compare").arg(&ours).arg(&reference));
    assert_eq!(result["passed"], true);
    assert_eq!(result["mean_nearest_m"], 0.0);
    fs::write(&ours, triangle.replace("v 1 ", "v 2 ")).unwrap();
    let fail = f
        .cmd()
        .arg("compare")
        .arg(&ours)
        .arg(&reference)
        .assert()
        .code(2);
    let report: Value = serde_json::from_slice(&fail.get_output().stdout).unwrap();
    assert_eq!(report["max_nearest_m"], 1.0);
    fs::write(&ours, "v BAD 0 0\n").unwrap();
    let invalid = f
        .cmd()
        .arg("compare")
        .arg(&ours)
        .arg(&reference)
        .assert()
        .code(1);
    let message: Value = serde_json::from_slice(&invalid.get_output().stderr).unwrap();
    assert!(
        message["error"]
            .as_str()
            .unwrap()
            .contains("invalid position")
    );
}

#[test]
fn gpu_listing_and_show() {
    let Some(f) = Fixture::open() else {
        return;
    };
    let gpu = success(f.cmd().arg("gpu"));
    assert!(
        gpu["adapter"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("nvidia")
    );
    let rows = success(f.cmd().args(["sims", "list"]).arg(&f.save));
    assert_eq!(rows["count"], 364);
    assert_eq!(rows["sims"][0]["index"], 0);
    assert_eq!(rows["sims"][1]["first_name"], "Eric");
    let sim = success(f.cmd().args(["sims", "show", &f.sim(1)]));
    assert_eq!(sim["last_name"], "Lewis");
}

#[test]
fn catalog_export_roundtrip_seed_and_resume() {
    let Some(f) = Fixture::open() else {
        return;
    };
    let hair = success(f.cmd().args([
        "catalog",
        "search",
        "--kind",
        "part",
        "--body-type",
        "hair",
        "--age",
        "ya",
        "--gender",
        "f",
        "--limit",
        "101",
    ]));
    assert!(hair["total"].as_u64().unwrap() > 100);
    assert_eq!(hair["items"].as_array().unwrap().len(), 101);
    let item = success(
        f.cmd()
            .args(["catalog", "show", hair["items"][0]["id"].as_str().unwrap()]),
    );
    assert_eq!(
        item["resource"]["data"]["body_type"],
        ts4_types::BodyType::HAIR.0
    );
    let spec = f.out("eric.toml");
    success(f.cmd().args(["sims", "spec", &f.sim(1), "-o"]).arg(&spec));
    let direct = success(
        f.cmd()
            .args(["export", &f.sim(1), "--out"])
            .arg(f.out("direct")),
    );
    let model = path(&direct["models"][0]);
    assert_eq!(model.extension().unwrap(), "glb");
    assert!(path(&direct["spec"]).is_file());
    assert!(path(&direct["log"]).is_file());
    let rebuilt = success(
        f.cmd()
            .arg("export")
            .arg(&spec)
            .arg("--out")
            .arg(f.out("rebuilt")),
    );
    let count = glb_vertices(model);
    assert!(count > 0);
    assert_eq!(count, glb_vertices(path(&rebuilt["models"][0])));
    let mut outputs = Vec::new();
    for dir in ["random-a", "random-b"] {
        let result = success(
            f.cmd()
                .args([
                    "random", "--age", "ya", "--gender", "f", "--seed", "881", "--count", "2",
                    "--out",
                ])
                .arg(f.out(dir)),
        );
        outputs.push(
            result["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| fs::read(path(p)).unwrap())
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(outputs[0].len(), 2);
    assert_eq!(outputs[0], outputs[1]);
    for expected in [0, 1] {
        let result = f
            .cmd()
            .arg("export-all")
            .arg(&f.save)
            .args(["--start", "1", "--count", "1", "--out"])
            .arg(f.out("batch"))
            .assert()
            .success();
        assert!(String::from_utf8_lossy(&result.get_output().stderr).contains("PROGRESS 1/1"));
        let json: Value = serde_json::from_slice(&result.get_output().stdout).unwrap();
        assert_eq!(json["skipped"], expected);
        assert!(
            fs::read_to_string(path(&json["index"]))
                .unwrap()
                .contains("0001_Eric_Lewis")
        );
    }
}

#[cfg(unix)]
#[test]
fn mod_override_replaces_base_resource() {
    use std::os::unix::fs::symlink;
    let Some(f) = Fixture::open() else {
        return;
    };
    // Use a real English STBL package twice. A link keeps the fixture small and the game read-only.
    let client = f.game.join("Data/Client");
    let package = fs::read_dir(&client)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .eq_ignore_ascii_case("Strings_ENG_US.package")
        })
        .expect("English base strings fixture");
    let db = ts4_dbpf::Package::open(&package).unwrap();
    let key = db
        .entries()
        .iter()
        .find(|e| e.key.rtype == ts4_types::rtype::STBL && !e.is_deleted())
        .unwrap()
        .key
        .to_string();
    let sandbox = f.out("game");
    let base = sandbox.join("Data/Client");
    let mods = f.out("Mods");
    fs::create_dir_all(&base).unwrap();
    fs::create_dir_all(&mods).unwrap();
    symlink(package.canonicalize().unwrap(), base.join("base.package")).unwrap();
    symlink(
        package.canonicalize().unwrap(),
        mods.join("override.package"),
    )
    .unwrap();
    for enabled in [false, true] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ts4forge"));
        cmd.arg("--game")
            .arg(&sandbox)
            .arg("--cache")
            .arg(f.out("cache"))
            .arg("--json");
        if enabled {
            cmd.arg("--mods").arg(&mods);
        } else {
            cmd.arg("--no-mods");
        }
        let resource = success(cmd.args(["inspect", &key]));
        assert_eq!(
            path(&resource["package"]).file_name().unwrap(),
            if enabled {
                "override.package"
            } else {
                "base.package"
            }
        );
    }
}

#[test]
#[ignore = "slow: exports and compares all twelve TS4SimRipper reference Sims on the RTX"]
fn golden_twelve_sims() {
    let Some(f) = Fixture::open() else {
        return;
    };
    let refs = f.save.parent().unwrap().join("golden/simripper/out");
    let mut failures = Vec::new();
    for index in [1, 2, 4, 5, 9, 10, 19, 20, 76, 231, 351, 355] {
        let export = success(
            f.cmd()
                .args(["export", &f.sim(index), "--out"])
                .arg(f.out("models")),
        );
        let glb = path(&export["models"][0]);
        let name = glb.file_stem().unwrap().to_str().unwrap();
        // TS4SimRipper bakes hair and accessories into the body atlas; ts4forge gives them
        // their own materials, so flatten the atlas-sized ones over the body before comparing.
        let body = path(&export["directory"]).join("textures/body_diffuse.png");
        let mut layers: Vec<_> = export["textures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| path(v).to_path_buf())
            .filter(|p| {
                let n = p.file_name().unwrap().to_str().unwrap();
                n.ends_with("_diffuse.png") && n != "body_diffuse.png" && png_size(p) == png_size(&body)
            })
            .collect();
        layers.sort();
        let result = f
            .cmd()
            .arg("compare")
            .arg(glb)
            .arg(refs.join(format!("{name}.obj")))
            .arg("--textures")
            .arg(path(&export["directory"]).join("textures/body_diffuse.png"))
            .arg(refs.join(format!("{name}_diffuse.png")))
            .args(layers.iter().flat_map(|l| [std::ffi::OsStr::new("--over"), l.as_os_str()]))
            .output()
            .unwrap();
        if !result.status.success() {
            failures.push(format!(
                "{name}: {} {}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
