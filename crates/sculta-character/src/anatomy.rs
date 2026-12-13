//! A small explorer. Dimensions are authored in a two-metre reference pose.
//! Rings cross joints so the same skin spans both sides of a bend.
use crate::{
    geometry::{row as r, Bind, Group},
    rig::{shape, Morph, Rig, CHEST, HEAD, HIPS, NECK, SPINE},
    v, Character, Ears, Hair, Recipe,
};

use std::sync::Arc;
use Ink::{Dye, Solid};

// Store the source of a color, even if two recipe fields currently have
// the same RGB value. Changing a swatch never requires tessellation.
#[derive(Clone, Copy)]
pub(crate) enum Ink {
    Solid(u32),
    Dye(usize, f64),
}
const GOLD: Ink = Solid(0xffba51);
const CREAM: Ink = Solid(0xffe4b3);
const INK: Ink = Solid(0x211829);
const SOLE: Ink = Solid(0x241f30);
const SKIN: Ink = Dye(0, 1.);
const HAIR: Ink = Dye(1, 1.);
const COAT: Ink = Dye(2, 1.);
const TRIM: Ink = Dye(3, 1.);
const LEATHER: Ink = Dye(4, 1.);
const PANTS: Ink = Dye(5, 1.);
const IRIS: Ink = Dye(6, 1.);
const EXTRA: usize = 7;

pub fn palette(recipe: &Recipe) -> Result<Vec<u32>, String> {
    [
        &recipe.skin,
        &recipe.hair_color,
        &recipe.coat,
        &recipe.accent,
        &recipe.leather,
        &recipe.trousers,
        &recipe.iris,
    ]
    .into_iter()
    .chain(recipe.extras.iter().map(|e| &e.color))
    .map(|s| crate::color(s))
    .collect()
}
fn tint(c: Ink, by: f64) -> Ink {
    match c {
        Dye(i, t) => Dye(i, t * by),
        Solid(c) => Solid(scale(c, by)),
    }
}
fn scale(c: u32, by: f64) -> u32 {
    if by == 1. {
        return c;
    }
    [0, 8, 16].iter().fold(0, |rgb, &k| {
        rgb | (((f64::from((c >> k) & 255) * by).min(255.) as u32) << k)
    })
}
impl Ink {
    pub fn resolve(self, palette: &[u32]) -> u32 {
        match self {
            Solid(c) => c,
            Dye(i, by) => scale(palette[i], by),
        }
    }
}

pub fn generate(
    recipe: &Recipe,
    rig: &Rig,
    previous: Option<&Character>,
) -> Result<Vec<Arc<Group>>, String> {
    let mut groups = vec![];
    let previous = previous.filter(|old| recipe.same_shape(&old.recipe));
    // Keep the export order stable, including when an optional group vanishes.
    let mut part =
        |name: &str, unchanged: bool, build: &dyn Fn(&mut Group)| -> Result<(), String> {
            if unchanged {
                if let Some(model) = previous {
                    if let Some(old) = model.groups.iter().find(|g| g.name == name) {
                        groups.push(Arc::clone(old));
                    }
                    return Ok(());
                }
            }
            let mut group = Group::new(name, recipe.detail);
            build(&mut group);
            if !group.tris.is_empty() {
                for a in &mut group.vertices {
                    let pos = shape(a.p, recipe);
                    a.delta[0] = shape(a.p + a.delta[0], recipe) - pos;
                    a.delta[1] = shape(a.p + a.delta[1], recipe) - pos;
                    a.p = pos;
                }
                group.finish()?;
                groups.push(Arc::new(group));
            }
            Ok(())
        };
    let old = previous.map_or(recipe, |m| &m.recipe);
    part("Body", true, &|g| {
        for (s, b) in [(1., 6), (-1., 14)] {
            hand(g, s, b + 3);
            leg(g, s, b + 4);
        }
    })?;
    part("Head", old.ears == recipe.ears, &|g| head_shape(g, recipe))?;
    part("Expression", old.eye_scale == recipe.eye_scale, &|g| {
        g.morph = Some(Morph::Face);
        features(g, recipe)
    })?;
    part(
        "Hair",
        old.hair == recipe.hair && old.expressive == recipe.expressive,
        &|g| locks(g, recipe),
    )?;
    part("Jacket", true, &|g| {
        jacket(g);
        arm(g, 1., 6);
        arm(g, -1., 14);
    })?;
    part("Boots", true, &|g| {
        boot(g, 1., 11);
        boot(g, -1., 19);
    })?;
    part(
        "Accessories",
        old.scarf == recipe.scarf
            && old.goggles == recipe.goggles
            && old.expressive == recipe.expressive,
        &|g| accessories(g, recipe),
    )?;
    if recipe.backpack {
        part("Backpack", old.backpack, &satchel)?;
    }
    for (i, extra) in recipe.extras.iter().enumerate() {
        let name = format!("{}_{}", extra.bone, i);
        if (extra.bone != "back" || old.backpack == recipe.backpack)
            && old
                .extras
                .get(i)
                .is_some_and(|e| e.bone == extra.bone && e.code == extra.code)
        {
            if let Some(group) = previous.and_then(|m| m.groups.iter().find(|g| g.name == name)) {
                groups.push(Arc::clone(group));
                continue;
            }
        }
        let (bone, origin) =
            crate::motion::anchor(&extra.bone, recipe, rig).ok_or("missing accessory joint")?;
        let mut scene = sculta_core::Scene::new();
        scene.allow_fs_import = false;
        scene.strict_manifold = true;
        let obs = sculta_lang::eval_script(&mut scene, sculta_lang::Dialect::Pipe, &extra.code)
            .map_err(|e| format!("extras[{i}]: {e}"))?;
        let m = scene.merged_scene_mesh().map_err(|e| e.to_string())?;
        if m.faces.is_empty() || m.faces.len() > 20000 || obs.boolean_approximate {
            return Err(format!(
                "extras[{i}] needs 1–20000 faces and exact booleans"
            ));
        }
        let mut g = Group::new(&name, recipe.detail);
        let c = Dye(EXTRA + i, 1.);
        for &pt in &m.verts {
            g.point(pt + origin, bone.into(), c, [pt.x as f32, pt.z as f32]);
        }
        for fi in 0..m.faces.len() {
            g.tris.extend(m.triangulate_face(fi));
        }
        g.finish()?;
        groups.push(Arc::new(g));
    }
    Ok(groups)
}
fn head_shape(g: &mut Group, o: &Recipe) {
    g.profile(
        SKIN,
        &[
            r(0., 0., 1.34, 0.072, 0.075),
            r(0., 0., 1.45, 0.077, 0.076),
            r(0., 0., 1.53, 0.088, 0.08),
            r(0., 0., 1.57, 0.091, 0.09),
        ],
        |z| Bind::smooth(NECK, HEAD, (z - 1.42) / 0.12),
    );
    g.profile(
        SKIN,
        &[
            r(0., -0.036, 1.497, 0.046, 0.071),
            r(0., -0.031, 1.517, 0.112, 0.12),
            r(0., -0.02, 1.55, 0.171, 0.156),
            r(0., -0.01, 1.59, 0.211, 0.182),
            r(0., -0.005, 1.642, 0.234, 0.194),
            r(0., 0., 1.695, 0.24, 0.20),
            r(0., 0.003, 1.753, 0.24, 0.204),
            r(0., 0.007, 1.81, 0.24, 0.202),
            r(0., 0.012, 1.867, 0.225, 0.194),
            r(0., 0.012, 1.927, 0.193, 0.169),
            r(0., 0.014, 1.967, 0.143, 0.116),
            r(0., 0.014, 1.991, 0.081, 0.066),
            r(0., 0.014, 2., 0.021, 0.017),
        ],
        |_| HEAD.into(),
    );
    g.ball(
        HEAD,
        tint(SKIN, 1.055),
        v(0., -0.199, 1.637),
        0.023,
        0.022,
        0.016,
    );
    for s in [-1., 1.] {
        let ear = |x: f64, z: f64| v(s * x, 0., z);
        g.ball(HEAD, SKIN, ear(0.236, 1.66), 0.057, 0.032, 0.067);
        g.ball(
            HEAD,
            tint(SKIN, 0.76),
            v(s * 0.254, -0.026, 1.664),
            0.026,
            0.012,
            0.039,
        );
        if o.ears == Ears::Elf {
            g.tube(
                HEAD,
                SKIN,
                &[
                    (ear(0.23, 1.654), 0.045),
                    (ear(0.284, 1.691), 0.038),
                    (ear(0.344, 1.755), 0.004),
                ],
            );
            g.tube(
                HEAD,
                tint(SKIN, 0.8),
                &[
                    (v(s * 0.254, -0.024, 1.663), 0.016),
                    (v(s * 0.283, -0.024, 1.688), 0.018),
                    (v(s * 0.319, -0.009, 1.729), 0.002),
                ],
            );
        }
        g.ball(HEAD, GOLD, v(0.255 * s, -0.028, 1.608), 0.014, 0.012, 0.014);
        g.ball(HEAD, IRIS, v(0.255 * s, -0.029, 1.577), 0.012, 0.011, 0.019);
        for (x, y, z) in [
            (0.122, -0.171, 1.627),
            (0.147, -0.155, 1.63),
            (0.132, -0.161, 1.612),
        ] {
            g.ball(
                HEAD,
                tint(SKIN, 0.63),
                v(x * s, y, z),
                0.0048,
                0.0048,
                0.0048,
            );
        }
    }
}
fn features(g: &mut Group, o: &Recipe) {
    for s in [-1., 1.] {
        let x = 0.096 * s;
        let first = g.vertices.len();
        let k = o.eye_scale;
        let eye = |x0: f64, y: f64, z: f64| v(x + x0 * s, y, 1.698 + z);
        // Wrap both eyes onto the curvature of the cheeks.
        g.ball(
            HEAD,
            INK,
            eye(0., -0.185, 0.004),
            0.054 * k,
            0.017,
            0.064 * k,
        );
        g.ball(
            HEAD,
            Solid(0xfff6df),
            eye(0., -0.19, -0.001),
            0.049 * k,
            0.017,
            0.056 * k,
        );
        g.ball(
            HEAD,
            INK,
            eye(-0.004, -0.202, 0.),
            0.036 * k,
            0.015,
            0.051 * k,
        );
        g.ball(
            HEAD,
            IRIS,
            eye(-0.004, -0.207, -0.004),
            0.032 * k,
            0.013,
            0.046 * k,
        );
        g.ball(
            HEAD,
            INK,
            eye(-0.005, -0.214, 0.006),
            0.022 * k,
            0.01,
            0.036 * k,
        );
        g.ball(
            HEAD,
            Solid(0xffffff),
            eye(-0.015, -0.225, 0.025),
            0.010 * k,
            0.004,
            0.011 * k,
        );
        g.ball(
            HEAD,
            Solid(0xfffdec),
            eye(0.011, -0.221, -0.018),
            0.004 * k,
            0.003,
            0.004 * k,
        );
        for a in &mut g.vertices[first..] {
            a.p.y += (a.p.x - x) * s * 0.35;
            a.delta[0].z = (1.693 - a.p.z) * 0.94;
            a.delta[0].y = (-0.183 - a.p.y + (a.p.x - x) * s * 0.35) * 0.92;
        }
        g.line(
            HEAD,
            HAIR,
            v(s * 0.049, -0.198, 1.777),
            v(s * 0.088, -0.2, 1.807),
            v(s * 0.147, -0.154, 1.789),
            0.009,
        );
    }
    let first = g.vertices.len();
    g.line(
        HEAD,
        Solid(0x642435),
        v(-0.047, -0.189, 1.593),
        v(0., -0.204, 1.566),
        v(0.047, -0.189, 1.593),
        0.005,
    );
    for a in &mut g.vertices[first..] {
        let t = (a.p.x / 0.052).abs();
        a.delta[1] = v(0.2 * a.p.x, 0., 0.024 * t - 0.004);
    }
}
fn locks(g: &mut Group, o: &Recipe) {
    if o.hair == Hair::Bald {
        return;
    }
    let dark = tint(HAIR, 0.78);
    let light = tint(HAIR, 1.29);
    g.ball(HEAD, dark, v(0., 0.079, 1.804), 0.259, 0.179, 0.23);
    g.profile(
        HAIR,
        &[
            r(0., 0.014, 1.815, 0.246, 0.213),
            r(0., 0.014, 1.855, 0.265, 0.228),
            r(0., 0.016, 1.938, 0.247, 0.216),
            r(0., 0.02, 1.993, 0.197, 0.169),
            r(0., 0.022, 2.035, 0.109, 0.103),
            r(0., 0.025, 2.047, 0.034, 0.035),
        ],
        |_| HEAD.into(),
    );
    for s in [-1., 1.] {
        g.tube(
            HEAD,
            HAIR,
            &[
                (v(s * 0.159, -0.084, 1.929), 0.081),
                (v(s * 0.209, -0.09, 1.835), 0.066),
                (v(s * 0.213, -0.11, 1.74), 0.036),
                (v(s * 0.208, -0.13, 1.658), 0.003),
            ],
        );
        for j in 0..4 {
            let a = j as f64 * 0.6;
            g.ball(
                HEAD,
                if j % 2 == 0 { HAIR } else { dark },
                v(s * 0.181 * a.cos(), 0.067 + 0.125 * a.sin(), 1.762),
                0.086,
                0.069,
                0.146,
            );
        }
        if o.hair == Hair::Braids {
            let first = g.vertices.len();
            for j in 0..6 {
                let t = j as f64;
                g.ball(
                    HEAD,
                    if j % 2 == 0 { HAIR } else { light },
                    v(
                        s * (0.222 + 0.014 * (j % 2) as f64),
                        0.07 - 0.035 * t,
                        1.61 - 0.051 * t,
                    ),
                    0.060 - t * 0.003,
                    0.053 - t * 0.002,
                    0.075 - t * 0.002,
                );
            }
            g.ring(HEAD, GOLD, v(s * 0.239, -0.123, 1.309), 0.039, 0.04, 0.02);
            g.tube(
                HEAD,
                HAIR,
                &[
                    (v(s * 0.24, -0.122, 1.296), 0.029),
                    (v(s * 0.252, -0.139, 1.24), 0.045),
                    (v(s * 0.221, -0.154, 1.173), 0.002),
                ],
            );
            if o.expressive {
                g.morph = Some(Morph::Braids);
                sway(&mut g.vertices[first..], 1.62, 1.17, 0.045);
            }
        }
    }
    for (i, (x, z)) in [
        (-0.151, 1.759),
        (-0.068, 1.806),
        (0.067, 1.818),
        (0.156, 1.765),
    ]
    .iter()
    .copied()
    .enumerate()
    {
        let dir = if i < 2 { 1. } else { -1. };
        g.tube(
            HEAD,
            if i == 1 || i == 3 { light } else { HAIR },
            &[
                (v(x + 0.082 * dir, -0.14, 1.961), 0.058),
                (v(x + 0.045 * dir, -0.176, 1.895), 0.069),
                (v(x, -0.203 + x * x * 1.6, z + 0.039), 0.033),
                (v(x - 0.025 * dir, -0.204 + x * x * 1.6, z), 0.002),
            ],
        );
    }
    if o.hair == Hair::Bun {
        g.ring(HEAD, TRIM, v(0., 0.128, 2.013), 0.095, 0.091, 0.027);
        g.ball(HEAD, HAIR, v(0., 0.14, 2.096), 0.14, 0.122, 0.119);
        g.ball(HEAD, light, v(-0.067, 0.09, 2.113), 0.072, 0.061, 0.081);
    }
}
fn jacket(g: &mut Group) {
    g.profile(
        COAT,
        &[
            r(0., 0., 0.803, 0.241, 0.166),
            r(0., 0., 0.819, 0.248, 0.177),
            r(0., 0., 0.87, 0.241, 0.173),
            r(0., 0., 0.94, 0.192, 0.146),
            r(0., 0., 1.012, 0.179, 0.13),
            r(0., 0., 1.096, 0.187, 0.138),
            r(0., 0., 1.17, 0.211, 0.143),
            r(0., 0., 1.257, 0.229, 0.151),
            r(0., 0., 1.323, 0.232, 0.14),
            r(0., 0., 1.367, 0.215, 0.128),
            r(0., 0., 1.405, 0.163, 0.104),
            r(0., 0., 1.431, 0.079, 0.085),
        ],
        |z| {
            if z < 1.1 {
                Bind::smooth(HIPS, SPINE, (z - 0.915) / 0.18)
            } else {
                Bind::smooth(SPINE, CHEST, (z - 1.1) / 0.19)
            }
        },
    );
    g.ring(HIPS, CREAM, v(0., 0., 0.839), 0.25, 0.182, 0.012);
    g.ring(SPINE, LEATHER, v(0., 0., 0.986), 0.20, 0.151, 0.044);
    g.ring(
        SPINE,
        tint(LEATHER, 1.35),
        v(0., 0., 1.014),
        0.201,
        0.152,
        0.006,
    );
    for s in [-1., 1.] {
        g.bar(
            SPINE,
            GOLD,
            v(0.045 * s, -0.157, 0.953),
            v(0.045 * s, -0.157, 1.017),
            0.008,
        );
        g.bar(
            SPINE,
            GOLD,
            v(-0.045, -0.157, 0.985 + s * 0.032),
            v(0.045, -0.157, 0.985 + s * 0.032),
            0.008,
        );
        g.line(
            CHEST,
            tint(COAT, 0.66),
            v(s * 0.153, -0.106, 1.357),
            v(s * 0.127, -0.145, 1.202),
            v(s * 0.122, -0.104, 1.048),
            0.009,
        );
    }
    g.bar(
        SPINE,
        GOLD,
        v(0.043, -0.162, 0.985),
        v(-0.008, -0.162, 0.985),
        0.006,
    );
    for (z, d) in [(1.084, 0.14), (1.167, 0.148), (1.25, 0.154), (1.328, 0.142)] {
        let b = if z < 1.144 { SPINE } else { CHEST };
        g.disc(b, tint(COAT, 0.64), v(0., -d, z), 0.021, 0.009);
        g.disc(b, GOLD, v(0., -d - 0.009, z), 0.013, 0.006);
    }
    // Leather belt pouch and overlapping flap.
    g.ring(HIPS, LEATHER, v(-0.171, -0.108, 0.923), 0.079, 0.052, 0.083);
    g.ring(
        HIPS,
        tint(LEATHER, 1.35),
        v(-0.171, -0.12, 0.956),
        0.082,
        0.054,
        0.041,
    );
    g.disc(HIPS, GOLD, v(-0.171, -0.175, 0.931), 0.013, 0.008);
}
fn arm(g: &mut Group, s: f64, b: usize) {
    g.profile(
        COAT,
        &[
            r(s * 0.446, -0.022, 0.86, 0.059, 0.061),
            r(s * 0.432, -0.018, 0.919, 0.078, 0.076),
            r(s * 0.404, -0.004, 1.008, 0.082, 0.08),
            r(s * 0.38, 0.008, 1.061, 0.077, 0.079),
            r(s * 0.36, 0.014, 1.096, 0.08, 0.082),
            r(s * 0.346, 0.011, 1.131, 0.087, 0.087),
            r(s * 0.31, 0.004, 1.213, 0.091, 0.096),
            r(s * 0.28, 0., 1.28, 0.104, 0.105),
            r(s * 0.25, 0., 1.36, 0.096, 0.09),
            r(s * 0.221, 0., 1.394, 0.052, 0.058),
        ],
        |z| Bind::smooth(b + 2, b + 1, (z - 1.023) / 0.146),
    );
    g.ring(
        b + 1,
        tint(COAT, 1.16),
        v(s * 0.274, 0., 1.301),
        0.117,
        0.114,
        0.04,
    );
    g.ring(b + 1, CREAM, v(s * 0.295, 0., 1.255), 0.107, 0.111, 0.012);
    g.ring(
        b + 2,
        LEATHER,
        v(s * 0.431, -0.018, 0.914),
        0.09,
        0.088,
        0.06,
    );
    g.ring(b + 2, GOLD, v(s * 0.412, -0.006, 0.958), 0.100, 0.099, 0.01);
    g.ring(
        b + 2,
        tint(LEATHER, 1.3),
        v(s * 0.454, -0.027, 0.865),
        0.096,
        0.094,
        0.016,
    );
}
fn hand(g: &mut Group, s: f64, b: usize) {
    let a = |x: f64, y, z| v(x * s, y, z);
    g.ball(b, SKIN, a(0.468, -0.034, 0.817), 0.054, 0.063, 0.084);
    for i in 0..4 {
        let t = i as f64;
        let y = -0.077 + 0.029 * t;
        let z = 0.707 + [0.011, 0., 0.004, 0.022][i];
        let end = a(0.467, y - 0.004, z);
        g.tube(
            b,
            SKIN,
            &[
                (a(0.469, y, 0.8), 0.021),
                (a(0.48, y, 0.753), 0.019),
                (end, 0.015),
            ],
        );
        g.ball(b, SKIN, end, 0.015, 0.015, 0.015);
    }
    g.bar(
        b,
        SKIN,
        a(0.436, -0.054, 0.832),
        a(0.429, -0.111, 0.767),
        0.024,
    );
    g.ball(b, SKIN, a(0.429, -0.111, 0.767), 0.024, 0.024, 0.024);
}
fn leg(g: &mut Group, s: f64, b: usize) {
    g.profile(
        PANTS,
        &[
            r(0.144 * s, 0., 0.154, 0.065, 0.075),
            r(0.141 * s, 0., 0.329, 0.089, 0.089),
            r(0.137 * s, -0.009, 0.404, 0.083, 0.083),
            r(0.136 * s, -0.015, 0.442, 0.081, 0.084),
            r(0.134 * s, -0.02, 0.477, 0.081, 0.086),
            r(0.132 * s, -0.015, 0.512, 0.086, 0.091),
            r(0.13 * s, -0.004, 0.561, 0.095, 0.097),
            r(0.125 * s, 0.001, 0.704, 0.106, 0.11),
            r(0.115 * s, 0., 0.796, 0.102, 0.106),
            r(0.11 * s, 0., 0.886, 0.098, 0.100),
        ],
        |z| {
            if z > 0.75 {
                Bind::smooth(b, HIPS, (z - 0.75) / 0.134)
            } else {
                Bind::smooth(b + 1, b, (z - 0.393) / 0.168)
            }
        },
    );
    g.ring(
        b,
        tint(PANTS, 1.62),
        v(s * 0.129, 0., 0.62),
        0.105,
        0.108,
        0.024,
    );
}
fn boot(g: &mut Group, s: f64, b: usize) {
    let x = s * 0.144;
    g.profile(
        LEATHER,
        &[
            r(x, 0., 0.093, 0.094, 0.104),
            r(x, 0., 0.195, 0.084, 0.084),
            r(x, 0.009, 0.28, 0.105, 0.101),
            r(x, 0., 0.363, 0.098, 0.097),
        ],
        |z| Bind::smooth(b + 1, b, (z - 0.1) / 0.09),
    );
    g.ring(b, CREAM, v(x, 0., 0.367), 0.11, 0.106, 0.028);
    g.ring(b, tint(LEATHER, 1.32), v(x, 0., 0.321), 0.115, 0.11, 0.028);
    g.ring(b, LEATHER, v(x, 0., 0.214), 0.101, 0.093, 0.017);
    g.disc(b, GOLD, v(x + s * 0.037, -0.10, 0.305), 0.021, 0.012);
    let foot_start = g.vertices.len();
    g.profile(
        LEATHER,
        &[
            r(x, -0.07, 0.044, 0.117, 0.192),
            r(x, -0.074, 0.082, 0.119, 0.186),
            r(x, -0.071, 0.119, 0.109, 0.167),
            r(x, -0.038, 0.149, 0.093, 0.122),
            r(x, -0.004, 0.179, 0.085, 0.086),
        ],
        |_| (b + 1).into(),
    );
    g.ring(b + 1, SOLE, v(x, -0.075, 0.029), 0.126, 0.198, 0.029);
    g.ring(
        b + 1,
        Solid(0xd78346),
        v(x, -0.075, 0.064),
        0.123,
        0.193,
        0.009,
    );
    for i in 0..3 {
        let t = i as f64;
        let y = -0.118 + 0.023 * t;
        g.bar(
            b + 1,
            CREAM,
            v(x - 0.054, y, 0.142 + t * 0.01),
            v(x + 0.054, y, 0.142 + t * 0.01),
            0.006,
        );
    }
    for a in &mut g.vertices[foot_start..] {
        a.bind = Bind::smooth(b + 1, b + 2, (-a.p.y - 0.085) / 0.09);
    }
}
// The fixed end stays attached. Both extremes bring the tip slightly
// forward and up along the arc, away from the coat.
fn sway(vertices: &mut [crate::geometry::Vertex], top: f64, end: f64, width: f64) {
    for a in vertices {
        let reach = ((top - a.p.z) / (top - end)).clamp(0., 1.);
        a.delta = [-1., 1.].map(|s| v(s, -0.38, 0.11) * (reach * reach * width));
    }
}
fn accessories(g: &mut Group, o: &Recipe) {
    if o.scarf {
        g.ring(NECK, tint(TRIM, 0.78), v(0., 0., 1.409), 0.179, 0.15, 0.058);
        g.ring(NECK, TRIM, v(0., 0., 1.455), 0.17, 0.155, 0.041);
        g.ball(CHEST, TRIM, v(0.123, -0.111, 1.412), 0.055, 0.051, 0.051);
        let first = g.vertices.len();
        g.tube(
            CHEST,
            TRIM,
            &[
                (v(0.127, -0.124, 1.416), 0.031),
                (v(0.111, -0.157, 1.315), 0.043),
                (v(0.076, -0.179, 1.238), 0.039),
                (v(0.099, -0.163, 1.191), 0.007),
            ],
        );
        if o.expressive {
            g.morph = Some(Morph::Scarf);
            sway(&mut g.vertices[first..], 1.40, 1.19, 0.052);
        }
        g.disc(CHEST, GOLD, v(0.122, -0.163, 1.413), 0.029, 0.011);
        g.disc(CHEST, IRIS, v(0.122, -0.174, 1.413), 0.016, 0.007);
    }
    if o.goggles {
        g.ring(HEAD, LEATHER, v(0., 0., 1.911), 0.27, 0.223, 0.032);
        g.bar(
            HEAD,
            GOLD,
            v(-0.1, -0.228, 1.926),
            v(0.1, -0.228, 1.926),
            0.014,
        );
        for s in [-1., 1.] {
            let a = |y| v(s * 0.108, y, 1.934);
            g.disc(HEAD, tint(LEATHER, 0.74), a(-0.196), 0.103, 0.038);
            g.disc(HEAD, GOLD, a(-0.228), 0.092, 0.021);
            g.disc(HEAD, INK, a(-0.249), 0.076, 0.01);
            g.ball(HEAD, Solid(0x22516a), a(-0.261), 0.067, 0.018, 0.067);
            g.line(
                HEAD,
                Solid(0x84e1e5),
                a(-0.277) + v(-0.043, 0., 0.007),
                a(-0.282) + v(-0.039, 0., 0.042),
                a(-0.278) + v(0.004, 0., 0.047),
                0.007,
            );
            g.ball(
                HEAD,
                CREAM,
                a(-0.28) + v(0.024, 0., 0.032),
                0.009,
                0.004,
                0.009,
            );
            g.disc(HEAD, GOLD, v(s * 0.235, -0.134, 1.91), 0.023, 0.016);
        }
    }
}
fn satchel(g: &mut Group) {
    g.ring(CHEST, LEATHER, v(0., 0.19, 1.186), 0.215, 0.128, 0.207);
    g.ring(
        CHEST,
        tint(LEATHER, 1.36),
        v(0., 0.229, 1.294),
        0.217,
        0.121,
        0.088,
    );
    for s in [-1., 1.] {
        g.line(
            CHEST,
            LEATHER,
            v(s * 0.145, -0.102, 1.026),
            v(s * 0.226, -0.173, 1.314),
            v(s * 0.137, 0., 1.413),
            0.022,
        );
        g.bar(
            CHEST,
            LEATHER,
            v(0.127 * s, 0.291, 1.01),
            v(0.127 * s, 0.339, 1.358),
            0.025,
        );
        g.disc(CHEST, GOLD, v(s * 0.174, -0.123, 1.262), 0.024, 0.015);
    }
    g.bar(
        CHEST,
        TRIM,
        v(-0.262, 0.211, 1.418),
        v(0.262, 0.211, 1.418),
        0.077,
    );
    for s in [-1., 1.] {
        g.bar(
            CHEST,
            LEATHER,
            v(0.154 * s, 0.211, 1.418),
            v(0.193 * s, 0.211, 1.418),
            0.083,
        );
    }
}

pub fn same_paint(a: &[u32], b: &[u32]) -> bool {
    a[..EXTRA] == b[..EXTRA]
}
