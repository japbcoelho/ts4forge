# Animation commands

## Search

Build the content index with the same game, pack and mod settings used for export. Call `ClipCatalog::build(&index)?` once and save the catalog with `catalog.save(path)?`. Use `ClipCatalog::load(path)?` on subsequent runs while the indexed packages and their override order are unchanged. Rebuild the catalog when that input changes.

For `ts4forge anim search TEXT [--species SPECIES] [--age AGE] [--json]`, pass the parsed options to `catalog.search_filtered(text, species, age)`. The lookup matches a case-insensitive substring of the clip name. The result includes the resource key, package origin, actor prefix, species, ages, duration, frame rate and facial-bone flag. An empty age list marks an object or an unclassified actor. Those rows are available through unfiltered search. Show `catalog.failures` with their keys when reporting catalog coverage.

## Export

After the model writer closes the skinned GLB, select every clip that fits the Sim. Pass the same rig used to write the mesh. The writer matches bone names in the GLB’s joint list, including when the file lists joints in a different order.

```rust
let selected = catalog.fitting(sim.species, sim.age);
let sampler = ts4_anim::AnimSampler::new(&gpu)?;
let writer = ts4_anim::AnimationWriter::append_with_rig(&model_path, &rig)?;
let written = writer.write_catalog(&index, &selected, &rig, &sampler, 30.0)?;
```

Use the returned count in terminal and JSON output. `write_catalog` fetches the winning package resource for each key, groups decoded clips by estimated working memory, samples their local transforms on the RTX and writes each animation to disk. The call publishes the finished file after processing the selection. A decode or write error returns to the command and leaves the existing model file intact.

For an armature-only export, create the writer with `AnimationWriter::armature(path, &rig)?` and pass the same selection to `write_catalog`. For a caller that already holds sampled clips, `append_to_glb` uses ts4-export’s rig-order skin palette. `write_animation_glb` creates an armature-only file from that slice.

The writer shares time arrays and constant curves and retains source key times when they coincide with the sample grid. The GLB format uses a 32-bit file length. A complete export that exceeds this limit returns an error before replacing the destination.
