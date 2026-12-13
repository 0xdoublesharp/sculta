//! Joint origins in right-handed Z-up metres, character facing -Y. The bind
//! rotations are identity, including for the sloping upper arms.
use super::{v, Recipe, V};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Clip {
    Idle,
    Walk,
    Run,
    Wave,
}
impl Clip {
    pub fn duration(self) -> f64 {
        match self {
            Self::Idle => 3.,
            Self::Walk => 1.,
            Self::Run => 0.6666666666666666,
            Self::Wave => 2.,
        }
    }
}
pub const HIPS: usize = 1;
pub const SPINE: usize = 2;
pub const CHEST: usize = 3;
pub const NECK: usize = 4;
pub const HEAD: usize = 5;
pub const COUNT: usize = 22;
pub const NAMES: [&str; COUNT] = [
    "Root",
    "Hips",
    "Spine",
    "Chest",
    "Neck",
    "Head",
    "LeftShoulder",
    "LeftUpperArm",
    "LeftLowerArm",
    "LeftHand",
    "LeftUpperLeg",
    "LeftLowerLeg",
    "LeftFoot",
    "LeftToes",
    "RightShoulder",
    "RightUpperArm",
    "RightLowerArm",
    "RightHand",
    "RightUpperLeg",
    "RightLowerLeg",
    "RightFoot",
    "RightToes",
];

#[derive(Clone, Copy)]
pub struct Joint {
    pub origin: V,
    pub parent: usize,
}
pub type Rig = [Joint; COUNT];

/// Use the same proportional changes for attachments, pivots and skin.
pub fn shape(p: V, r: &Recipe) -> V {
    let h = p.z - 1.48;
    let head = (h * 24.).clamp(0., 1.);
    let width = r.build + (r.head_scale - r.build) * head;
    let depth = 1. + (width - 1.) * 0.7;
    v(
        p.x * width,
        p.y * depth,
        p.z + h.max(0.) * (r.head_scale - 1.),
    ) * (r.height / (1.48 + 0.52 * r.head_scale))
}
pub fn skeleton(r: &Recipe) -> Rig {
    let mut rig = [Joint {
        origin: V::ZERO,
        parent: 0,
    }; COUNT];
    let mut set = |i, parent, x, y, z| {
        rig[i] = Joint {
            parent,
            origin: shape(v(x, y, z), r),
        }
    };
    set(HIPS, 0, 0., 0., 0.855);
    set(SPINE, HIPS, 0., 0., 1.015);
    set(CHEST, SPINE, 0., 0., 1.226);
    set(NECK, CHEST, 0., 0., 1.429);
    set(HEAD, NECK, 0., 0., 1.51);
    for (i, s) in [(6, 1.), (14, -1.)] {
        set(i, CHEST, s * 0.092, 0., 1.37);
        set(i + 1, i, s * 0.238, 0., 1.352);
        set(i + 2, i + 1, s * 0.36, 0.014, 1.096);
        set(i + 3, i + 2, s * 0.453, -0.023, 0.862);
        set(i + 4, HIPS, s * 0.118, 0., 0.846);
        set(i + 5, i + 4, s * 0.134, -0.02, 0.477);
        set(i + 6, i + 5, s * 0.144, 0., 0.126);
        set(i + 7, i + 6, s * 0.144, -0.12, 0.05);
    }
    rig
}

#[derive(Clone, Copy, Debug)]
pub struct Quat(pub V, pub f64);
impl Quat {
    const ID: Self = Self(V::ZERO, 1.);
    fn axis(axis: V, a: f64) -> Self {
        let (s, c) = (a.to_radians() * 0.5).sin_cos();
        Self(axis * s, c)
    }
    fn mul(self, r: Self) -> Self {
        Self(
            r.0 * self.1 + self.0 * r.1 + self.0.cross(r.0),
            self.1 * r.1 - self.0.dot(r.0),
        )
    }
    pub fn rot(self, p: V) -> V {
        let u = self.0.cross(p) * 2.;
        p + u * self.1 + self.0.cross(u)
    }
    pub fn gltf(self) -> [f32; 4] {
        [
            self.0.x as f32,
            self.0.z as f32,
            -self.0.y as f32,
            self.1 as f32,
        ]
    }
}
#[derive(Clone)]
pub struct Pose {
    pub rotation: [Quat; COUNT],
    pub lift: V,
    pub face: [f32; 2],
}
impl Pose {
    pub fn sample(clip: Option<Clip>, phase: f64, height: f64) -> Self {
        let mut out = Self {
            rotation: [Quat::ID; COUNT],
            lift: V::ZERO,
            face: [0.; 2],
        };
        let Some(c) = clip else { return out };
        let t = phase.rem_euclid(1.);
        let a = TAU * t;
        let run = c == Clip::Run;
        let gait = matches!(c, Clip::Walk | Clip::Run);
        let x = |d| Quat::axis(V::X, d);
        let y = |d| Quat::axis(V::Y, d);
        let z = |d| Quat::axis(V::Z, d);
        let q = &mut out.rotation;
        if gait {
            let stride = if run { 39. } else { 24. };
            out.lift.x = 0.009 * a.sin() * height / 2.;
            q[HIPS] = z(5. * a.cos());
            q[CHEST] = z(-10. * a.cos()).mul(x(if run { 12. } else { 3. }));
            q[HEAD] = z(5. * a.cos()).mul(x(if run { -10. } else { -3. }));
            for (i, s) in [(6, 1.), (14, -1.)] {
                let swing = s * a.cos();
                let flex = (s * a.sin()).max(0.);
                let knee = if run {
                    14. + 76. * flex
                } else {
                    4. + 42. * flex
                };
                let hip = stride * swing - knee * 0.42;
                q[i + 4] = x(hip);
                q[i + 5] = x(knee);
                q[i + 6] = x(-hip - knee + flex * 12.);
                q[i + 7] = x(-flex * 12.);
                q[i + 1] = y(s * 11.).mul(x(-stride * swing + if run { 26. } else { 5. }));
                q[i + 2] = x(if run {
                    -72. + 9. * swing
                } else {
                    -15. + 7. * swing
                });
            }
        } else {
            let b = a.sin();
            q[CHEST] = x(1.6 * b);
            q[HEAD] = z(4. * b).mul(x(-2. * b));

            for (i, s) in [(7, 1.), (15, -1.)] {
                q[i] = y(s * (6. + 1.4 * b));
                q[i + 1] = x(-9.);
            }
            if c == Clip::Wave {
                let k = (t.min(1. - t) * 4.).clamp(0., 1.);
                let k = k * k * (3. - 2. * k);
                q[7] = y(6. - 56. * k).mul(x(-18. * k));
                q[8] = y((-83. + 17. * (a * 3.).sin()) * k).mul(x(-9.));
                q[9] = y(12. * k * (a * 3.).sin());
                q[HEAD] = y(6. * k);
                out.face[1] = k as f32;
            }
            out.face[0] = (1. - ((t - 0.4) * c.duration() / 0.083).abs()).clamp(0., 1.) as f32;
        }
        out
    }
    pub fn transforms(&self, rig: &Rig) -> [(Quat, V); COUNT] {
        let mut world = [(Quat::ID, V::ZERO); COUNT];
        for (i, j) in rig.iter().enumerate() {
            let (q, p) = world[j.parent];
            let pos = p
                + q.rot(j.origin - rig[j.parent].origin)
                + if i == HIPS { self.lift } else { V::ZERO };
            world[i] = (q.mul(self.rotation[i]), pos);
        }
        for (j, (q, p)) in rig.iter().zip(world.iter_mut()) {
            *p = *p - q.rot(j.origin);
        }
        world
    }
}
