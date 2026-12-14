use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};
fn run(args: &[&str], input: &str) -> (bool, String) {
    let mut p = Command::new(env!("CARGO_BIN_EXE_sculta-character"))
        .args(args)
        .env_remove("SCULTA_MCP_ROOT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start character command");
    p.stdin
        .take()
        .expect("open stdin")
        .write_all(input.as_bytes())
        .expect("send request");
    let r = p.wait_with_output().expect("wait for response");
    (
        r.status.success(),
        String::from_utf8(r.stdout).expect("UTF-8 response"),
    )
}
fn json(s: &str) -> Value {
    serde_json::from_str(s).expect("valid JSON response")
}
#[test]
fn character_agent_roundtrip() {
    let dir = std::env::temp_dir().join(format!("sculta-avatar-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = |p: &str| dir.join(p).to_str().unwrap().to_owned();
    let (glb, png, html) = (path("hero.glb"), path("still.png"), path("player.html"));
    let recipe = json!({"name":"Wren","height":1.65,"hair":"braids","ears":"elf","clips":["idle","walk","run","wave"]});
    let (ok, out) = run(
        &[
            "build",
            "-",
            "--out",
            &glb,
            "--preview",
            &png,
            "--viewer",
            &html,
            "--pose",
            "wave",
            "--phase",
            "0.5",
        ],
        &recipe.to_string(),
    );
    assert!(ok && json(&out)["ok"] == true, "{out}");
    let bytes = fs::read(&glb).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    let field = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
    assert_eq!(field(4), 2);
    assert_eq!(field(8), bytes.len());
    let doc: Value = serde_json::from_slice(&bytes[20..20 + field(12)]).unwrap();
    assert!(doc["skins"][0]["joints"].as_array().unwrap().len() >= 18);
    assert_eq!(doc["animations"].as_array().unwrap().len(), 4);
    assert!(doc["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["extras"]["targetNames"] == json!(["Blink", "Smile"])));
    for mesh in doc["meshes"].as_array().unwrap() {
        for prim in mesh["primitives"].as_array().unwrap() {
            let a = &prim["attributes"];
            for k in [
                "POSITION",
                "NORMAL",
                "COLOR_0",
                "TEXCOORD_0",
                "JOINTS_0",
                "WEIGHTS_0",
            ] {
                assert!(a[k].is_number(), "{k}")
            }
        }
    }
    assert!(fs::read(&png).unwrap().starts_with(b"\x89PNG"));
    assert!(fs::read_to_string(&html).unwrap().contains("webgl2"));
    let request = |id: i32, args: Value| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"character_build","arguments":args}});
    let lines = [
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        request(
            2,
            json!({"recipe":recipe,"glb":path("second.glb"),"image":true,"size":256}),
        ),
        request(3, json!({"recipe":{"height":0}})),
        request(4, json!({"glb":path("../outside.glb")})),
        request(5, json!({"recipe":{"haair":"braids"}})),
        request(6, json!({})),
    ];
    let (ok, res) = run(
        &["--mcp", "--root", dir.to_str().unwrap()],
        &lines
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    );
    assert!(ok);
    let r: Vec<_> = res.lines().map(json).collect();
    assert_eq!(r.len(), 7);
    assert!(r[0]["result"]["capabilities"]["tools"].is_object());
    assert_eq!(r[1]["result"]["tools"][0]["name"], "character_build");
    assert_eq!(r[2]["result"]["content"][1]["type"], "image");
    assert_eq!(fs::read(path("second.glb")).unwrap(), bytes);
    for item in &r[3..6] {
        assert_eq!(item["result"]["isError"], true)
    }
    assert_eq!(r[6]["result"]["isError"], false);
    let atlas = path("palette.png");
    let (ok, out) = run(
        &[
            "build",
            "-",
            "--texture",
            "palette",
            "--atlas",
            &atlas,
            "--out",
            &glb,
            "--viewer",
            &html,
        ],
        &recipe.to_string(),
    );
    assert!(ok, "{out}");
    let report = json(&out);
    assert_eq!(report["atlas"]["mode"], "palette");
    assert_eq!(report["atlas"]["packing_passes"], 0);
    assert_eq!(report["atlas"]["charts"], report["atlas"]["padded_pixels"]);
    let png = fs::read(atlas).unwrap();
    let side = u32::from_be_bytes(png[16..20].try_into().unwrap());
    assert_eq!(report["atlas"]["size"], side);
    assert!(side < 1024);
    let compact = fs::read(&glb).unwrap();
    assert!(compact.len() < bytes.len());
    let mut game = recipe;
    game["texture"] = json!("palette");
    let output = path("game.glb");
    let (ok, res) = run(
        &["--mcp", "--root", dir.to_str().unwrap()],
        &request(7, json!({"recipe":game,"glb":output})).to_string(),
    );
    assert!(ok && json(&res)["result"]["isError"] == false, "{res}");
    assert!(compact == fs::read(output).unwrap());
    let (ok, out) = run(&["build", "--texture", "unknown", "--out", &glb], "");
    assert!(!ok && json(&out)["error"].is_string());
    let (ok, out) = run(&["build", "-", "--out", &glb], r#"{"height":-1}"#);
    assert!(!ok && json(&out)["error"].is_string());
    assert!(fs::read(&glb).unwrap() == compact);
    fs::remove_dir_all(dir).unwrap();
}

fn lines(values: &[Value]) -> String {
    values
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn edit_session_commits_only_successful_updates() {
    let dir = std::env::temp_dir().join(format!("sculta-edit-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let root = dir.to_str().unwrap();
    let requests = [
        json!({"action":"create","recipe":{"name":"Wren","detail":"low","coat":"#102030"}}),
        json!({"recipe":{"hair":"bun","clips":["run"]},"glb":dir.join("hero.glb")}),
        json!({"recipe":{"name":"invalid","extras":[{"bone":"Chest","code":"bad(","color":"#ffffff"}]}}),
        json!({"recipe":{"name":"outside"},"glb":dir.join("../outside.glb")}),
        json!({"recipe":{"height":0}}),
        json!({"action":"inspect","pose":"run","phase":0.5}),
        json!({"action":"close"}),
        json!({"action":"inspect"}),
    ];
    let (ok, out) = run(&["session", "--root", root], &lines(&requests));
    let res: Vec<_> = out.lines().map(json).collect();
    assert_eq!(res.len(), requests.len(), "{out}");
    assert!(!ok);
    assert_eq!(res[0]["atlas"]["packing_passes"], 0);
    assert_eq!(res[1]["name"], "Wren");
    for i in [2, 3, 4, 7] {
        assert_eq!(res[i]["ok"], false, "{out}");
    }
    assert_eq!(res[5]["recipe"]["coat"], "#102030");
    assert_eq!(res[5]["recipe"]["hair"], "bun");
    assert_eq!(res[5]["recipe"]["name"], "Wren");
    assert_eq!(
        res[5]["joint_positions"]["LeftHand"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(res[6]["ok"], true);
    let fresh = sculta_character::Character::generate(
        serde_json::from_value(res[5]["recipe"].clone()).unwrap(),
    )
    .unwrap();
    assert!(fresh.glb() == fs::read(dir.join("hero.glb")).unwrap());
    let mut calls:Vec<_>=requests.iter().enumerate().map(|(id,args)|json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"character_edit","arguments":args}})).collect();
    calls.insert(2,json!({"jsonrpc":"2.0","id":100,"method":"tools/call","params":{"name":"character_build","arguments":{}}}));
    let (ok, out) = run(&["--mcp", "--root", root], &lines(&calls));
    assert!(ok);
    let m: Vec<_> = out.lines().map(json).collect();
    assert_eq!(m.len(), calls.len());
    assert_eq!(m[1]["result"]["isError"], false, "{out}");
    assert_eq!(
        json(m[2]["result"]["content"][0]["text"].as_str().unwrap())["name"],
        "Piper"
    );
    assert_eq!(
        json(m[6]["result"]["content"][0]["text"].as_str().unwrap())["recipe"],
        res[5]["recipe"]
    );
    for i in [3, 4, 5, 8] {
        assert_eq!(m[i]["result"]["isError"], true);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn batch_preserves_input_order_and_rejects_aliases_before_writing() {
    let dir = std::env::temp_dir().join(format!("sculta-variants-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.glb");
    let mut batch = json!({"workers":2,"jobs":[
       {"recipe":{"name":"First","detail":"high"},"glb":path},
       {"recipe":{"name":"Second","detail":"low"},"glb":dir.join("alias/../a.glb")}
    ]});
    let args = ["batch", "--root", dir.to_str().unwrap()];
    let (ok, out) = run(&args, &batch.to_string());
    assert!(
        !ok && json(&out)["error"].as_str().unwrap().contains("duplicate"),
        "{out}"
    );
    assert!(!path.exists());
    batch["jobs"][1]["glb"] = json!(dir.join("b.glb"));
    let (ok, out) = run(&args, &batch.to_string());
    assert!(ok, "{out}");
    assert_eq!(json(&out)["results"][0]["name"], "First");
    assert_eq!(json(&out)["results"][1]["name"], "Second");
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"character_batch","arguments":batch}});
    let (ok, out) = run(
        &["--mcp", "--root", dir.to_str().unwrap()],
        &request.to_string(),
    );
    assert!(ok && json(&out)["result"]["isError"] == false, "{out}");
    for job in batch["jobs"].as_array().unwrap() {
        let model = sculta_character::Character::generate(
            serde_json::from_value(job["recipe"].clone()).unwrap(),
        )
        .unwrap();
        assert!(fs::read(job["glb"].as_str().unwrap()).unwrap() == model.glb());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn draft_previews_follow_the_pose_without_changing_exports() {
    let dir = std::env::temp_dir().join(format!("sculta-draft-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let posed = dir.join("posed.png");
    let still = dir.join("still.png");
    let model = dir.join("draft.glb");
    let edits = [
        json!({"action":"create","draft":true,"size":256,"preview":still}),
        json!({"draft":true,"size":256,"preview":posed,"pose":"wave","phase":0.5,"glb":model}),
    ];
    let (ok, out) = run(
        &["session", "--root", dir.to_str().unwrap()],
        &lines(&edits),
    );
    assert!(ok, "{out}");
    let fresh = sculta_character::Character::generate(Default::default()).unwrap();
    assert!(fresh.glb() == fs::read(model).unwrap());
    let bytes = fs::read(&posed).unwrap();
    assert_ne!(bytes, fs::read(still).unwrap());
    let (ok, out) = run(
        &[
            "build",
            "--preview",
            posed.to_str().unwrap(),
            "--draft",
            "--pose",
            "wave",
            "--phase",
            "0.5",
            "--size",
            "256",
        ],
        "",
    );
    assert!(ok, "{out}");
    assert!(bytes == fs::read(&posed).unwrap());
    assert!(
        bytes
            != fresh
                .preview(Some(sculta_character::Clip::Wave), 0.5, 256, "threequarter")
                .unwrap()
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn guarded_exports_preserve_identity_and_do_not_write_failed_candidates() {
    let dir = std::env::temp_dir().join(format!("sculta-guard-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("hero.glb");
    let output = glb.to_str().unwrap();
    let mut ranger = json(include_str!("../examples/ranger-playable.json"));
    ranger["clips"] = json!(["idle", "walk", "run", "wave"]);
    let input = ranger.to_string();
    let (ok, out) = run(&["check", "-", "--role", "outpost_npc"], &input);
    assert!(ok, "{out}");
    assert_eq!(json(&out)["check"]["engine"], "untested");
    fs::write(&glb, b"old").unwrap();
    let (ok, out) = run(
        &[
            "check",
            "-",
            "--role",
            "playable_character",
            "--max-triangles",
            "30000",
            "--out",
            output,
        ],
        &input,
    );
    assert!(!ok);
    assert_eq!(fs::read(&glb).unwrap(), b"old");
    let issues = json(&out);
    assert_eq!(
        issues["check"]["issues"][0]["missing"],
        json!(["attack", "hit", "death"])
    );
    assert_eq!(issues["check"]["patch"]["detail"], "standard");
    let (ok, out) = run(
        &[
            "repair",
            "-",
            "--role",
            "playable_character",
            "--max-triangles",
            "30000",
            "--out",
            output,
        ],
        &input,
    );
    assert!(ok, "{out}");
    let repaired = json(&out);
    assert_eq!(repaired["check"]["applied"], issues["check"]["patch"]);
    assert_eq!(repaired["recipe"]["extras"], ranger["extras"]);
    assert_eq!(repaired["recipe"]["coat"], ranger["coat"]);
    assert_eq!(repaired["recipe"]["detail"], "standard");
    assert!(repaired["triangles"].as_u64().unwrap() <= 30000);
    let fresh = sculta_character::Character::generate(
        serde_json::from_value(repaired["recipe"].clone()).unwrap(),
    )
    .unwrap();
    assert!(fs::read(&glb).unwrap() == fresh.glb());
    let (ok, out) = run(
        &["repair", "-", "--role", "playable_character"],
        &repaired["recipe"].to_string(),
    );
    assert!(ok);
    assert_eq!(json(&out)["check"]["applied"], json!({}));
    let denied = json!({"role":"playable_character","max_triangles":10,"repair":true});
    let jobs = json!({"workers":1,"jobs":[
        {"recipe":ranger,"check":denied,"glb":glb},
        {"recipe":{"name":"Other"},"check":{"role":"playable_character","repair":true}},
    ]});
    let (ok, out) = run(
        &["batch", "--root", dir.to_str().unwrap()],
        &jobs.to_string(),
    );
    assert!(!ok);
    assert_eq!(json(&out)["results"][0]["ok"], false);
    assert_eq!(json(&out)["results"][1]["ok"], true);
    assert!(fs::read(&glb).unwrap() == fresh.glb());
    let (ok, out) = run(
        &["session", "--root", dir.to_str().unwrap()],
        &lines(&[
            json!({"action":"create","recipe":ranger}),
            json!({"recipe":{"name":"Rejected"},"check":denied}),
            json!({"action":"inspect","check":{"role":"playable_character","repair":true}}),
            json!({"action":"inspect"}),
        ]),
    );
    assert!(!ok);
    let replies: Vec<_> = out.lines().map(json).collect();
    assert_eq!(replies[1]["check"]["applied"], json!({}));
    assert_eq!(replies[2]["ok"], false);
    assert_eq!(replies[3]["recipe"]["name"], "Ranger");
    assert_eq!(replies[3]["recipe"]["clips"], ranger["clips"]);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn agent_can_discover_check_repair_then_inspect_in_place() {
    let mut messages = vec![json!({"jsonrpc":"2.0","method":"tools/list","id":0})];
    for (name, args) in [
        ("character_catalog", json!({})),
        (
            "character_edit",
            json!({"action":"create","recipe":{"name":"Guide","clips":["wave"],"expressive":true}}),
        ),
        ("character_check", json!({"role":"playable_character"})),
        (
            "character_repair",
            json!({"role":"playable_character","max_meshes":1}),
        ),
        (
            "character_repair",
            json!({"role":"outpost_npc","recipe":{"name":"Other","clips":[]}}),
        ),
        ("character_repair", json!({"role":"outpost_npc"})),
        ("character_edit", json!({"action":"inspect"})),
        (
            "character_check",
            json!({"role":"outpost_npc","action":"close"}),
        ),
        (
            "character_repair",
            json!({"role":"outpost_npc","glb":"../escape.glb"}),
        ),
    ] {
        messages.push(json!({"jsonrpc":"2.0","method":"tools/call","id":messages.len(),"params":{"name":name,"arguments":args}}));
    }
    let (ok, out) = run(&["--mcp", "--root", "."], &lines(&messages));
    assert!(ok);
    let res: Vec<_> = out
        .lines()
        .map(json)
        .map(|mut r| r["result"].take())
        .collect();
    let info = |i: usize| json(res[i]["content"][0]["text"].as_str().unwrap());
    assert!(res[0]["tools"].as_array().unwrap().iter().any(
        |t| t["name"] == "character_repair" && t["inputSchema"]["required"] == json!(["role"])
    ));
    assert_eq!(info(1)["motions"].as_array().unwrap().len(), 7);
    assert_eq!(info(1)["roles"]["outpost_npc"], json!(["idle"]));
    assert_eq!(info(3)["check"]["issues"][0]["code"], "MISSING_CLIPS");
    for i in [3, 4, 8, 9] {
        assert_eq!(res[i]["isError"], true);
    }
    assert_eq!(info(5)["recipe"]["name"], "Other");
    assert_eq!(
        info(6)["check"]["applied"],
        json!({"clips":["wave","idle"]})
    );
    assert_eq!(info(7)["recipe"]["name"], "Guide");
    assert_eq!(info(7)["recipe"]["expressive"], true);
    assert_eq!(info(7)["recipe"]["clips"], json!(["wave", "idle"]));
}

#[test]
fn asset_and_cutscene_roundtrip_across_cli_and_mcp() {
    let dir = std::env::temp_dir().join(format!("sculta-film-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let root = dir.to_str().unwrap();
    let model = dir.join("bird.glb");
    let scene = dir.join("scene.glb");
    let asset = json!({"source":{"pipe":"core = icosphere(1,subdiv=1)"},"glb":model,
        "rig":{"template":"winged","overrides":{"LeftWing":[0.65,0.6,0.5]}},
        "motions":[{"name":"fly","duration":1.0,"loop":true,"events":[{"name":"beat","at":0.5}],
            "tracks":[{"path":"rotation","node":"LeftWing","keys":[[0,0,0,0],[0.5,0,0,60],[1,0,0,0]]}]}]});
    let (ok, out) = run(&["asset", "--root", root], &asset.to_string());
    assert!(ok, "{out}");
    let timeline = json!({"name":"Dawn","duration":2,"fps":12,"glb":scene,"actors":[
        {"id":"bird","source":model,"cues":[{"at":0,"clip":"fly","speed":2.0,"offset":0.25}],
            "path":[{"at":0,"position":[0,1,0]},{"at":2,"position":[1,2,3]}]},
        {"id":"visitor","source":{"recipe":{"detail":"low","expressive":true}},
            "cues":[{"at":0,"clip":"idle"},{"at":0.5,"clip":"wave","blend":0.35}]}],
        "events":[{"name":"start","at":0}],
        "camera":{"keys":[{"at":0,"position":[0,1,5],"target":[0,1,0]},
            {"at":1,"cut":true,"position":[1,2,3],"target":[0,0,0]}]}});
    let (ok, out) = run(&["cutscene", "--root", root], &timeline.to_string());
    assert!(ok, "{out}");
    let res = json(&out);
    assert_eq!(res["frames"], 25);
    assert_eq!(res["events"].as_array().unwrap().len(), 5);
    assert_eq!(res["events"][1]["at"], 0.125);
    assert_eq!(res["events"][4]["data"]["actor"], "bird");
    let bytes = fs::read(&scene).unwrap();
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let doc: Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
    assert_eq!(doc["skins"].as_array().unwrap().len(), 2);
    assert_eq!(doc["animations"][0]["extras"]["events"], res["events"]);
    assert_eq!(doc["cameras"][0]["type"], "perspective");
    assert_eq!(doc["images"].as_array().unwrap().len(), 1);
    for (i, node) in doc["nodes"].as_array().unwrap().iter().enumerate() {
        if node["skin"].is_number() {
            assert!(doc["scenes"][0]["nodes"]
                .as_array()
                .unwrap()
                .contains(&json!(i)));
        }
    }
    let rpc = |id: i32, name: &str, args: Value| json!({"jsonrpc":"2.0","method":"tools/call","id":id,"params":{"name":name,"arguments":args}});
    let requests = [
        rpc(1, "character_asset", json!({"source":model})),
        rpc(2, "character_asset", json!({"source":model,"glb":model})),
        rpc(
            3,
            "character_asset",
            json!({"source":dir.join("../outside.glb")}),
        ),
        rpc(4, "character_cutscene", timeline.clone()),
        rpc(
            5,
            "character_asset",
            json!({"source":model,"glb":dir.join("../escaped.glb")}),
        ),
    ];
    let (ok, out) = run(&["--mcp", "--root", root], &lines(&requests));
    let responses: Vec<_> = out.lines().map(json).collect();
    assert!(ok && responses.len() == 5);
    for (r, err) in responses.iter().zip([false, true, true, false, true]) {
        assert_eq!(r["result"]["isError"], err);
    }
    assert!(bytes == fs::read(&scene).unwrap());
    for (key, value) in [
        ("/actors/0/cues/0/clip", json!("missing")),
        ("/actors/1/id", json!("bird")),
        ("/actors/1/cues/1/blend", json!(5)),
        ("/camera/keys/0/target", json!([0, 1, 5])),
        ("/events/0/at", json!(3)),
        ("/actors/0/path/1/at", json!(0)),
    ] {
        let mut bad = timeline.clone();
        *bad.pointer_mut(key).unwrap() = value;
        let (ok, result) = run(&["cutscene", "--root", root], &bad.to_string());
        assert!(!ok && json(&result)["error"].is_string(), "{key}");
        assert!(bytes == fs::read(&scene).unwrap());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn prop_imports_preserve_hierarchy_instances_and_outputs_across_rebuilds() {
    let dir = std::env::temp_dir().join(format!("sculta-props-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Wheel.glb");
    let access = ["props", "--root", dir.to_str().unwrap()];
    let code = "rim = cyl(0.5,0.1,segs=24) | mat(\"brass\",color=(0.8,0.5,0.1))";
    let job = json!({"name":"Wheel","glb":file,"parts":[
        {"name":"front","pipe":code,"collision":"cylinder"},
        {"name":"back","pipe":code,"parent":"front","pivot":[0,0,2]}],
        "sockets":[{"name":"hub","parent":"back","position":[0,0.2,0]}],"lod_ratio":0.5,
        "placements":[{"name":"west","position":[-2,0,0]},{"name":"east","position":[2,0,0],"rotation":[0,90,0]}]});
    let batch = json!({"jobs":[job]});
    let gen = |args: &Value| {
        let (ok, out) = run(&access, &args.to_string());
        assert!(ok, "{out}");
        json(&out)["jobs"][0].clone()
    };
    let first = gen(&batch);
    assert_eq!(first["cached"], false);
    let stats = &first["files"][0];
    assert_eq!(stats["meshes"], 1);
    assert_eq!(stats["nodes"], 8);
    assert_eq!(
        stats["placed_triangles"].as_u64(),
        Some(4 * stats["stored_triangles"].as_u64().unwrap())
    );
    assert!(
        first["files"][1]["stored_triangles"].as_u64().unwrap()
            < stats["stored_triangles"].as_u64().unwrap()
    );
    let bytes = fs::read(&file).unwrap();
    let end = 20 + u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let doc: Value = serde_json::from_slice(&bytes[20..end]).unwrap();
    let nodes = &doc["nodes"];
    assert_eq!(nodes[0]["children"], json!([1]));
    assert_eq!(nodes[2]["children"], json!([3]));
    assert_eq!(nodes[3]["name"], "west__hub");
    assert_eq!(nodes[2]["mesh"], nodes[5]["mesh"]);
    assert_eq!(nodes[2]["translation"], json!([0.0, 0.0, 2.0]));
    assert_eq!(doc["asset"]["extras"]["prop"]["key"], first["prop"]["key"]);
    let stamp = fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(gen(&batch)["cached"], true);
    assert_eq!(stamp, fs::metadata(&file).unwrap().modified().unwrap());
    let sidecar = file.with_extension("prop.json");
    let mut stale = json(&fs::read_to_string(&sidecar).unwrap());
    stale["prop"]["sockets"][0]["name"] = json!("wrong");
    fs::write(&sidecar, stale.to_string()).unwrap();
    let repaired = gen(&batch);
    assert_eq!(repaired["cached"], false);
    assert_eq!(repaired["prop"]["sockets"][0]["name"], "hub");
    let low = file.with_extension("lod1.glb");
    let mut broken = fs::read(&low).unwrap();
    broken[0] ^= 1;
    fs::write(&low, broken).unwrap();
    assert_eq!(gen(&batch)["cached"], false);
    assert_eq!(fs::read(&low).unwrap()[0], b'g');
    assert_eq!(gen(&batch)["cached"], true);
    let mut changed = batch.clone();
    changed["jobs"][0]["parts"][1]["pivot"] = json!([0, 0, 1]);
    let second = gen(&changed);
    assert_eq!(second["cached"], false);
    assert_ne!(first["prop"]["key"], second["prop"]["key"]);
    let rpc = json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"prop_batch","arguments":batch}});
    let (ok, result) = run(&["--mcp", "--root", dir.to_str().unwrap()], &lines(&[rpc]));
    assert!(
        ok && json(&result)["result"]["isError"] == false,
        "{result}"
    );
    assert_eq!(bytes, fs::read(&file).unwrap());
    for (field, value) in [
        ("/jobs/0/parts/1/parent", json!("late")),
        ("/jobs/0/parts/0/pipe", json!("p = load(\"file.glb\")")),
        ("/jobs/0/placements/1/name", json!("west")),
        ("/jobs/0/sockets/0/name", json!("west__rim")),
        ("/jobs/0/parts/0/name", json!("bad/name")),
        ("/jobs/0/glb", json!(dir.join("../escaped.glb"))),
    ] {
        let mut bad = batch.clone();
        *bad.pointer_mut(field).unwrap() = value;
        assert!(!run(&access, &bad.to_string()).0, "{field}");
    }
    for (out, pipe) in [(low, code), (dir.join("Next.glb"), "a = bogus()")] {
        let args = json!({"jobs":[changed["jobs"][0],{"name":"Next","glb":out,"parts":[{"name":"p","pipe":pipe}]}]});
        assert!(!run(&access, &args.to_string()).0);
        assert_eq!(bytes, fs::read(&file).unwrap());
    }
    fs::remove_dir_all(dir).unwrap();
}
