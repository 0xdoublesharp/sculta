# Sculta Character

Generate a skinned, stylized humanoid from a JSON recipe. The native CLI, Rust library and two MCP tools work offline after the first build. Each build starts with a fresh recipe, so an agent can reproduce a variant without preserving its conversation history. Keep the recipe with your game source.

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

## Agent workflow

Launch `target/release/sculta-character --mcp --root DIR` over stdio. Use an existing output directory and pass absolute output paths under it. Repeat `--root` to allow more directories. As with Sculta, omitting both roots and `SCULTA_MCP_ROOT` allows unrestricted output paths. Use trusted local recipes. Individual accessories can run geometry operations.

1. Call `character_defaults` with `{}` for a full editable recipe and the ordered bone names. Start from [Piper](examples/piper.json) or [Rowan](examples/rowan.json).
2. Call `character_build` with the current recipe. Request a small image to check the silhouette, then inspect the face and moving joints at a few phases. Each call is independent.
3. Add output paths for `glb`, `viewer`, `atlas` and/or `preview` when ready. The result includes mesh and triangle counts, clips, atlas packing passes and written files. Save the exact recipe. Rebuilding a file overwrites it.

An inline inspection request looks like this.

```json
{
  "recipe": {"name":"Piper", "hair":"braids", "detail":"standard"},
  "pose":"wave", "phase":0.55, "image":true, "size":512, "view":"threequarter"
}
```

Choose `low`, `standard` or `high` for mesh detail. Height is in metres to the bare crown. Adjust `build`, `head_scale`, `eye_scale`, hair, ears, clothing colors and gear. Set `clips: []` for a skinned bind pose without animation tracks. The preview pose and phase affect only the still image.

## Custom parts and game import

Rowan adds a small gold pin with Sculta-Pipe. Each `extras` entry has a bone, a color and a script that creates one or more named solids. Use metres relative to the joint in the bind pose, +Z up, front toward −Y. The combined part follows that bone rigidly and uses a solid material. Filesystem imports are disabled. A recipe can attach up to 12 parts.

The GLB uses metres, +Y up and +Z forward. Import it directly into a skin-aware engine. The 22-joint hierarchy starts with Root → Hips → Spine → Chest → Neck → Head, with named left and right limbs. Arm, knee and foot transitions use blended weights. The Expression mesh has Blink and Smile morph targets. Idle, walk, run and wave are in-place loops. Move the game entity separately and tune its speed to the stride. Check clothing clearance and foot sliding with the game's animation controller.

The built-in meshes share one embedded 1024² base-color texture. Each chart includes four pixels of bleed on each side. Padded area includes these borders. Painting the separate PNG requires reassigning the texture in the engine. Keep the same layout when painting. Changing a recipe can move the charts.

This generator builds one family of stylized humanoids. It does not auto-rig imported meshes. Sculta's static mesh importer and exporter discard skin and animation data, so use the recipe to make changes and regenerate the GLB.

## Packing

Both the character tool and [Sculta's optional fast UV mode](../../docs/fast-uv.md) use the same `bin-packing` dependency. A single build shares one layout across all outputs. Preview-only requests, animation frames and viewer playback perform no packing. The library is linked into the generator, with no separate solver process required.
