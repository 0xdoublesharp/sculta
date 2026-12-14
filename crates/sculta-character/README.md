# Sculta Character

For interactive objects, scenery, collision shapes, attachment points and cached builds, see [Game props](PROPS.md).

For imported models, creatures, custom skeletons, motion transfer and scenes, start with [Rigs, motion and cutscenes](ANIMATION.md). The same binary supports a general GLB workflow and the humanoid recipe editor below.

Generate a skinned, stylized humanoid from a JSON recipe. The native CLI, Rust library and MCP tools work offline after the first build. Keep one character open for small edits, build a fresh recipe in one call, or generate a batch of independent variants. Keep the recipe with your game source.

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

## Choose a texture for game export

Use `--texture palette` for characters that use the recipe's solid colors. This skips UV packing and stores one exact sRGB color per surface in a small square PNG. Recoloring keeps each surface in its own slot even when two colors match.

```sh
target/release/sculta-character build crates/sculta-character/examples/piper.json \
  --texture palette --out piper-game.glb --viewer piper-game.html
```

Set `"texture":"palette"` in the recipe to keep this choice across builds. The CLI flag overrides the recipe for that build. In MCP or a CLI edit session, send `{"recipe":{"texture":"palette"},"glb":"piper-game.glb"}` to update the open character. Use `"texture":"paintable"` to switch back.

* **Palette** uses nearest filtering without mipmaps. Keep these settings in the game engine to prevent colors from blending. Antialiasing can produce small differences along edges. Each surface samples one texel, so choose the paintable layout for logos, patterns or brushwork.
* **Paintable** is the default. The built-in meshes share a 1024×1024 texture with four pixels of color bleed around each chart. Keep the layout when painting and reassign the edited PNG in the engine. Changing the shape can move the charts.

`--atlas` saves the PNG embedded in the GLB in either mode. The response reports its mode and side length under `atlas`. Both modes use 16-bit triangle indices for meshes with at most 65,535 vertices and 32-bit indices for larger meshes. Mesh detail, joints, skin weights and animation are independent of the texture setting.

## Check a character for a game role

Run these commands from the workspace root. Piper starts with the four default clips. The second command adds three missing actions and uses the highest detail at or below the requested level that fits the example budget.

```sh
tool=target/release/sculta-character
"$tool" catalog
"$tool" check crates/sculta-character/examples/piper.json --role outpost_npc
"$tool" repair crates/sculta-character/examples/piper.json --role playable_character \
  --max-triangles 20000 --out piper-game.glb --viewer piper-game.html
"$tool" check crates/sculta-character/examples/ranger-playable.json --role playable_character
```

* `outpost_npc` requires idle. `playable_character` requires idle, walk, run, attack, hit and death. Wave is optional. The four default clips stay unchanged. A missing required clip fails `check` with a nonzero exit code and a machine-readable `check.issues` list.
* `check.patch` suggests a recipe update. `repair` can append required clips and reduce detail only for an explicit triangle budget. It preserves existing clips, parts, colors and proportions. It leaves the input file alone and returns the resulting `recipe` and `check.applied` on success. An impossible triangle limit or `--max-meshes` fails without removing parts.
* Checks run before rendering or writing files. They cover the 22-joint hierarchy, bind pose, skin influences, finite motion, loop boundaries, sole heights, custom parts below the floor and the final held pose. Preview an offending part at the reported clip and phase. Fix script or input errors before requesting repair.
* A local pass has `check.scope = generated_character` and `check.engine = untested`. Review clothing intersections and silhouette at game scale. Test foot sliding at the controller's actual speed. The checker accepts recipes and sessions, not arbitrary meshes.

### Validate edits and batches

Use `character_catalog` to discover options. Pass a full or partial `recipe` to `character_check` or `character_repair` for an independent candidate. Omit `recipe` to work on the active editor. Both accept a required `role`, optional `max_triangles`, `max_meshes` and the normal output options. Run `schema check` for their shared input shape.

For a single call, include a `check` object in `character_edit`, `character_build` or each `character_batch` job. The equivalent CLI session accepts one object per line.

```jsonl
{"action":"create","recipe":{"name":"Guide","hair":"braids","expressive":true,"clips":["idle","wave"]}}
{"check":{"role":"outpost_npc"},"pose":"wave","phase":0.45,"draft":true,"preview":"guide.png"}
{"check":{"role":"playable_character","max_triangles":20000,"repair":true},"glb":"guide.glb","viewer":"guide.html"}
```

Failed checks leave the active recipe and output files unchanged. A batch evaluates jobs independently. `inspect` cannot apply repairs. The Rust API exposes the same policy through `Session::check`. Cached geometry and motion checks survive palette-only changes.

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

1. Call `character_defaults` with `{}` for editable defaults and ordered bone names. Start from [Piper](examples/piper.json), [Rowan](examples/rowan.json) or [Ranger with seven clips](examples/ranger-playable.json).
2. Use `character_edit` for incremental changes. Use `character_build` for a single independent request. Request a small draft image to check the silhouette, then inspect the face and moving joints at a few phases.
3. Run `character_check` for the role. Use `character_repair` for additive clip and budget fixes. Add output paths for `glb`, `viewer`, `atlas` or `preview` to the final call. Save the exact returned recipe. Rebuilding a file overwrites it.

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

Set `"expressive": true` in a recipe for head turns, shoulder motion, wrist follow-through and secondary movement. Braids and scarf tips get separate left/right morph targets when present. This preserves bone names and leg timing. The optional attack and hit actions recover to standing. Death settles on the body and holds the last pose. Play wave once for a single greeting if the game calls for it.

### Rig contract v1

Read `asset.extras.rig` in the GLB or `check.rig` in a passing report. The recipe stays in `asset.extras.recipe`.

* `legs.left` and `legs.right` list each bone chain from thigh to toes. `sockets.grip_left`, `grip_right` and `back` have a bone name, local translation in GLB metres and local XYZW quaternion. The back position adjusts for the backpack. Use the socket name instead of a joint in an extra's `bone` field to fit that part automatically. Sculta-Pipe offsets still use Z up.
* `clips` is keyed by clip name. Each clip also carries its own `animation.extras` with duration in seconds, `loop`, `hold` and `in_place`. Read these flags in the importer. Walk and run include `contacts.left` and `contacts.right`. Each pair is the first and last normalized phase of consecutive samples with the lowest sole within 1 cm of the floor at 30 Hz. Intervals split at the loop seam. They measure vertical proximity only.

### Optional Godot import test

Use a Godot 4 executable and an absolute GLB path. Run from the repository root with `GODOT_BIN` set to the executable. The script uses the directory holding the test GLB as its working project.

```sh
model="$PWD/piper-game.glb"
"$GODOT_BIN" --headless --path "$(dirname "$model")" \
  --script "$PWD/crates/sculta-character/tests/godot_smoke.gd" -- "$model" playable_character
```

Require a final JSON line with `ok: true` and `scope: godot_cpu_skin`. The test imports the GLB, checks mesh bindings, samples skin positions from Godot bone transforms and weights, and inspects morph playback. Run the game's own rendered checks separately for controller blending, final appearance and foot planting.

The recipe editor builds one family of stylized humanoids. Keep the recipe to regenerate the body. Use [`asset`](ANIMATION.md) to bind other models or append clips to an existing rig. Sculta's static mesh importer and exporter discard skin and animation data.

## Packing

The paintable layout and [Sculta's optional fast UV mode](../../docs/fast-uv.md) use the same `bin-packing` dependency. A single build shares one layout across all outputs. Palette exports, preview-only requests, animation frames and viewer playback perform no packing. The library is linked into the generator, with no separate solver process required.

## Rust and performance checks

Use `Session::new(recipe)` once and call `update` with the complete revised recipe. `revised` also lets you keep the original while trying a variant. `glb` and `atlas_png` borrow the cached bytes. `draft`, `preview` and `joint_positions` work without first exporting the model. For patches, `workflow::Editor::edit` accepts the same JSON objects as the CLI.

Run `cargo run --locked --release -p sculta-character --example iterations` to time in-memory generation, edits and posed previews with [Piper and Rowan](examples/iterations.rs). The example checks each clip selection against a fresh GLB. To include MCP and file writes, keep a copy of the previous release binary and run [the pipeline comparison](../../bench/character_pipeline.py) with `--baseline PATH --scratch DIR`. It uses the current release binary by default, checks the output bytes and measures drafts separately from standard shading.
