//! Finds the game, the user's game data folder (Documents/Electronic Arts/The Sims 4) and the
//! cache folder on Windows and Linux, so that no command needs a path on a usual installation.
//!
//! Order for the game and the data folder: environment variable, then the config file, then the
//! usual install locations. The config file is `ts4forge/config.toml` in the user's config folder
//! (`%APPDATA%` on Windows, `$XDG_CONFIG_HOME` or `~/.config` elsewhere), overridden by
//! `TS4FORGE_CONFIG`:
//!
//! ```toml
//! game = "D:/Games/The Sims 4"
//! docs = "C:/Users/me/Documents/Electronic Arts/The Sims 4"
//! ```

use std::env;
use std::path::{Path, PathBuf};

/// Environment variable with the game folder.
pub const GAME_ENV: &str = "TS4_GAME_DIR";
/// Environment variable with the user's game data folder.
pub const DOCS_ENV: &str = "TS4_DOCS_DIR";
/// Environment variable with the config file path.
pub const CONFIG_ENV: &str = "TS4FORGE_CONFIG";
/// Steam app id of The Sims 4; its Proton prefix holds the data folder on Linux.
const STEAM_APP_ID: &str = "1222670";

#[derive(Default, serde::Deserialize)]
struct Config {
    game: Option<PathBuf>,
    docs: Option<PathBuf>,
}

fn home() -> Option<PathBuf> {
    env::home_dir().filter(|p| !p.as_os_str().is_empty())
}

fn var(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The user's config folder.
pub fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| home().map(|h| h.join(".config")))
    }
}

/// The cache folder of ts4forge: `%LOCALAPPDATA%\ts4forge` on Windows, `$XDG_CACHE_HOME/ts4forge`
/// or `~/.cache/ts4forge` elsewhere.
pub fn cache_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_CACHE_HOME").or_else(|| home().map(|h| h.join(".cache")))
    };
    base.map(|b| b.join("ts4forge"))
}

/// Path of the config file, whether or not it exists.
pub fn config_file() -> Option<PathBuf> {
    var(CONFIG_ENV).or_else(|| config_dir().map(|d| d.join("ts4forge").join("config.toml")))
}

fn config() -> Config {
    config_file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default()
}

/// A game folder holds `Data/Client` with the base game packages.
pub fn is_game_dir(dir: &Path) -> bool {
    dir.join("Data").join("Client").is_dir()
}

fn game_candidates() -> Vec<PathBuf> {
    let mut list = Vec::new();
    if cfg!(windows) {
        for var_name in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = var(var_name) {
                list.push(base.join("EA Games").join("The Sims 4"));
                list.push(base.join("Origin Games").join("The Sims 4"));
                list.push(base.join("Steam").join("steamapps").join("common").join("The Sims 4"));
            }
        }
    } else if let Some(h) = home() {
        for steam in [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/data/Steam"] {
            list.push(h.join(steam).join("steamapps/common/The Sims 4"));
        }
    }
    list
}

fn docs_candidates() -> Vec<PathBuf> {
    let tail = Path::new("Electronic Arts").join("The Sims 4");
    let mut list = Vec::new();
    if cfg!(windows) {
        if let Some(od) = var("OneDrive") {
            list.push(od.join("Documents").join(&tail));
        }
        if let Some(profile) = var("USERPROFILE") {
            list.push(profile.join("Documents").join(&tail));
        }
    } else if let Some(h) = home() {
        for steam in [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/data/Steam"] {
            list.push(
                h.join(steam)
                    .join("steamapps/compatdata")
                    .join(STEAM_APP_ID)
                    .join("pfx/drive_c/users/steamuser/Documents")
                    .join(&tail),
            );
        }
        list.push(h.join("Documents").join(&tail));
    }
    list
}

/// The game folder: `TS4_GAME_DIR`, the config file's `game`, or the first usual install location
/// that holds the game.
pub fn game_dir() -> Option<PathBuf> {
    var(GAME_ENV)
        .or_else(|| config().game)
        .or_else(|| game_candidates().into_iter().find(|d| is_game_dir(d)))
}

/// The user's game data folder (with `Mods/`, `saves/`, `Tray/`): `TS4_DOCS_DIR`, the config
/// file's `docs`, or the first usual location that exists.
pub fn docs_dir() -> Option<PathBuf> {
    var(DOCS_ENV)
        .or_else(|| config().docs)
        .or_else(|| docs_candidates().into_iter().find(|d| d.is_dir()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_dir_needs_data_client() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_game_dir(dir.path()));
        std::fs::create_dir_all(dir.path().join("Data").join("Client")).unwrap();
        assert!(is_game_dir(dir.path()));
    }

    #[test]
    fn config_file_parses_both_keys() {
        let c: Config = toml::from_str("game = \"/g\"\ndocs = \"/d\"\n").unwrap();
        assert_eq!(c.game, Some(PathBuf::from("/g")));
        assert_eq!(c.docs, Some(PathBuf::from("/d")));
    }
}
