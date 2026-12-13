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
                    for (u, offset, len) in [(v.uv[0], t.x, t.w), (v.uv[1], t.y, t.h)] {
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
