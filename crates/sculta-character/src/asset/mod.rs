//! Game-independent GLB operations. All transforms are in glTF axes and metres.
mod binding;
mod container;
mod motion;
mod props;
pub use props::prop_batch;
mod schema;
mod sequence;
use glam::{Quat, Vec3};
pub use schema::{asset_schema, prop_schema, sequence_schema};
use sculta_core::fs_roots::{canonical_path, check_inside_roots};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;
struct Asset {
    doc: Value,
    bin: Vec<u8>,
}

fn index(v: &Value) -> Result<usize> {
    v.as_u64()
        .filter(|n| *n <= u32::MAX as u64)
        .map(|n| n as usize)
        .ok_or_else(|| "invalid or missing unsigned index".into())
}
fn array<'a>(o: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    o[key]
        .as_array()
        .ok_or_else(|| format!("expected {key} array"))
}
fn decode<T: DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}
fn vector(v: [f32; 3]) -> Result<Vec3> {
    let p = Vec3::from_array(v);
    if !p.is_finite() || p.abs().max_element() > 1e6 {
        return Err("invalid or excessive vector".into());
    }
    Ok(p)
}
fn euler(v: [f32; 3]) -> Result<Quat> {
    let p = vector(v)? * std::f32::consts::PI / 180.;
    Ok(Quat::from_euler(glam::EulerRot::ZYX, p.z, p.y, p.x))
}
fn label(s: &str) -> Result<()> {
    if s.trim().is_empty() || s.len() > 128 || s.chars().any(char::is_control) {
        return Err("expected a nonempty name up to 128 bytes".into());
    }
    Ok(())
}
fn time_range(t: f32, duration: f32) -> bool {
    (0.0..=duration).contains(&t)
}
fn ordered(times: impl Iterator<Item = f32>, duration: f32) -> Result<()> {
    let mut last = -1.;
    for t in times {
        if !time_range(t, duration) || t <= last {
            return Err(format!(
                "expected increasing times in 0..={duration} seconds"
            ));
        }
        last = t;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Source {
    File(String),
    Generated { recipe: Box<crate::Recipe> },
    Pipe { pipe: String },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    source: Source,
    rig: Option<binding::Rig>,
    #[serde(default)]
    motions: Vec<motion::Motion>,
    #[serde(default)]
    retarget: Vec<motion::Transfer>,
    glb: Option<String>,
}
fn pipe_scene(pipe: &str) -> Result<sculta_core::Scene> {
    if pipe.len() > 65536 {
        return Err("pipe source exceeds 64 KiB".into());
    }
    let mut scene = sculta_core::Scene::new();
    scene.allow_fs_import = false;
    scene.strict_manifold = true;
    let result = sculta_lang::eval_script_quiet(&mut scene, sculta_lang::Dialect::Pipe, pipe)
        .map_err(|e| e.to_string())?;
    if result.boolean_approximate {
        return Err("expected exact geometry".into());
    }
    Ok(scene)
}

fn atomic_write(roots: &[PathBuf], path: &str, bytes: &[u8]) -> Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);
    check_inside_roots(roots, path, "asset output")?;
    let p = Path::new(path);
    if let Some(dir) = p.parent().filter(|s| !s.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    check_inside_roots(roots, path, "asset output")?;
    // Atomic replacement also protects an input with hard-linked aliases; the monotonic sequence
    // number avoids collisions across parallel worker threads or PID reuse after SIGKILL.
    let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let tmp = p.with_extension(format!(
        "{}.{}.{}.part",
        p.extension().and_then(|s| s.to_str()).unwrap_or("asset"),
        std::process::id(),
        seq
    ));
    let mut file = fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
    use std::io::Write;
    if let Err(e) = file.write_all(bytes).and_then(|_| fs::rename(&tmp, p)) {
        let _ = fs::remove_file(tmp);
        return Err(e.to_string());
    }
    Ok(())
}

struct Context<'a> {
    roots: &'a [PathBuf],
    inputs: BTreeSet<PathBuf>,
}
impl Context<'_> {
    fn load(&mut self, source: Source) -> Result<Asset> {
        let bytes = match source {
            Source::File(path) => {
                check_inside_roots(self.roots, &path, "GLB input")?;
                let p = Path::new(&path);
                let meta = fs::metadata(p).map_err(|e| format!("{path}: {e}"))?;
                if !meta.is_file()
                    || meta.len() > 268435456
                    || p.extension().is_none_or(|ext| ext != "glb")
                {
                    return Err("expected a .glb file up to 256 MiB".into());
                }
                self.inputs.insert(canonical_path(p)?);
                fs::read(p).map_err(|e| e.to_string())?
            }
            Source::Generated { recipe } => crate::Character::generate(*recipe)?.glb(),
            Source::Pipe { pipe } => {
                let scene = pipe_scene(&pipe)?;
                let mesh = scene.merged_scene_mesh().map_err(|e| e.to_string())?;
                sculta_core::export::write_glb_bytes(&mesh, true)?
            }
        };
        Asset::parse(&bytes)
    }
    fn finish(&self, model: Asset, path: Option<String>, mut report: Value) -> Result<Value> {
        if let Some(path) = path {
            check_inside_roots(self.roots, &path, "GLB output")?;
            let p = Path::new(&path);
            if p.extension().is_none_or(|ext| ext != "glb")
                || self.inputs.contains(&canonical_path(p)?)
                || fs::symlink_metadata(p).is_ok_and(|m| !m.is_file())
            {
                return Err("expected a distinct .glb output path".into());
            }
            let bytes = model.encode()?;
            atomic_write(self.roots, &path, &bytes)?;
            report["file"] = json!({"path":path,"bytes":bytes.len()});
        }
        Ok(report)
    }
}

impl Asset {
    fn nodes(&self) -> &[Value] {
        self.doc["nodes"].as_array().expect("node array")
    }
    fn node(&self, name: &str) -> Result<usize> {
        let mut hits = self
            .nodes()
            .iter()
            .enumerate()
            .filter(|(_, n)| n["name"] == name);
        let (i, _) = hits.next().ok_or_else(|| format!("unknown node {name}"))?;
        if hits.next().is_some() {
            return Err(format!("ambiguous node {name}"));
        }
        Ok(i)
    }
    fn parents(&self) -> Result<Vec<Option<usize>>> {
        let mut parents = vec![None; self.nodes().len()];
        if parents.is_empty() || parents.len() > 8192 {
            return Err("expected 1–8192 scene nodes".into());
        }
        for (i, node) in self.nodes().iter().enumerate() {
            if !node.is_object() {
                return Err("invalid node".into());
            }
            if node.get("children").is_some() {
                for child in array(node, "children")? {
                    if parents
                        .get_mut(index(child)?)
                        .ok_or("unknown child")?
                        .replace(i)
                        .is_some()
                    {
                        return Err("multiple parents for node".into());
                    }
                }
            }
        }
        for mut parent in parents.iter().copied() {
            let mut depth = 0;
            while let Some(i) = parent {
                depth += 1;
                if depth > 256 {
                    return Err("cyclic or excessive node depth".into());
                }
                parent = parents[i];
            }
        }
        Ok(parents)
    }
    fn summary(&self) -> Result<Value> {
        self.parents()?;
        let mut skins = vec![];
        for skin in self.doc["skins"].as_array().into_iter().flatten() {
            let mut names = vec![];
            for joint in array(skin, "joints")? {
                let n = self
                    .nodes()
                    .get(index(joint)?)
                    .ok_or("missing skin joint")?;
                names.push(&n["name"]);
            }
            skins.push(names);
        }
        let clips: Vec<_> = self.doc["animations"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| &a["name"])
            .collect();
        let nodes: Vec<_> = self
            .nodes()
            .iter()
            .filter_map(|n| n["name"].as_str())
            .collect();
        let meshes: Vec<_> = array(&self.doc, "meshes")?
            .iter()
            .map(|m| json!({"name":m["name"],"morphs":m["extras"]["targetNames"]}))
            .collect();
        Ok(
            json!({"ok":true,"nodes":nodes,"skins":skins,"meshes":meshes,"clips":clips,
            "images":self.doc["images"].as_array().map_or(0, Vec::len)}),
        )
    }
}

/// Inspect or extend an existing GLB, a procedural humanoid or Sculta-Pipe geometry.
pub fn build(args: Value, roots: &[PathBuf]) -> Result<Value> {
    let r: Request = decode(args)?;
    let mut ctx = Context {
        roots,
        inputs: BTreeSet::new(),
    };
    let mut model = ctx.load(r.source)?;
    model.parents()?;
    if r.retarget.len() + r.motions.len() > 64 {
        return Err("at most 64 added clips".into());
    }
    let binding = r.rig.map(|rig| binding::fit(&mut model, rig)).transpose()?;
    for m in r.motions {
        motion::author(&mut model, m)?;
    }
    for t in r.retarget {
        motion::transfer(&mut model, t, &mut ctx)?;
    }
    let mut info = model.summary()?;
    if let Some(binding) = binding {
        info["binding"] = binding;
    }
    ctx.finish(model, r.glb, info)
}

/// Bake a camera and multiple actors into one portable animated GLB.
pub fn cutscene(args: Value, roots: &[PathBuf]) -> Result<Value> {
    sequence::bake(
        decode(args)?,
        &mut Context {
            roots,
            inputs: BTreeSet::new(),
        },
    )
}

#[cfg(test)]
mod tests;
