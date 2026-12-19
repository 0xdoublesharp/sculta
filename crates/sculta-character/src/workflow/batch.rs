use super::{outputs, schema, validate, Request, Session};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::PathBuf, thread};

const MAX_JOBS: usize = 64;
const MAX_WORKERS: usize = 8;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    jobs: Vec<Request>,
    workers: Option<usize>,
}

pub fn batch_schema() -> Value {
    let mut item = schema();
    item["properties"]
        .as_object_mut()
        .expect("request properties")
        .remove("image");
    json!({"type":"object","additionalProperties":false,"required":["jobs"],"properties":{
        "jobs":{"type":"array","minItems":1,"maxItems":MAX_JOBS,"items":item},
        "workers":{"type":"integer","minimum":1,"maximum":MAX_WORKERS}
    }})
}

/// Preflight the entire manifest before starting work. Each worker keeps
/// only its last successful character. Jobs always start with a full recipe.
pub fn batch(args: Value, roots: &[PathBuf]) -> Result<Value, String> {
    let Batch { jobs, workers } = serde_json::from_value(args).map_err(|e| e.to_string())?;
    let count = jobs.len();
    let requested = workers.unwrap_or(MAX_WORKERS);
    if !(1..=MAX_JOBS).contains(&count) || !(1..=MAX_WORKERS).contains(&requested) {
        return Err(format!(
            "expected 1–{MAX_JOBS} jobs and 1–{MAX_WORKERS} workers"
        ));
    }
    let mut paths = BTreeSet::new();
    for (i, req) in jobs.iter().enumerate() {
        if req.image {
            return Err("batch jobs use preview paths instead of inline images".into());
        }
        req.recipe
            .validate()
            .and_then(|_| validate(req, roots, &mut paths))
            .map_err(|e| format!("jobs[{i}]: {e}"))?;
    }
    for path in &paths {
        if path
            .ancestors()
            .skip(1)
            .any(|parent| paths.contains(parent))
        {
            return Err("one output path is inside another".into());
        }
    }
    let cpus = thread::available_parallelism().map_or(1, usize::from);
    let limit = std::env::var("COMPUTE_JOBS")
        .ok()
        .or_else(|| std::env::var("SCULTA_THREADS").ok())
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or_else(|| cpus.min(8));
    let workers = requested.min(cpus).min(limit.max(1)).min(count);
    // Group jobs with matching base body geometry so adjacent variants stay on the same worker
    // and maximize `Session::revised()` cache reuse, while scattering results back by original index.
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|&a, &b| {
        let ra = &jobs[a].recipe;
        let rb = &jobs[b].recipe;
        (
            ra.detail as u8,
            ra.height.to_bits(),
            ra.build.to_bits(),
            ra.head_scale.to_bits(),
            a,
        )
            .cmp(&(
                rb.detail as u8,
                rb.height.to_bits(),
                rb.build.to_bits(),
                rb.head_scale.to_bits(),
                b,
            ))
    });
    let chunk_size = count.div_ceil(workers);
    let mut results = vec![Value::Null; count];
    thread::scope(|scope| -> Result<(), String> {
        let mut handles = vec![];
        for chunk in order.chunks(chunk_size) {
            let jobs = &jobs;
            let handle = thread::Builder::new()
                .spawn_scoped(scope, move || {
                    let mut previous: Option<Session> = None;
                    let mut done = Vec::with_capacity(chunk.len());
                    for &i in chunk {
                        let req = &jobs[i];
                        let next = match &previous {
                            Some(s) => s.revised(req.recipe.clone()),
                            None => Session::new(req.recipe.clone()),
                        };
                        let result = next.and_then(|mut s| {
                            let (info, _) = outputs(&mut s, req, roots)?;
                            previous = Some(s);
                            Ok(info)
                        });
                        done.push((i, result.unwrap_or_else(|e| json!({"ok":false,"error":e}))));
                    }
                    done
                })
                .map_err(|e| e.to_string())?;
            handles.push(handle);
        }
        for handle in handles {
            for (i, result) in handle.join().map_err(|_| "character worker failed")? {
                results[i] = result;
            }
        }
        Ok(())
    })?;
    Ok(json!({"ok":results.iter().all(|r|r["ok"]==true),"workers":workers,"results":results}))
}
