//! The exporter, local checks and agent tools all read the same sampled motion.
use crate::{
    glb::yup,
    rig::{shape, Rig, CHEST},
    v, Character, Clip, Pose, Recipe, NAMES, V,
};
use serde_json::{json, Value};

pub(crate) const SOCKETS: [&str; 3] = ["grip_right", "grip_left", "back"];

/// Return a bone and bind-space origin, in the generator's Z-up metres.
/// The two palm centres match anatomy::hand. Back clears the optional satchel.
pub(crate) fn anchor(name: &str, r: &Recipe, rig: &Rig) -> Option<(usize, V)> {
    let (bone, point) = match name {
        "grip_right" => (17, v(-0.468, -0.034, 0.817)),
        "grip_left" => (9, v(0.468, -0.034, 0.817)),
        "back" => (CHEST, v(0., if r.backpack { 0.38 } else { 0.18 }, 1.226)),
        _ => {
            return NAMES
                .iter()
                .position(|n| *n == name)
                .map(|i| (i, rig[i].origin))
        }
    };
    Some((bone, shape(point, r)))
}

pub(crate) struct Track {
    pub frames: Vec<Pose>,
    pub metadata: Value,
}

impl Character {
    pub(crate) fn track(&self, clip: Clip) -> &Track {
        self.motion[clip as usize].get_or_init(|| {
            let n = (clip.duration() * 30.).round() as usize;
            let frames: Vec<_> = (0..=n)
                .map(|i| self.pose(Some(clip), i as f64 / n as f64))
                .collect();
            let mut metadata = json!({"duration":clip.duration(),"loop":clip.loops(),
                "hold":clip==Clip::Death, "in_place":true});
            if matches!(clip, Clip::Walk | Clip::Run) {
                let heights: Vec<_> = frames.iter().map(|p| self.sole_heights(p)).collect();
                // Sampled near-floor windows, split at the loop seam. These
                // indicate vertical contact, not world-space foot locking.
                for (side, name) in ["left", "right"].into_iter().enumerate() {
                    let mut windows = Vec::new();
                    let mut start = None;
                    for (i, pair) in heights.iter().enumerate() {
                        let touching = pair[side].abs() <= 0.01;
                        if touching {
                            start.get_or_insert(i);
                        }
                        if !touching || i == n {
                            if let Some(first) = start.take() {
                                let last = if touching { i } else { i - 1 };
                                windows.push([first as f64 / n as f64, last as f64 / n as f64]);
                            }
                        }
                    }
                    metadata["contacts"][name] = json!(windows);
                }
            }
            Track { frames, metadata }
        })
    }

    pub(crate) fn sole_heights(&self, pose: &Pose) -> [f64; 2] {
        let world = pose.transforms(&self.rig);
        let mut heights = [f64::INFINITY; 2];
        for a in self
            .groups
            .iter()
            .filter(|g| g.name == "Boots")
            .flat_map(|g| &g.vertices)
            .filter(|a| a.p.z == 0.)
        {
            let side = usize::from(a.p.x < 0.);
            heights[side] = heights[side].min(a.posed(&world, pose.face).z);
        }
        heights
    }

    /// Machine-readable rig contract embedded alongside the recipe in every GLB.
    pub fn rig_info(&self) -> Value {
        let mut clips = json!({});
        for &clip in &self.recipe.clips {
            let key = json!(clip);
            clips[key.as_str().expect("clip name")] = self.track(clip).metadata.clone();
        }
        let mut sockets = json!({});
        for name in SOCKETS {
            let (i, origin) = anchor(name, &self.recipe, &self.rig).expect("known socket");
            sockets[name] = json!({"bone":NAMES[i],"translation":yup(origin - self.rig[i].origin),
                "rotation":[0,0,0,1]});
        }
        json!({"version":1,"units":"m","up":"+Y","forward":"+Z","sockets":sockets,
            "clips":clips,"legs":{"left":&NAMES[10..14],"right":&NAMES[18..22]}})
    }
}
