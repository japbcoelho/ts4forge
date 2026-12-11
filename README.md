# ts4forge

Export The Sims 4 Sims to Blender as rigged GLB models, and create Sims from text specs, from the terminal.

[Install](#install) · [Usage](#usage) · [Documentation](docs/README.md) · [License](#license)

ts4forge reads a save, a Library household or a spec file and writes a GLB that Blender imports with the skeleton, skin weights, clothes, hair, textures and the main game animations. It reads the game, its packs and your `Mods` folder, so mod content exports with no extra setup. Every command can print JSON, which makes it easy to drive from a script or an AI assistant.

On 12 reference Sims (every human age, both genders, a cat and a dog), the exported geometry matched TS4SimRipper's exports, and exporting all 364 Sims of a test save took about 1.1 s per Sim.

Requirements:

- The Sims 4 installed, on Windows or Linux.
- An NVIDIA graphics card with Vulkan drivers. Morphs, skin painting and previews run on the GPU, and there is no CPU fallback.
- Blender to open the models (tested with Blender 5.3).

ts4forge is developed and tested on Linux. The code also targets Windows, but it has not been tested there yet.

## Install

Install [Rust](https://rustup.rs) 1.90 or newer, then:

```sh
git clone https://github.com/japbcoelho/ts4forge
cd ts4forge
cargo xtask fetch-data
cargo install --path crates/ts4forge
ts4forge gpu
```

`cargo xtask fetch-data` downloads the base body meshes, skins and skeletons that ts4forge builds in. They come from [TS4SimRipper](https://github.com/CmarNYC-Tools/TS4SimRipper) at a fixed commit, and each file is checked against its SHA-256 hash. `ts4forge gpu` prints the graphics card it will use.

ts4forge finds the game and the `Documents/Electronic Arts/The Sims 4` folder in their usual places. For other locations, see [Configuration](docs/CONFIGURATION.md).

## Usage

```sh
ts4forge sims list "path/to/Slot_00000001.save"
ts4forge export "path/to/Slot_00000001.save#1" --out exports --preview
ts4forge catalog search --kind part --body-type hair --text long --limit 20
ts4forge export my-sim.toml --out created
```

| Command | What it does |
| --- | --- |
| `sims list`, `sims show` | List the Sims of a save or household |
| `export` | Export one Sim or one spec to GLB, glTF or OBJ |
| `export-all` | Export every Sim of a save, resumable |
| `preview` | Render PNG previews of a Sim |
| `sims spec`, `random` | Write a spec from a Sim, or random specs |
| `catalog search`, `catalog show` | Search parts, skin tones, sliders and presets |
| `anim search` | Search the game's animations |
| `compare` | Compare an export with a reference OBJ |

Run `ts4forge --help` for all commands and options. The [usage guide](docs/USAGE.md) covers each task step by step, including the Blender import script in `blender/`.

## License

ts4forge is free software under the [GNU General Public License v3.0 or later](LICENSE). It is a Rust port of the Sim assembly logic of [TS4SimRipper](https://github.com/CmarNYC-Tools/TS4SimRipper) by CmarNYC, also GPLv3; see [NOTICE](NOTICE.md). The Sims 4 is a trademark of Electronic Arts. This project is not affiliated with or endorsed by Electronic Arts.
