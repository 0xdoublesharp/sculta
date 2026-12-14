# Prebuild game props

Use `sculta-character props` for named rigid parts, reusable static scenery
and attachment points. Use [the character tools](ANIMATION.md) for skins and
for sequencing the finished GLBs. All generation runs offline after setup.

## Try the kit

Run from the workspace root. Choose a disposable export directory.

```sh
cargo build --locked --release -p sculta-character
tool="$PWD/target/release/sculta-character"
out=/Volumes/Scratch/sculta/reports/game-kit
python3 -B crates/sculta-character/examples/prop_kit.py "$tool" "$out"
"$tool" schema props
```

The [example generator](examples/prop_kit.py) builds a hanging bell, an
astrolabe, a lantern, an oak cart, a mossy root and a walkway of 24 lanterns.
Run it again to check for cache hits. The bell has a `ring` clip and a
`chime` event. The astrolabe has a `turn` clip with a `detent` event.
Each moving piece can also be controlled directly about its local origin.

## Write a recipe

Pipe one request into `"$tool" props --root "$out"` or use `prop_batch`
on the [character MCP server](README.md). The Rust entry point is
`sculta_character::asset::prop_batch`. Omit `glb` to compute and inspect
the manifest without writing. Use trusted local recipes.

```json
{
  "jobs": [{
    "name": "Gate",
    "parts": [
      {"name":"post","pipe":"wood = box(0.15,0.15,1.6) | move(0,0,0.8)","collision":"box"},
      {"name":"leaf","parent":"post","pivot":[0.1,0.75,0],
       "pipe":"rail = box(1.2,0.07,0.16) | move(0.6,0,0)"}
    ],
    "sockets":[{"name":"latch","parent":"leaf","position":[1.2,0,0]}],
    "motions":[{"name":"open_gate","duration":0.6,"tracks":[
      {"node":"leaf","path":"rotation","keys":[[0,0,0,0],[0.6,0,-90,0]]}
    ]}]
  }]
}
```

* Write geometry in metres around each part's local origin using Z-up
  Sculta-Pipe. All lines in one `pipe` become one rigid mesh. Identical
  scripts within a job share a mesh, even when their pivots differ. Each
  script is limited to 64 KiB and runs with file imports disabled.
* Put parents first. `pivot` and socket `position` are relative to the parent,
  in glTF metres with +Y up and +Z forward. Optional `rotation` uses XYZ
  degrees. The manifest stores XYZW quaternions. Names start with an ASCII
  letter and use up to 63 letters, digits and underscores. Reserve `__`
  for generated names.
* `collision` accepts `box` or `cylinder`. Both use full-detail local bounds.
  The cylinder stands along Y. Use several simple parts for shapes such as
  arches where a single box would block a passage. Use `sockets` for empty
  attachment nodes that follow their parent as it moves.
* For multiple static copies, add a job field such as
  `"placements":[{"name":"east","position":[2,0,0]},{"name":"west","position":[-2,0,0],"rotation":[0,180,0]}]`.
  Each copy has a placement root, named pieces such as `east__post` and
  sockets such as `east__latch`. Mesh buffers and PBR materials are shared.
  Draw calls still depend on the renderer. For independent playback, omit
  placements and instance the animated GLB in the engine.
* `motions` uses the [clip format](ANIMATION.md#fit-a-model-and-author-a-clip).
  Each job allows up to 256 parts and sockets combined, 64 clips and 8,192
  scene nodes. A request allows 1–128 jobs and 256 MiB of pending output.

## Rebuild safely

Set `glb` on each job to a distinct absolute path inside an allowed root.
For `Gate.glb` the builder writes `Gate.prop.json` alongside the GLB.
Adding `"lod_ratio":0.4` requests a separate `Gate.lod1.glb` at roughly
40% of the triangles. The simplifier can retain additional faces to preserve
topology. Both levels keep the same transforms, collision and sockets.
Choose which level to display in the consumer.

Read `asset.extras.prop` inside the GLB or `prop` in the returned job for the
hierarchy, pivots and attachment metadata. `files` lists SHA-256 hashes,
byte sizes and stored versus placed triangle counts. Cache keys include the
recipe excluding the destination, generator version, platform and build
profile. A hit verifies the files and their embedded prop metadata. Changed
jobs rebuild independently. The builder prepares all jobs before writing,
replaces each file atomically and writes each manifest last. Keep the recipe
as the editable source. Only consume the paths listed in the latest result.

## Optional Godot 4 importer

Copy [prop_import.gd](examples/prop_import.gd) into the Godot project. Assign
it as the GLB's **Import Script** in the Import dock and reimport. The
[post-import callback](https://docs.godotengine.org/en/stable/classes/class_editorscenepostimport.html)
creates static physics bodies, marks socket nodes with `sculta_socket`, saves
`sculta_prop` and `sculta_clips` on the packed root and applies loop flags.
Use game-side physics for moving bodies and dispatch events from the clip
metadata. No generator or source GLB access is needed at runtime.

For the kit check, place the ten GLBs at the project root and assign the
import script to all ten. With `GODOT_BIN` and `project` set, run

```sh
"$GODOT_BIN" --headless --path "$project" --import
"$GODOT_BIN" --headless --path "$project" --script "$PWD/crates/sculta-character/tests/prop_smoke.gd"
```

To compare the character CLI's merged static `asset` path with `props`,
run [the repeated-prop benchmark](../../bench/prop_pipeline.py) with the
release binary and an existing scratch directory as arguments. It alternates
fresh exports of 256 lanterns, times an unchanged rebuild and checks world
bounds and triangle counts by material. This measures CLI generation and
file writes. Test in-game performance separately.
