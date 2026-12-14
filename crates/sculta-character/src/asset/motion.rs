use super::{
    array, decode, euler, index, label, ordered, time_range, Asset, Context, Result, Source,
};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize, Clone, Copy, PartialOrd, Ord, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub(super) enum Path {
    Rotation,
    Translation,
    Scale,
    Weights,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Event {
    pub at: f32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
}
pub(super) fn events(events: &[Event], duration: f32) -> Result<()> {
    if events.len() > 2048 {
        return Err("at most 2048 events".into());
    }
    let mut last = 0.;
    for e in events {
        label(&e.name)?;
        if e.at < last || !time_range(e.at, duration) {
            return Err("events must be ordered and within the clip".into());
        }
        last = e.at;
    }
    Ok(())
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Motion {
    name: String,
    duration: f32,
    #[serde(default)]
    r#loop: bool,
    #[serde(default)]
    events: Vec<Event>,
    tracks: Vec<Track>,
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Track {
    node: String,
    path: Path,
    keys: Vec<Vec<f32>>,
    #[serde(default)]
    step: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Transfer {
    source: Source,
    clip: String,
    name: String,
    #[serde(default)]
    map: BTreeMap<String, String>,
    translation: Option<String>,
    scale: Option<f32>,
    fps: Option<u32>,
}

pub(super) struct Samples {
    pub times: Vec<f32>,
    pub values: Vec<f32>,
    pub width: usize,
    pub step: bool,
}
pub(super) type Channels = BTreeMap<(usize, Path), Samples>;
pub(super) struct Animation {
    pub duration: f32,
    pub looping: bool,
    pub channels: Channels,
    pub events: Vec<Event>,
}

fn quat(v: &[f32]) -> Result<Quat> {
    let q = Quat::from_slice(v);
    if !(0.98..=1.02).contains(&q.length_squared()) {
        return Err("expected a unit quaternion".into());
    }
    Ok(q.normalize())
}
pub(super) fn mix(path: Path, a: &[f32], b: &[f32], t: f32, out: &mut Vec<f32>) {
    if path == Path::Rotation {
        let p = Quat::from_slice(a).normalize();
        let q = Quat::from_slice(b).normalize();
        out.extend(p.slerp(q, t).normalize().to_array());
    } else {
        out.extend(a.iter().zip(b).map(|(&a, &b)| a + (b - a) * t));
    }
}
impl Samples {
    pub fn sample(&self, path: Path, time: f32, out: &mut Vec<f32>) {
        let next = self.times.partition_point(|&x| x <= time);
        let left = next.saturating_sub(1);
        let row = |i: usize| &self.values[i * self.width..(i + 1) * self.width];
        if next == 0 || next == self.times.len() || self.step {
            out.extend(row(left));
            return;
        }
        let u = (time - self.times[left]) / (self.times[next] - self.times[left]);
        mix(path, row(left), row(next), u, out);
    }
}
pub(super) fn rate(fps: Option<u32>, duration: f32) -> Result<usize> {
    let hz = fps.unwrap_or(30);
    if !(1..=120).contains(&hz) || !(0.001..=600.).contains(&duration) {
        return Err("expected 1–120 fps and duration 0.001–600 seconds".into());
    }
    Ok((duration * hz as f32).ceil() as usize)
}
pub(super) fn timeline(n: usize, duration: f32) -> Vec<f32> {
    (0..=n).map(|i| i as f32 / n as f32 * duration).collect()
}
impl Asset {
    pub(super) fn rest(&self, id: usize, path: Path) -> Result<Vec<f32>> {
        let node = self.nodes().get(id).ok_or("unknown target node")?;
        if node.get("matrix").is_some() {
            return Err(format!("node {id} needs TRS instead of a matrix"));
        }
        if path == Path::Weights {
            let mesh = &self.doc["meshes"][index(&node["mesh"])?];
            let count = array(&mesh["primitives"][0], "targets")?.len();
            if !(1..=128).contains(&count) {
                return Err("expected 1–128 morphs".into());
            }
            let w: Vec<f32> = node
                .get("weights")
                .or_else(|| mesh.get("weights"))
                .map(|x| decode(x.clone()))
                .transpose()?
                .unwrap_or_else(|| vec![0.; count]);
            if w.len() != count || w.iter().any(|x| !x.is_finite()) {
                return Err("invalid morph count or weight".into());
            }
            return Ok(w);
        }
        let (key, default) = match path {
            Path::Rotation => ("rotation", vec![0., 0., 0., 1.]),
            Path::Translation => ("translation", vec![0.; 3]),
            _ => ("scale", vec![1.; 3]),
        };
        let Some(v) = node.get(key) else {
            return Ok(default);
        };
        let mut values: Vec<f32> = decode(v.clone())?;
        if values.len() != default.len() || values.iter().any(|x| !x.is_finite()) {
            return Err(format!("invalid {key} on node {id}"));
        }
        if path == Path::Rotation {
            values = quat(&values)?.to_array().to_vec();
        }
        Ok(values)
    }

    pub(super) fn animation(&self, name: &str) -> Result<Animation> {
        let mut found = array(&self.doc, "animations")?
            .iter()
            .filter(|a| a["name"] == name);
        let a = found.next().ok_or_else(|| format!("missing clip {name}"))?;
        if found.next().is_some() {
            return Err(format!("ambiguous clip {name}"));
        }
        let mut channels = BTreeMap::new();
        let mut duration = 0.0f32;
        let mut total = 0usize;
        for ch in array(a, "channels")? {
            let node = index(&ch["target"]["node"])?;
            let path: Path = decode(ch["target"]["path"].clone())?;
            let width = self.rest(node, path)?.len();
            let sampler = &a["samplers"][index(&ch["sampler"])?];
            let step = match sampler["interpolation"].as_str().unwrap_or("LINEAR") {
                "LINEAR" => false,
                "STEP" => true,
                _ => return Err("use STEP or LINEAR animation curves".into()),
            };
            let times = self.read_floats(&sampler["input"], "SCALAR", 1)?;
            ordered(times.iter().copied(), 600.)?;
            duration = duration.max(*times.last().ok_or("empty track")?);
            let (kind, n) = layout(path);
            let values = self.read_floats(&sampler["output"], kind, n)?;
            total += values.len();
            if times.len() * width != values.len() || total > 8_000_000 {
                return Err("invalid track length or too many samples".into());
            }
            if path == Path::Rotation {
                for q in values.as_chunks::<4>().0 {
                    quat(q)?;
                }
            }
            if channels
                .insert(
                    (node, path),
                    Samples {
                        times,
                        values,
                        width,
                        step,
                    },
                )
                .is_some()
            {
                return Err("duplicate channel".into());
            }
        }
        rate(None, duration)?;
        let ev = a["extras"]
            .get("events")
            .map(|v| decode(v.clone()))
            .transpose()?
            .unwrap_or_default();
        let events_vec: Vec<Event> = ev;
        events(&events_vec, duration)?;
        Ok(Animation {
            duration,
            channels,
            looping: a["extras"]["loop"]
                .as_bool()
                .unwrap_or_else(|| name.ends_with("_loop")),
            events: events_vec,
        })
    }

    pub(super) fn add_clip(&mut self, name: &str, animation: Animation) -> Result<()> {
        label(name)?;
        if self.doc["animations"]
            .as_array()
            .is_some_and(|a| a.iter().any(|c| c["name"] == name))
        {
            return Err(format!("clip {name} already exists. Choose a new name"));
        }
        if animation.channels.is_empty() {
            return Err("expected at least one animated channel".into());
        }
        let mut channels = vec![];
        let mut samplers = vec![];
        let rigged = self.doc["asset"]["extras"]["rig"]["clips"].is_object();
        let mut in_place = true;
        let mut shared: Option<(Vec<f32>, usize)> = None;
        for ((node, path), track) in animation.channels {
            // The v1 rig's hips can bob vertically. Treat translated roots
            // and horizontal hip travel conservatively as actor motion.
            if rigged && path == Path::Translation {
                let name = self.nodes()[node]["name"].as_str();
                if matches!(name, Some("Root" | "Hips")) {
                    let rest = self.rest(node, path)?;
                    in_place &= track.values.as_chunks::<3>().0.iter().all(|p| {
                        (p[0] - rest[0]).abs() < 1e-5
                            && (p[2] - rest[2]).abs() < 1e-5
                            && (name == Some("Hips") || (p[1] - rest[1]).abs() < 1e-5)
                    });
                }
            }
            let last = *track.times.last().ok_or("empty channel")?;
            if track.values.iter().any(|x| !x.is_finite())
                || track.values.len() != track.width * track.times.len()
            {
                return Err("invalid channel samples".into());
            }
            let input = if let Some((_, i)) = shared.as_ref().filter(|(t, _)| *t == track.times) {
                *i
            } else {
                let i = self.floats("SCALAR", &track.times);
                self.doc["accessors"][i]["min"] = json!([track.times[0]]);
                self.doc["accessors"][i]["max"] = json!([last]);
                shared = Some((track.times, i));
                i
            };
            let output = self.floats(layout(path).0, &track.values);
            channels.push(json!({"sampler":samplers.len(),"target":{"node":node,"path":path}}));
            samplers.push(json!({"input":input,"output":output,"interpolation":if track.step{"STEP"}else{"LINEAR"}}));
        }
        let mut meta = json!({"duration":animation.duration,"loop":animation.looping,"events":animation.events});
        if rigged {
            meta["in_place"] = json!(in_place);
            meta["hold"] = json!(false);
            self.doc["asset"]["extras"]["rig"]["clips"][name] = meta.clone();
        }
        self.push(
            "animations",
            json!({"name":name,"channels":channels,"samplers":samplers,"extras":meta.take()}),
        );
        Ok(())
    }
}
fn layout(path: Path) -> (&'static str, usize) {
    match path {
        Path::Rotation => ("VEC4", 4),
        Path::Weights => ("SCALAR", 1),
        _ => ("VEC3", 3),
    }
}

pub(super) fn author(model: &mut Asset, m: Motion) -> Result<()> {
    rate(None, m.duration)?;
    events(&m.events, m.duration)?;
    let mut channels = BTreeMap::new();
    for track in m.tracks {
        let id = model.node(&track.node)?;
        let rest = model.rest(id, track.path)?;
        let width = rest.len();
        let mut times = vec![];
        let mut values = vec![];
        for key in track.keys {
            if key.len()
                != 1 + if track.path == Path::Rotation {
                    3
                } else {
                    width
                }
                || key.iter().any(|x| !x.is_finite())
            {
                return Err(format!("invalid key size or number for {}", track.node));
            }
            times.push(key[0]);
            match track.path {
                Path::Rotation => {
                    let q =
                        (Quat::from_slice(&rest) * euler([key[1], key[2], key[3]])?).normalize();
                    values.extend(q.to_array());
                }
                Path::Translation => values.extend(rest.iter().zip(&key[1..]).map(|(a, b)| a + b)),
                _ => values.extend_from_slice(&key[1..]),
            }
        }
        ordered(times.iter().copied(), m.duration)?;
        if times.first() != Some(&0.) || times.last() != Some(&m.duration) {
            return Err(format!("{} needs keys at 0 and duration", track.node));
        }
        if m.r#loop {
            let first = &values[..width];
            let last = &values[values.len() - width..];
            let mismatch = if track.path == Path::Rotation {
                Quat::from_slice(first).dot(Quat::from_slice(last)).abs() < 0.999999
            } else {
                first.iter().zip(last).any(|(a, b)| (a - b).abs() > 1e-5)
            };
            if mismatch {
                return Err(format!("loop seam on {}", track.node));
            }
        }
        if channels
            .insert(
                (id, track.path),
                Samples {
                    times,
                    values,
                    width,
                    step: track.step,
                },
            )
            .is_some()
        {
            return Err("duplicate node and path".into());
        }
    }
    model.add_clip(
        &m.name,
        Animation {
            duration: m.duration,
            looping: m.r#loop,
            events: m.events,
            channels,
        },
    )
}

// Solve source rotations in parent-first order. Apply each change in model
// space, then recover a local rotation below the *animated* target parent.
struct Hierarchy {
    order: Vec<usize>,
    parents: Vec<Option<usize>>,
    local: Vec<Quat>,
    rest: Vec<Quat>,
}
impl Hierarchy {
    fn new(m: &Asset) -> Result<Self> {
        let parents = m.parents()?;
        let mut order: Vec<_> = (0..parents.len()).collect();
        order.sort_by_cached_key(|&i| std::iter::successors(parents[i], |&j| parents[j]).count());
        let mut local = vec![Quat::IDENTITY; parents.len()];
        let mut rest = local.clone();
        for &i in &order {
            let scale = m.rest(i, Path::Scale)?;
            if scale.iter().any(|&s| (s - 1.).abs() > 0.001) {
                return Err("bake non-unit node scales before transfer".into());
            }
            local[i] = Quat::from_slice(&m.rest(i, Path::Rotation)?);
            rest[i] = parents[i]
                .map_or(local[i], |p| rest[p] * local[i])
                .normalize();
        }
        Ok(Self {
            order,
            parents,
            local,
            rest,
        })
    }
    fn parent(&self, i: usize, pose: &[Quat]) -> Quat {
        self.parents[i].map_or(Quat::IDENTITY, |p| pose[p])
    }
}

fn joints(m: &Asset) -> Result<BTreeSet<usize>> {
    let mut ids = BTreeSet::new();
    for s in array(&m.doc, "skins")? {
        for id in array(s, "joints")? {
            let i = index(id)?;
            if i >= m.nodes().len() {
                return Err("missing joint".into());
            }
            ids.insert(i);
        }
    }
    Ok(ids)
}

pub(super) fn transfer(target: &mut Asset, t: Transfer, ctx: &mut Context<'_>) -> Result<()> {
    let src = ctx.load(t.source)?;
    let clip = src.animation(&t.clip)?;
    let a = Hierarchy::new(&src)?;
    let b = Hierarchy::new(target)?;
    let src_ids = joints(&src)?;
    let dst_ids = joints(target)?;
    let mut map = BTreeMap::new();
    if t.map.is_empty() {
        let names: BTreeSet<_> = dst_ids
            .iter()
            .filter_map(|&j| target.nodes()[j]["name"].as_str())
            .collect();
        for &i in &src_ids {
            let Some(name) = src.nodes()[i]["name"].as_str() else {
                continue;
            };
            if names.contains(name) {
                map.insert(target.node(name)?, src.node(name)?);
            }
        }
    } else {
        for (from, to) in &t.map {
            let i = src.node(from)?;
            let j = target.node(to)?;
            if !src_ids.contains(&i) || !dst_ids.contains(&j) || map.insert(j, i).is_some() {
                return Err(format!("invalid or repeated joint mapping {from} to {to}"));
            }
        }
    }
    if map.is_empty() {
        return Err("no matching skin joints. Supply a source-to-target map".into());
    }
    for (&(i, path), track) in &clip.channels {
        if path == Path::Scale && track.values.iter().any(|&v| (v - 1.).abs() > 0.001) {
            return Err(format!("unsupported animated scale on node {i}"));
        }
    }
    let n = rate(t.fps, clip.duration)?;
    if n * (a.order.len() + b.order.len()) > 3_000_000 {
        return Err("reduce transfer duration, sample rate or node count".into());
    }
    let times = timeline(n, clip.duration);
    let mut channels = Channels::new();
    let mut source = a.rest.clone();
    let mut dest = b.rest.clone();
    let mut tmp = vec![];
    let mut changed = false;
    for &second in &times {
        for &i in &a.order {
            let q = if let Some(track) = clip.channels.get(&(i, Path::Rotation)) {
                tmp.clear();
                track.sample(Path::Rotation, second, &mut tmp);
                Quat::from_slice(&tmp).normalize()
            } else {
                a.local[i]
            };
            source[i] = (a.parent(i, &source) * q).normalize();
        }
        for &j in &b.order {
            let parent = b.parent(j, &dest);
            if let Some(&i) = map.get(&j) {
                dest[j] = (source[i] * a.rest[i].inverse() * b.rest[j]).normalize();
                let local = (parent.inverse() * dest[j]).normalize();
                changed |= local.dot(b.local[j]).abs() < 0.999999;
                let track = channels
                    .entry((j, Path::Rotation))
                    .or_insert_with(|| Samples {
                        times: times.clone(),
                        width: 4,
                        step: false,
                        values: vec![],
                    });
                track.values.extend(local.to_array());
            } else {
                dest[j] = (parent * b.local[j]).normalize();
            }
        }
    }
    if let Some(name) = t.translation {
        let i = src.node(&name)?;
        let (&j, _) = map
            .iter()
            .find(|(_, s)| **s == i)
            .ok_or("translation joint must be mapped")?;
        let track = clip
            .channels
            .get(&(i, Path::Translation))
            .ok_or("missing translation track")?;
        let src_bind = Vec3::from_slice(&src.rest(i, Path::Translation)?);
        let dst_bind = Vec3::from_slice(&target.rest(j, Path::Translation)?);
        let scale = t.scale.unwrap_or(1.);
        if !scale.is_finite() || scale <= 0. {
            return Err("scale must be positive".into());
        }
        let correction = b.parent(j, &b.rest).inverse() * a.parent(i, &a.rest);
        let mut values = vec![];
        for &s in &times {
            tmp.clear();
            track.sample(Path::Translation, s, &mut tmp);
            let delta = correction * (Vec3::from_slice(&tmp) - src_bind) * scale;
            changed |= delta.length_squared() > 1e-10;
            values.extend((dst_bind + delta).to_array());
        }
        channels.insert(
            (j, Path::Translation),
            Samples {
                times,
                width: 3,
                step: false,
                values,
            },
        );
    } else if t.scale.is_some() {
        return Err("scale requires a translation joint".into());
    }
    if !changed {
        return Err("no motion reached the mapped joints".into());
    }
    target.add_clip(
        &t.name,
        Animation {
            duration: clip.duration,
            events: clip.events,
            looping: clip.looping,
            channels,
        },
    )
}
