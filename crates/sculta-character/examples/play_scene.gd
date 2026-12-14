extends SceneTree
## Optional reference consumer. With --headless, check bindings and playback.
## Otherwise play once, or pass an existing output directory to render PNG frames.
var scene: Node3D
var player: AnimationPlayer
var actions: Array
var duration: float
var next_event := 0

func _initialize() -> void:
    run.call_deferred()

func fail(message: String) -> void:
    printerr(JSON.stringify({"ok":false,"error":message}))
    quit(1)

func run() -> void:
    var args := OS.get_cmdline_user_args()
    if args.is_empty():
        fail("Expected a GLB path")
        return
    GLTFDocument.register_gltf_document_extension(GLTFDocumentExtensionConvertImporterMesh.new())
    var doc := GLTFDocument.new()
    var state := GLTFState.new()
    if doc.append_from_file(args[0],state) != OK:
        fail("Failed to read GLB")
        return
    var timeline: Dictionary = state.get_json().get("asset",{}).get("extras",{}).get("timeline",{})
    if timeline.get("version") != 1:
        fail("Expected a baked timeline")
        return
    scene = doc.generate_scene(state)
    if not scene:
        fail("Failed to instantiate scene")
        return
    var stage: Viewport = root
    if args.size() > 1:
        var surface := SubViewport.new()
        surface.size = root.size
        surface.world_3d = World3D.new()
        surface.render_target_update_mode = SubViewport.UPDATE_ALWAYS
        root.add_child(surface)
        stage = surface
    stage.add_child(scene)
    var cameras := scene.find_children("*","Camera3D",true,false)
    var players := scene.find_children("*","AnimationPlayer",true,false)
    if cameras.is_empty() or players.size() != 1:
        fail("Playback needs a camera and an AnimationPlayer")
        return
    var camera: Camera3D = cameras.back()
    camera.make_current()
    player = players[0]
    var clips := player.get_animation_list()
    if clips.size() != 1:
        fail("Expected one baked clip")
        return
    player.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
    player.play(clips[0])
    duration = timeline.duration
    if absf(duration-player.current_animation_length) > .001:
        fail("Animation duration does not match timeline")
        return
    actions = timeline.events
    var bound := 0
    for mesh in scene.find_children("*","MeshInstance3D",true,false):
        if mesh.skin:
            if not mesh.get_node_or_null(mesh.skeleton) is Skeleton3D:
                fail("Unbound mesh " + str(mesh.name))
                return
            bound += 1
    print(JSON.stringify({"duration":duration,"bound_meshes":bound,"camera":camera.name,"clip":clips[0]}))
    if DisplayServer.get_name() == "headless":
        if args.size() > 1:
            fail("PNG output requires a rendering driver")
            return
        var rigs := scene.find_children("*","Skeleton3D",true,false)
        var initial := {}
        var moving := {}
        var start: Transform3D
        for i in 31:
            pose(duration*i/30.0)
            if i == 0: start = camera.global_transform
            for rig in rigs:
                for j in rig.get_bone_count():
                    var key := str(rig.get_path()) + "/" + str(j)
                    var trans: Transform3D = rig.get_bone_global_pose(j)
                    if not trans.is_finite():
                        fail("Non-finite pose at " + key)
                        return
                    if i == 0: initial[key] = trans
                    elif not trans.is_equal_approx(initial[key]): moving[str(rig.get_path())] = true
        print(JSON.stringify({"ok":true,"moving_rigs":moving.size(),"rigs":rigs.size(),
            "camera_moved":not camera.global_transform.is_equal_approx(start),"events":next_event}))
        quit()
        return
    light_stage(stage)
    if args.size() > 1:
        var fps := int(timeline.fps)
        for i in ceili(duration*fps):
            pose(float(i)/fps)
            await process_frame
            RenderingServer.force_draw(false, 1.0/fps)
            var frame := stage.get_texture().get_image()
            if not frame or frame.save_png(args[1].path_join("%05d.png" % i)) != OK:
                fail("Cannot write PNG frames")
                return
        print(JSON.stringify({"ok":true,"frames":ceili(duration*fps),"fps":fps}))
    else:
        var elapsed := 0.0
        while elapsed < duration:
            pose(elapsed)
            await process_frame
            elapsed += root.get_process_delta_time()
        pose(duration)
    quit()

func pose(t: float) -> void:
    player.seek(t,true)
    while next_event < actions.size() and actions[next_event].at <= t:
        print(JSON.stringify({"event":actions[next_event]}))
        next_event += 1

func light_stage(stage: Viewport) -> void:
    stage.msaa_3d = Viewport.MSAA_4X
    var env := Environment.new()
    env.background_mode = Environment.BG_COLOR
    env.background_color = Color("a1c0d9")
    env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
    env.ambient_light_color = Color("b2c6ec")
    env.ambient_light_energy = .50
    env.fog_enabled = true
    env.fog_density = .028
    env.fog_light_color = Color("a9d2ed")
    env.fog_sky_affect = 0.0
    env.fog_depth_begin = 2.8
    env.fog_depth_end = 14.0
    env.fog_mode = Environment.FOG_MODE_DEPTH
    env.fog_depth_curve = 1.1
    stage.world_3d.environment = env
    var key := DirectionalLight3D.new()
    key.light_color = Color("ffdfbb")
    key.light_energy = .84
    key.rotation_degrees = Vector3(-46,33,0)
    key.shadow_enabled = true
    key.directional_shadow_max_distance = 16
    key.shadow_blur = 2.1
    stage.add_child(key)
    var rim := DirectionalLight3D.new()
    rim.rotation_degrees = Vector3(-24,-135,0)
    rim.light_color = Color("ffedbc")
    rim.light_energy = .41
    stage.add_child(rim)
