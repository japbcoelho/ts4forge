# Export a Sim to Blender

Build and install ts4forge as the [README](../README.md#install) describes, then check that it finds the NVIDIA adapter. Export, preview and model comparison need an NVIDIA graphics card with Vulkan support.

```sh
ts4forge gpu
```

ts4forge looks for the game and for its data folder (`Documents/Electronic Arts/The Sims 4`, with `Mods/`, `saves/` and `Tray/`) by itself. When it cannot find them, give the folders once in the config file, through `TS4_GAME_DIR` and `TS4_DOCS_DIR`, or with `--game` and `--docs` on each command ([Configuration](CONFIGURATION.md)).

## Find a Sim and export it

```sh
save="path/to/Slot_00000001.save"
ts4forge sims list "$save"
ts4forge sims show "$save#1"
ts4forge export "$save#1" --out exports --preview
```

The first column of `sims list` is the Sim number. Saves live in the `saves/` folder of the game data folder. In a new game, Sim 1 is Eric Lewis; for him, open `exports/0001_Eric_Lewis/0001_Eric_Lewis.glb` in Blender. This binary glTF model carries its skeleton, skin weights and materials. The same directory holds `sim.toml` for editing, `textures/` for individual PNG images, and `log.txt` for assembly warnings such as missing parts. The five preview images show the front, three-quarter view, side, back and face.

Use a household’s tray file in place of the save path to select a Sim from the Library. Keep its companion household files together. Use `--outfit` with the zero-based position in the `outfits` array from `sims show`. The default uses the Sim’s current outfit. For an OBJ with a material library, an external-file glTF and a self-contained GLB in the same directory, select `all`. The `--hq` option doubles the atlas dimensions.

```sh
ts4forge sims list household.trayitem
ts4forge export 'household.trayitem#0' --out exports
ts4forge export "$save#1" --outfit 0 --format all --hq --out high-resolution
ts4forge preview "$save#1" --views threequarter,face --size 768 --out portraits
ts4forge export-all "$save" --start 0 --count 20 --out batch
```

To resume a batch, repeat the same command. Each completed directory has a `.finished` marker. The batch rechecks the Sim and the package selection before skipping it. The file `batch/index.tsv` lists completed Sims across ranges. Each `PROGRESS done/total` line includes completed skips. With `--json`, progress goes to standard error so standard output contains one JSON result.

## Find content from the game, packs and mods

```sh
ts4forge index
ts4forge catalog build
ts4forge catalog search --kind part --body-type hair --age ya --gender f \
  --species human --text long --limit 20
ts4forge catalog search --kind tone --source base --limit 5
ts4forge catalog search --source EP01 --limit 10
ts4forge catalog search --source mods --limit 10
```

Copy an item’s full ID from the search results. The three hexadecimal fields identify the resource type, group and instance. The following commands use `jq` (a JSON query tool) to select an installed hair part and a part with a thumbnail. The thumbnail command accepts several IDs.

```sh
id=$(ts4forge catalog search --kind part --body-type hair --limit 1 --json | jq -er '.items[0].id')
ts4forge catalog show "$id"
ts4forge inspect "$id" --type casp
thumb=$(ts4forge catalog search --kind part --json | jq -er 'first(.items[] | select(.thumbnail != null) | .id)')
ts4forge catalog thumbs "$thumb" --out thumbnails
```

The `show` result includes the source package, mesh references and texture references. Search kinds are `part`, `tone`, `modifier` and `sculpt`. The `inspect` command also accepts a numeric instance. Supply `--type` when several types share that number. Prefix hexadecimal instances with `0x` to distinguish them from decimal numbers.

| Global option | Effect |
| --- | --- |
| `--game DIR` | Reads packages from this installation. The default is [found automatically](CONFIGURATION.md). |
| `--docs DIR` | Selects the game data folder. The default is [found automatically](CONFIGURATION.md). |
| `--mods DIR` | Selects a mods directory. Repeat for several locations. The default is the `Mods` folder under `--docs`. |
| `--no-mods` | Uses game and pack content only. |
| `--cache DIR` | Stores the package index and English catalog here. The default is `%LOCALAPPDATA%\ts4forge` on Windows and `~/.cache/ts4forge` on Linux. |
| `--json` | Writes the result as JSON. Command errors go to standard error and return exit code 1. |
| `-v` | Reports index and catalog activity on standard error. |

The index scans for `.package` files in the game, installed packs and selected mods directories, including up to five nested directories beneath each mods root. A mod resource with the same full key overrides the game version. Changing the package selection, size or modification time refreshes the catalog on its next use.

## Edit a Sim or create one from a spec

```sh
ts4forge sims spec "$save#1" -o eric.toml
ts4forge export eric.toml --out edited
ts4forge export crates/ts4-sim/examples/spec.toml --out created
ts4forge random --age ya --gender f --species human --seed 42 --count 2 \
  --sources base,mods --out specs
ts4forge export specs/random-0001.toml --out created
```

A spec can be a TOML or JSON file. Set the name, age, gender and species at the top level. The `parts` table maps body slots such as `Hair` and `Shoes` to catalog names, quoted instance IDs or `"random"`. The `face_modifiers` and `body_modifiers` tables map slider names or IDs to weights. Use `sculpts` for a list of presets. A spec can begin with `base = "save:PATH#N"` or `base = "tray:PATH#N"` to apply edits to an existing Sim. The example includes named clothing, a skin tone, slider weights and a commented mod part. [Example spec](../crates/ts4-sim/examples/spec.toml)

For repeatable random choices, keep both the seed and the installed content fixed. A resolved spec records the chosen parts as instance IDs. A standalone spec exports under `0001_First_Last/`.

## Import, render and check in Blender

For interactive work, choose **File → Import → glTF 2.0** and select the GLB. For the prepared hair materials, three lights and camera, run the import helper. It accepts an optional PNG destination. On a hybrid Linux laptop, launch Blender on the NVIDIA adapter.

```sh
model=exports/0001_Eric_Lewis/0001_Eric_Lewis.glb
__NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia \
  blender -b -P blender/ts4forge_import.py -- "$model" --render eric.png
__NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia \
  blender -b -P blender/test_import.py -- "$model"
```

The check looks for one armature with more than 50 bones, meshes weighted to that armature and materials with readable images. It reads the adjacent `sim.toml` to apply the 1.6–2.0 metre height check to adult humans. For a standalone GLB it assumes an adult human. A successful check writes a `.check.png` image and prints `BLENDER-CHECK ok`.

## Compare with a reference export

```sh
ref=simripper-export/0001_Eric_Lewis
ts4forge compare "$model" "$ref.obj" \
  --textures exports/0001_Eric_Lewis/textures/body_diffuse.png "${ref}_diffuse.png" --json
```

The first model may be OBJ or GLB. The reference is an OBJ, such as a TS4SimRipper export, in the same coordinate system, with metres as the unit. The result gives the counts of vertices and triangles, both bounding boxes and the mean and maximum distance from each exported vertex to its nearest reference vertex. Texture comparison reports the mean absolute difference for each red, green, blue and alpha channel on a scale of 0 to 1.

Exit code 0 means the counts match, every bounding-box coordinate differs by at most 1 mm, and the mean nearest distance is below 1 mm. When textures are supplied, their dimensions must match and the mean difference across all four channels must be below 8/255. A comparison outside those limits returns code 2 and still prints its measurements.
