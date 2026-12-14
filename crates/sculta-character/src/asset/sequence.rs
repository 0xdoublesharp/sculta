//! Bake deterministic, independently seekable multi-actor shots into one clip.
use super::motion::{self, Animation, Channels, Event, Path, Samples};
use super::{
    array, container::optional, euler, index, label, ordered, vector, Asset, Context, Result,
    Source,
};
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sequence {
    name: String,
    duration: f32,
    fps: Option<u32>,
    glb: Option<String>,
    actors: Vec<Actor>,
    camera: Option<Camera>,
    #[serde(default)]
    events: Vec<Event>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Actor {
    id: String,
    source: Source,
    #[serde(default)]
    cues: Vec<Cue>,
    #[serde(default)]
    path: Vec<Waypoint>,
    scale: Option<f32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cue {
    at: f32,
    clip: String,
    #[serde(default)]
    blend: f32,
    speed: Option<f32>,
    r#loop: Option<bool>,
    #[serde(default)]
    offset: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Waypoint {
    at: f32,
    position: [f32; 3],
    #[serde(default)]
    rotation: [f32; 3],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Camera {
    keys: Vec<Shot>,
    fov: Option<f32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shot {
    at: f32,
    position: [f32; 3],
    target: [f32; 3],
    #[serde(default)]
    cut: bool,
}

fn shift(v: &mut Value, base: usize, len: usize) -> Result<()> {
    let i = index(v)?;
    if i >= len {
        return Err(format!("out of range glTF reference {i}"));
    }
    *v = json!(base + i);
    Ok(())
}

// Remap the core glTF index spaces explicitly. Unknown extensions can hide
// their own indices and are rejected for composition rather than rewritten.
fn append(
    dst: &mut Asset,
    mut src: Asset,
    id: &str,
    scale: f32,
    scene_roots: &mut Vec<usize>,
) -> Result<(usize, usize)> {
    if !src.doc["extensionsUsed"]
        .as_array()
        .is_none_or(Vec::is_empty)
        || src.doc["extensions"].is_object()
    {
        return Err("scene composition needs core glTF assets without extensions".into());
    }
    let scene = optional(&src.doc, "scene", 0)?;
    let mut roots = array(&src.doc["scenes"][scene], "nodes")?.clone();
    let keys = [
        "bufferViews",
        "accessors",
        "images",
        "samplers",
        "textures",
        "materials",
        "meshes",
        "nodes",
        "skins",
        "cameras",
    ];
    if dst.bin.len() + src.bin.len() > 256 * 1024 * 1024 {
        return Err("combined binary exceeds 256 MiB".into());
    }
    dst.bin.resize(dst.bin.len().next_multiple_of(4), 0);
    let byte_base = dst.bin.len();
    let spaces: BTreeMap<_, _> = keys
        .iter()
        .map(|&key| {
            (
                key,
                (
                    dst.doc[key].as_array().map_or(0, Vec::len),
                    src.doc[key].as_array().map_or(0, Vec::len),
                ),
            )
        })
        .collect();
    let remap = |v: &mut Value, key: &str| {
        let (base, len) = spaces[key];
        shift(v, base, len)
    };
    let field = |o: &mut Value, k: &str, space: &str| -> Result<()> {
        if let Some(v) = o.get_mut(k) {
            remap(v, space)?;
        }
        Ok(())
    };
    for v in &mut roots {
        remap(v, "nodes")?;
    }
    for key in keys {
        let Some(items) = src.doc[key].as_array_mut() else {
            continue;
        };
        for mut item in items.drain(..) {
            if !item.is_object() {
                return Err(format!("invalid {key} record"));
            }
            match key {
                "bufferViews" => {
                    item["byteOffset"] = json!(byte_base + optional(&item, "byteOffset", 0)?)
                }
                "accessors" => {
                    if item.get("sparse").is_some() {
                        return Err("expand sparse accessors before combining".into());
                    }
                    field(&mut item, "bufferView", "bufferViews")?;
                }
                "images" => field(&mut item, "bufferView", "bufferViews")?,
                "textures" => {
                    field(&mut item, "source", "images")?;
                    field(&mut item, "sampler", "samplers")?;
                }
                "materials" => {
                    for path in [
                        "/pbrMetallicRoughness/baseColorTexture/index",
                        "/pbrMetallicRoughness/metallicRoughnessTexture/index",
                        "/normalTexture/index",
                        "/occlusionTexture/index",
                        "/emissiveTexture/index",
                    ] {
                        if let Some(v) = item.pointer_mut(path) {
                            remap(v, "textures")?;
                        }
                    }
                }
                "meshes" => {
                    for p in item["primitives"]
                        .as_array_mut()
                        .ok_or("missing mesh primitives")?
                    {
                        field(p, "indices", "accessors")?;
                        field(p, "material", "materials")?;
                        for v in p
                            .get_mut("attributes")
                            .and_then(Value::as_object_mut)
                            .ok_or("missing mesh attributes")?
                            .values_mut()
                        {
                            remap(v, "accessors")?;
                        }
                        for t in p
                            .get_mut("targets")
                            .and_then(Value::as_array_mut)
                            .into_iter()
                            .flatten()
                        {
                            for v in t
                                .as_object_mut()
                                .ok_or("invalid morph target")?
                                .values_mut()
                            {
                                remap(v, "accessors")?;
                            }
                        }
                    }
                }
                "nodes" => {
                    for (k, space) in [("skin", "skins"), ("mesh", "meshes"), ("camera", "cameras")]
                    {
                        field(&mut item, k, space)?;
                    }
                    for child in item
                        .get_mut("children")
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten()
                    {
                        remap(child, "nodes")?;
                    }
                }
                "skins" => {
                    field(&mut item, "skeleton", "nodes")?;
                    field(&mut item, "inverseBindMatrices", "accessors")?;
                    for joint in item["joints"].as_array_mut().ok_or("missing skin joints")? {
                        remap(joint, "nodes")?;
                    }
                }
                _ => (),
            }
            dst.push(key, item);
        }
    }
    dst.bin.extend(src.bin);
    // Skinning already follows the skeleton's global transform. Keep mesh
    // instances at scene level so engines don't also apply the actor path.
    roots.retain(|v| {
        let node = v.as_u64().expect("remapped root") as usize;
        if dst.nodes()[node].get("skin").is_some() {
            scene_roots.push(node);
            false
        } else {
            true
        }
    });
    if roots.is_empty() {
        return Err("actor has no transformable roots".into());
    }
    let actor = dst.push(
        "nodes",
        json!({"name":id,"children":roots,"scale":[scale,scale,scale]}),
    );
    Ok((actor, spaces["nodes"].0))
}

fn place(channels: &mut Channels, node: usize, keys: Vec<(f32, Vec3, Quat)>) {
    for (path, width) in [(Path::Translation, 3), (Path::Rotation, 4)] {
        let mut values = vec![];
        for (_, p, q) in &keys {
            if path == Path::Rotation {
                values.extend(q.to_array());
            } else {
                values.extend(p.to_array());
            }
        }
        channels.insert(
            (node, path),
            Samples {
                times: keys.iter().map(|k| k.0).collect(),
                values,
                width,
                step: false,
            },
        );
    }
}
fn camera(model: &mut Asset, channels: &mut Channels, cam: Camera, duration: f32) -> Result<usize> {
    ordered(cam.keys.iter().map(|k| k.at), duration)?;
    let fov = cam.fov.unwrap_or(40.);
    if !(5. ..=160.).contains(&fov) || cam.keys.first().is_none_or(|k| k.at != 0. || k.cut) {
        return Err(
            "camera needs a first key at zero and a 5–160 degree vertical field of view".into(),
        );
    }
    let mut keys: Vec<(f32, Vec3, Quat)> = vec![];
    for k in cam.keys {
        let p = vector(k.position)?;
        let target = vector(k.target)?;
        if (target - p).cross(Vec3::Y).length_squared() < 1e-9 {
            return Err("camera target must be distinct and off the vertical axis".into());
        }
        let q = Quat::from_mat4(&Mat4::look_at_rh(p, target, Vec3::Y).inverse()).normalize();
        if k.cut {
            let &(t, prev, r) = keys.last().ok_or("missing previous camera key")?;
            let before = k.at.next_down();
            if before <= t {
                return Err("camera cut too close to previous key".into());
            }
            keys.push((before, prev, r));
        }
        keys.push((k.at, p, q));
    }
    let id=model.push("cameras",json!({"type":"perspective","perspective":{"yfov":fov.to_radians(),"znear":0.02,"zfar":10000}}));
    let node = model.push("nodes", json!({"name":"ShotCamera","camera":id}));
    place(channels, node, keys);
    Ok(node)
}

fn sample(
    cue: &Cue,
    clip: &Animation,
    key: (usize, Path),
    rest: &[f32],
    t: f32,
    out: &mut Vec<f32>,
) {
    let local = (t - cue.at) * cue.speed.unwrap_or(1.) + cue.offset;
    let time = if cue.r#loop.unwrap_or(clip.looping) {
        local.rem_euclid(clip.duration)
    } else {
        local.min(clip.duration)
    };
    if let Some(track) = clip.channels.get(&key) {
        track.sample(key.1, time, out);
    } else {
        out.extend(rest);
    }
}

// Cue ownership changes at its start, even during the visual crossfade.
// This avoids firing an action twice from the two blended poses.
fn emit_markers(
    clip: &Animation,
    cue: &Cue,
    end: f32,
    actor: &str,
    final_cue: bool,
    events: &mut Vec<Event>,
) -> Result<()> {
    let speed = cue.speed.unwrap_or(1.);
    for marker in &clip.events {
        let repeating = cue.r#loop.unwrap_or(clip.looping);
        let mut local = marker.at;
        if local < cue.offset {
            if !repeating {
                continue;
            }
            local += clip.duration;
        }
        for cycle in 0.. {
            let at = cue.at + (local + cycle as f32 * clip.duration - cue.offset) / speed;
            if at > end || (at == end && (!final_cue || (cycle > 0 && marker.at == 0.))) {
                break;
            }
            if events.len() >= 2048 {
                return Err("too many events, split the timeline".into());
            }
            events.push(Event {
                at,
                name: marker.name.clone(),
                data: json!({"actor":actor,"clip":cue.clip,"payload":marker.data}),
            });
            if !repeating {
                break;
            }
        }
    }
    Ok(())
}

fn compose(
    model: &Asset,
    cues: &[Cue],
    times: &[f32],
    span: f32,
    actor: &str,
    events: &mut Vec<Event>,
) -> Result<Channels> {
    let mut result = Channels::new();
    if cues.is_empty() {
        return Ok(result);
    }
    ordered(cues.iter().map(|c| c.at), span)?;
    if cues[0].at != 0. || cues[0].blend != 0. {
        return Err("first actor cue must start at zero without blending".into());
    }
    let mut clips = BTreeMap::new();
    let mut keys = BTreeSet::new();
    for (i, c) in cues.iter().enumerate() {
        let end = cues.get(i + 1).map_or(span, |c| c.at);
        if c.at >= span
            || !(0. ..=end - c.at).contains(&c.blend)
            || !(0.01..=100.).contains(&c.speed.unwrap_or(1.))
        {
            return Err("invalid cue, speed or overlapping blend".into());
        }
        if !clips.contains_key(&c.clip) {
            let a = model.animation(&c.clip)?;
            keys.extend(a.channels.keys().copied());
            clips.insert(c.clip.clone(), a);
        }
        if !super::time_range(c.offset, clips[&c.clip].duration) {
            return Err("cue offset outside clip".into());
        }
        emit_markers(&clips[&c.clip], c, end, actor, i + 1 == cues.len(), events)?;
    }
    let mut count = 0;
    for key in keys {
        let rest = model.rest(key.0, key.1)?;
        count += times.len() * rest.len();
        if count > 8_000_000 {
            return Err("too many baked samples. Split the shot or lower fps".into());
        }
        let mut values = Vec::with_capacity(times.len() * rest.len());
        let (mut prev, mut now) = (vec![], vec![]);
        for &t in times {
            let i = cues.partition_point(|c| c.at <= t) - 1;
            let cue = &cues[i];
            if i > 0 && t - cue.at < cue.blend {
                prev.clear();
                now.clear();
                let before = &cues[i - 1];
                sample(before, &clips[&before.clip], key, &rest, t, &mut prev);
                sample(cue, &clips[&cue.clip], key, &rest, t, &mut now);
                let u = (t - cue.at) / cue.blend;
                motion::mix(key.1, &prev, &now, u * u * (3. - 2. * u), &mut values);
            } else {
                sample(cue, &clips[&cue.clip], key, &rest, t, &mut values);
            }
        }
        result.insert(
            key,
            Samples {
                values,
                width: rest.len(),
                times: times.to_vec(),
                step: false,
            },
        );
    }
    Ok(result)
}

pub(super) fn bake(mut s: Sequence, ctx: &mut Context<'_>) -> Result<Value> {
    label(&s.name)?;
    motion::events(&s.events, s.duration)?;
    let n = motion::rate(s.fps, s.duration)?;
    let times = motion::timeline(n, s.duration);
    if !(1..=32).contains(&s.actors.len()) {
        return Err("expected 1–32 actors".into());
    }
    let mut model = Asset {
        doc: json!({"asset":{"version":"2.0","generator":"sculta-character","extras":{"timeline":{"version":1,"duration":s.duration,"fps":s.fps.unwrap_or(30),"events":s.events}}},
        "scene":0,"scenes":[{"name":s.name}],"buffers":[{}],"nodes":[],"meshes":[]}),
        bin: vec![],
    };
    let mut roots = vec![];
    let mut channels = Channels::new();
    let mut ids = BTreeSet::new();
    for actor in s.actors {
        label(&actor.id)?;
        if !ids.insert(actor.id.clone()) || actor.id == "ShotCamera" {
            return Err(format!("duplicate or reserved actor id {}", actor.id));
        }
        let scale = actor.scale.unwrap_or(1.);
        if !(0.0001..=1000.).contains(&scale) {
            return Err("invalid actor scale".into());
        }
        let src = ctx.load(actor.source)?;
        src.parents()?;
        let baked = compose(
            &src,
            &actor.cues,
            &times,
            s.duration,
            &actor.id,
            &mut s.events,
        )
        .map_err(|e| format!("{}: {e}", actor.id))?;
        let (node, base) = append(&mut model, src, &actor.id, scale, &mut roots)?;
        roots.push(node);
        for ((id, path), samples) in baked {
            channels.insert((base + id, path), samples);
        }
        ordered(actor.path.iter().map(|k| k.at), s.duration)?;
        let mut keys = vec![];
        for k in actor.path {
            keys.push((k.at, vector(k.position)?, euler(k.rotation)?));
        }
        if keys.is_empty() {
            keys.push((0., Vec3::ZERO, Quat::IDENTITY));
        }
        if keys[0].0 != 0. {
            return Err("actor path must start at zero".into());
        }
        let last = keys[keys.len() - 1];
        if last.0 < s.duration {
            keys.push((s.duration, last.1, last.2));
        }
        place(&mut channels, node, keys);
    }
    if let Some(cam) = s.camera {
        roots.push(camera(&mut model, &mut channels, cam, s.duration)?);
    }
    model.doc["scenes"][0]["nodes"] = json!(roots);
    s.events.sort_by(|a, b| a.at.total_cmp(&b.at));
    model.doc["asset"]["extras"]["timeline"]["events"] = json!(s.events);
    model.parents()?;
    model.add_clip(
        &s.name,
        Animation {
            channels,
            events: s.events,
            looping: false,
            duration: s.duration,
        },
    )?;
    let report = json!({"ok":true,"name":s.name,"duration":s.duration,"frames":n+1,"actors":ids,
        "camera":model.doc["cameras"].is_array(),"events":model.doc["asset"]["extras"]["timeline"]["events"]});
    ctx.finish(model, s.glb, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::decode;
    #[test]
    fn camera_holds_the_previous_shot_until_the_cut() {
        let mut m = Asset {
            doc: json!({"nodes":[]}),
            bin: vec![],
        };
        let mut channels = motion::Channels::new();
        let cam = decode(json!({"keys":[
            {"at":0,"position":[0,1,3],"target":[0,1,0]},
            {"at":1,"cut":true,"position":[4,2,0],"target":[0,1,0]},
            {"at":2,"position":[2,2,0],"target":[0,1,0]}
        ]}))
        .unwrap();
        let node = camera(&mut m, &mut channels, cam, 2.).unwrap();
        let path = motion::Path::Translation;
        let tr = &channels[&(node, path)];
        for (at, expected) in [
            (1f32.next_down(), [0., 1., 3.]),
            (1., [4., 2., 0.]),
            (1.5, [3., 2., 0.]),
        ] {
            let mut v = vec![];
            tr.sample(path, at, &mut v);
            assert_eq!(v, expected);
        }
    }
}
