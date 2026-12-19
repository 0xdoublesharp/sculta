//! Ahead-of-time game props. Each piece is authored about its own local origin.
//! Shared Arc meshes preserve that pivot through the core glTF exporter.
use super::{
    array, atomic_write, canonical_path, check_inside_roots, decode, euler, index, motion,
    pipe_scene, vector, Asset, Result,
};
use sculta_core::{
    export::write_scene_glb_bytes_with_options,
    instancing::{GlbSceneOptions, SceneExportNode, Trs},
    ops::decimate_mesh,
    PolyMesh, Unit,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

// Bump the revision for output changes between package versions.
const GENERATOR: &str = concat!("sculta-character/", env!("CARGO_PKG_VERSION"), "/props-1");
const MAX_BYTES: usize = 256 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    jobs: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    name: String,
    parts: Vec<Part>,
    #[serde(default)]
    sockets: Vec<Socket>,
    #[serde(default)]
    placements: Vec<Placement>,
    #[serde(default)]
    motions: Vec<motion::Motion>,
    lod_ratio: Option<f64>,
    glb: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    name: String,
    pipe: String,
    parent: Option<String>,
    #[serde(default)]
    pivot: [f32; 3],
    #[serde(default)]
    rotation: [f32; 3],
    collision: Option<Shape>,
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Shape {
    Box,
    Cylinder,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Socket {
    name: String,
    parent: String,
    position: [f32; 3],
    #[serde(default)]
    rotation: [f32; 3],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    name: String,
    position: [f32; 3],
    #[serde(default)]
    rotation: [f32; 3],
}

fn identifier(s: &str) -> Result<()> {
    if s.len() > 63
        || !s.starts_with(|c: char| c.is_ascii_alphabetic())
        || s.contains("__")
        || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(format!("invalid prop identifier {s:?}"));
    }
    Ok(())
}

impl Job {
    fn validate(&self) -> Result<()> {
        identifier(&self.name)?;
        let per = self.parts.len() + self.sockets.len();
        if self.parts.is_empty()
            || per > 256
            || self.motions.len() > 64
            || self.placements.len().saturating_mul(per + 1) > 8192
        {
            return Err(
                "expected parts, up to 256 parts and sockets, 64 motions and 8192 placed nodes"
                    .into(),
            );
        }
        if !self.placements.is_empty() && !self.motions.is_empty() {
            return Err(
                "instance animated prefabs in the engine or use cutscene for actor cues".into(),
            );
        }
        if self.lod_ratio.is_some_and(|r| !(0.05..1.).contains(&r)) {
            return Err("lod_ratio must be at least 0.05 and below 1".into());
        }
        let mut names = BTreeSet::new();
        for p in &self.parts {
            identifier(&p.name)?;
            vector(p.pivot)?;
            euler(p.rotation)?;
            if p.parent.as_ref().is_some_and(|name| !names.contains(name)) || !names.insert(&p.name)
            {
                return Err(format!(
                    "duplicate part or missing preceding parent for {}",
                    p.name
                ));
            }
        }
        let mut sockets = BTreeSet::new();
        for s in &self.sockets {
            identifier(&s.name)?;
            vector(s.position)?;
            euler(s.rotation)?;
            if !names.contains(&s.parent) || names.contains(&s.name) || !sockets.insert(&s.name) {
                return Err(format!("duplicate socket or unknown parent for {}", s.name));
            }
        }
        let mut places = BTreeSet::new();
        for p in &self.placements {
            identifier(&p.name)?;
            vector(p.position)?;
            euler(p.rotation)?;
            if !places.insert(&p.name) {
                return Err(format!("duplicate placement {}", p.name));
            }
        }
        Ok(())
    }
}

type Meshes<'a> = BTreeMap<&'a str, Arc<PolyMesh>>;

fn geometry(job: &Job) -> Result<Meshes<'_>> {
    let mut meshes = Meshes::new();
    for p in &job.parts {
        if meshes.contains_key(p.pipe.as_str()) {
            continue;
        }
        let scene = pipe_scene(&p.pipe).map_err(|e| format!("{}: {e}", p.name))?;
        if scene.unit != Unit::Meter {
            return Err("prop geometry must use metres".into());
        }
        let mesh = scene.merged_scene_mesh().map_err(|e| e.to_string())?;
        if mesh.verts.is_empty() || mesh.faces.is_empty() {
            return Err(format!("empty part {}", p.name));
        }
        meshes.insert(&p.pipe, Arc::new(mesh));
    }
    Ok(meshes)
}

// Collision stays identical at all detail levels. Map Pipe (x,y,z) to glTF (x,z,-y).
fn collision(mesh: &PolyMesh, kind: &Shape) -> Value {
    let bounds = mesh.aabb();
    let c = (bounds.min + bounds.max) * 0.5;
    let size = bounds.size();
    let center = [c.x, c.z, -c.y];
    match kind {
        Shape::Box => json!({"shape":"box","center":center,"size":[size.x,size.z,size.y]}),
        Shape::Cylinder => {
            let r2 = mesh
                .verts
                .iter()
                .map(|p| (p.x - c.x).powi(2) + (p.y - c.y).powi(2))
                .fold(0., f64::max);
            json!({"shape":"cylinder","center":center,"height":size.z,"radius":r2.sqrt()})
        }
    }
}

fn manifest(job: &Job, meshes: &Meshes<'_>, key: &str) -> Result<Value> {
    let mut parts = vec![];
    for p in &job.parts {
        let mut info = json!({"name":p.name,"parent":p.parent,"pivot":p.pivot,"rotation":euler(p.rotation)?.to_array()});
        if let Some(kind) = &p.collision {
            info["collision"] = collision(&meshes[p.pipe.as_str()], kind);
        }
        parts.push(info);
    }
    let mut sockets = vec![];
    for s in &job.sockets {
        sockets.push(json!({"name":s.name,"parent":s.parent,"position":s.position,"rotation":euler(s.rotation)?.to_array()}));
    }
    let placements: Vec<_> = job.placements.iter().map(|p| &p.name).collect();
    Ok(
        json!({"version":1,"name":job.name,"generator":GENERATOR,"key":key,
        "units":"m","up":"+Y","forward":"+Z","parts":parts,"sockets":sockets,"placements":placements}),
    )
}

#[derive(Default)]
struct Tree {
    nodes: Vec<Value>,
    roots: Vec<usize>,
}
impl Tree {
    fn add(&mut self, node: Value, parent: Option<usize>) -> usize {
        let id = self.nodes.len();
        if let Some(index) = parent {
            let children = &mut self.nodes[index]["children"];
            if children.is_null() {
                *children = json!([]);
            }
            children
                .as_array_mut()
                .expect("new children")
                .push(json!(id));
        } else {
            self.roots.push(id);
        }
        self.nodes.push(node);
        id
    }

    fn place(
        &mut self,
        prop: &Value,
        meshes: &BTreeMap<String, usize>,
        placement: Option<&Placement>,
    ) -> Result<()> {
        let (prefix, root) = if let Some(p) = placement {
            let id = self.add(
                json!({"name":p.name,"translation":p.position,"rotation":euler(p.rotation)?.to_array()}),
                None,
            );
            (format!("{}__", p.name), Some(id))
        } else {
            (String::new(), None)
        };
        let mut parts = BTreeMap::new();
        for p in array(prop, "parts")? {
            let name = p["name"].as_str().expect("part name");
            let parent = p["parent"].as_str().map(|s| parts[s]).or(root);
            let node = json!({"name":format!("{prefix}{name}"),"mesh":meshes[name],
                "translation":p["pivot"],"rotation":p["rotation"]});
            parts.insert(name, self.add(node, parent));
        }
        for s in array(prop, "sockets")? {
            let parent = parts[s["parent"].as_str().expect("socket parent")];
            let name = s["name"].as_str().expect("socket name");
            self.add(
                json!({"name":format!("{prefix}{name}"),"translation":s["position"],
                "rotation":s["rotation"]}),
                Some(parent),
            );
        }
        Ok(())
    }
}

fn export(job: &Job, meshes: &Meshes<'_>, prop: &Value, lod: usize) -> Result<(Vec<u8>, Value)> {
    let parts: Vec<_> = job
        .parts
        .iter()
        .map(|p| SceneExportNode {
            name: &p.name,
            mesh: &meshes[p.pipe.as_str()],
            group: None,
            trs: Trs::IDENTITY,
        })
        .collect();
    let opts = GlbSceneOptions {
        deduplicate: false,
        preserve_node_names: true,
        ..Default::default()
    };
    let mut model = Asset::parse(&write_scene_glb_bytes_with_options(
        &parts,
        Unit::Meter,
        opts,
    )?)?;
    let mut ids = BTreeMap::new();
    for n in model.nodes() {
        ids.insert(
            n["name"].as_str().ok_or("missing part name")?.to_owned(),
            index(&n["mesh"])?,
        );
    }
    if !job.parts.iter().all(|p| ids.contains_key(&p.name)) {
        return Err("unexportable prop part".into());
    }
    let mut tree = Tree::default();
    if job.placements.is_empty() {
        tree.place(prop, &ids, None)?;
    }
    for p in &job.placements {
        tree.place(prop, &ids, Some(p))?;
    }
    model.doc["nodes"] = Value::Array(tree.nodes);
    model.doc["scenes"] = json!([{"name":job.name,"nodes":tree.roots}]);
    model.doc["asset"]["extras"]["prop"] = prop.clone();
    model.doc["asset"]["extras"]["prop"]["lod"] = json!(lod);
    model.parents()?;
    for clip in &job.motions {
        motion::author(&mut model, clip.clone())?;
    }
    let mut counts = vec![];
    for mesh in array(&model.doc, "meshes")? {
        let mut tris = 0;
        for p in array(mesh, "primitives")? {
            tris += index(&model.doc["accessors"][index(&p["indices"])?]["count"])? / 3;
        }
        counts.push(tris);
    }
    let visible = ids.values().map(|i| counts[*i]).sum::<usize>() * job.placements.len().max(1);
    let mut stats = json!({"lod":lod,"meshes":counts.len(),"nodes":model.nodes().len(),
        "materials":model.doc["materials"].as_array().map_or(0,Vec::len),
        "stored_triangles":counts.iter().sum::<usize>(),"placed_triangles":visible});
    let bytes = model.encode()?;
    stats["bytes"] = json!(bytes.len());
    stats["sha256"] = json!(digest(&bytes));
    Ok((bytes, stats))
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

struct Files {
    models: Vec<String>,
    manifest: String,
}
impl Files {
    fn new(job: &Job) -> Result<Option<Self>> {
        let Some(path) = &job.glb else {
            return Ok(None);
        };
        let p = Path::new(path);
        if p.extension().is_none_or(|ext| ext != "glb") {
            return Err("expected .glb output".into());
        }
        let sibling = |ext: &str| p.with_extension(ext).to_string_lossy().into_owned();
        let mut models = vec![path.clone()];
        if job.lod_ratio.is_some() {
            models.push(sibling("lod1.glb"));
        }
        Ok(Some(Self {
            models,
            manifest: sibling("prop.json"),
        }))
    }

    fn cached(&self, key: &str) -> Option<Value> {
        if fs::metadata(&self.manifest).ok()?.len() > 4 * 1024 * 1024 {
            return None;
        }
        let report: Value = serde_json::from_slice(&fs::read(&self.manifest).ok()?).ok()?;
        if report["prop"]["key"] != key || report["files"].as_array()?.len() != self.models.len() {
            return None;
        }
        for (lod, (path, file)) in self
            .models
            .iter()
            .zip(report["files"].as_array()?)
            .enumerate()
        {
            let len = fs::metadata(path).ok()?.len();
            if len > MAX_BYTES as u64 || file["bytes"] != len || file["lod"] != lod {
                return None;
            }
            let bytes = fs::read(path).ok()?;
            if file["sha256"] != digest(&bytes) {
                return None;
            }
            // Detect a swapped manifest, including stale pivots and sockets,
            // without decoding vertex data or rebuilding any geometry.
            let header: Value =
                serde_json::from_slice(super::container::chunk(&bytes, 12, b"JSON").ok()?).ok()?;
            let mut expected = report["prop"].clone();
            expected["lod"] = json!(lod);
            if header["asset"]["extras"]["prop"] != expected {
                return None;
            }
        }
        Some(report)
    }
}

fn prepare(
    job: &Job,
    key: &str,
    paths: Option<&Files>,
    writes: &mut Vec<(String, Vec<u8>)>,
) -> Result<Value> {
    if let Some(hit) = paths.and_then(|p| p.cached(key)) {
        return Ok(json!({"cached":true,"prop":hit["prop"],"files":hit["files"]}));
    }
    let mut meshes = geometry(job)?;
    let prop = manifest(job, &meshes, key)?;
    let mut files = vec![];
    for lod in 0..=usize::from(job.lod_ratio.is_some()) {
        if let (1, Some(ratio)) = (lod, job.lod_ratio) {
            for mesh in meshes.values_mut() {
                *mesh = Arc::new(decimate_mesh(mesh, ratio, None, 0)?);
            }
        }
        let (bytes, stats) = export(job, &meshes, &prop, lod)?;
        files.push(stats);
        if let Some(p) = paths {
            writes.push((p.models[lod].clone(), bytes));
        }
    }
    let mut report = json!({"prop":prop,"files":files});
    if let Some(p) = paths {
        writes.push((
            p.manifest.clone(),
            serde_json::to_vec(&report).map_err(|e| e.to_string())?,
        ));
    }
    report["cached"] = json!(false);
    Ok(report)
}

/// Build the entire batch before replacing any files. The manifest is written
/// last so an interrupted write cannot be mistaken for a completed build.
pub fn prop_batch(args: Value, roots: &[PathBuf]) -> Result<Value> {
    let batch: Batch = decode(args)?;
    if !(1..=128).contains(&batch.jobs.len()) {
        return Err("expected 1–128 prop jobs".into());
    }
    let mut paths = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut jobs = vec![];
    for (i, mut raw) in batch.jobs.into_iter().enumerate() {
        let job: Job = decode(raw.clone()).map_err(|e| format!("jobs[{i}]: {e}"))?;
        job.validate().map_err(|e| format!("jobs[{i}]: {e}"))?;
        if !names.insert(job.name.clone()) {
            return Err(format!("duplicate job {}", job.name));
        }
        let files = Files::new(&job)?;
        if let Some(p) = &files {
            for path in p.models.iter().chain([&p.manifest]) {
                check_inside_roots(roots, path, "prop output")?;
                let dest = Path::new(path);
                let resolved = canonical_path(dest)?;
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                let resolved = PathBuf::from(resolved.to_string_lossy().to_lowercase());
                if !paths.insert(resolved) || fs::symlink_metadata(dest).is_ok_and(|m| !m.is_file())
                {
                    return Err(format!("expected distinct regular output files: {path}"));
                }
            }
        }
        raw.as_object_mut()
            .ok_or("expected a prop job object")?
            .remove("glb");
        // Optimized trigonometry may round a clip key differently across builds.
        let build = (
            GENERATOR,
            std::env::consts::OS,
            std::env::consts::ARCH,
            cfg!(debug_assertions),
        );
        let key = digest(&serde_json::to_vec(&(build, raw)).map_err(|e| e.to_string())?);
        jobs.push((job, key, files));
    }
    if paths
        .iter()
        .any(|p| p.ancestors().skip(1).any(|a| paths.contains(a)))
    {
        return Err("nested prop output paths".into());
    }
    let mut reports = Vec::with_capacity(jobs.len());
    let mut writes = vec![];
    let workers = {
        let avail = std::thread::available_parallelism().map_or(1, usize::from);
        let limit = std::env::var("SCULTA_THREADS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| n >= 1)
            .map_or(avail.min(8), |n| n.min(64));
        limit.min(jobs.len())
    };
    type PropOutcome = Result<(Value, Vec<(String, Vec<u8>)>)>;
    let outcomes: Vec<PropOutcome> = if workers > 1 {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let next = AtomicUsize::new(0);
        let jobs_ref = &jobs;
        let mut slots: Vec<Option<PropOutcome>> = (0..jobs.len()).map(|_| None).collect();
        std::thread::scope(|s| {
            let worker = || {
                let mut done = Vec::new();
                loop {
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    if idx >= jobs_ref.len() {
                        break;
                    }
                    let (job, key, files) = &jobs_ref[idx];
                    let mut job_writes = Vec::new();
                    let res = prepare(job, key, files.as_ref(), &mut job_writes)
                        .map(|mut report| {
                            if let Some(p) = files {
                                report["outputs"] = json!({"models":p.models,"manifest":p.manifest});
                            }
                            (report, job_writes)
                        })
                        .map_err(|e| format!("{}: {e}", job.name));
                    done.push((idx, res));
                }
                done
            };
            let handles: Vec<_> = (1..workers).map(|_| s.spawn(worker)).collect();
            let mut all = worker();
            for h in handles {
                all.extend(h.join().unwrap_or_else(|p| std::panic::resume_unwind(p)));
            }
            for (idx, res) in all {
                slots[idx] = Some(res);
            }
        });
        slots
            .into_iter()
            .map(|s| s.expect("every prop job was processed"))
            .collect()
    } else {
        jobs.iter()
            .map(|(job, key, files)| {
                let mut job_writes = Vec::new();
                let mut report = prepare(job, key, files.as_ref(), &mut job_writes)
                    .map_err(|e| format!("{}: {e}", job.name))?;
                if let Some(p) = files {
                    report["outputs"] = json!({"models":p.models,"manifest":p.manifest});
                }
                Ok((report, job_writes))
            })
            .collect()
    };
    let mut total_bytes = 0usize;
    for outcome in outcomes {
        let (report, job_writes) = outcome?;
        total_bytes = total_bytes.saturating_add(job_writes.iter().map(|(_, b)| b.len()).sum());
        if total_bytes > MAX_BYTES {
            return Err("split prop batches exceeding 256 MiB".into());
        }
        writes.extend(job_writes);
        reports.push(report);
    }
    for (path, bytes) in writes {
        atomic_write(roots, &path, &bytes)?;
    }
    Ok(json!({"ok":true,"jobs":reports}))
}
