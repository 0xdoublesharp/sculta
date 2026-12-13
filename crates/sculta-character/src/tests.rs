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
