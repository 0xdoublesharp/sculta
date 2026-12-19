//! Fit a template in mesh coordinates and relax influences over welded triangle
//! edges. This is a surface heuristic, not anatomical landmark detection.
use super::{array, index, label, vector, Asset, Result};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rig {
    template: Option<String>,
    #[serde(default)]
    joints: Vec<Joint>,
    #[serde(default)]
    overrides: BTreeMap<String, [f32; 3]>,
    iterations: Option<usize>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Joint {
    name: String,
    parent: Option<String>,
    position: [f32; 3],
}

fn template(name: &str) -> Result<Vec<Joint>> {
    if name == "humanoid" {
        let rig = crate::rig::skeleton(&crate::Recipe {
            height: 2.,
            ..Default::default()
        });
        return Ok(rig
            .iter()
            .enumerate()
            .map(|(i, j)| Joint {
                name: crate::NAMES[i].into(),
                parent: (i > 0).then(|| crate::NAMES[j.parent].into()),
                position: [
                    0.5 + j.origin.x as f32 * 0.94,
                    j.origin.z as f32 / 2.,
                    0.5 - j.origin.y as f32,
                ],
            })
            .collect());
    }
    if !matches!(name, "quadruped" | "winged") {
        return Err("template must be humanoid, quadruped or winged".into());
    }
    let mut joints = vec![];
    let mut add = |n: &str, p: &str, x, y, z| {
        joints.push(Joint {
            name: n.into(),
            parent: (!p.is_empty()).then(|| p.into()),
            position: [x, y, z],
        })
    };
    add("Root", "", 0.5, 0., 0.5);
    add("Body", "Root", 0.5, 0.53, 0.4);
    add("Chest", "Body", 0.5, 0.6, 0.66);
    add("Neck", "Chest", 0.5, 0.7, 0.76);
    add("Head", "Neck", 0.5, 0.82, 0.88);
    add("TailBase", "Body", 0.5, 0.56, 0.29);
    add("TailTip", "TailBase", 0.5, 0.61, 0.10);
    for (side, s) in [("Left", 1.), ("Right", -1.)] {
        if name == "winged" {
            let wing = format!("{side}Wing");
            add(&wing, "Chest", 0.5 + s * 0.1, 0.63, 0.56);
            add(&format!("{wing}Tip"), &wing, 0.5 + s * 0.31, 0.67, 0.49);
        }
        for (leg, parent, z) in [("Rear", "Body", 0.36), ("Front", "Chest", 0.68)] {
            if name == "winged" && leg == "Front" {
                continue;
            }
            let x = 0.5 + s * if name == "winged" { 0.055 } else { 0.235 };
            let a = format!("{side}{leg}Upper");
            let b = format!("{side}{leg}Lower");
            add(&a, parent, x, 0.51, z);
            add(
                &b,
                &a,
                x,
                0.29,
                z + if leg == "Rear" { 0.05 } else { -0.035 },
            );
            add(&format!("{side}{leg}Foot"), &b, x, 0.08, z + 0.015);
        }
    }
    Ok(joints)
}

#[derive(Clone, Copy, Default)]
struct Weights {
    j: [u16; 4],
    w: [f32; 4],
}
impl Weights {
    fn best(scores: &[f32]) -> Self {
        let mut out = Self::default();
        for (i, &v) in scores.iter().enumerate() {
            if v <= out.w[3] {
                continue;
            }
            let mut k = 3;
            while k > 0 && v > out.w[k - 1] {
                out.w[k] = out.w[k - 1];
                out.j[k] = out.j[k - 1];
                k -= 1;
            }
            out.w[k] = v;
            out.j[k] = i as u16;
        }
        let total: f32 = out.w.iter().sum();
        if total > 0.0 && total.is_finite() {
            for w in &mut out.w {
                *w /= total;
            }
        } else {
            out.j = [0; 4];
            out.w = [1.0, 0.0, 0.0, 0.0];
        }
        out
    }
    fn best_sparse(scores: &mut [f32], touched: &mut Vec<usize>) -> Self {
        let mut out = Self {
            j: [0; 4],
            w: [0.; 4],
        };
        for &i in touched.iter() {
            let v = scores[i];
            scores[i] = 0.0;
            if v <= out.w[3] {
                continue;
            }
            let mut k = 3;
            while k > 0 && v > out.w[k - 1] {
                out.w[k] = out.w[k - 1];
                out.j[k] = out.j[k - 1];
                k -= 1;
            }
            out.w[k] = v;
            out.j[k] = i as u16;
        }
        touched.clear();
        let total: f32 = out.w.iter().sum();
        if total > 0.0 && total.is_finite() {
            for w in &mut out.w {
                *w /= total;
            }
        } else {
            out.j = [0; 4];
            out.w = [1.0, 0.0, 0.0, 0.0];
        }
        out
    }
    fn add(&self, scale: f32, scores: &mut [f32]) {
        for (&j, w) in self.j.iter().zip(self.w) {
            scores[j as usize] += scale * w;
        }
    }
    fn add_sparse(&self, scale: f32, scores: &mut [f32], touched: &mut Vec<usize>) {
        for (&j, w) in self.j.iter().zip(self.w) {
            if w <= 0.0 {
                continue;
            }
            let idx = j as usize;
            if scores[idx] == 0.0 {
                touched.push(idx);
            }
            scores[idx] += scale * w;
        }
    }
}

fn weights(
    points: &[Vec3],
    edge_offsets: &[usize],
    edge_neighbors: &[usize],
    bones: &[Vec3],
    parents: &[usize],
    size: f32,
    iterations: usize,
) -> Vec<Weights> {
    let mut scores = vec![0.0f32; bones.len()];
    let mut touched: Vec<usize> = Vec::with_capacity(16);
    let mut segments = Vec::new();
    // A joint drives its outgoing segments. A terminal joint gets a short
    // extension along its incoming direction. The root is a motion pivot.
    for i in 1..bones.len() {
        let p = parents[i];
        let span = bones[i] - bones[p];
        if p != 0 {
            segments.push((p, bones[p], span));
        }
        if !parents.contains(&i) || p == 0 {
            segments.push((i, bones[i], span * if p == 0 { 0. } else { 0.45 }));
        }
    }
    let seeds: Vec<_> = points
        .iter()
        .map(|pos| {
            scores.fill(0.);
            for &(bone, a, d) in &segments {
                let diff = *pos - a;
                let t = (diff.dot(d) / d.length_squared().max(1e-15)).clamp(0., 1.);
                let dist = (diff - d * t).length_squared() / (size * size);
                let score = 1. / (dist + 0.00055).powi(2);
                scores[bone] = scores[bone].max(score);
            }
            Weights::best(&scores)
        })
        .collect();
    scores.fill(0.0);
    let mut current = seeds.clone();
    let mut next = current.clone();
    let n_pts = points.len();
    for _ in 0..iterations {
        for i in 0..n_pts {
            let adj = &edge_neighbors[edge_offsets[i]..edge_offsets[i + 1]];
            if adj.is_empty() {
                continue;
            }
            seeds[i].add_sparse(0.22, &mut scores, &mut touched);
            let factor = 0.78 / adj.len() as f32;
            for &other in adj {
                current[other].add_sparse(factor, &mut scores, &mut touched);
            }
            next[i] = Weights::best_sparse(&mut scores, &mut touched);
        }
        std::mem::swap(&mut next, &mut current);
    }
    current
}

fn triangles(model: &Asset, p: &Value, n: usize) -> Result<Vec<usize>> {
    if p.get("mode").is_some_and(|v| v != 4) {
        return Err("bind triangle primitives only".into());
    }
    let indices: Vec<usize> = if let Some(id) = p.get("indices") {
        let (_, rows) = model.rows(id, "SCALAR", 1, &[5121, 5123, 5125])?;
        rows.map(|row| row.iter().rev().fold(0, |idx, &b| (idx << 8) | b as usize))
            .collect()
    } else {
        (0..n).collect()
    };
    if !indices.len().is_multiple_of(3) || indices.iter().any(|&i| i >= n) {
        return Err("invalid triangle indices".into());
    }
    Ok(indices)
}

pub(super) fn fit(model: &mut Asset, mut rig: Rig) -> Result<Value> {
    if model.doc["skins"].as_array().is_some_and(|s| !s.is_empty())
        || model.doc["animations"]
            .as_array()
            .is_some_and(|s| !s.is_empty())
    {
        return Err(
            "fit requires static geometry. Use motions or retarget for an existing rig".into(),
        );
    }
    let iterations = rig.iterations.unwrap_or(5);
    if iterations > 24 {
        return Err("at most 24 smoothing passes".into());
    }
    if let Some(name) = rig.template {
        if !rig.joints.is_empty() {
            return Err("choose a template or joints".into());
        }
        rig.joints = template(&name)?;
    }
    if !(2..=128).contains(&rig.joints.len()) {
        return Err("expected 2–128 joints".into());
    }
    let scene = super::container::optional(&model.doc, "scene", 0)?;
    let roots = array(&model.doc["scenes"][scene], "nodes")?;
    let mesh_nodes: Vec<_> = model
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, n)| n.get("mesh").is_some())
        .map(|(i, _)| i)
        .collect();
    if mesh_nodes.is_empty() {
        return Err("no meshes to bind".into());
    }
    for &i in &mesh_nodes {
        let node = &model.nodes()[i];
        if !roots.contains(&json!(i))
            || ["matrix", "translation", "scale", "rotation", "skin"]
                .iter()
                .any(|k| node.get(k).is_some())
            || index(&node["mesh"])? >= array(&model.doc, "meshes")?.len()
        {
            return Err(
                "bake mesh transforms and place static meshes at the scene root before fitting"
                    .into(),
            );
        }
    }
    let mut points = vec![];
    let mut seen: sculta_core::fast_hash::FastMap<[u32; 3], usize> =
        sculta_core::fast_hash::FastMap::default();
    let mut parts = vec![];
    let mut raw_edges: Vec<(usize, usize)> = vec![];
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = -lo;
    let mut total = 0;
    for (m, mesh) in array(&model.doc, "meshes")?.iter().enumerate() {
        for (k, p) in array(mesh, "primitives")?.iter().enumerate() {
            let a = &p["attributes"];
            if a.get("JOINTS_0").is_some() || a.get("WEIGHTS_0").is_some() {
                return Err("refusing to replace skin weights".into());
            }
            let xyz = model.read_floats(&a["POSITION"], "VEC3", 3)?;
            let prim_verts = xyz.len() / 3;
            total += prim_verts;
            if total > 1_000_000 {
                return Err("at most one million vertices per fit".into());
            }
            seen.reserve(prim_verts);
            let mut ids = Vec::with_capacity(prim_verts);
            for row in xyz.as_chunks::<3>().0 {
                let pos = vector([row[0], row[1], row[2]])?;
                lo = lo.min(pos);
                hi = hi.max(pos);
                let id = seen
                    .entry(
                        pos.to_array()
                            .map(|x| if x == 0. { 0 } else { x.to_bits() }),
                    )
                    .or_insert_with(|| {
                        points.push(pos);
                        points.len() - 1
                    });
                ids.push(*id);
            }
            for tri in triangles(model, p, ids.len())?.as_chunks::<3>().0 {
                for j in 0..3 {
                    let (a, b) = (ids[tri[j]], ids[tri[(j + 1) % 3]]);
                    if a != b {
                        raw_edges.push((a, b));
                        raw_edges.push((b, a));
                    }
                }
            }
            parts.push((m, k, ids));
        }
    }
    let size = hi - lo;
    if !size.is_finite() || size.max_element() < 1e-5 {
        return Err("empty or collapsed mesh".into());
    }
    // Build flat CSR vertex-neighbor adjacency (eliminates up to 1M per-vertex Vec allocations).
    let n_pts = points.len();
    let mut edge_offsets = vec![0usize; n_pts + 1];
    for &(a, _) in &raw_edges {
        edge_offsets[a + 1] += 1;
    }
    for i in 0..n_pts {
        edge_offsets[i + 1] += edge_offsets[i];
    }
    let mut edge_neighbors = vec![0usize; edge_offsets[n_pts]];
    let mut write_pos = edge_offsets[..n_pts].to_vec();
    for (a, b) in raw_edges {
        edge_neighbors[write_pos[a]] = b;
        write_pos[a] += 1;
    }
    // Deduplicate each vertex's neighbor slice in place and compact CSR.
    let mut compact_offsets = Vec::with_capacity(n_pts + 1);
    compact_offsets.push(0);
    let mut out_len = 0usize;
    for i in 0..n_pts {
        let start = edge_offsets[i];
        let end = edge_offsets[i + 1];
        edge_neighbors[start..end].sort_unstable();
        let mut prev = usize::MAX;
        for idx in start..end {
            let nb = edge_neighbors[idx];
            if nb != prev {
                edge_neighbors[out_len] = nb;
                out_len += 1;
                prev = nb;
            }
        }
        compact_offsets.push(out_len);
    }
    edge_neighbors.truncate(out_len);
    let mut names = BTreeMap::new();
    let mut parents = vec![];
    let mut bones = vec![];
    let start = model.nodes().len();
    let mut report = vec![];
    for (i, j) in rig.joints.iter().enumerate() {
        label(&j.name)?;
        if names.contains_key(&j.name) || model.nodes().iter().any(|n| n["name"] == j.name) {
            return Err(format!("duplicate node {}", j.name));
        }
        let parent = match (i, &j.parent) {
            (0, None) => 0,
            (_, Some(p)) if i != 0 => *names
                .get(p)
                .ok_or_else(|| format!("parent {p} must precede {}", j.name))?,
            _ => return Err("one parentless root must come first".into()),
        };
        let p = vector(rig.overrides.remove(&j.name).unwrap_or(j.position))?;
        if p.min_element() < 0. || p.max_element() > 1. {
            return Err(format!(
                "{} position outside normalized mesh bounds",
                j.name
            ));
        }
        let pos = lo + p * size;
        let local = if i == 0 { pos } else { pos - bones[parent] };
        if i > 0 && local.length() < size.max_element() * 1e-6 {
            return Err(format!("collapsed joint {}", j.name));
        }
        model.push(
            "nodes",
            json!({"name":j.name,"translation":local.to_array()}),
        );
        if i > 0 {
            let children = &mut model.doc["nodes"][start + parent]["children"];
            if children.is_null() {
                *children = json!([]);
            }
            children
                .as_array_mut()
                .expect("created child array")
                .push(json!(start + i));
        }
        names.insert(j.name.clone(), i);
        report.push(json!({"name":j.name,"parent":j.parent,"position":pos.to_array()}));
        parents.push(parent);
        bones.push(pos);
    }
    if !rig.overrides.is_empty() {
        return Err(format!(
            "unknown joint overrides {:?}",
            rig.overrides.keys()
        ));
    }
    let w = weights(
        &points,
        &compact_offsets,
        &edge_neighbors,
        &bones,
        &parents,
        size.max_element(),
        iterations,
    );
    let mut mass = vec![0.; bones.len()];
    for row in &w {
        row.add(1., &mut mass);
    }
    for (m, k, ids) in parts {
        let joint = model.data(
            "VEC4",
            5123,
            ids.len(),
            ids.iter()
                .flat_map(|&i| w[i].j.into_iter().flat_map(u16::to_le_bytes)),
        );
        let weight = model.data(
            "VEC4",
            5126,
            ids.len(),
            ids.iter()
                .flat_map(|&i| w[i].w.into_iter().flat_map(f32::to_le_bytes)),
        );
        let a = &mut model.doc["meshes"][m]["primitives"][k]["attributes"];
        a["JOINTS_0"] = json!(joint);
        a["WEIGHTS_0"] = json!(weight);
    }
    let inv: Vec<_> = bones
        .iter()
        .flat_map(|&p| Mat4::from_translation(-p).to_cols_array())
        .collect();
    let ibm = model.floats("MAT4", &inv);
    model.doc["scenes"][scene]["nodes"]
        .as_array_mut()
        .expect("roots")
        .push(json!(start));
    model.doc["skins"] = json!([{"skeleton":start,"joints":(start..start+bones.len()).collect::<Vec<_>>(),"inverseBindMatrices":ibm}]);
    for i in mesh_nodes {
        model.doc["nodes"][i]["skin"] = json!(0);
    }
    let weak: Vec<_> = mass
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, m)| **m < 0.5)
        .map(|(i, _)| &rig.joints[i].name)
        .collect();
    Ok(
        json!({"joints":report,"vertices":total,"welded":points.len(),"weak_influences":weak,"bounds":[lo.to_array(),hi.to_array()]}),
    )
}
