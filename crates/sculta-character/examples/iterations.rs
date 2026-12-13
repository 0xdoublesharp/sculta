//! Run in release mode. Times include recipe updates, exclude disk and agent transport.
use sculta_character::{Character, Clip, Recipe, Session};
use std::{hint::black_box, time::Instant};

fn measure<T>(f: impl FnOnce() -> T) -> (f64, T) {
    let t = Instant::now();
    let value = black_box(f());
    (t.elapsed().as_secs_f64() * 1e3, value)
}

fn median(samples: &mut [f64]) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

fn compare(base: &Recipe, round: usize) -> Result<(), String> {
    let mut model = Session::new(base.clone())?;
    model.glb()?;
    let mut fresh = vec![];
    let mut cached = vec![];
    let mut full = vec![];
    let mut draft = vec![];
    let mut pose = vec![];
    let mut paint = vec![];
    let mut hair = vec![];
    let mut changed = Session::new(base.clone())?;
    for k in 0..17 {
        let mut recipe = base.clone();
        let mask = (k + 13) % 15 + 1;
        recipe.clips = base
            .clips
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, c)| *c)
            .collect();
        let mut reference = vec![];
        let mut timing = [0.; 2];
        for j in 0..2 {
            let i = (j + k + round) % 2;
            timing[i] = if i == 0 {
                let (elapsed, result) =
                    measure(|| Character::generate(recipe.clone()).map(|c| c.glb()));
                reference = result?;
                elapsed
            } else {
                let (elapsed, result) = measure(|| {
                    model.update(recipe.clone())?;
                    model.glb().map(|bytes| bytes.len())
                });
                result?;
                elapsed
            };
        }
        if reference != model.glb()? {
            return Err(format!("clip selection {mask} differed"));
        }
        let phase = k as f64 / 17.;
        let (render, png) = measure(|| model.draft(Some(Clip::Run), phase, 256, "threequarter"));
        black_box(png?);
        let (check, xyz) = measure(|| model.joint_positions(Some(Clip::Run), phase));
        black_box(xyz?);
        let mut edit = changed.recipe().clone();
        edit.coat = format!("#1122{k:02x}");
        let (recolor, ok) = measure(|| changed.update(edit));
        ok?;
        let mut edit = changed.recipe().clone();
        edit.hair = if k % 2 == 0 {
            sculta_character::Hair::Crop
        } else {
            base.hair
        };
        let (restyle, ok) = measure(|| changed.update(edit));
        ok?;
        let (build, all) = measure(|| Character::generate(base.clone()).map(|c| c.glb()));
        black_box(all?);
        if k >= 2 {
            fresh.push(timing[0]);
            cached.push(timing[1]);
            draft.push(render);
            pose.push(check);
            paint.push(recolor);
            hair.push(restyle);
            full.push(build);
        }
    }
    let cold = median(&mut fresh);
    let warm = median(&mut cached);
    println!("{} round {} median ms, 15 byte-checked selections: fresh {:.4}, session {:.4} ({:.2}x), four-clip build {:.4}, draft256 {:.4}, run joints {:.5}, color edit {:.5}, hair edit {:.4}",
        base.name,round+1,cold,warm,cold/warm,median(&mut full),median(&mut draft),median(&mut pose),median(&mut paint),median(&mut hair));
    Ok(())
}

fn main() -> Result<(), String> {
    for src in [include_str!("piper.json"), include_str!("rowan.json")] {
        let recipe = serde_json::from_str(src).map_err(|e| e.to_string())?;
        for round in 0..2 {
            compare(&recipe, round)?;
        }
    }
    Ok(())
}
