//! Local acceptance checks. A pass describes the generated asset only.
//! The consumer still has to test the imported skin and runtime controller.
use crate::{
    rig::{Morph, COUNT, HEAD},
    Character, Clip, Detail, Session, NAMES,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub(crate) struct Verification {
    frames: usize,
    issues: Vec<Value>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    OutpostNpc,
    PlayableCharacter,
}

impl Role {
    pub fn required(self) -> &'static [Clip] {
        use Clip::*;
        match self {
            Self::OutpostNpc => &[Idle],
            Self::PlayableCharacter => &[Idle, Walk, Run, Attack, Hit, Death],
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub role: Role,
    pub max_triangles: Option<usize>,
    pub max_meshes: Option<usize>,
    #[serde(default)]
    pub repair: bool,
}

impl Check {
    pub(crate) fn validate(self) -> Result<(), String> {
        if self.max_triangles == Some(0) || self.max_meshes == Some(0) {
            return Err("character budgets must be positive".into());
        }
        Ok(())
    }
}

impl Session {
    /// Stage only additive clip repairs and an explicitly budgeted detail
    /// reduction. Never commit a partial repair, including an impossible budget.
    pub fn check(&mut self, policy: Check) -> Result<Value, String> {
        policy.validate()?;
        let mut recipe = self.recipe().clone();
        let mut patch = json!({});
        let mut issues = Vec::new();
        let missing: Vec<_> = policy
            .role
            .required()
            .iter()
            .copied()
            .filter(|c| !recipe.clips.contains(c))
            .collect();
        if !missing.is_empty() {
            recipe.clips.extend(&missing);
            patch["clips"] = json!(recipe.clips);
            issues.push(json!({"code":"MISSING_CLIPS","field":"clips","missing":missing}));
        }
        if let Some(limit) = policy.max_meshes {
            if self.model.groups.len() > limit {
                issues.push(
                    json!({"code":"MESH_BUDGET","actual":self.model.groups.len(),"limit":limit,
                    "hint":"Review optional parts or extras. Repairs never remove them."}),
                );
            }
        }
        let mut candidate = None;
        if let Some(limit) = policy.max_triangles {
            if self.model.triangles() > limit {
                let mut smallest = self.model.triangles();
                let lower: &[Detail] = match recipe.detail {
                    Detail::High => &[Detail::Standard, Detail::Low],
                    Detail::Standard => &[Detail::Low],
                    Detail::Low => &[],
                };
                for &detail in lower {
                    recipe.detail = detail;
                    let trial = self.revised(recipe.clone())?;
                    smallest = trial.model.triangles();
                    if smallest <= limit {
                        patch["detail"] = json!(detail);
                        candidate = Some(trial);
                        break;
                    }
                }
                issues.push(
                    json!({"code":"TRIANGLE_BUDGET","field":"detail","limit":limit,
                    "actual":self.model.triangles(),"lowest_tested":smallest}),
                );
            }
        }
        if policy.repair && patch != json!({}) {
            let mut trial = match candidate {
                Some(trial) => trial,
                None => {
                    // A failed budget search must never implicitly lower detail.
                    recipe.detail = self.recipe().detail;
                    self.revised(recipe)?
                }
            };
            let mut report = trial.check(Check {
                repair: false,
                ..policy
            })?;
            if report["ok"] == true {
                report["applied"] = patch;
                report["resolved"] = json!(issues);
                *self = trial;
                return Ok(report);
            }
            // Report against the unchanged input, including any problems
            // exposed only when previewing the proposed repair.
            issues.push(json!({"code":"REPAIR_BLOCKED","remaining":report["issues"]}));
        }
        let model = &self.model;
        // Policy and appearance can change without invalidating the geometry.
        let verification = model.verification.get_or_init(|| {
            let mut issues = Vec::new();
            let frames = model.verify(&mut issues);
            Verification { frames, issues }
        });
        issues.extend_from_slice(&verification.issues);
        let rig = verification.issues.is_empty().then(|| model.rig_info());
        Ok(
            json!({"ok":issues.is_empty(),"role":policy.role,"scope":"generated_character",
            "engine":"untested","issues":issues,"patch":patch,"applied":{},
            "frames_checked":verification.frames,"triangles":model.triangles(),"meshes":model.groups.len(),
            "rig":rig}),
        )
    }
}

impl Character {
    fn verify(&self, issues: &mut Vec<Value>) -> usize {
        // Enforce the v1 hierarchy independently of the rig generator.
        const PARENTS: [usize; COUNT] = [
            0, 0, 1, 2, 3, 4, 3, 6, 7, 8, 1, 10, 11, 12, 3, 14, 15, 16, 1, 18, 19, 20,
        ];
        for (i, joint) in self.rig.iter().enumerate() {
            if joint.parent != PARENTS[i]
                || !joint.origin.is_finite()
                || (i != 0 && (joint.origin - self.rig[joint.parent].origin).len_sq() < 1e-12)
            {
                issues.push(json!({"code":"INVALID_JOINT","bone":NAMES[i]}));
                return 0;
            }
        }
        let rest = self.pose(None, 0.).transforms(&self.rig);
        for g in &self.groups {
            for (i, a) in g.vertices.iter().enumerate() {
                let b = a.bind;
                // The two exported weights are (1-k, k). Validate before indexing.
                if b.0 >= COUNT
                    || b.1 >= COUNT
                    || !(0. ..=1.).contains(&b.2)
                    || !a.p.is_finite()
                    || !a.delta[0].is_finite()
                    || !a.delta[1].is_finite()
                    || (a.posed(&rest, [0.; 2]) - a.p).len_sq() > 1e-12
                {
                    issues.push(json!({"code":"INVALID_SKIN","mesh":g.name,"vertex":i}));
                    return 0;
                }
            }
        }
        let mut checked = 0;
        for &clip in &self.recipe.clips {
            let frames = &self.track(clip).frames;
            let first = &frames[0];
            let last = &frames[frames.len() - 1];
            let morphs = [Morph::Face, Morph::Braids, Morph::Scarf].map(Some);
            let matches_end = |p: &crate::Pose| {
                p.lift == last.lift
                    && p.rotation.map(|q| q.gltf()) == last.rotation.map(|q| q.gltf())
                    && morphs
                        .iter()
                        .all(|&kind| p.weights(kind) == last.weights(kind))
            };
            if clip.loops() && !matches_end(first) {
                issues.push(json!({"code":"LOOP_SEAM","clip":clip}));
            }
            let mut min_extra = vec![None; self.recipe.extras.len()];
            let mut max_travel = 0.0f64;
            let start = first.transforms(&self.rig);
            let mut contact = [false; 2];
            for (i, pose) in frames.iter().enumerate() {
                checked += 1;
                if !pose.lift.is_finite()
                    || pose
                        .rotation
                        .iter()
                        .any(|q| !(0.99999..=1.00001).contains(&(q.0.len_sq() + q.1 * q.1)))
                    || morphs
                        .iter()
                        .flat_map(|&m| pose.weights(m))
                        .any(|w| !(0.0..=1.0).contains(&w))
                {
                    issues.push(json!({"code":"INVALID_POSE","clip":clip,"frame":i}));
                    break;
                }
                let world = pose.transforms(&self.rig);
                for (j, joint) in self.rig.iter().enumerate() {
                    let offset = |(q, t): (crate::rig::Quat, crate::V)| q.rot(joint.origin) + t;
                    max_travel = max_travel.max((offset(world[j]) - offset(start[j])).len_sq());
                }
                if clip != Clip::Death {
                    let feet = self.sole_heights(pose);
                    for side in 0..2 {
                        contact[side] |= feet[side].abs() <= 0.01;
                    }
                    if feet.iter().any(|z| !z.is_finite()) || feet[0].min(feet[1]).abs() > 0.001 {
                        issues.push(
                            json!({"code":"FOOT_HEIGHT","clip":clip,"frame":i,"metres":feet}),
                        );
                        break;
                    }
                }
                // Report only the worst penetration for each custom part.
                if min_extra.is_empty() {
                    continue;
                }
                let rows = crate::geometry::vertical_rows(&world);
                for (idx, g) in self.groups[self.groups.len() - min_extra.len()..]
                    .iter()
                    .enumerate()
                {
                    let z = g
                        .vertices
                        .iter()
                        .map(|a| a.height(&rows, [0.; 2]))
                        .fold(f64::INFINITY, f64::min);
                    if z < -0.01 && min_extra[idx].is_none_or(|(_, old)| z < old) {
                        min_extra[idx] = Some((i, z));
                    }
                }
            }
            for (idx, problem) in min_extra.into_iter().enumerate() {
                if let Some((frame, z)) = problem {
                    issues.push(
                        json!({"code":"EXTRA_BELOW_FLOOR","field":format!("extras[{idx}]"),
                        "clip":clip,"frame":frame,"phase":frame as f64/(frames.len()-1) as f64,
                        "metres":z,"hint":"Adjust the part or its anchor and preview this phase."}),
                    );
                }
            }
            if max_travel < 1e-8 {
                issues.push(json!({"code":"STATIC_CLIP","clip":clip}));
            }
            if clip != Clip::Death && !contact.into_iter().all(|c| c) {
                issues.push(json!({"code":"MISSING_CONTACT","clip":clip}));
            }
            if clip == Clip::Death {
                let (q, t) = last.transforms(&self.rig)[HEAD];
                if (q.rot(self.rig[HEAD].origin) + t).z > self.recipe.height * 0.45
                    || last.lift.z >= 0.
                    || !matches_end(&frames[frames.len() - 2])
                {
                    issues.push(json!({"code":"DEATH_END","clip":clip}));
                }
            }
        }
        checked
    }
}
