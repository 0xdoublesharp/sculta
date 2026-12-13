extends SceneTree
## Standalone Godot 4 import and CPU skin smoke test. No game project or editor import.
## godot --headless --script /absolute/path/godot_smoke.gd -- /path/hero.glb playable_character

const ROLES := {
    "outpost_npc": ["idle"],
    "playable_character": ["idle", "walk", "run", "attack", "hit", "death"]
}
var problems: Array[String] = []
var samples: Array[Dictionary] = []
var movement := {}
var morphs := {}
var skins: Array[MeshInstance3D] = []
var actor: Node

func _initialize() -> void:
    run.call_deferred()

func run() -> void:
    var args := OS.get_cmdline_user_args()
    if args.size() != 2 or not ROLES.has(args[1]):
        problems.append("Expected a GLB path and outpost_npc or playable_character")
    else:
        check_asset(args[0], args[1])
    if actor: actor.free()
    print(JSON.stringify({"ok": problems.is_empty(), "scope": "godot_cpu_skin", "issues": problems,
        "samples": samples.size(), "max_morph_weights": morphs, "max_displacement_m": movement}))
    quit(0 if problems.is_empty() else 1)

func check_asset(path: String, role: String) -> void:
    # Editor binaries running --script can otherwise leave ImporterMesh nodes.
    GLTFDocument.register_gltf_document_extension(GLTFDocumentExtensionConvertImporterMesh.new())
    var document := GLTFDocument.new()
    var state := GLTFState.new()
    if document.append_from_file(path, state) != OK:
        problems.append("GLB import failed")
        return
    actor = document.generate_scene(state)
    if not actor:
        problems.append("Scene creation failed")
        return
    root.add_child(actor)
    var rigs := actor.find_children("*", "Skeleton3D", true, false)
    var players := actor.find_children("*", "AnimationPlayer", true, false)
    if rigs.size() != 1 or players.size() != 1:
        problems.append("Expected one skeleton and one animation player")
        return
    var rig: Skeleton3D = rigs[0]
    var player: AnimationPlayer = players[0]
    var extras: Dictionary = state.get_json().get("asset", {}).get("extras", {})
    var contract: Dictionary = extras.get("rig", {})
    var recipe: Dictionary = extras.get("recipe", {})
    if contract.get("version") != 1 or rig.get_bone_count() != 22:
        problems.append("Expected a Sculta humanoid v1 rig")
        return
    for name in ["Chest", "Head", "LeftHand", "RightHand", "Hips"]:
        if rig.find_bone(name) < 0: problems.append("Missing bone " + name)
    for side in ["Left", "Right"]:
        var parent := rig.find_bone("Hips")
        for part in ["UpperLeg", "LowerLeg", "Foot", "Toes"]:
            var child := rig.find_bone(side + part)
            if child < 0 or rig.get_bone_parent(child) != parent:
                problems.append("Invalid leg chain " + side + part)
            parent = child
    for mesh in actor.find_children("*", "MeshInstance3D", true, false):
        sample_mesh(mesh, rig)
        skins.append(mesh)
        for idx in mesh.get_blend_shape_count():
            morphs[mesh.mesh.get_blend_shape_name(idx)] = 0.0
    if skins.size() != state.get_json().get("meshes", []).size():
        problems.append("Missing imported mesh")
    for name in ["Blink", "Smile"]:
        if not morphs.has(name): problems.append("Missing morph " + name)
    if samples.is_empty(): problems.append("No bound vertices")
    for key in ROLES[role]:
        if not player.has_animation(key): problems.append("Missing clip " + key)
    if not problems.is_empty(): return
    for key in player.get_animation_list():
        var clip: Animation = player.get_animation(key)
        var meta: Dictionary = contract.get("clips", {}).get(key, {})
        if not is_equal_approx(clip.length, meta.get("duration", -1.0)):
            problems.append("Duration mismatch in " + key)
            continue
        # Read the exported loop policy explicitly. GLB import alone does not set it.
        clip.loop_mode = Animation.LOOP_LINEAR if meta.loop else Animation.LOOP_NONE
        player.stop()
        rig.reset_bone_poses()
        player.play(key)
        var start := PackedVector3Array()
        var peak := 0.0
        for phase in [0.0, 0.25, 0.4, 0.5, 0.75, 1.0]:
            player.seek(phase * clip.length, true)
            for mesh in skins:
                for idx in mesh.get_blend_shape_count():
                    var name: StringName = mesh.mesh.get_blend_shape_name(idx)
                    morphs[name] = maxf(morphs[name], mesh.get_blend_shape_value(idx))
            var points := skin_points(rig)
            if phase == 0.0:
                start = points
                continue
            var change := 0.0
            for i in points.size():
                change = maxf(change, points[i].distance_to(start[i]))
            peak = maxf(peak, change)
            if phase == 1.0 and key == "death" and change < 0.2:
                problems.append("Death returned to its starting pose")
        if peak < 0.0001 or not is_finite(peak): problems.append("Static or invalid skin in " + key)
        movement[key] = peak
    if recipe.get("expressive", false):
        for side in ["Left","Right"]:
            if recipe.get("hair") == "braids" and morphs.get("Braids" + side, 0.0) <= 0.0:
                problems.append("Missing braid motion " + side)
            if recipe.get("scarf", false) and morphs.get("Scarf" + side, 0.0) <= 0.0:
                problems.append("Missing scarf motion " + side)

func sample_mesh(mesh: MeshInstance3D, rig: Skeleton3D) -> void:
    if not mesh.skin or mesh.get_node_or_null(mesh.skeleton) != rig:
        problems.append("Unbound mesh " + str(mesh.name))
        return
    var skin := mesh.skin
    var bones := PackedInt32Array()
    for i in skin.get_bind_count():
        var name := skin.get_bind_name(i)
        var bone := rig.find_bone(name) if not name.is_empty() else skin.get_bind_bone(i)
        if bone < 0 or bone >= rig.get_bone_count():
            problems.append("Invalid bind on " + str(mesh.name))
            return
        bones.append(bone)
    for surface in mesh.mesh.get_surface_count():
        var arrays := mesh.mesh.surface_get_arrays(surface)
        var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
        var joints: PackedInt32Array = arrays[Mesh.ARRAY_BONES]
        var weights: PackedFloat32Array = arrays[Mesh.ARRAY_WEIGHTS]
        if vertices.is_empty() or joints.size() != 4 * vertices.size() or weights.size() != joints.size():
            problems.append("Invalid skin arrays on " + str(mesh.name))
            return
        for i in range(0, vertices.size(), ceili(vertices.size() / 64.0)):
            var influences := []
            var total := 0.0
            for k in range(4 * i, 4 * i + 4):
                if weights[k] == 0: continue
                var bind := joints[k]
                if bind < 0 or bind >= bones.size():
                    problems.append("Invalid skin index on " + str(mesh.name))
                    return
                total += weights[k]
                influences.append([bones[bind], skin.get_bind_pose(bind) * vertices[i], weights[k]])
            if absf(total - 1.0) > 0.001:
                problems.append("Unnormalized weights on " + str(mesh.name))
                return
            samples.append({"influences": influences})

func skin_points(rig: Skeleton3D) -> PackedVector3Array:
    var transforms: Array[Transform3D] = []
    for i in rig.get_bone_count(): transforms.append(rig.get_bone_global_pose(i))
    var points := PackedVector3Array()
    for sample in samples:
        var point := Vector3.ZERO
        for item in sample.influences:
            point += (transforms[item[0]] * item[1]) * item[2]
        points.append(point)
    return points
