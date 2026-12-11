# Configuration

ts4forge needs two folders: the game folder, which holds `Data/Client`, and the game data folder, which holds `Mods/`, `saves/` and `Tray/`. It finds each one in this order and uses the first match.

1. The command-line option: `--game DIR` or `--docs DIR`.
2. The environment variable: `TS4_GAME_DIR` or `TS4_DOCS_DIR`.
3. The config file: the `game` or `docs` key.
4. The usual install locations below.

## Config file

Start from [`config.example.toml`](../config.example.toml) in the repository root.

The file is `ts4forge/config.toml` inside the user's config folder: `%APPDATA%\ts4forge\config.toml` on Windows, and `$XDG_CONFIG_HOME/ts4forge/config.toml` or `~/.config/ts4forge/config.toml` on Linux. Set `TS4FORGE_CONFIG` to use another file.

```toml
game = "D:/Games/The Sims 4"
docs = "C:/Users/me/Documents/Electronic Arts/The Sims 4"
```

## Usual install locations

| System | Game folder | Game data folder |
| --- | --- | --- |
| Windows | `EA Games`, `Origin Games` or `Steam\steamapps\common` under `Program Files` or `Program Files (x86)` | `Documents\Electronic Arts\The Sims 4`, also under OneDrive |
| Linux | `steamapps/common/The Sims 4` in Steam's folder | `Documents/Electronic Arts/The Sims 4` in the Proton prefix of app 1222670 |

On Linux, ts4forge checks the Steam folders `~/.local/share/Steam`, `~/.steam/steam` and the Flatpak Steam folder `~/.var/app/com.valvesoftware.Steam/data/Steam`. Other launchers, such as Lutris, Heroic or a plain Wine prefix, need the config file or the environment variables.

## Cache

The package index and the English catalog live in `%LOCALAPPDATA%\ts4forge` on Windows and in `$XDG_CACHE_HOME/ts4forge` or `~/.cache/ts4forge` on Linux. Use `--cache DIR` to put them elsewhere. Deleting the folder is safe; ts4forge rebuilds it on the next run.

## Tests

The tests that read the installed game use the same search, so `TS4_GAME_DIR` points them at a game folder. Without a game they pass without checking anything. The comparison tests against reference exports also need files in `testdata/`, which the repository does not include.
