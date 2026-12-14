use super::{array, binding, decode, motion, Asset, Context, Source};
use glam::Quat;
use serde_json::{json, Value};

fn ctx() -> Context<'static> {
    Context {
        roots: &[],
        inputs: Default::default(),
    }
}
fn generated() -> Asset {
    ctx()
        .load(decode(json!({"recipe":{"detail":"low","expressive":true}})).unwrap())
        .unwrap()
}
fn lightweight() -> Asset {
    ctx()
        .load(Source::Pipe {
            pipe: "body = sphere(0.6,segs=16) | scale(0.4,0.65,1)".into(),
        })
        .unwrap()
}

#[test]
fn clip_edit_preserves_texture_skin_and_binary_prefix() {
    let mut m = generated();
    let doc = m.doc.clone();
    let data = m.bin.clone();
    motion::author(
        &mut m,
        decode(json!({"name":"wink","duration":1,"tracks":[
            {"path":"weights","node":"Expression_Mesh","keys":[[0,0,0],[0.5,1,0.5],[1,0,1]]},
            {"path":"rotation","node":"Head","keys":[[0,0,0,0],[1,10,15,0]]}
        ]}))
        .unwrap(),
    )
    .unwrap();
    let r = Asset::parse(&m.encode().unwrap()).unwrap();
    assert!(r.bin.starts_with(&data));
    for key in [
        "skins",
        "meshes",
        "nodes",
        "textures",
        "images",
        "materials",
    ] {
        assert_eq!(doc[key], r.doc[key]);
    }
    for (i, a) in array(&doc, "animations").unwrap().iter().enumerate() {
        assert_eq!(a, &r.doc["animations"][i]);
    }
    let wink = r.animation("wink").unwrap();
    let mut sample = vec![];
    wink.channels[&(r.node("Expression_Mesh").unwrap(), motion::Path::Weights)].sample(
        motion::Path::Weights,
        0.25,
        &mut sample,
    );
    assert_eq!(sample, [0.5, 0.25]);
    assert_eq!(
        r.doc["asset"]["extras"]["rig"]["clips"]["wink"]["loop"],
        false
    );
    assert_eq!(
        r.doc["asset"]["extras"]["rig"]["clips"]["wink"]["in_place"],
        true
    );
    assert_eq!(
        r.doc["asset"]["extras"]["rig"]["clips"]["run"],
        doc["asset"]["extras"]["rig"]["clips"]["run"]
    );
    let mut moved = r;
    motion::author(
        &mut moved,
        decode(json!({"name":"travel","duration":1,"tracks":[
            {"path":"translation","node":"Root","keys":[[0,0,0,0],[1,0,0,2]]}
        ]}))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        moved.doc["asset"]["extras"]["rig"]["clips"]["travel"]["in_place"],
        false
    );
}

#[test]
fn four_weight_fit_preserves_a_textured_static_mesh() {
    let mut m = generated();
    let original = m.bin.clone();
    let images = m.doc["images"].clone();
    let mut nodes = vec![];
    for (i, mesh) in m.doc["meshes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        nodes.push(json!({"name":format!("Part{i}"),"mesh":i}));
        for p in mesh["primitives"].as_array_mut().unwrap() {
            let a = p["attributes"].as_object_mut().unwrap();
            a.remove("WEIGHTS_0");
            a.remove("JOINTS_0");
        }
    }
    m.doc["asset"] = json!({"version":"2.0"});
    m.doc["scenes"][0]["nodes"] = json!((0..nodes.len()).collect::<Vec<usize>>());
    m.doc["nodes"] = json!(nodes);
    for k in ["skins", "animations"] {
        m.doc.as_object_mut().unwrap().remove(k);
    }
    let report = binding::fit(
        &mut m,
        decode(json!({"template":"humanoid","iterations":2})).unwrap(),
    )
    .unwrap();
    assert!(report["welded"].as_u64().unwrap() < report["vertices"].as_u64().unwrap());
    assert!(m.bin.starts_with(&original));
    assert_eq!(m.doc["images"], images);
    assert_eq!(array(&m.doc["skins"][0], "joints").unwrap().len(), 22);
    let mut smooth = 0;
    for mesh in array(&m.doc, "meshes").unwrap() {
        for p in array(mesh, "primitives").unwrap() {
            let a = &p["attributes"];
            let weights = m.read_floats(&a["WEIGHTS_0"], "VEC4", 4).unwrap();
            let (_, ids) = m.rows(&a["JOINTS_0"], "VEC4", 4, &[5123]).unwrap();
            for (w, row) in weights.as_chunks::<4>().0.iter().zip(ids) {
                assert!((w.iter().sum::<f32>() - 1.).abs() < 1e-5);
                assert!(w.iter().all(|x| (0.0..=1.).contains(x)));
                assert!(row
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|v| u16::from_le_bytes(*v) < 22));
                if w[1] > 0.05 {
                    smooth += 1;
                }
            }
        }
    }
    assert!(smooth > 50);
    assert!(binding::fit(&mut m, decode(json!({"template":"winged"})).unwrap()).is_err());
}

#[test]
fn custom_skeleton_and_non_identity_rest_retarget() {
    let mut m = lightweight();
    let rig = json!({"joints":[{"name":"Origin","position":[0.5,0,0.5]},
        {"name":"Fin","parent":"Origin","position":[0.5,0.4,0.5]},
        {"name":"Tip","parent":"Fin","position":[0.5,0.9,0.5]}]});
    binding::fit(&mut m, decode(rig).unwrap()).unwrap();
    let parent = m.node("Origin").unwrap();
    let fin = m.node("Fin").unwrap();
    let base = Quat::from_rotation_y(0.67);
    let bind = Quat::from_rotation_x(-0.24);
    m.doc["nodes"][parent]["rotation"] = json!(base.to_array());
    m.doc["nodes"][fin]["rotation"] = json!(bind.to_array());
    let transfer = json!({"source":{"recipe":{"detail":"low","clips":["wave"]}},"clip":"wave","name":"fan","map":{"LeftUpperArm":"Fin"}});
    motion::transfer(&mut m, decode(transfer).unwrap(), &mut ctx()).unwrap();
    let fan = m.animation("fan").unwrap();
    let mut values = vec![];
    fan.channels[&(fin, motion::Path::Rotation)].sample(motion::Path::Rotation, 1., &mut values);
    let source = generated();
    let wave = source.animation("wave").unwrap();
    let mut expected = Quat::IDENTITY;
    for name in ["Chest", "LeftUpperArm"] {
        let mut q = vec![];
        wave.channels[&(source.node(name).unwrap(), motion::Path::Rotation)].sample(
            motion::Path::Rotation,
            1.,
            &mut q,
        );
        expected *= Quat::from_slice(&q);
    }
    let delta = base * Quat::from_slice(&values) * (base * bind).inverse();
    assert!(expected.dot(delta).abs() > 0.99999);
    assert_eq!(fan.channels.len(), 1);
}

#[test]
fn malformed_primitives_are_rejected_before_scene_composition() {
    for bad in [
        json!(17),
        json!({"attributes":[]}),
        json!({"attributes":{}}),
    ] {
        let mut m = lightweight();
        m.doc["meshes"][0]["primitives"][0] = bad;
        assert!(Asset::parse(&m.encode().unwrap()).is_err());
    }
}

#[test]
fn invalid_sources_and_curves_fail_cleanly() {
    let bytes = lightweight().encode().unwrap();
    for end in [0, 1, 8, 18, bytes.len() - 1] {
        assert!(Asset::parse(&bytes[..end]).is_err());
    }
    let mut fixture = lightweight();
    fixture.doc["accessors"][0]["count"] = json!(4294967295u32);
    assert!(fixture.rows(&json!(0), "VEC3", 3, &[5126]).is_err());
    let mut m = generated();
    let valid = json!({"name":"test","duration":1,"loop":true,"tracks":[{"path":"rotation","node":"Head","keys":[[0,0,0,0],[1,0,0,0]]}]});
    for (pointer, val) in [
        ("/tracks/0/node", json!("missing")),
        ("/tracks/0/keys/0/0", json!(1)),
        ("/tracks/0/keys/1/1", json!(17)),
        ("/tracks/0/keys/1", json!([1, 2])),
        ("/name", json!("wave")),
        ("/duration", json!(0)),
    ] {
        let mut bad: Value = valid.clone();
        *bad.pointer_mut(pointer).unwrap() = val;
        assert!(
            motion::author(&mut m, decode(bad).unwrap()).is_err(),
            "{pointer}"
        );
    }
    m.push("nodes", json!({"name":"Head"}));
    let transfer =
        json!({"source":{"recipe":{"detail":"low","clips":["wave"]}},"clip":"wave","name":"greet"});
    assert!(
        motion::transfer(&mut m, decode(transfer).unwrap(), &mut ctx())
            .unwrap_err()
            .contains("ambiguous node Head")
    );
    for name in ["quadruped", "winged"] {
        let mut model = lightweight();
        binding::fit(&mut model, decode(json!({"template":name})).unwrap()).unwrap();
        assert!(model.node("TailTip").is_ok());
        assert_eq!(model.node("RightWing").is_ok(), name == "winged");
    }
}
