//! Write final vertices, joints and animation tracks together. Passing the
//! result back through the static Sculta exporter would lose its bindings.
use super::{
    rig::{COUNT, HIPS, NAMES},
    Character, V,
};
use serde_json::{json, Value};

#[derive(Default)]
struct Buffer {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}
fn yup(p: V) -> [f32; 3] {
    [p.x as f32, p.z as f32, -p.y as f32]
}
impl Buffer {
    fn view(&mut self, bytes: &[u8]) -> usize {
        let i = self.views.len();
        self.views
            .push(json!({"buffer":0,"byteOffset":self.bin.len(),"byteLength":bytes.len()}));
        self.bin.extend(bytes);
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        i
    }
    fn push(&mut self, data: &[u8], count: usize, kind: &str, ty: u32) -> usize {
        let i = self.accessors.len();
        let view = self.view(data);
        self.accessors
            .push(json!({"bufferView":view,"count":count,"componentType":ty,"type":kind}));
        i
    }
    fn floats<const N: usize>(
        &mut self,
        src: impl Iterator<Item = [f32; N]>,
        bounds: bool,
    ) -> usize {
        let mut min = [f32::INFINITY; N];
        let mut max = [f32::NEG_INFINITY; N];
        let mut data = Vec::with_capacity(src.size_hint().0 * N * 4);
        for row in src {
            for (i, x) in row.iter().enumerate() {
                min[i] = min[i].min(*x);
                max[i] = max[i].max(*x);
                data.extend(x.to_le_bytes());
            }
        }
        let kind = match N {
            1 => "SCALAR",
            2 => "VEC2",
            3 => "VEC3",
            4 => "VEC4",
            16 => "MAT4",
            _ => unreachable!(),
        };
        let idx = self.push(&data, data.len() / (4 * N), kind, 5126);
        if bounds {
            self.accessors[idx]["min"] = json!(min.as_slice());
            self.accessors[idx]["max"] = json!(max.as_slice());
        }
        idx
    }
}
fn tracks(model: &Character, buf: &mut Buffer, expression: usize) -> Vec<Value> {
    model
        .recipe
        .clips
        .iter()
        .map(|&clip| {
            let n = (clip.duration() * 30.).round() as usize;
            let frames: Vec<_> = (0..=n)
                .map(|i| model.pose(Some(clip), i as f64 / n as f64))
                .collect();
            let time = buf.floats(
                (0..=n).map(|i| [(i as f64 * clip.duration() / n as f64) as f32]),
                true,
            );
            let mut channels = vec![];
            let mut samplers = vec![];
            let mut add = |node: usize, path: &str, output: usize| {
                channels.push(json!({"sampler":samplers.len(),"target":{"node":node,"path":path}}));
                samplers.push(json!({"input":time,"output":output,"interpolation":"LINEAR"}));
            };
            let hips = model.rig[HIPS].origin;
            add(
                HIPS,
                "translation",
                buf.floats(frames.iter().map(|f| yup(hips + f.lift)), false),
            );
            for i in 0..COUNT {
                if frames.iter().all(|f| f.rotation[i].0.len_sq() == 0.) {
                    continue;
                }
                add(
                    i,
                    "rotation",
                    buf.floats(frames.iter().map(|p| p.rotation[i].gltf()), false),
                );
            }
            if frames.iter().any(|p| p.face != [0., 0.]) {
                add(
                    expression,
                    "weights",
                    buf.floats(frames.iter().flat_map(|p| p.face.map(|x| [x])), false),
                );
            }
            json!({"name":clip,"channels":channels,"samplers":samplers})
        })
        .collect()
}

pub fn export(model: &Character) -> Vec<u8> {
    let mut buf = Buffer::default();
    let rig = &model.rig;
    let mut nodes: Vec<_> = rig
        .iter()
        .enumerate()
        .map(|(i, j)| {
            let kids: Vec<_> = (1..COUNT).filter(|&k| rig[k].parent == i).collect();
            let mut node =
                json!({"name":NAMES[i],"translation":yup(j.origin-rig[j.parent].origin)});
            if !kids.is_empty() {
                node["children"] = json!(kids)
            }
            node
        })
        .collect();
    let inverse = buf.floats(
        rig.iter().map(|j| {
            let [x, y, z] = yup(-j.origin);
            [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., x, y, z, 1.]
        }),
        false,
    );
    let mut roots = vec![0];
    let mut meshes = vec![];
    let mut expression = 0;
    let mut materials = vec![
        json!({"name":"Paint","pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicFactor":0,"roughnessFactor":0.71}}),
    ];
    for g in &model.groups {
        let first_view = buf.views.len();
        let verts = &g.vertices;
        let pos = buf.floats(verts.iter().map(|a| yup(a.p)), true);
        let normal = buf.floats(verts.iter().map(|a| yup(a.n)), false);

        let mut joint = Vec::with_capacity(verts.len() * 4);
        let mut color = Vec::with_capacity(verts.len() * 4);
        for a in verts {
            let b = a.bind;
            joint.extend([
                if b.2 == 1. { 0 } else { b.0 as u8 },
                if b.2 == 0. { 0 } else { b.1 as u8 },
                0,
                0,
            ]);
            let light = (245. + a.n.z * 10.) as u8;
            color.extend([light, light, light, 255]);
        }
        let col = buf.push(&color, verts.len(), "VEC4", 5121);
        buf.accessors[col]["normalized"] = json!(true);
        let joints = buf.push(&joint, verts.len(), "VEC4", 5121);
        let weights = buf.floats(
            verts.iter().map(|a| {
                let k = a.bind.2 as f32;
                [1. - k, k, 0., 0.]
            }),
            false,
        );
        let indices: Vec<u8> = g
            .tris
            .iter()
            .flatten()
            .flat_map(|&j| (j as u32).to_le_bytes())
            .collect();
        let index_view = buf.views.len();
        let idx = buf.push(&indices, g.tris.len() * 3, "SCALAR", 5125);
        let mut attrs = json!({"POSITION":pos,"NORMAL":normal,"JOINTS_0":joints,"WEIGHTS_0":weights,"COLOR_0":col});
        let mut material = 0;
        if g.charts.is_empty() {
            let [r, g, b] = crate::rgb(verts[0].color).map(|s| {
                if s <= 0.04045 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            });

            material = materials.len();
            materials.push(json!({"pbrMetallicRoughness":{"baseColorFactor":[r,g,b,1.],"metallicFactor":0,"roughnessFactor":0.68}}));
        } else {
            attrs["TEXCOORD_0"] = json!(buf.floats(verts.iter().map(|a| a.uv), false));
        }
        let mut mesh = json!({"name":g.name,"primitives":[{"indices":idx,"material":material,"attributes":attrs}]});
        if g.name == "Expression" {
            expression = nodes.len();
            let blink = buf.floats(verts.iter().map(|a| yup(a.blink)), true);
            let smile = buf.floats(verts.iter().map(|a| yup(a.smile)), true);
            mesh["primitives"][0]["targets"] = json!([{"POSITION":blink},{"POSITION":smile}]);
            mesh["weights"] = json!([0, 0]);
            mesh["extras"] = json!({"targetNames":["Blink","Smile"]});
        }
        for i in first_view..buf.views.len() {
            buf.views[i]["target"] = json!(if i == index_view { 34963 } else { 34962 });
        }
        roots.push(nodes.len());
        nodes.push(json!({"name":format!("{}_Mesh",g.name),"mesh":meshes.len(),"skin":0}));
        meshes.push(mesh);
    }
    let animations = tracks(model, &mut buf, expression);
    let image = buf.view(&model.atlas.png);
    let mut doc = json!({
    "asset":{"version":"2.0","generator":"sculta-character","extras":{"recipe":model.recipe}},
    "scene":0,"scenes":[{"name":model.recipe.name,"nodes":roots}],"nodes":nodes,"meshes":meshes,
    "skins":[{"name":"Humanoid","joints":(0..COUNT).collect::<Vec<_>>(),"skeleton":0,"inverseBindMatrices":inverse}],
    "materials":materials,"images":[{"bufferView":image,"mimeType":"image/png"}],"textures":[{"source":0,"sampler":0}],
    "samplers":[{"magFilter":9729,"minFilter":9729,"wrapS":33071,"wrapT":33071}],
    "accessors":buf.accessors,"bufferViews":buf.views,"buffers":[{"byteLength":buf.bin.len()}]
    });
    if !animations.is_empty() {
        doc["animations"] = json!(animations)
    }
    let mut json = serde_json::to_vec(&doc).expect("finite checked character");
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let size = 28 + json.len() + buf.bin.len();
    let mut out = Vec::with_capacity(size);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((size as u32).to_le_bytes());
    for (tag, bytes) in [(b"JSON", json), (b"BIN\0", buf.bin)] {
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(tag);
        out.extend(bytes);
    }
    out
}
