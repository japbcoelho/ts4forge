//! Tests that read resources extracted from the game (`tests/data/`, not in the public repository)
//! compile only when that folder exists: `cfg(game_fixtures)`.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(game_fixtures)");
    println!("cargo::rerun-if-changed=tests/data");
    if std::path::Path::new("tests/data").is_dir() {
        println!("cargo::rustc-cfg=game_fixtures");
    }
}
