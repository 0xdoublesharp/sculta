//! Shared one-shot, incremental and batch operations for CLI and MCP.
use super::{motion::SOCKETS, Check, Clip, Recipe, Role, Session, NAMES};
use sculta_core::fs_roots::{canonical_path, check_inside_roots};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub recipe: Recipe,
    pub check: Option<Check>,
    pub glb: Option<String>,
    pub preview: Option<String>,
    pub viewer: Option<String>,
    pub atlas: Option<String>,
    pub pose: Option<Clip>,
    pub phase: f64,
    pub size: usize,
    pub view: String,
    pub image: bool,
    pub draft: bool,
}
impl Default for Request {
    fn default() -> Self {
        Self {
            recipe: Recipe::default(),
            check: None,
            glb: None,
            preview: None,
            viewer: None,
            atlas: None,
            pose: None,
            phase: 0.,
            size: 640,
            view: "threequarter".into(),
            image: false,
            draft: false,
        }
    }
}
const VIEWS: [&str; 9] = [
    "portrait",
    "threequarter",
    "front",
    "back",
    "left",
    "right",
    "top",
    "iso",
    "quad",
];

fn policy_schema() -> Value {
    json!({"type":"object","required":["role"],"additionalProperties":false,"properties":{
        "role":{"enum":[Role::OutpostNpc,Role::PlayableCharacter]},
        "max_triangles":{"type":"integer","minimum":1},
        "max_meshes":{"type":"integer","minimum":1},
        "repair":{"type":"boolean","default":false,"description":"Add required clips and lower detail only to meet an explicit triangle limit."}
    }})
}

pub fn schema() -> Value {
    let anchors: Vec<_> = NAMES.into_iter().chain(SOCKETS).collect();
    let mut poses = vec![Value::Null];
    poses.extend(Clip::ALL.map(|c| json!(c)));
    let mut fields = json!({
    "name":{"type":"string","maxLength":64,"minLength":1},
    "height":{"type":"number","minimum":0.5,"maximum":3,"description":"Bare head height in metres"},
    "build":{"type":"number","minimum":0.75,"maximum":1.35},
    "head_scale":{"type":"number","minimum":0.8,"maximum":1.3},
    "eye_scale":{"type":"number","minimum":0.7,"maximum":1.2},
    "hair":{"enum":["crop","braids","bun","bald"]},"ears":{"enum":["elf","human"]},
    "goggles":{"type":"boolean"},"backpack":{"type":"boolean"},"scarf":{"type":"boolean"},
    "expressive":{"type":"boolean","description":"Add head turns, wrist follow-through, braid and scarf sway without changing the skeleton or leg cadence."},
    "texture":{"enum":["paintable","palette"],"default":"paintable","description":"Choose a paintable 1024px atlas or a compact palette of exact surface colors for games."},
    "detail":{"enum":["low","standard","high"]},"clips":{"type":"array","uniqueItems":true,"maxItems":Clip::ALL.len(),"items":{"enum":Clip::ALL}},
    "extras":{"type":"array","maxItems":12,"items":{"type":"object","additionalProperties":false,"required":["bone","code","color"],"properties":{
    "bone":{"enum":anchors},"code":{"type":"string","maxLength":4096,"description":"Named Sculta-Pipe solids in metres relative to a joint or socket. Z up, front -Y. No filesystem imports."},"color":{"type":"string","pattern":"^#[0-9a-fA-F]{6}$"}}}}
    });
    for key in [
        "skin",
        "hair_color",
        "iris",
        "coat",
        "accent",
        "leather",
        "trousers",
    ] {
        fields[key] = json!({"type":"string","pattern":"^#[0-9a-fA-F]{6}$"});
    }
    json!({"type":"object","additionalProperties":false,"properties":{
     "recipe":{"type":"object","additionalProperties":false,"properties":fields},
     "check":policy_schema(),
     "glb":{"type":"string","description":"Animated .glb output path"},
     "preview":{"type":"string","description":"Posed .png output path"},
     "viewer":{"type":"string","description":"Offline .html player output path"},
     "atlas":{"type":"string","description":"Save the selected base color PNG alongside the model"},
     "draft":{"type":"boolean","description":"Fast PNG with skinned normals and no crease outlines. Does not change exports."},
     "image":{"type":"boolean","description":"Return inline PNG to inspect"},
     "size":{"type":"integer","minimum":128,"maximum":2048},
     "view":{"enum":VIEWS},"pose":{"enum":poses},
     "phase":{"type":"number","minimum":0,"maximum":1,"description":"Preview time as fraction of clip"}
    }})
}
fn validate(req: &Request, roots: &[PathBuf], paths: &mut BTreeSet<PathBuf>) -> Result<(), String> {
    if let Some(policy) = req.check {
        policy.validate()?;
    }
    if !(128..=2048).contains(&req.size)
        || !(0.0..=1.0).contains(&req.phase)
        || !VIEWS.contains(&req.view.as_str())
    {
        return Err("invalid preview options, see character schema".into());
    }

    for (file, ext) in [
        (&req.glb, "glb"),
        (&req.preview, "png"),
        (&req.viewer, "html"),
        (&req.atlas, "png"),
    ] {
        if let Some(path) = file {
            check_inside_roots(roots, path, "character output")?;
            let p = Path::new(path);
            if p.extension().and_then(|s| s.to_str()) != Some(ext) || p.is_dir() {
                return Err(format!("expected a .{ext} output file, got {path}"));
            }
            let canonical = canonical_path(p)?;
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            let canonical = PathBuf::from(canonical.to_string_lossy().to_lowercase());
            if !paths.insert(canonical) {
                return Err(format!("duplicate output path {path}"));
            }
        }
    }
    Ok(())
}

type Response = Result<(Value, Option<Vec<u8>>), String>;

pub fn execute(req: Request, roots: &[PathBuf]) -> Response {
    validate(&req, roots, &mut BTreeSet::new())?;
    let mut session = Session::new(req.recipe.clone())?;
    outputs(&mut session, &req, roots)
}

fn outputs(session: &mut Session, req: &Request, roots: &[PathBuf]) -> Response {
    let report = if let Some(policy) = req.check {
        let report = session.check(policy)?;
        if report["ok"] != true {
            return Ok((
                json!({"ok":false,"name":session.recipe().name,"check":report,"files":[]}),
                None,
            ));
        }
        Some(report)
    } else {
        None
    };
    let png = if req.image || req.preview.is_some() {
        let render = if req.draft {
            Session::draft
        } else {
            Session::preview
        };
        Some(render(session, req.pose, req.phase, req.size, &req.view)?)
    } else {
        None
    };
    let bytes = if req.glb.is_some() || req.viewer.is_some() {
        Some(session.glb()?)
    } else {
        None
    };
    let mut files = Vec::new();
    let mut save = |path: &str, data: &[u8]| -> Result<(), String> {
        let p = Path::new(path);
        if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(|e| format!("{path}: {e}"))?;
        }
        check_inside_roots(roots, path, "character output")?;
        fs::write(p, data).map_err(|e| format!("{path}: {e}"))?;
        files.push(json!({"path":path,"bytes":data.len()}));
        Ok(())
    };
    if let (Some(file), Some(glb)) = (&req.glb, bytes) {
        save(file, glb)?;
    }
    if let (Some(file), Some(img)) = (&req.preview, &png) {
        save(file, img)?;
    }
    if let (Some(file), Some(glb)) = (&req.viewer, bytes) {
        let player = include_str!("player.html").replace("__MODEL__", &base64_encode(glb));
        save(file, player.as_bytes())?;
    }
    if let Some(file) = &req.atlas {
        save(file, session.atlas_png()?)?;
    }
    let model = &session.model;
    let used = model.chart_sizes().map(|(w, h)| w * h).sum::<usize>();
    let mut summary = json!({"ok":true,"name":model.recipe.name,"joints":NAMES.len(),"vertices":model.vertices(),"triangles":model.triangles(),
 "meshes":model.groups.iter().map(|g|&g.name).collect::<Vec<_>>(),"clips":model.recipe.clips,"morphs":model.groups.iter().filter_map(|g|g.morph).flat_map(|m|m.names()).collect::<Vec<_>>(),
 "atlas":{"mode":model.recipe.texture,"size":model.texture_size(),"charts":model.chart_sizes().count(),"padded_pixels":used,"packing_passes":model.atlas.passes},
 "files":files});
    if let Some(report) = report {
        summary["check"] = report;
        summary["recipe"] = json!(model.recipe);
    }
    Ok((summary, if req.image { png } else { None }))
}

pub fn edit_schema() -> Value {
    let mut schema = schema();
    schema["properties"]["action"] =
        json!({"enum":["create","update","inspect","close"],"default":"update"});
    schema
}

#[derive(Default)]
pub struct Editor(Option<Session>);

impl Editor {
    pub fn edit(&mut self, mut args: Value, roots: &[PathBuf]) -> Response {
        let obj = args
            .as_object_mut()
            .ok_or("expected a character edit object")?;
        let action = obj.remove("action").unwrap_or(json!("update"));
        let action = action.as_str().ok_or("invalid action")?;
        if action == "close" {
            if !obj.is_empty() {
                return Err("close accepts no options".into());
            }
            self.0 = None;
            return Ok((json!({"ok":true,"closed":true}), None));
        }
        let current = match action {
            "create" => None,
            "inspect" | "update" => Some(self.0.as_ref().ok_or("create a character first")?),
            _ => return Err("expected create, update, inspect or close".into()),
        };
        if let Some(old) = current {
            let mut recipe = serde_json::to_value(old.recipe()).map_err(|e| e.to_string())?;
            if let Some(patch) = obj.remove("recipe") {
                if action == "inspect" {
                    return Err("inspect cannot change the recipe".into());
                }
                for (key, value) in patch.as_object().ok_or("recipe must be an object")? {
                    recipe[key] = value.clone();
                }
            }
            obj.insert("recipe".into(), recipe);
        }
        let req: Request = serde_json::from_value(args).map_err(|e| e.to_string())?;
        if action == "inspect" && req.check.is_some_and(|c| c.repair) {
            return Err("inspect cannot repair the recipe".into());
        }
        validate(&req, roots, &mut BTreeSet::new())?;
        let mut next = match current {
            Some(old) => old.revised(req.recipe.clone())?,
            None => Session::new(req.recipe.clone())?,
        };
        let (mut info, image) = outputs(&mut next, &req, roots)?;
        if info["ok"] != true {
            return Ok((info, image));
        }
        if action == "inspect" {
            info["recipe"] = json!(next.recipe());
            let xyz = next.joint_positions(req.pose, req.phase)?;
            info["joint_positions"] = json!(NAMES
                .into_iter()
                .zip(xyz)
                .collect::<std::collections::BTreeMap<_, _>>());
            info["coordinates"] = json!("metres, Z up");
        }
        self.0 = Some(next);
        Ok((info, image))
    }
}

/// Process one request per line. A bad edit rolls back; subsequent lines
/// still run, and the final exit status reports any failures.
pub fn stream(roots: &[PathBuf]) -> io::Result<bool> {
    let mut editor = Editor::default();
    let mut output = io::stdout().lock();
    let mut ok = true;
    for line in io::stdin().lines() {
        let result = serde_json::from_str(&line?)
            .map_err(|e| e.to_string())
            .and_then(|v| editor.edit(v, roots));
        let response = match result {
            Ok((mut info, image)) => {
                if let Some(png) = image {
                    info["image_png_base64"] = json!(base64_encode(&png));
                }
                ok &= info["ok"] == true;
                info
            }
            Err(e) => {
                ok = false;
                json!({"ok":false,"error":e})
            }
        };
        writeln!(output, "{response}")?;
        output.flush()?;
    }
    Ok(ok)
}

mod batch;
pub use batch::{batch, batch_schema};

/// Explicit recipe means a separate candidate. Otherwise use the current edit.
pub fn check_schema() -> Value {
    let mut schema = schema();
    let fields = schema["properties"]
        .as_object_mut()
        .expect("request fields");
    fields.remove("check");
    let mut policy = policy_schema();
    let props = policy["properties"].as_object_mut().expect("policy fields");
    props.remove("repair");
    fields.append(props);
    schema["required"] = json!(["role"]);
    schema
}

pub fn catalog() -> Value {
    let schema = schema();
    let fields = &schema["properties"]["recipe"]["properties"];
    json!({"roles":{"outpost_npc":Role::OutpostNpc.required(),"playable_character":Role::PlayableCharacter.required()},
        "motions":Clip::ALL.map(|c| json!({"clip":c,"duration":c.duration(),"loop":c.loops(),"hold":c==Clip::Death})),
        "sockets":SOCKETS,"bones":NAMES,"hair":fields["hair"]["enum"],"ears":fields["ears"]["enum"],
        "detail":fields["detail"]["enum"],"texture":fields["texture"]["enum"],"optional_parts":["backpack","goggles","scarf"],"expressive":fields["expressive"]})
}

fn check_call(mut args: Value, roots: &[PathBuf], editor: &mut Editor, repair: bool) -> Response {
    let obj = args.as_object_mut().ok_or("expected check arguments")?;
    if obj.contains_key("check") || obj.contains_key("action") {
        return Err("pass role and limits directly".into());
    }
    let mut policy = json!({"repair":repair});
    for key in ["role", "max_triangles", "max_meshes"] {
        if let Some(v) = obj.remove(key) {
            policy[key] = v;
        }
    }
    obj.insert("check".into(), policy);
    if obj.contains_key("recipe") {
        execute(
            serde_json::from_value(args).map_err(|e| e.to_string())?,
            roots,
        )
    } else {
        editor.edit(args, roots)
    }
}

fn call(params: &Value, roots: &[PathBuf], editor: &mut Editor) -> Response {
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    match params["name"].as_str() {
        Some("character_build") => execute(
            serde_json::from_value(args).map_err(|e| e.to_string())?,
            roots,
        ),
        Some("character_edit") => editor.edit(args, roots),
        Some("prop_batch") => Ok((crate::asset::prop_batch(args, roots)?, None)),
        Some("character_asset") => Ok((crate::asset::build(args, roots)?, None)),
        Some("character_cutscene") => Ok((crate::asset::cutscene(args, roots)?, None)),
        Some("character_catalog") if args == json!({}) => Ok((catalog(), None)),
        Some("character_check") => check_call(args, roots, editor, false),
        Some("character_repair") => check_call(args, roots, editor, true),
        Some("character_batch") => Ok((batch(args, roots)?, None)),
        Some("character_defaults") if args == json!({}) => {
            Ok((json!({"recipe":Recipe::default(),"bones":NAMES}), None))
        }
        _ => Err("unknown tool or invalid arguments".into()),
    }
}
fn rpc(msg: &Value, roots: &[PathBuf], editor: &mut Editor) -> Option<Value> {
    let error = |code: i32, message: &str| json!({"jsonrpc":"2.0","id":msg["id"],"error":{"code":code,"message":message}});
    if msg["jsonrpc"] != "2.0" || !msg["method"].is_string() {
        return Some(error(-32600, "Invalid request"));
    }
    let id = msg.get("id")?;
    let params = &msg["params"];
    let result = match msg["method"].as_str()? {
        "initialize" => {
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| {
                    matches!(
                        *v,
                        "2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05"
                    )
                })
                .unwrap_or("2025-06-18");
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"sculta-character","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":[
          {"name":"character_build","description":"Generate a skinned humanoid with a texture and motion clips. Pass a full or partial recipe each time. Set image=true for a posed PNG. Outputs are optional.","inputSchema":schema()},
          {"name":"character_catalog","description":"List supported roles, motions, sockets and appearance options.","inputSchema":{"type":"object","additionalProperties":false,"properties":{}}},
          {"name":"character_check","description":"Check a role and budgets against the open character or an independent recipe. Report issues and a proposed patch. Export only on local success. Engine playback is separate.","inputSchema":check_schema()},
          {"name":"character_repair","description":"Add required clips and reduce detail to meet an explicit triangle limit. Commit to the open character only if all checks pass. Providing recipe works independently. Returns the exact recipe on success.","inputSchema":check_schema()},
          {"name":"character_edit","description":"One character per connection. Start with action=create. Update only changed recipe fields. Arrays replace. Inspect returns the full recipe and posed joints. Output and pose options apply once. Close frees the model.","inputSchema":edit_schema()},
          {"name":"character_batch","description":"Build independent recipes in parallel with distinct output paths. Results follow input order.","inputSchema":batch_schema()},
          {"name":"character_defaults","description":"Read editable recipe defaults and valid joint names.","inputSchema":{"type":"object","additionalProperties":false,"properties":{}}},
          {"name":"prop_batch","description":"Prebuild reusable GLB assemblies. List parent parts before children. Pivots and sockets use local Y-up metres, XYZ degrees. Use placements for shared static copies or motions for a movable assembly. Unchanged files are reused.","inputSchema":crate::asset::prop_schema()},
          {"name":"character_asset","description":"Inspect a GLB, recipe or Pipe mesh. Optionally fit a rig to static geometry, author motion curves, transfer clips, then save a new GLB. Positions Y-up, time in seconds.","inputSchema":crate::asset::asset_schema()},
          {"name":"character_cutscene","description":"Bake a portable GLB with actors, clip cues, crossfades, paths, camera shots and timed events. Time in seconds, Y-up metres, XYZ degrees.","inputSchema":crate::asset::sequence_schema()}
        ]}),
        "tools/call" => {
            match call(params, roots, editor) {
                Ok((info, img)) => {
                    let failed = info["ok"] == false;
                    let mut content = vec![json!({"type":"text","text":info.to_string()})];
                    if let Some(img) = img {
                        content.push(json!({"type":"image","data":base64_encode(&img),"mimeType":"image/png"}))
                    }
                    json!({"content":content,"isError":failed})
                }
                Err(e) => json!({"content":[{"type":"text","text":e}],"isError":true}),
            }
        }
        _ => return Some(error(-32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
const MAX_MCP_FRAME_BYTES: usize = 16 * 1024 * 1024;

fn read_bounded_line<R: io::BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> io::Result<Option<std::result::Result<String, usize>>> {
    let mut raw = Vec::new();
    let mut total = 0usize;
    let mut oversized = false;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return if total == 0 {
                Ok(None)
            } else if oversized {
                Ok(Some(Err(total)))
            } else {
                Ok(Some(Ok(String::from_utf8_lossy(&raw).into_owned())))
            };
        }
        let nl = buf.iter().position(|&b| b == b'\n');
        let take = nl.map_or(buf.len(), |i| i + 1);
        total = total.saturating_add(take);
        if total > max_bytes {
            oversized = true;
            raw.clear();
        } else if !oversized {
            raw.extend_from_slice(&buf[..take]);
        }
        reader.consume(take);
        if nl.is_some() {
            return if oversized {
                Ok(Some(Err(total)))
            } else {
                Ok(Some(Ok(String::from_utf8_lossy(&raw).into_owned())))
            };
        }
    }
}

pub fn serve(roots: &[PathBuf]) -> io::Result<()> {
    let mut editor = Editor::default();
    let stdin = io::stdin();
    let stdout = io::stdout();
    loop {
        // Release stdin/stdout locks across tool dispatch so worker threads cannot deadlock.
        let frame = {
            let mut reader = stdin.lock();
            read_bounded_line(&mut reader, MAX_MCP_FRAME_BYTES)?
        };
        let Some(frame) = frame else {
            break;
        };
        let response = match frame {
            Err(len) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32600, "message": format!("Request exceeds {MAX_MCP_FRAME_BYTES} bytes ({len} bytes)") }
            })),
            Ok(line) => match serde_json::from_str::<Value>(&line) {
                Ok(msg) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    rpc(&msg, roots, &mut editor)
                }))
                .unwrap_or_else(|_| {
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": msg.get("id").cloned().unwrap_or(Value::Null),
                        "error": { "code": -32603, "message": "Internal tool panic recovered" }
                    }))
                }),
                Err(_) => Some(
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
                ),
            },
        };
        if let Some(r) = response {
            let mut output = stdout.lock();
            writeln!(output, "{r}")?;
            output.flush()?
        }
    }
    Ok(())
}
fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}
