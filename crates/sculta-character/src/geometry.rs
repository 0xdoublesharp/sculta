use super::{
    anatomy::Ink,
    rig::{Morph, Quat, COUNT},
    v, Detail, V,
};
use std::f64::consts::{PI, TAU};

/// Two-bone linear weights along a ring. Preserve them through UV splits.
#[derive(Clone, Copy)]
pub struct Bind(pub usize, pub usize, pub f64);
impl From<usize> for Bind {
    fn from(b: usize) -> Self {
        Self(b, b, 0.)
    }
}
impl Bind {
    pub fn smooth(a: usize, b: usize, t: f64) -> Self {
        let x = t.clamp(0., 1.);
        Self(a, b, x * x * (3. - 2. * x))
    }
}
pub struct Vertex {
    pub p: V,
    pub n: V,
    pub uv: [f32; 2],
    pub bind: Bind,
    pub color: Ink,
    pub delta: [V; 2],
}
impl Vertex {
    fn morphed(&self, weights: [f32; 2]) -> V {
        if weights == [0.; 2] {
            return self.p;
        }
        self.p + self.delta[0] * f64::from(weights[0]) + self.delta[1] * f64::from(weights[1])
    }
    pub fn posed(&self, world: &[(Quat, V); COUNT], weights: [f32; 2]) -> V {
        let p = self.morphed(weights);
        let trans = |i: usize| world[i].0.rot(p) + world[i].1;
        trans(self.bind.0).lerp(trans(self.bind.1), self.bind.2)
    }
    // Only the last row of each skin transform affects floor contact.
    pub fn height(&self, rows: &[(V, f64); COUNT], weights: [f32; 2]) -> f64 {
        let p = self.morphed(weights);
        let height = |i: usize| rows[i].0.dot(p) + rows[i].1;
        let a = height(self.bind.0);
        if self.bind.2 == 0. {
            return a;
        }
        a + (height(self.bind.1) - a) * self.bind.2
    }
}

pub fn vertical_rows(world: &[(Quat, V); COUNT]) -> [(V, f64); COUNT] {
    world.map(|(q, t)| (Quat(-q.0, q.1).rot(V::Z), t.z))
}
pub struct Group {
    pub name: String,
    pub morph: Option<Morph>,
    pub vertices: Vec<Vertex>,
    pub tris: Vec<[usize; 3]>,
    pub charts: Vec<crate::atlas::Chart>,
    n: usize,
    seams: Vec<(usize, usize)>,
}
type Row = (V, V, V, Bind);
impl Group {
    pub fn new(name: &str, d: Detail) -> Self {
        Self {
            name: name.into(),
            morph: None,
            vertices: vec![],
            tris: vec![],
            charts: vec![],
            n: match d {
                Detail::Low => 8,
                Detail::Standard => 12,
                Detail::High => 18,
            },
            seams: vec![],
        }
    }
    pub fn finish(&mut self) -> Result<(), String> {
        for &[a, b, c] in &self.tris {
            let p = self.vertices[a].p;
            let cross = (self.vertices[b].p - p).cross(self.vertices[c].p - p);
            if !cross.is_finite() || cross.len_sq() < 1e-30 {
                return Err(format!("{} has a degenerate triangle", self.name));
            }
            for i in [a, b, c] {
                self.vertices[i].n += cross;
            }
        }
        for &(a, b) in &self.seams {
            let n = self.vertices[a].n + self.vertices[b].n;
            self.vertices[a].n = n;
            self.vertices[b].n = n;
        }
        for vertex in &mut self.vertices {
            vertex.n = vertex.n.normalized();
            if !vertex.p.is_finite() || vertex.p.len() > 100. || vertex.n.len_sq() < 0.99 {
                return Err(format!("{} invalid vertex or normal", self.name));
            }
        }
        Ok(())
    }
    pub fn point(&mut self, p: V, bind: Bind, color: Ink, uv: [f32; 2]) {
        self.vertices.push(Vertex {
            p,
            bind,
            color,
            uv,
            n: V::ZERO,
            delta: [V::ZERO; 2],
        });
    }
    // Each section is a centre and two radius vectors. The section frame's normal
    // points toward the next section. Duplicate the meridian for continuous UVs.
    fn surface(&mut self, rows: &[Row], color: Ink, n: usize) {
        // Every ring and both caps use the same angular samples.
        let circle: Vec<_> = (0..n)
            .map(|j| (TAU * j as f64 / n as f64).sin_cos())
            .collect();
        self.vertices.reserve((rows.len() + 2) * (n + 1));
        self.tris.reserve(2 * rows.len() * n);
        let start = self.vertices.len();
        for (k, &(p, x, y, b)) in rows.iter().enumerate() {
            let first = self.vertices.len();
            for i in 0..=n {
                let (s, c) = circle[i % n];
                let j = self.vertices.len();
                self.point(
                    p + x * c + y * s,
                    b,
                    color,
                    [i as f32 / n as f32, 1. - k as f32 / (rows.len() - 1) as f32],
                );
                if i > 0 && k > 0 {
                    let prev = j - n - 1;
                    self.tris
                        .extend([[prev - 1, prev, j], [prev - 1, j, j - 1]]);
                }
            }
            self.seams.push((first, first + n));
        }
        let width = rows
            .iter()
            .map(|r| PI * (r.1.len() + r.2.len()))
            .fold(0., f64::max);
        let height = rows
            .windows(2)
            .map(|s| (s[0].0 - s[1].0).len().hypot(s[0].1.len() - s[1].1.len()))
            .sum();
        self.charts.push(crate::atlas::Chart {
            range: start..self.vertices.len(),
            width,
            height,
        });
        for k in [0, rows.len() - 1] {
            let (p, x, y, b) = rows[k];
            let idx = self.vertices.len();
            self.point(p, b, color, [0.5, 0.5]);
            for (j, &(s, c)) in circle.iter().enumerate() {
                self.point(
                    p + x * c + y * s,
                    b,
                    color,
                    [0.5 + 0.5 * c as f32, 0.5 + 0.5 * s as f32],
                );
                let a = idx + 1 + j;
                let next = idx + 1 + (j + 1) % n;
                self.tris.push(if k == 0 {
                    [idx, next, a]
                } else {
                    [idx, a, next]
                });
            }
            self.charts.push(crate::atlas::Chart {
                range: idx..self.vertices.len(),
                width: 2. * x.len(),
                height: 2. * y.len(),
            });
        }
    }
    /// Elliptical sections, ordered from feet to crown.
    pub fn profile(&mut self, color: Ink, rows: &[(V, f64, f64)], weight: impl Fn(f64) -> Bind) {
        let rows: Vec<_> = rows
            .iter()
            .map(|&(p, x, y)| (p, V::X * x, V::Y * y, weight(p.z)))
            .collect();
        self.surface(&rows, color, self.n * 2);
    }
    pub fn ball(&mut self, bone: usize, col: Ink, p: V, rx: f64, ry: f64, rz: f64) {
        let n = if rx.max(ry).max(rz) > 0.125 {
            self.n * 2
        } else if rx.max(ry).max(rz) < 0.019 {
            self.n * 2 / 3
        } else {
            self.n
        };
        let count = n / 2;
        let rows: Vec<_> = (0..=count)
            .map(|k| {
                let (s, c) = (PI * ((k as f64 + 0.5) / (count + 1) as f64 - 0.5)).sin_cos();
                (
                    p + V::Z * (rz * s),
                    V::X * (rx * c),
                    V::Y * (ry * c),
                    bone.into(),
                )
            })
            .collect();
        self.surface(&rows, col, n);
    }
    /// Parallel transport keeps tapered hair strands and sewn trim from twisting.
    pub fn tube(&mut self, bone: usize, col: Ink, pts: &[(V, f64)]) {
        let mut last = V::ZERO;
        let rows: Vec<_> = pts
            .iter()
            .enumerate()
            .map(|(i, &(p, r))| {
                let dir =
                    (pts[(i + 1).min(pts.len() - 1)].0 - pts[i.saturating_sub(1)].0).normalized();
                if i == 0 {
                    last = if dir.x.abs() < 0.85 { V::X } else { V::Y };
                }
                let side = dir.cross(last).normalized();
                last = side.cross(dir);
                (p, last * r, side * r, bone.into())
            })
            .collect();
        self.surface(&rows, col, (self.n * 2 / 3).max(6))
    }
    pub fn bar(&mut self, b: usize, col: Ink, from: V, to: V, r: f64) {
        self.tube(b, col, &[(from, r), (to, r)])
    }
    pub fn ring(&mut self, b: usize, col: Ink, p: V, rx: f64, ry: f64, rz: f64) {
        self.profile(
            col,
            &[
                (p - V::Z * rz, rx * 0.94, ry * 0.94),
                (p - V::Z * (rz * 0.68), rx, ry),
                (p + V::Z * (rz * 0.68), rx, ry),
                (p + V::Z * rz, rx * 0.94, ry * 0.94),
            ],
            |_| b.into(),
        )
    }
    pub fn disc(&mut self, b: usize, col: Ink, p: V, r: f64, depth: f64) {
        let rows: Vec<_> = [(-1., 0.86), (-0.65, 1.), (0.65, 1.), (1., 0.86)]
            .iter()
            .map(|&(t, m)| {
                (
                    p - V::Y * (t * depth),
                    V::X * (r * m),
                    V::Z * (r * m),
                    b.into(),
                )
            })
            .collect();
        self.surface(&rows, col, self.n * 2);
    }
    pub fn line(&mut self, b: usize, col: Ink, a: V, c: V, d: V, thickness: f64) {
        let path: Vec<_> = (0..=8)
            .map(|i| {
                let t = i as f64 / 8.;
                (a.lerp(c, t).lerp(c.lerp(d, t), t), thickness)
            })
            .collect();
        self.tube(b, col, &path)
    }
}
pub fn row(x: f64, y: f64, z: f64, w: f64, d: f64) -> (V, f64, f64) {
    (v(x, y, z), w, d)
}
