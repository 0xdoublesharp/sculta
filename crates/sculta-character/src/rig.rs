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
    Attack,
    Hit,
    Death,
}
impl Clip {
    pub const ALL: [Self; 7] = [
        Self::Idle,
        Self::Walk,
        Self::Run,
        Self::Wave,
        Self::Attack,
        Self::Hit,
        Self::Death,
    ];
    pub fn loops(self) -> bool {
        matches!(self, Self::Idle | Self::Walk | Self::Run | Self::Wave)
    }
    pub fn duration(self) -> f64 {
        match self {
            Self::Idle => 3.,
            Self::Walk => 1.,
            Self::Run => 0.6666666666666666,
            Self::Wave => 2.,
            Self::Attack => 0.8,
            Self::Hit => 0.4,
            Self::Death => 1.2,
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
#[derive(Clone, Copy)]
pub enum Morph {
    Face,
    Braids,
    Scarf,
}
impl Morph {
    pub fn names(self) -> [&'static str; 2] {
        match self {
            Self::Face => ["Blink", "Smile"],
            Self::Braids => ["BraidsLeft", "BraidsRight"],
            Self::Scarf => ["ScarfLeft", "ScarfRight"],
        }
    }
}
#[derive(Clone)]
pub struct Pose {
    pub rotation: [Quat; COUNT],
    pub lift: V,
    pub face: [f32; 2],
    braids: [f32; 2],
    scarf: [f32; 2],
}
impl Pose {
    pub fn sample(clip: Option<Clip>, phase: f64, height: f64) -> Self {
        let mut out = Self {
            rotation: [Quat::ID; COUNT],
            lift: V::ZERO,
            face: [0.; 2],
            braids: [0.; 2],
            scarf: [0.; 2],
        };
        let Some(c) = clip else { return out };
        let t = if c.loops() {
            phase.rem_euclid(1.)
        } else {
            phase.clamp(0., 1.)
        };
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
            if !c.loops() {
                // Stay planted during upper-body actions. Start and recover at
                // the idle boundary so the game can blend in a running base.
                let ramp = |start: f64, end: f64| {
                    let u = ((t - start) / (end - start)).clamp(0., 1.);
                    u * u * (3. - 2. * u)
                };
                match c {
                    Clip::Attack => {
                        let gather = ramp(0., 0.29) - ramp(0.29, 0.5);
                        let reach = ramp(0.29, 0.5) - ramp(0.54, 1.);
                        q[CHEST] = z(-19. * gather + 27. * reach).mul(x(10. * reach));
                        q[HEAD] = z(13. * gather - 21. * reach).mul(x(-7. * reach));
                        q[15] = x(25. * gather - 76. * reach).mul(y(-6. + 16. * gather));
                        q[16] = x(-9. - 79. * gather - 5. * reach);
                        q[7] = x(-22. * gather + 21. * reach).mul(y(6.));
                        q[8] = x(-9. - 37. * gather - 15. * reach);
                        out.face[0] = 0.;
                    }
                    Clip::Hit => {
                        let recoil = ramp(0., 0.25) - ramp(0.25, 1.);
                        q[CHEST] = x(-19. * recoil).mul(z(12. * recoil));
                        q[HEAD] = x(-14. * recoil);
                        for (i, s) in [(7, 1.), (15, -1.)] {
                            q[i] = x(-29. * recoil).mul(y(s * (6. - 14. * recoil)));
                            q[i + 1] = x(-9. - 41. * recoil);
                        }
                        out.face[0] = recoil as f32;
                    }
                    Clip::Death => {
                        // Buckle, tip backwards, then settle. The vertical
                        // offset is solved against the dressed body in pose().
                        let bend = ramp(0., 0.32) - ramp(0.35, 0.82);
                        let fall = ramp(0.14, 0.81);
                        let settle = ramp(0.72, 0.93);
                        q[HIPS] = x(-90. * fall);
                        q[CHEST] = x(17. * bend);
                        q[HEAD] = x(18. * (fall - settle) + 8. * bend);
                        for (i, s) in [(7, 1.), (15, -1.)] {
                            q[i] = y(s * (6. - 44. * fall + 12. * settle)).mul(x(-20. * bend));
                            q[i + 1] = x(-9. - 33. * bend + 7. * settle);
                            q[i + 3] = x(-41. * bend - 9. * fall);
                            q[i + 4] = x(78. * bend + 14. * fall);
                            q[i + 5] = x(-37. * bend);
                        }
                        out.face[0] = ramp(0.1, 0.37) as f32;
                    }
                    _ => unreachable!(),
                }
            }
        }
        out
    }
    pub fn weights(&self, morph: Option<Morph>) -> [f32; 2] {
        match morph {
            Some(Morph::Face) => self.face,
            Some(Morph::Braids) => self.braids,
            Some(Morph::Scarf) => self.scarf,
            None => [0.; 2],
        }
    }

    /// Optional secondary movement. Leave the legs, root and clip lengths
    /// alone so the same contact windows and controller remain valid.
    pub fn follow_through(&mut self, clip: Clip, phase: f64) {
        let t = if clip.loops() {
            phase.rem_euclid(1.)
        } else {
            phase
        };
        let a = TAU * t;
        let x = |d| Quat::axis(V::X, d);
        let y = |d| Quat::axis(V::Y, d);
        let z = |d| Quat::axis(V::Z, d);
        let q = &mut self.rotation;
        let (amplitude, frequency) = match clip {
            Clip::Idle | Clip::Wave => {
                let wave = clip == Clip::Wave;
                let breath = a.sin() + 0.16 * (2. * a).sin();
                let look = if wave {
                    (1. - a.cos()) * 3.
                } else {
                    7. * ((a - 0.32).sin() + 0.22 * (2. * a).sin())
                };
                q[SPINE] = x(-1.2 * breath);
                q[NECK] = z(0.35 * look);
                q[HEAD] = q[HEAD].mul(z(0.65 * look)).mul(y(1.7 * (a - 0.32).sin()));
                for (i, s) in [(6, 1.), (14, -1.)] {
                    q[i] = y(-s * 1.4 * breath);
                    q[i + 2] = q[i + 2].mul(x(-2.6 * (a - 0.36).sin()));
                    q[i + 3] = q[i + 3].mul(x(-3.7 * (a - 0.67).sin()));
                }
                if wave {
                    q[9] = q[9].mul(z(14. * (a * 3. - 0.55).sin() * (1. - a.cos()) * 0.5));
                    (0.44, 2.)
                } else {
                    (0.22, 1.)
                }
            }
            Clip::Walk | Clip::Run => {
                let run = clip == Clip::Run;
                for (i, s) in [(6, 1.), (14, -1.)] {
                    q[i] = z(-s * 3. * a.cos());
                    q[i + 2] = q[i + 2].mul(x(s * 6. * (a - 0.4).sin()));
                    q[i + 3] = x(s * 8. * (a - 0.75).sin());
                }
                q[NECK] = x(1.8 * (2. * a - 0.4).sin());
                (if run { 0.95 } else { 0.6 }, 1.)
            }
            Clip::Attack | Clip::Hit | Clip::Death => {
                // Ease out before the held death frames, and meet the idle
                // boundary for the two recovering actions.
                let u = if clip == Clip::Death {
                    (t / 0.90).min(1.)
                } else {
                    t
                };
                let envelope = 0.5 - 0.5 * (TAU * u).cos();
                let lag = (a - 0.8).sin() * envelope;
                q[NECK] = x(-6. * lag);
                q[17] = x(-13. * lag);
                q[9] = x(-7. * lag);
                (envelope, 1.5)
            }
        };
        let sway = |lag: f64| {
            let amount = (amplitude * (frequency * a - lag).sin()) as f32;
            [(-amount).max(0.), amount.max(0.)]
        };
        self.braids = sway(0.64);
        self.scarf = sway(1.18);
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
