use super::{workflow, Character, Clip, Detail, Hair, Recipe, NAMES};

#[test]
fn rig_bind_and_animated_extremes() {
    let model = Character::generate(Recipe::default()).unwrap();
    let rest = model.pose(None, 0.).transforms(&model.rig);
    let mut blends = 0;
    for a in model.groups.iter().flat_map(|g| &g.vertices) {
        assert!((a.posed(&rest, [0.; 2]) - a.p).len() < 1e-10);
        assert!(a.bind.0 < NAMES.len() && a.bind.1 < NAMES.len());
        assert!((0.0..=1.0).contains(&a.bind.2));
        if a.bind.2 > 0. && a.bind.2 < 1. {
            blends += 1;
        }
    }
    assert!(blends > 100);
    for &clip in &model.recipe.clips {
        let start = model.pose(Some(clip), 0.);
        let end = model.pose(Some(clip), 1.);
        assert_eq!(start.face, end.face);
        assert_eq!(
            start.rotation.map(|q| q.gltf()),
            end.rotation.map(|q| q.gltf())
        );
        assert!((start.lift - end.lift).len() < 1e-10);
        for frame in 0..=20 {
            let sample = model.pose(Some(clip), f64::from(frame) / 20.);
            let world = sample.transforms(&model.rig);
            let min = model
                .groups
                .iter()
                .find(|g| g.name == "Boots")
                .unwrap()
                .vertices
                .iter()
                .map(|a| a.posed(&world, sample.face).z)
                .fold(f64::INFINITY, f64::min);
            assert!(min.abs() < 1e-6, "{clip:?} {frame} foot height {min}");
        }
    }
    let wrist = 9;
    let wave = model.pose(Some(Clip::Wave), 0.5);
    let (q, t) = wave.transforms(&model.rig)[wrist];
    assert!((q.rot(model.rig[wrist].origin) + t).z > model.rig[3].origin.z);
    assert_eq!(wave.face[1], 1.);
    assert_eq!(model.pose(Some(Clip::Idle), 0.4).face[0], 1.);
}

#[test]
fn padded_tiles_and_custom_accessory() {
    for source in [
        include_str!("../examples/piper.json"),
        include_str!("../examples/rowan.json"),
    ] {
        let recipe: Recipe = serde_json::from_str(source).unwrap();
        let model = Character::generate(recipe).unwrap();
        assert!(model.atlas.passes > 0);
        let mut tiles = model.atlas.tiles.iter();
        for g in &model.groups {
            if g.charts.is_empty() {
                assert_eq!(g.name, "Chest_0");
                assert!(g.vertices.iter().all(|v| NAMES[v.bind.0] == "Chest"));
            }
            for c in &g.charts {
                let t = tiles.next().unwrap();
                for v in &g.vertices[c.range.clone()] {
                    for (u, offset, len) in [(t.uv(v.uv)[0], t.x, t.w), (t.uv(v.uv)[1], t.y, t.h)] {
                        assert!(
                            ((offset + 1) as f32..=(offset + len - 1) as f32).contains(&(u * 256.))
                        );
                    }
                }
            }
        }
        assert!(tiles.next().is_none());
    }
}

#[test]
fn preview_skips_layout_and_preserves_the_pose() {
    let recipe = Recipe {
        hair: Hair::Bald,
        clips: vec![],
        detail: Detail::Low,
        scarf: false,
        backpack: false,
        goggles: false,
        ..Recipe::default()
    };
    let (summary, preview) = workflow::execute(
        workflow::Request {
            image: true,
            size: 160,
            recipe: recipe.clone(),
            ..Default::default()
        },
        &[],
    )
    .unwrap();
    assert_eq!(summary["atlas"]["packing_passes"], 0);
    let full = Character::generate(recipe).unwrap();
    assert_eq!(
        preview.unwrap(),
        full.preview(None, 0., 160, "threequarter").unwrap()
    );
    assert!(!full.groups.iter().any(|g| g.name == "Hair"));
    let data = full.glb();
    let len = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
    let doc: serde_json::Value = serde_json::from_slice(&data[20..20 + len]).unwrap();
    assert!(doc.get("animations").is_none());
}

#[test]
fn rejects_ambiguous_and_invalid_inputs() {
    for source in [
        r#"{"clips":["wave","wave"]}"#,
        r##"{"skin":"#xyz"}"##,
        r##"{"extras":[{"bone":"Unknown","code":"m=box(1,1,1)","color":"#ffffff"}]}"##,
        r##"{"extras":[{"bone":"Head","code":"m=load(\"a.glb\")","color":"#ffffff"}]}"##,
    ] {
        let recipe = serde_json::from_str(source).unwrap();
        assert!(Character::generate(recipe).is_err());
    }
    let request = workflow::Request {
        preview: Some("same.png".into()),
        atlas: Some("same.png".into()),
        ..Default::default()
    };
    assert!(workflow::execute(request, &[])
        .unwrap_err()
        .contains("duplicate"));
}

#[test]
fn palette_recolors_and_mode_changes_match_fresh_exports() {
    let mut r = Recipe::default();
    let mut session = crate::Session::new(r.clone()).unwrap();
    let original = session.glb().unwrap().to_vec();
    let body = std::sync::Arc::clone(&session.model.groups[0]);
    r.texture = crate::TextureMode::Palette;
    // Equal swatches must still be independent after a cached dye edit.
    for dye in [r.accent.clone(), r.coat.clone()] {
        r.coat = dye;
        session.update(r.clone()).unwrap();
        assert!(session.glb().unwrap() == Character::generate(r.clone()).unwrap().glb());
        assert!(session.model.atlas.tiles.is_empty());
        assert_eq!(session.model.atlas.passes, 0);
        assert!(std::sync::Arc::ptr_eq(&body, &session.model.groups[0]));
    }
    r.texture = crate::TextureMode::Paintable;
    session.update(r).unwrap();
    assert!(session.glb().unwrap() == original);
}

#[test]
fn cached_revisions_match_fresh_exports() {
    use std::sync::Arc;
    let mut recipe = Recipe::default();
    let mut s = crate::Session::new(recipe.clone()).unwrap();
    let original = s.glb().unwrap().to_vec();
    let original_body = Arc::clone(&s.model.groups[0]);
    let original_tiles = Arc::clone(&s.model.atlas.tiles);
    let original_png = Arc::clone(&s.model.atlas.png);
    let original_motion = Arc::clone(&s.model.motion);
    for mask in 0..16 {
        let mut selection = recipe.clone();
        selection.clips = recipe
            .clips
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, c)| *c)
            .collect();
        if mask % 2 == 0 {
            selection.clips.reverse();
        }
        s.update(selection.clone()).unwrap();
        assert!(
            s.glb().unwrap() == Character::generate(selection).unwrap().glb(),
            "mask {mask}"
        );
    }
    assert!(s.glb().unwrap() == original);
    assert!(Arc::ptr_eq(&original_body, &s.model.groups[0]));
    assert!(Arc::ptr_eq(&original_png, &s.model.atlas.png));
    assert!(Arc::ptr_eq(&original_motion, &s.model.motion));
    recipe.coat = recipe.skin.clone();
    s.update(recipe.clone()).unwrap();
    assert!(s.model.atlas.png.is_empty());
    assert!(Arc::ptr_eq(&original_tiles, &s.model.atlas.tiles));
    assert!(Arc::ptr_eq(&original_body, &s.model.groups[0]));
    assert!(s.glb().unwrap() == Character::generate(recipe.clone()).unwrap().glb());
    let rowan: Recipe = serde_json::from_str(include_str!("../examples/rowan.json")).unwrap();
    for step in 0..13 {
        match step {
            0 => recipe.skin = "#807090".into(),
            1 => recipe.extras = rowan.extras.clone(),
            2 => recipe.extras[0].color = "#001122".into(),
            3 => recipe.extras[0].bone = "LeftHand".into(),
            4 => recipe.hair = Hair::Bald,
            5 => {
                recipe.goggles = false;
                recipe.scarf = false;
                recipe.backpack = false;
            }
            6 => {
                recipe.hair = Hair::Bun;
                recipe.backpack = true;
                recipe.scarf = true;
                recipe.eye_scale = 1.1;
                recipe.ears = crate::Ears::Human;
            }
            7 => recipe.head_scale = 0.91,
            8 => recipe.height = 1.92,
            9 => recipe.build = 1.24,
            10 => recipe.detail = Detail::Low,
            11 => recipe = rowan.clone(),
            _ => recipe = Recipe::default(),
        }
        s.update(recipe.clone()).unwrap();
        if step <= 6 {
            assert!(Arc::ptr_eq(&original_body, &s.model.groups[0]));
        }
        if step == 1 || step == 2 {
            assert!(Arc::ptr_eq(&original_tiles, &s.model.atlas.tiles));
        }
        if step == 7 {
            assert!(!Arc::ptr_eq(&original_motion, &s.model.motion));
        }
        let fresh = Character::generate(recipe.clone()).unwrap();
        assert!(s.glb().unwrap() == fresh.glb(), "step {step}");
        assert_eq!(
            s.joint_positions(Some(Clip::Run), 0.3).unwrap(),
            fresh.joint_positions(Some(Clip::Run), 0.3).unwrap()
        );
    }
    assert!(s.glb().unwrap() == original);
    assert!(s
        .update(Recipe {
            height: f64::NAN,
            ..recipe
        })
        .is_err());
    assert!(s.glb().unwrap() == original);
}

#[test]
fn preview_cache_refreshes_after_pose_color_and_shape_edits() {
    let mut recipe = Recipe {
        detail: Detail::Low,
        ..Default::default()
    };
    let mut session = crate::Session::new(recipe.clone()).unwrap();
    for i in 0..4 {
        match i {
            2 => recipe.iris = "#008844".into(),
            3 => recipe.hair = Hair::Crop,
            _ => {}
        }
        session.update(recipe.clone()).unwrap();
        let phase = i as f64 / 5.;
        let fresh = crate::Session::new(recipe.clone()).unwrap();
        let preview =
            |s: &crate::Session| s.preview(Some(Clip::Walk), phase, 144, "front").unwrap();
        let draft = |s: &crate::Session| s.draft(Some(Clip::Walk), phase, 144, "portrait").unwrap();
        assert!(preview(&session) == preview(&fresh));
        assert!(draft(&session) == draft(&fresh));
        assert!(session.model.atlas.tiles.is_empty());
    }
}

fn policy() -> crate::Check {
    crate::Check {
        role: crate::Role::PlayableCharacter,
        max_triangles: None,
        max_meshes: None,
        repair: false,
    }
}

#[test]
fn v1_contract_matches_actual_keyframes_and_survives_cached_edits() {
    use serde_json::{json, Value};
    use std::sync::Arc;
    let mut recipe = Recipe {
        clips: Clip::ALL.to_vec(),
        detail: Detail::Low,
        ..Default::default()
    };
    let mut session = crate::Session::new(recipe.clone()).unwrap();
    let mut original_legs = None;
    for step in 0..5 {
        match step {
            1 => recipe.expressive = true,
            2 => recipe.backpack = false,
            3 => {
                recipe.hair = Hair::Crop;
                recipe.scarf = false;
            }
            4 => recipe.expressive = false,
            _ => (),
        }
        session.update(recipe.clone()).unwrap();
        let result = session.check(policy()).unwrap();
        assert_eq!(result["issues"], json!([]));
        assert_eq!(result["frames_checked"], 279);
        let bytes = session.glb().unwrap();
        let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let doc: Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
        let rig = &doc["asset"]["extras"]["rig"];
        assert_eq!(rig["version"], 1);
        assert_eq!(rig["sockets"]["grip_right"]["bone"], "RightHand");
        assert_eq!(rig["sockets"]["back"]["bone"], "Chest");
        assert_eq!(rig["legs"]["left"], json!(&NAMES[10..14]));
        assert_eq!(doc["animations"].as_array().unwrap().len(), 7);
        assert_eq!(doc["skins"][0]["joints"].as_array().unwrap().len(), 22);
        let morphs: Vec<_> = doc["meshes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["extras"].get("targetNames"))
            .collect();
        assert_eq!(morphs.len(), if step == 1 || step == 2 { 3 } else { 1 });
        assert_eq!(*morphs[0], json!(["Blink", "Smile"]));
        for a in doc["animations"].as_array().unwrap() {
            let name = a["name"].as_str().unwrap();
            assert_eq!(a["extras"], rig["clips"][name]);
            assert_eq!(
                a["extras"]["loop"],
                matches!(name, "walk" | "run" | "wave" | "idle")
            );
            assert_eq!(a["extras"]["hold"], name == "death");
            for channel in a["channels"].as_array().unwrap() {
                if channel["target"]["path"] == "translation" {
                    assert_eq!(channel["target"]["node"], 1);
                }
            }
        }
        let model = &session.model;
        for c in [Clip::Walk, Clip::Run] {
            let track = model.track(c);
            for (side, name) in ["left", "right"].into_iter().enumerate() {
                let intervals = track.metadata["contacts"][name].as_array().unwrap();
                assert!(!intervals.is_empty());
                for (i, p) in track.frames.iter().enumerate() {
                    let phase = i as f64 / (track.frames.len() - 1) as f64;
                    let on_floor = model.sole_heights(p)[side].abs() <= 0.01;
                    assert_eq!(
                        on_floor,
                        intervals
                            .iter()
                            .any(|pair| pair[0].as_f64().unwrap() <= phase
                                && phase <= pair[1].as_f64().unwrap())
                    );
                }
            }
        }
        let legs = model.joint_positions(Some(Clip::Run), 0.22).unwrap()[10..14].to_vec();
        assert_eq!(&legs, original_legs.get_or_insert(legs.clone()));
        for frame in &model.track(Clip::Death).frames {
            let world = frame.transforms(&model.rig);
            let mut floor = f64::INFINITY;
            for g in &model.groups {
                for a in &g.vertices {
                    floor = floor.min(a.posed(&world, frame.weights(g.morph)).z);
                }
            }
            assert!(floor.abs() < 1e-8, "fall height {floor}");
        }
        assert_eq!(
            session.glb().unwrap(),
            Character::generate(recipe.clone()).unwrap().glb()
        );
    }
    let cached = Arc::clone(&session.model.verification);
    recipe.coat = "#000102".to_owned();
    session.update(recipe.clone()).unwrap();
    assert!(Arc::ptr_eq(&session.model.verification, &cached));
    recipe.clips.pop();
    session.update(recipe).unwrap();
    assert!(!Arc::ptr_eq(&session.model.verification, &cached));
    assert_eq!(session.check(policy()).unwrap()["ok"], false);
}

#[test]
fn checks_reject_bad_bindings_misplaced_extras_and_invalid_joint_order() {
    use std::sync::Arc;
    let mut s = crate::Session::new(Recipe::default()).unwrap();
    Arc::get_mut(&mut s.model.groups[0]).unwrap().vertices[0]
        .bind
        .2 = f64::NAN;
    assert_eq!(
        s.check(policy()).unwrap()["issues"][1]["code"],
        "INVALID_SKIN"
    );
    let mut s = crate::Session::new(Recipe::default()).unwrap();
    s.model.rig[10].parent = 500;
    assert_eq!(
        s.check(policy()).unwrap()["issues"][1]["code"],
        "INVALID_JOINT"
    );
    let mut recipe = Recipe {
        clips: vec![Clip::Idle],
        ..Default::default()
    };
    recipe.extras.push(crate::Accessory {
        bone: "back".into(),
        code: "tag = box(0.02,0.02,0.02)".into(),
        color: "#102030".into(),
    });
    let mut s = crate::Session::new(recipe.clone()).unwrap();
    let back = |s: &crate::Session| s.model.groups.last().unwrap().vertices[0].p.y;
    let with_pack = back(&s);
    recipe.backpack = false;
    s.update(recipe.clone()).unwrap();
    assert!(back(&s) < with_pack - 0.1);
    assert!(s.glb().unwrap() == Character::generate(recipe.clone()).unwrap().glb());
    recipe.extras[0].bone = "grip_right".into();
    recipe.extras[0].code += " | move(0,0,-2)";
    s.update(recipe).unwrap();
    let result = s
        .check(crate::Check {
            role: crate::Role::OutpostNpc,
            ..policy()
        })
        .unwrap();
    assert_eq!(result["issues"][0]["code"], "EXTRA_BELOW_FLOOR");
    assert_eq!(result["issues"][0]["field"], "extras[0]");
}
