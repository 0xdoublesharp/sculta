# Sculta Character

Generate a skinned, stylized humanoid from a JSON recipe. The native CLI, Rust library and four MCP tools work offline after the first build. Keep one character open for small edits, build a fresh recipe in one call, or generate a batch of independent variants. Keep the recipe with your game source.

## Build and preview

Use Rust 1.99 or later for the optional character tool. From the Sculta workspace root, run

```sh
cargo build --locked --release -p sculta-character
tool=target/release/sculta-character
"$tool" defaults
"$tool" schema
"$tool" build crates/sculta-character/examples/piper.json \
  --preview piper.png --pose wave --phase 0.55 --size 920 \
  --out piper.glb --atlas piper-atlas.png --viewer piper.html
```

Open the HTML file locally in a WebGL 2 browser. Drag to orbit, scroll to zoom, select a motion and scrub the timeline. Toggle **Skeleton** to check joints. Download the embedded GLB, texture or full recipe from the viewer. The PNG preview uses Sculta's CPU renderer and works without a GPU or browser.

For quick iterations, send a partial recipe on stdin. Rendering a preview alone skips texture layout and PNG texture encoding.

```sh
echo '{"name":"Ash","hair":"crop","ears":"human","goggles":false,"coat":"#31456d"}' |
  target/release/sculta-character build - --view portrait --preview ash.png
```

All options are optional. Omitted fields take the values from `defaults`. The command prints one JSON result. Invalid requests return a nonzero exit code. Run `schema` for the complete request format, including valid bones under `properties.recipe.properties.extras`. A CLI recipe contains only the fields inside `recipe`.

## Edit a character locally

Run the [Ranger session](examples/ranger.jsonl) from the workspace root to generate a high-detail character, two lighter meshes, a texture, stills and a self-contained motion viewer. Use a new output directory to avoid overwriting existing files.

```sh
repo="$PWD"
mkdir ranger && (
  cd ranger &&
  "$repo/target/release/sculta-character" session --root . < "$repo/crates/sculta-character/examples/ranger.jsonl"
)
```

Open `ranger/Ranger.html` to inspect the rig in motion. The three GLBs share the same joint names and hierarchy. Each contains its own skin, four clips and texture. Select the appropriate mesh in your engine according to distance. Reuse painted textures only after checking the UV layout at each detail level.

For an interactive session, run `target/release/sculta-character session --root .` and send one JSON object per line. An agent can send the same objects to `character_edit` over MCP.

```jsonl
{"action":"create","recipe":{"name":"Ash","hair":"crop","detail":"high"}}
{"recipe":{"coat":"#254830","backpack":true}}
{"pose":"walk","phase":0.3,"draft":true,"size":256,"preview":"ash-step.png"}
{"action":"inspect","pose":"walk","phase":0.3}
{"recipe":{"clips":["idle","walk"]},"glb":"ash.glb","viewer":"ash.html"}
{"action":"close"}
```

* Each connection holds one active character. `create` starts from defaults and replaces it after success. An omitted action means `update`. Omitted recipe fields keep their values. Arrays such as `clips` and `extras` replace the whole list. Use `[]` to clear one.
* `inspect` returns the current recipe and all 22 posed joint positions in metres, Z up. Use it to check reach or compare poses without producing an image. Inspect uses the generator coordinate system, while GLB uses Y up.
* Paths, camera options, `pose`, `phase` and `draft` apply only to that request. A failed request leaves the previous recipe active. Files written before a later write fails can remain. The CLI reports errors per line, continues, and exits unsuccessfully if any line failed.
* `draft:true` or `build --draft` accelerates PNG previews with skinned vertex normals and no crease outlines. It preserves the model, pose and framing. Use the standard preview for final shading. `image:true` returns a PNG as MCP image content or in the CLI response field `image_png_base64`.
* The session reuses unchanged body parts, accessories and animation samples. Recoloring retains the geometry and UV layout. Texture encoding waits for a texture, GLB or viewer request. A clip change reuses the serialized mesh. Changing body proportions or detail rebuilds the shape and its dependent data. `close` releases the character.

## Batch generation

Use `character_batch` or pipe a manifest into `batch`. Each job is an independent build with its own recipe. Omitted fields use defaults. Use unique output paths and preview files for images.

```sh
target/release/sculta-character batch --root . <<'EOF'
{"workers":2,"jobs":[
  {"recipe":{"name":"Scout","detail":"high","coat":"#254830"},"glb":"scout.glb"},
  {"recipe":{"name":"Guide","hair":"bun","coat":"#77405a"},"glb":"guide.glb"}
]}
EOF
```

A batch takes 1–64 jobs and uses up to eight workers, limited by available CPUs and `COMPUTE_JOBS` when set. Each worker can reuse its last compatible model. Recipe field validation and path checks run before any writes. A later modeling or file error is reported per job. Check `results` in input order and the overall `ok` flag. Get the schemas with `schema session` and `schema batch`.

## Agent workflow

Launch `target/release/sculta-character --mcp --root DIR` over stdio. Use an existing output directory and pass absolute output paths under it. Repeat `--root` to allow more directories. As with Sculta, omitting both roots and `SCULTA_MCP_ROOT` allows unrestricted output paths. Use trusted local recipes. Individual accessories can run geometry operations.

1. Call `character_defaults` with `{}` for a full editable recipe and the ordered bone names. Start from [Piper](examples/piper.json) or [Rowan](examples/rowan.json).
2. Use `character_edit` for incremental changes. Use `character_build` for a single independent request. Request a small draft image to check the silhouette, then inspect the face and moving joints at a few phases.
3. Add output paths for `glb`, `viewer`, `atlas` and/or `preview` when ready. The result includes mesh and triangle counts, clips, atlas packing passes and written files. Save the exact recipe. Rebuilding a file overwrites it.

An inline inspection request looks like this.

```json
{
  "recipe": {"name":"Piper", "hair":"braids", "detail":"standard"},
  "pose":"wave", "phase":0.55, "image":true, "size":512, "view":"threequarter"
}
```

Choose `low`, `standard` or `high` for mesh detail. Height is in metres to the bare crown. Adjust `build`, `head_scale`, `eye_scale`, hair, ears, clothing colors and gear. Set `clips: []` for a skinned bind pose without animation tracks. The preview pose and phase affect the still image and joint inspection. The clip list controls what plays in the GLB.

## Custom parts and game import

Rowan adds a small gold pin with Sculta-Pipe. Each `extras` entry has a bone, a color and a script that creates one or more named solids. Use metres relative to the joint in the bind pose, +Z up, front toward −Y. The combined part follows that bone rigidly and uses a solid material. Filesystem imports are disabled. A recipe can attach up to 12 parts.

The GLB uses metres, +Y up and +Z forward. Import it directly into a skin-aware engine. The 22-joint hierarchy starts with Root → Hips → Spine → Chest → Neck → Head, with named left and right limbs. Arm, knee and foot transitions use blended weights. The Expression mesh has Blink and Smile morph targets. Idle, walk, run and wave are in-place loops. Move the game entity separately and tune its speed to the stride. Check clothing clearance and foot sliding with the game's animation controller.

The built-in meshes share one embedded 1024² base-color texture. Each chart includes four pixels of bleed on each side. Padded area includes these borders. Painting the separate PNG requires reassigning the texture in the engine. Keep the same layout when painting. Changing a recipe can move the charts.

This generator builds one family of stylized humanoids. It does not auto-rig imported meshes. Sculta's static mesh importer and exporter discard skin and animation data, so use the recipe to make changes and regenerate the GLB.

## Packing

Both the character tool and [Sculta's optional fast UV mode](../../docs/fast-uv.md) use the same `bin-packing` dependency. A single build shares one layout across all outputs. Preview-only requests, animation frames and viewer playback perform no packing. The library is linked into the generator, with no separate solver process required.

## Rust and performance checks

Use `Session::new(recipe)` once and call `update` with the complete revised recipe. `revised` also lets you keep the original while trying a variant. `glb` and `atlas_png` borrow the cached bytes. `draft`, `preview` and `joint_positions` work without first exporting the model. For patches, `workflow::Editor::edit` accepts the same JSON objects as the CLI.

Run `cargo run --locked --release -p sculta-character --example iterations` to time in-memory generation, edits and posed previews with [Piper and Rowan](examples/iterations.rs). The example checks each clip selection against a fresh GLB. To include MCP and file writes, keep a copy of the previous release binary and run [the pipeline comparison](../../bench/character_pipeline.py) with `--baseline PATH --scratch DIR`. It uses the current release binary by default, checks the output bytes and measures drafts separately from standard shading.
