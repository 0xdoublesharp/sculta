extends SceneTree
## Check the imported PackedScenes from examples/prop_kit.py after prop_import.gd.
var failed := false

func check(ok: bool, message: String) -> void:
    if not ok:
        failed = true
        push_error(message)

func _initialize() -> void:
    run.call_deferred()

func run() -> void:
    var models := {}
    for label in ["Bell", "Astrolabe", "IronwoodLantern", "OakCart", "GroveRoot", "LanternWalk"]:
        var levels := [""] if label in ["Bell","Astrolabe"] else ["",".lod1"]
        for suffix in levels:
            var key: String = label + suffix
            var packed := load("res://" + key + ".glb") as PackedScene
            if packed == null:
                push_error("Couldn't load " + key)
                quit(1)
                return
            var model := packed.instantiate()
            root.add_child(model)
            models[key] = model
            if not model.has_meta("sculta_prop"):
                push_error("Import script missing on " + key)
                quit(1)
                return
            var prop: Dictionary = model.get_meta("sculta_prop")
            check(prop.name == label and int(prop.lod) == levels.find(suffix), key)
            var shapes := model.find_children("*", "CollisionShape3D", true, false)
            if levels.size() > 1:
                check(shapes.size() == (24 if label == "LanternWalk" else 1), key + " collision")
                for collider in shapes:
                    check(collider.shape != null and collider.get_parent() is StaticBody3D, key)
            if label == "OakCart":
                check(model.find_child("left_front").mesh == model.find_child("right_back").mesh, "wheel sharing")
                check(model.find_child("hitch").get_meta("sculta_socket") == "hitch", "cart hitch")
            if label == "LanternWalk":
                var lamp = model.find_child("post0__lamp")
                check(lamp.mesh == model.find_child("post23__lamp").mesh, "lamp sharing")
                check(model.find_child("post23__light").global_position.is_equal_approx(Vector3(-2.5,1.22,-44)), "socket")
                check(shapes[0].shape is CylinderShape3D, "lamp cylinder")
    for label in ["Bell","Astrolabe"]:
        var model: Node = models[label]
        var player: AnimationPlayer = model.find_children("*","AnimationPlayer",true,false)[0]
        var clip := "ring" if label == "Bell" else "turn"
        check(model.get_meta("sculta_clips")[clip].events.size() == 1, "events")
        player.play(clip)
        player.seek(0.13,true)
        if label == "Bell":
            var shell := model.find_child("bell") as Node3D
            var weight := model.find_child("clapper") as Node3D
            check(shell.get_parent().name == "yoke" and weight.get_parent() == shell, "bell hierarchy")
            check(shell.global_position.is_equal_approx(Vector3(0,1.01,0)), "bell pivot")
            check(weight.position.is_equal_approx(Vector3(0,-0.83,0)), "clapper pivot")
            check(shell.rotation.z > 0.15 and weight.rotation.z < -0.15, "opposing hinge rotations")
        else:
            check(model.find_child("outer_ring").rotation.z < -0.2, "outer")
            check(model.find_child("inner_ring").rotation.z > 0.2, "inner")
            check(model.find_child("pointer").rotation.z < -0.2, "pointer")
            check(model.find_child("target").rotation.is_zero_approx(), "target stays fixed")
    print(JSON.stringify({"ok":not failed,"scenes":models.size()}))
    quit(1 if failed else 0)
