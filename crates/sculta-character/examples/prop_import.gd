@tool
extends EditorScenePostImport
## Attach this script to a Sculta prop GLB in Godot's Import dock.
## The packed scene owns the metadata and simple, static collision shapes.

func _post_import(scene: Node) -> Object:
    var file := FileAccess.open(get_source_file(), FileAccess.READ)
    if not file or file.get_32() != 0x46546c67 or file.get_32() != 2 or file.get_32() != file.get_length():
        return reject("Expected a complete GLB 2.0")
    var length := file.get_32()
    if file.get_32() != 0x4e4f534a or length > file.get_length() - file.get_position():
        return reject("Missing GLB header")
    var doc = JSON.parse_string(file.get_buffer(length).get_string_from_utf8())
    if not doc is Dictionary:
        return reject("Invalid GLB document")
    var prop: Dictionary = doc.get("asset", {}).get("extras", {}).get("prop", {})
    if prop.get("version") != 1 or prop.get("up") != "+Y" or prop.get("units") != "m":
        return reject("Expected Sculta prop v1")
    var nodes := {}
    for n in scene.find_children("*", "Node3D", true, false):
        nodes[str(n.name)] = n
    var prefixes := [""]
    if prop.placements.size():
        prefixes.clear()
        for place in prop.placements:
            prefixes.append(place + "__")
    for prefix in prefixes:
        for part in prop.parts:
            var piece = nodes.get(prefix + part.name)
            if not piece is MeshInstance3D:
                return reject("Missing part " + prefix + part.name)
            if part.parent != null and piece.get_parent() != nodes.get(prefix + part.parent):
                return reject("Wrong parent for " + prefix + part.name)
            if part.has("collision"):
                if not add_collision(scene, piece, part.collision):
                    return reject("Invalid collider for " + part.name)
        for socket in prop.sockets:
            var anchor = nodes.get(prefix + socket.name)
            if not anchor or anchor.get_parent() != nodes.get(prefix + socket.parent):
                return reject("Missing or misplaced socket " + prefix + socket.name)
            anchor.set_meta("sculta_socket", socket.name)
    var clips := {}
    for clip in doc.get("animations", []):
        clips[clip.name] = clip.get("extras", {})
    for player in scene.find_children("*", "AnimationPlayer", true, false):
        for key in clips:
            if player.has_animation(key):
                player.get_animation(key).loop_mode = Animation.LOOP_LINEAR if clips[key].get("loop", false) else Animation.LOOP_NONE
    scene.set_meta("sculta_prop", prop)
    scene.set_meta("sculta_clips", clips)
    return scene

func add_collision(scene: Node, piece: Node, data: Dictionary) -> bool:
    var shape: Shape3D
    if data.shape == "box":
        var box := BoxShape3D.new()
        box.size = Vector3(data.size[0], data.size[1], data.size[2])
        shape = box
    elif data.shape == "cylinder":
        var cylinder := CylinderShape3D.new()
        cylinder.radius = data.radius
        cylinder.height = data.height
        shape = cylinder
    else:
        return false
    var body := StaticBody3D.new()
    body.name = "ScultaBody"
    piece.add_child(body)
    body.owner = scene
    var collider := CollisionShape3D.new()
    collider.name = "ScultaCollider"
    collider.shape = shape
    collider.position = Vector3(data.center[0], data.center[1], data.center[2])
    body.add_child(collider)
    collider.owner = scene
    return true

func reject(message: String) -> Object:
    push_error(message)
    return null
