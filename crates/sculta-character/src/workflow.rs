//! Stateless requests shared by CLI and MCP. Each recipe is an editable source asset.
use super::{atlas, Character, Clip, Recipe, NAMES};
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
    pub glb: Option<String>,
    pub preview: Option<String>,
    pub viewer: Option<String>,
    pub atlas: Option<String>,
    pub pose: Option<Clip>,
    pub phase: f64,
    pub size: usize,
    pub view: String,
    pub image: bool,
}
impl Default for Request {
    fn default() -> Self {
        Self {
            recipe: Recipe::default(),
            glb: None,
            preview: None,
            viewer: None,
            atlas: None,
            pose: None,
            phase: 0.,
            size: 640,
            view: "threequarter".into(),
            image: false,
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

pub fn schema() -> Value {
    let mut fields = json!({
    "name":{"type":"string","maxLength":64,"minLength":1},
    "height":{"type":"number","minimum":0.5,"maximum":3,"description":"Bare head height in metres"},
    "build":{"type":"number","minimum":0.75,"maximum":1.35},
    "head_scale":{"type":"number","minimum":0.8,"maximum":1.3},
    "eye_scale":{"type":"number","minimum":0.7,"maximum":1.2},
    "hair":{"enum":["crop","braids","bun","bald"]},"ears":{"enum":["elf","human"]},
    "goggles":{"type":"boolean"},"backpack":{"type":"boolean"},"scarf":{"type":"boolean"},
    "detail":{"enum":["low","standard","high"]},"clips":{"type":"array","uniqueItems":true,"maxItems":4,"items":{"enum":["idle","walk","run","wave"]}},
    "extras":{"type":"array","maxItems":12,"items":{"type":"object","additionalProperties":false,"required":["bone","code","color"],"properties":{
    "bone":{"enum":NAMES},"code":{"type":"string","maxLength":4096,"description":"Named Sculta-Pipe solids in metres relative to the joint. Z up, front -Y. No filesystem imports."},"color":{"type":"string","pattern":"^#[0-9a-fA-F]{6}$"}}}}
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
     "glb":{"type":"string","description":"Animated .glb output path"},
     "preview":{"type":"string","description":"Posed .png output path"},
     "viewer":{"type":"string","description":"Offline .html player output path"},
     "atlas":{"type":"string","description":"Paintable .png base color texture output path"},
     "image":{"type":"boolean","description":"Return inline PNG to inspect"},
     "size":{"type":"integer","minimum":128,"maximum":2048},
     "view":{"enum":VIEWS},"pose":{"enum":[null,"idle","walk","run","wave"]},
     "phase":{"type":"number","minimum":0,"maximum":1,"description":"Preview time as fraction of clip"}
    }})
}
pub fn execute(req: Request, roots: &[PathBuf]) -> Result<(Value, Option<Vec<u8>>), String> {
    if !(128..=2048).contains(&req.size)
        || !(0.0..=1.0).contains(&req.phase)
        || !VIEWS.contains(&req.view.as_str())
    {
        return Err("invalid preview options, see character schema".into());
    }
    let mut paths = BTreeSet::new();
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
            if !paths.insert(canonical_path(p)?) {
                return Err(format!("duplicate output path {path}"));
            }
        }
    }
    let textured = req.glb.is_some() || req.viewer.is_some() || req.atlas.is_some();
    let model = Character::build(req.recipe, textured)?;
    let png = if req.image || req.preview.is_some() {
        Some(model.preview(req.pose, req.phase, req.size, &req.view)?)
    } else {
        None
    };
    let bytes = (req.glb.is_some() || req.viewer.is_some()).then(|| model.glb());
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
    if let (Some(file), Some(glb)) = (req.glb, &bytes) {
        save(&file, glb)?;
    }
    if let (Some(file), Some(img)) = (req.preview, &png) {
        save(&file, img)?;
    }
    if let Some(file) = req.atlas {
        save(&file, model.atlas_png())?;
    }
    if let (Some(file), Some(glb)) = (req.viewer, &bytes) {
        let player = include_str!("player.html").replace("__MODEL__", &base64_encode(glb));
        save(&file, player.as_bytes())?;
    }
    let used = model.chart_sizes().map(|(w, h)| w * h).sum::<usize>();
    let summary = json!({"ok":true,"name":model.recipe.name,"joints":NAMES.len(),"vertices":model.vertices(),"triangles":model.triangles(),
 "meshes":model.groups.iter().map(|g|&g.name).collect::<Vec<_>>(),"clips":model.recipe.clips,"morphs":["Blink","Smile"],
 "atlas":{"size":atlas::SIZE,"charts":model.atlas.tiles.len(),"padded_pixels":used,"packing_passes":model.atlas.passes},
 "files":files});
    Ok((summary, if req.image { png } else { None }))
}

fn call(params: &Value, roots: &[PathBuf]) -> Result<(Value, Option<Vec<u8>>), String> {
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    match params["name"].as_str() {
        Some("character_build") => execute(
            serde_json::from_value(args).map_err(|e| e.to_string())?,
            roots,
        ),
        Some("character_defaults") if args == json!({}) => {
            Ok((json!({"recipe":Recipe::default(),"bones":NAMES}), None))
        }
        _ => Err("unknown tool or invalid arguments".into()),
    }
}
fn rpc(msg: &Value, roots: &[PathBuf]) -> Option<Value> {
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
          {"name":"character_build","description":"Generate a skinned humanoid with a texture and looping clips. Pass a full or partial recipe each time. Set image=true for a posed PNG. Outputs are optional.","inputSchema":schema()},
          {"name":"character_defaults","description":"Read editable recipe defaults and valid joint names.","inputSchema":{"type":"object","additionalProperties":false,"properties":{}}}
        ]}),
        "tools/call" => {
            match call(params, roots) {
                Ok((info, img)) => {
                    let mut content = vec![json!({"type":"text","text":info.to_string()})];
                    if let Some(img) = img {
                        content.push(json!({"type":"image","data":base64_encode(&img),"mimeType":"image/png"}))
                    }
                    json!({"content":content,"isError":false})
                }
                Err(e) => json!({"content":[{"type":"text","text":e}],"isError":true}),
            }
        }
        _ => return Some(error(-32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
pub fn serve(roots: &[PathBuf]) -> io::Result<()> {
    let mut output = io::stdout().lock();
    for line in io::stdin().lines() {
        let response = match serde_json::from_str(&line?) {
            Ok(msg) => rpc(&msg, roots),
            Err(_) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
            ),
        };
        if let Some(r) = response {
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
