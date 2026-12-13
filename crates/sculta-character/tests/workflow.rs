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
    let (ok, out) = run(&["build", "-", "--out", &glb], r#"{"height":-1}"#);
    assert!(!ok && json(&out)["error"].is_string());
    assert_eq!(fs::read(&glb).unwrap(), bytes);
    fs::remove_dir_all(dir).unwrap();
}
