//! Write final vertices, joints and animation tracks together. Passing the
//! result back through the static Sculta exporter would lose its bindings.
use super::{
    rig::{Morph, COUNT, HIPS, NAMES},
    Character, V,
};
use serde_json::{json, Value};

#[derive(Clone, Default)]
struct Buffer {
    base: usize,
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}
pub(crate) fn yup(p: V) -> [f32; 3] {
    [p.x as f32, p.z as f32, -p.y as f32]
}
impl Buffer {
    fn view(&mut self, bytes: &[u8]) -> usize {
        let start = self.bin.len();
        self.bin.extend_from_slice(bytes);
        self.finish_view(start)
    }
    fn finish_view(&mut self, start: usize) -> usize {
        let i = self.views.len();
        self.views.push(
            json!({"buffer":0,"byteOffset":self.base+start,"byteLength":self.bin.len()-start}),
        );
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        i
    }
    fn push(&mut self, data: &[u8], count: usize, kind: &str, ty: u32) -> usize {
        let view = self.view(data);
        self.accessor(view, count, kind, ty)
    }
    fn accessor(&mut self, view: usize, count: usize, kind: &str, ty: u32) -> usize {
        let i = self.accessors.len();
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
        let start = self.bin.len();
        self.bin.reserve(src.size_hint().0 * N * 4);
        for row in src {
            for (i, x) in row.iter().enumerate() {
                if bounds {
                    min[i] = min[i].min(*x);
                    max[i] = max[i].max(*x);
                }
                self.bin.extend_from_slice(&x.to_le_bytes());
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
        let count = (self.bin.len() - start) / (4 * N);
        let view = self.finish_view(start);
        let idx = self.accessor(view, count, kind, 5126);
        if bounds {
            self.accessors[idx]["min"] = json!(min.as_slice());
            self.accessors[idx]["max"] = json!(max.as_slice());
        }
        idx
    }
}
fn tracks(model: &Character, buf: &mut Buffer, morphs: &[(usize, Morph)]) -> Vec<Value> {
    model
        .recipe
        .clips
        .iter()
        .map(|&clip| {
            let track = model.track(clip);
            let frames = &track.frames;
            let n = frames.len() - 1;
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
            for &(node, morph) in morphs {
                if frames.iter().all(|p| p.weights(Some(morph)) == [0., 0.]) {
                    continue;
                }
                add(
                    node,
                    "weights",
                    buf.floats(
                        frames
                            .iter()
                            .flat_map(|p| p.weights(Some(morph)).map(|x| [x])),
                        false,
                    ),
                );
            }
            json!({"name":clip,"channels":channels,"samplers":samplers,"extras":track.metadata})
        })
        .collect()
}

// All buffer views preceding the first animation are independent of clip
// selection. Keep the binary prefix separate so a new GLB copies it once.
pub(crate) struct Prepared {
    prefix: Vec<u8>,
    metadata: Buffer,
    nodes: Vec<Value>,
    roots: Vec<usize>,
    meshes: Vec<Value>,
    materials: Vec<Value>,
    morphs: Vec<(usize, Morph)>,
    inverse: usize,
}

impl Prepared {
    pub fn new(model: &Character) -> Self {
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
        let mut morphs = Vec::new();
        let mut materials = vec![
            json!({"name":"Paint","pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicFactor":0,"roughnessFactor":0.71}}),
        ];
        let mut tiles = model.atlas.tiles.iter();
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
                let [r, g, b] = crate::rgb(verts[0].color.resolve(&model.palette)).map(|s| {
                    if s <= 0.04045 {
                        s / 12.92
                    } else {
                        ((s + 0.055) / 1.055).powf(2.4)
                    }
                });

                material = materials.len();
                materials.push(json!({"pbrMetallicRoughness":{"baseColorFactor":[r,g,b,1.],"metallicFactor":0,"roughnessFactor":0.68}}));
            } else {
                // Keep the original UVs on shared parts so changing another part's
                // packing never applies the atlas transform twice.
                let uv = g
                    .charts
                    .iter()
                    .zip(tiles.by_ref().take(g.charts.len()))
                    .flat_map(|(chart, tile)| {
                        verts[chart.range.clone()]
                            .iter()
                            .map(move |v| tile.uv(v.uv))
                    });
                attrs["TEXCOORD_0"] = json!(buf.floats(uv, false));
            }
            let mut mesh = json!({"name":g.name,"primitives":[{"indices":idx,"material":material,"attributes":attrs}]});
            if let Some(morph) = g.morph {
                morphs.push((nodes.len(), morph));
                mesh["primitives"][0]["targets"] = json!([0,1].map(|idx|
                    json!({"POSITION":buf.floats(verts.iter().map(|a| yup(a.delta[idx])), true)})));
                mesh["weights"] = json!([0, 0]);
                mesh["extras"] = json!({"targetNames":morph.names()});
            }
            for i in first_view..buf.views.len() {
                buf.views[i]["target"] = json!(if i == index_view { 34963 } else { 34962 });
            }
            roots.push(nodes.len());
            nodes.push(json!({"name":format!("{}_Mesh",g.name),"mesh":meshes.len(),"skin":0}));
            meshes.push(mesh);
        }
        let prefix = std::mem::take(&mut buf.bin);
        buf.base = prefix.len();
        Self {
            prefix,
            metadata: buf,
            nodes,
            roots,
            meshes,
            materials,
            morphs,
            inverse,
        }
    }

    pub fn export(&self, model: &Character) -> Vec<u8> {
        let Self {
            prefix,
            metadata,
            nodes,
            roots,
            meshes,
            materials,
            morphs,
            inverse,
        } = self;
        let mut buf = metadata.clone();
        let animations = tracks(model, &mut buf, morphs);
        let image = buf.view(&model.atlas.png);
        let mut doc = json!({
        "asset":{"version":"2.0","generator":"sculta-character","extras":{"recipe":model.recipe,"rig":model.rig_info()}},
        "scene":0,"scenes":[{"name":model.recipe.name,"nodes":roots}],"nodes":nodes,"meshes":meshes,
        "skins":[{"name":"Humanoid","joints":(0..COUNT).collect::<Vec<_>>(),"skeleton":0,"inverseBindMatrices":inverse}],
        "materials":materials,"images":[{"bufferView":image,"mimeType":"image/png"}],"textures":[{"source":0,"sampler":0}],
        "samplers":[{"magFilter":9729,"minFilter":9729,"wrapS":33071,"wrapT":33071}],
        "buffers":[{"byteLength":buf.base+buf.bin.len()}]
        });
        doc["accessors"] = Value::Array(buf.accessors);
        doc["bufferViews"] = Value::Array(buf.views);
        if !animations.is_empty() {
            doc["animations"] = Value::Array(animations)
        }
        let mut json = serde_json::to_vec(&doc).expect("finite checked character");
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let size = 28 + json.len() + buf.base + buf.bin.len();
        let mut out = Vec::with_capacity(size);
        out.extend(b"glTF");
        out.extend(2u32.to_le_bytes());
        out.extend((size as u32).to_le_bytes());
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(json);
        out.extend(((buf.base + buf.bin.len()) as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend_from_slice(prefix);
        out.extend(buf.bin);
        out
    }
}
