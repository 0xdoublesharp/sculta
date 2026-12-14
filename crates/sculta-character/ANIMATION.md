# Rigs, motion and cutscenes

Use the optional `sculta-character` binary to build portable glTF 2.0 assets.
It runs locally without a game engine or Blender. Keep the requests and source
models so an agent can regenerate a shot. The consuming project owns animation
state, gameplay rules, audio, lighting and engine-specific bone aliases.
Use [game props](PROPS.md) to build articulated objects, then use the resulting
GLB paths as actor sources.

## Run the example

From the workspace root, choose an output directory and run

```sh
cargo build --locked --release -p sculta-character
tool="$PWD/target/release/sculta-character"
out=/Volumes/Scratch/sculta/reports/animation
python3 -B crates/sculta-character/examples/wind_post.py "$tool" "$out"
```

[Wind Post](examples/wind_post.py) models and rigs a bird, builds a traveler,
transfers a nod from another character and stages both on a mountain overlook.
Open `WindPost.glb` and play the single animation through `ShotCamera`.
Use `Sunbird.glb` or `Traveler.glb` separately to play their individual clips.

## Agent interface

| Task | CLI reading JSON on stdin | MCP tool |
|---|---|---|
| Inspect, fit, author or transfer | `sculta-character asset --root DIR` | `character_asset` |
| Bake one timeline | `sculta-character cutscene --root DIR` | `character_cutscene` |

Discover the schemas with `schema asset` and `schema cutscene` or start
`sculta-character --mcp --root DIR`. In Rust, use `asset::build` and
`asset::cutscene`. Each request is independent of the open recipe editor.
Role presets are optional and apply only to the [recipe workflow](README.md).

Use trusted inputs and pass absolute paths under the allowed roots. Relative
paths resolve from the process working directory. Omitting `glb` computes a
report without writing. A successful export replaces its output atomically.
Choose a different path from all inputs.

```sh
printf '{"source":"%s/Sunbird.glb"}\n' "$out" | "$tool" asset --root "$out"
```

Inspect `nodes`, `skins`, `meshes` (including named morph targets), `images`
and `clips` before choosing names. Anywhere a request accepts `source`, use
a self-contained GLB path, `{"recipe":{"detail":"low"}}` for a humanoid, or
`{"pipe":"body = sphere(0.6)"}` for a static model. Pipe geometry uses metres
and Z up, with file imports disabled. Rig and animation coordinates use
glTF axes with Y up. The templates face +Z.

## Fit a model and author a clip

This small test rig bends the top of a tapered shape. Run the JSON examples
from the same writable output directory using `"$tool" asset --root .` for
the first two and `"$tool" cutscene --root .` for the last.

```json
{
  "source": {"pipe": "stem = cone(0.2,0.08,1,segs=12)"},
  "rig": {"joints": [
    {"name":"Origin","position":[0.5,0,0.5]},
    {"name":"Base","parent":"Origin","position":[0.5,0.1,0.5]},
    {"name":"Tip","parent":"Base","position":[0.5,0.65,0.5]}
  ]},
  "motions": [{
    "name":"sway","duration":1,"loop":true,
    "tracks":[{"node":"Tip","path":"rotation",
      "keys":[[0,0,0,0],[0.25,0,0,18],[0.75,0,0,-18],[1,0,0,0]]}],
    "events":[{"at":0.25,"name":"crest"}]
  }],
  "glb":"Stem.glb"
}
```

* Fit static triangle meshes with transforms baked into vertex positions.
  Mesh nodes must be scene roots without transform properties, skins or clips.
  Existing rigged models can skip `rig` and go straight to `motions` or
  `retarget`. Adding clips preserves the original mesh, skin, images,
  materials, existing animations and binary data.
  For a v1 humanoid, new clips include `hold: false` and `in_place` in both
  clip metadata locations. Translating Root or moving Hips horizontally
  beyond the numeric tolerance marks a clip as moving. Existing contacts
  remain attached to their original clips.
* Choose `"template":"humanoid"`, `"quadruped"` or `"winged"` inside `rig`,
  or supply 2–128 uniquely named joints in parent-first order. The first
  joint is the motion pivot. Positions and `overrides` are absolute fractions
  along each axis of the model bounds, from 0 to 1. For example,
  `"overrides":{"LeftWing":[0.64,0.51,0.61]}` moves one wing pivot.
* The fitter scores distance to bone segments and smooths influence along
  triangle edges shared by coincident positions. It stores up to four
  normalized weights per vertex. Set `iterations` to 0–24 (default 5).
  Inspect the resulting joint positions in metres and `binding.weak_influences`.
  Test extreme poses, especially where limbs touch the torso. Adjust pivots
  on the original static source. This heuristic cannot infer anatomy.
* Each key is `[seconds,...values]`. Use strictly increasing times from 0
  through the clip duration. Loops require matching endpoints. Rotation is
  a local offset from rest in XYZ degrees, applied as `Rz * Ry * Rx`.
  Translation adds a local offset in metres. Scale and morph `weights` are
  absolute. Supply one weight per morph in mesh order. Rotations interpolate
  spherically, other values linearly. Use `"step":true` to hold keys.

## Transfer between rigs

```json
{
  "source":{"recipe":{"name":"Fern","clips":[]}},
  "retarget":[{"source":"Stem.glb","clip":"sway","name":"tilt",
               "map":{"Tip":"Head"},"fps":30}],
  "glb":"Fern.glb"
}
```

Omit `map` to match shared skin joint names. An explicit map selects only
the listed source-to-target pairs. The transfer applies each source joint's
rotation change from rest in model space, then converts it to the animated
target parent's space. Keep the same reference facing and use unit scales
and separate translation, rotation and scale properties. To transfer one
translation track, set `translation` to a mapped source joint name and
optionally set a positive distance multiplier in `scale`. Morph tracks and
foot constraints need separate authoring.

## Bake a scene

```json
{
  "name":"Breeze","duration":2,"fps":30,
  "actors":[
    {"id":"Plant","source":"Stem.glb","cues":[{"at":0,"clip":"sway"}],
     "path":[{"at":0,"position":[0.55,0,0]}]},
    {"id":"Visitor","source":"Fern.glb","cues":[{"at":0,"clip":"tilt"}]}
  ],
  "camera":{"fov":38,"keys":[
    {"at":0,"position":[0.2,1.3,3.5],"target":[0.2,0.9,0]},
    {"at":1,"cut":true,"position":[0.3,1.6,2],"target":[0.2,1.3,0]}
  ]},
  "events":[{"at":1,"name":"wind","data":{"intensity":0.5}}],
  "glb":"Breeze.glb"
}
```

* Use 1–32 actors with unique IDs. Omit cues for a static set. Paths and
  cues start at zero and run in increasing time order. Actor waypoints take
  a position in metres and optional XYZ rotation in degrees. Actor `scale`
  is uniform. Camera keys aim at a target. A cut holds the last camera
  pose until the new key, so add a key just before a cut to end a push.
* A cue can override `loop`, playback `speed` and starting `offset` in clip
  seconds. Looping defaults to `animation.extras.loop` or a `_loop` suffix.
  One-shots hold their last pose. Set `blend` in seconds on an incoming cue
  to crossfade with smoothstep. Finish each blend before the next cue.
* Bake 0.001–600 seconds at 1–120 fps (default 30). The sample count in the
  report includes the end pose. Actor channels, including stepped curves,
  are sampled and baked as linear tracks. Keep the sources for editing.
* Read sorted events from `asset.extras.timeline.events` or the baked
  animation's `extras.events`. A clip marker repeats with its cue and carries
  `data.actor`, `data.clip` and `data.payload`. Only the incoming cue emits
  markers during a crossfade. The player dispatches events such as sounds
  or subtitles. Audio is external.

Use core GLB 2.0 with one embedded buffer and embedded images, up to 256 MiB.
Expand sparse or compressed geometry, bake transforms before fitting and
convert animation channels to dense float LINEAR or STEP samples. Scene
composition requires extension-free input. For the underlying conventions
see the [glTF specification](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html).

## Optional playback and capture

[The example Godot 4 player](examples/play_scene.gd) loads the GLB directly,
checks skin bindings, samples poses and reports camera motion and events.
Set `GODOT_BIN` to your executable. Use a new empty project directory.

```sh
project=/Volumes/Scratch/sculta/tmp/wind-post-player
mkdir -p "$project/frames"
printf 'config_version=5\n' > "$project/project.godot"
script="$PWD/crates/sculta-character/examples/play_scene.gd"
"$GODOT_BIN" --headless --path "$project" --script "$script" -- "$out/WindPost.glb"
```

Remove `--headless` for playback. To capture Wind Post at 30 fps with a
rendering driver and FFmpeg, run the following from the same shell.

```sh
"$GODOT_BIN" --minimized --disable-render-loop --resolution 1280x720 \
  --disable-vsync --fixed-fps 30 --path "$project" --script "$script" -- \
  "$out/WindPost.glb" "$project/frames"
ffmpeg -framerate 30 -i "$project/frames/%05d.png" -frames:v 180 \
  -vf scale=1280:720 -c:v libx264 -crf 16 -pix_fmt yuv420p \
  -movflags +faststart "$out/WindPost.mp4"
```

## Further reading

[Baran and Popović](https://dspace.mit.edu/entities/publication/02216671-1424-4552-a2d3-74cec29e2062)
describe automatic skeleton embedding and skin attachment. Sculta uses
template bounds and explicit overrides for placement.
[Wicked Engine's retargeting walkthrough](https://wickedengine.net/category/devblog/2022/09/23/animation-retargeting/index.html)
explains model-space rotation transfer. [Godot's retargeting guide](https://docs.godotengine.org/en/latest/tutorials/assets_pipeline/retargeting_3d_skeletons.html)
discusses reference poses and the problems caused by transferring every
joint's translation to characters with different proportions.
