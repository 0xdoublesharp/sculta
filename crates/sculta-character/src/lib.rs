//! A deterministic, opt-in humanoid asset generator for Sculta.
mod anatomy;
pub mod asset;
mod atlas;
mod check;
pub use check::{Check, Role};
mod geometry;
mod glb;
mod motion;
mod rig;
mod session;
pub use session::Session;
use std::sync::{Arc, OnceLock};
pub mod workflow;

use geometry::Group;
pub use rig::{Clip, NAMES};
use rig::{Pose, Rig};
use sculta_core::math::Vec3 as V;
use serde::{Deserialize, Serialize};
fn v(x: f64, y: f64, z: f64) -> V {
    V::new(x, y, z)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hair {
    Crop,
    Braids,
    Bun,
    Bald,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ears {
    Human,
    Elf,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    Low,
    Standard,
    High,
}
/// Paintable UV islands or one exact sRGB swatch per generated surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextureMode {
    Paintable,
    Palette,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accessory {
    pub bone: String,
    pub code: String,
    pub color: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Recipe {
    pub name: String,
    pub height: f64,
    pub build: f64,
    pub head_scale: f64,
    pub eye_scale: f64,
    pub hair: Hair,
    pub ears: Ears,
    pub goggles: bool,
    pub backpack: bool,
    pub scarf: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub expressive: bool,
    pub skin: String,
    pub hair_color: String,
    pub iris: String,
    pub coat: String,
    pub accent: String,
    pub leather: String,
    pub trousers: String,
    pub detail: Detail,
    pub texture: TextureMode,
    pub clips: Vec<Clip>,
    pub extras: Vec<Accessory>,
}
impl Default for Recipe {
    fn default() -> Self {
        Self {
            name: "Piper".into(),
            height: 1.65,
            build: 1.,
            head_scale: 1.,
            eye_scale: 1.,
            hair: Hair::Braids,
            ears: Ears::Elf,
            goggles: true,
            backpack: true,
            scarf: true,
            expressive: false,
            skin: "#c78058".into(),
            hair_color: "#442333".into(),
            iris: "#2bb6a5".into(),
            coat: "#19777b".into(),
            accent: "#f26432".into(),
            leather: "#65322a".into(),
            trousers: "#27324b".into(),
            detail: Detail::Standard,
            texture: TextureMode::Paintable,
            clips: vec![Clip::Idle, Clip::Walk, Clip::Run, Clip::Wave],
            extras: vec![],
        }
    }
}
impl Recipe {
    // These fields affect every generated part, the bind skeleton, or the
    // boot samples used to keep walking and running clips grounded.
    fn same_shape(&self, old: &Recipe) -> bool {
        self.height == old.height
            && self.build == old.build
            && self.head_scale == old.head_scale
            && self.detail == old.detail
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 64
            || self.name.chars().any(char::is_control)
        {
            return Err("name must be 1–64 printable characters".into());
        }
        for (key, val, lo, hi) in [
            ("height", self.height, 0.5, 3.),
            ("build", self.build, 0.75, 1.35),
            ("head_scale", self.head_scale, 0.8, 1.3),
            ("eye_scale", self.eye_scale, 0.7, 1.2),
        ] {
            if !(lo..=hi).contains(&val) {
                return Err(format!("{key} must be in {lo}..={hi}"));
            }
        }
        for (i, c) in self.clips.iter().enumerate() {
            if self.clips[..i].contains(c) {
                return Err("duplicate clip".into());
            }
        }
        if self.extras.len() > 12 {
            return Err("at most 12 custom accessories".into());
        }
        for item in &self.extras {
            if !NAMES.contains(&item.bone.as_str())
                && !motion::SOCKETS.contains(&item.bone.as_str())
            {
                return Err(format!("unknown bone '{}'", item.bone));
            }
            if item.code.chars().count() > 4096 {
                return Err("maximum 4096 characters of Sculta-Pipe per accessory".into());
            }
            color(&item.color)?;
        }
        for col in [
            &self.skin,
            &self.hair_color,
            &self.iris,
            &self.coat,
            &self.accent,
            &self.leather,
            &self.trousers,
        ] {
            color(col)?;
        }
        Ok(())
    }
}
fn color(s: &str) -> Result<u32, String> {
    s.strip_prefix('#')
        .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .ok_or_else(|| format!("expected #RRGGBB color, received {s:?}"))
}
fn rgb(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|n| ((c >> n) & 255) as f32 / 255.)
}

pub struct Character {
    atlas: atlas::Atlas,
    recipe: Recipe,
    rig: Rig,
    groups: Vec<Arc<Group>>,
    palette: Vec<u32>,
    motion: Arc<[OnceLock<motion::Track>; Clip::ALL.len()]>,
    verification: Arc<OnceLock<check::Verification>>,
}
impl Character {
    pub fn generate(recipe: Recipe) -> Result<Self, String> {
        Self::build(recipe, true)
    }
    // Preview requests use vertex colors directly and need no UVs or texture.
    fn build(recipe: Recipe, textured: bool) -> Result<Self, String> {
        let mut model = Self::assemble(recipe, None)?;
        if textured {
            model.texture()?;
        }
        Ok(model)
    }
    fn assemble(recipe: Recipe, previous: Option<&Character>) -> Result<Self, String> {
        recipe.validate()?;
        let palette = anatomy::palette(&recipe)?;
        let rig = rig::skeleton(&recipe);
        let groups = anatomy::generate(&recipe, &rig, previous)?;
        let motion = previous
            // The fall rests on the generated outfit, head and hair. Rigid
            // custom extras never lift the body off the floor.
            .filter(|p| {
                recipe.same_shape(&p.recipe)
                    && recipe.expressive == p.recipe.expressive
                    && p.groups
                        .iter()
                        .filter(|g| !g.charts.is_empty())
                        .map(Arc::as_ptr)
                        .eq(groups
                            .iter()
                            .filter(|g| !g.charts.is_empty())
                            .map(Arc::as_ptr))
            })
            .map(|p| Arc::clone(&p.motion))
            .unwrap_or_default();
        let verification = previous
            .filter(|old| {
                recipe.clips == old.recipe.clips
                    && Arc::ptr_eq(&motion, &old.motion)
                    && groups
                        .iter()
                        .map(Arc::as_ptr)
                        .eq(old.groups.iter().map(Arc::as_ptr))
            })
            .map(|old| Arc::clone(&old.verification))
            .unwrap_or_default();
        Ok(Self {
            recipe,
            palette,
            rig,
            groups,
            motion,
            verification,
            atlas: atlas::Atlas::default(),
        })
    }
    fn texture(&mut self) -> Result<(), String> {
        if self.recipe.texture == TextureMode::Palette {
            if self.atlas.png.is_empty() {
                self.atlas.png = atlas::swatches(&self.groups, &self.palette, self.texture_size())?;
            }
            return Ok(());
        }
        if self.atlas.tiles.is_empty() {
            self.atlas = atlas::pack(&self.groups)?;
        }
        if self.atlas.png.is_empty() {
            self.atlas.paint(&self.groups, &self.palette)?;
        }
        Ok(())
    }
    /// Posed joint locations in metres, Z up, in the same order as NAMES.
    pub fn joint_positions(
        &self,
        clip: Option<Clip>,
        phase: f64,
    ) -> Result<[[f64; 3]; rig::COUNT], String> {
        if !(0.0..=1.0).contains(&phase) {
            return Err("phase must be 0–1".into());
        }
        let world = self.pose(clip, phase).transforms(&self.rig);
        Ok(std::array::from_fn(|i| {
            let (q, t) = world[i];
            let p = q.rot(self.rig[i].origin) + t;
            [p.x, p.y, p.z]
        }))
    }
    pub fn recipe(&self) -> &Recipe {
        &self.recipe
    }
    fn pose(&self, clip: Option<Clip>, phase: f64) -> Pose {
        let mut pose = Pose::sample(clip, phase, self.recipe.height);
        if self.recipe.expressive {
            if let Some(c) = clip {
                pose.follow_through(c, phase);
            }
        }
        if matches!(clip, Some(Clip::Walk | Clip::Run)) {
            let [l, r] = self.sole_heights(&pose);
            pose.lift.z -= l.min(r);
        } else if clip == Some(Clip::Death) {
            let rows = &geometry::vertical_rows(&pose.transforms(&self.rig));
            let floor = self
                .groups
                .iter()
                .filter(|g| !g.charts.is_empty())
                .flat_map(|g| {
                    let weights = pose.weights(g.morph);
                    g.vertices.iter().map(move |a| a.height(rows, weights))
                })
                .fold(f64::INFINITY, f64::min);
            pose.lift.z -= floor;
        }
        pose
    }
    pub fn vertices(&self) -> usize {
        self.groups.iter().map(|g| g.vertices.len()).sum()
    }
    pub fn triangles(&self) -> usize {
        self.groups.iter().map(|g| g.tris.len()).sum()
    }
    pub fn glb(&self) -> Vec<u8> {
        glb::Prepared::new(self).export(self)
    }
    pub fn atlas_png(&self) -> &[u8] {
        &self.atlas.png
    }
    /// Side length of the selected square base-color image in pixels.
    pub fn texture_size(&self) -> usize {
        match self.recipe.texture {
            TextureMode::Paintable => atlas::SIZE,
            TextureMode::Palette => {
                let count = self.chart_count();
                let side = count.isqrt();
                (side + usize::from(side * side < count)).next_power_of_two()
            }
        }
    }
    fn chart_count(&self) -> usize {
        self.groups.iter().map(|g| g.charts.len()).sum()
    }
    pub fn chart_sizes(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let swatches = if self.recipe.texture == TextureMode::Palette && !self.atlas.png.is_empty()
        {
            self.chart_count()
        } else {
            0
        };
        self.atlas
            .tiles
            .iter()
            .map(|t| {
                if t.rotated {
                    (4 * t.h, 4 * t.w)
                } else {
                    (4 * t.w, 4 * t.h)
                }
            })
            .chain(std::iter::repeat_n((1, 1), swatches))
    }
    pub fn preview(
        &self,
        pose: Option<Clip>,
        phase: f64,
        size: usize,
        view: &str,
    ) -> Result<Vec<u8>, String> {
        self.render(&mut None, pose, phase, size, view)
    }
    fn camera(&self, size: usize, view: &str) -> Option<sculta_core::render::Camera> {
        if !matches!(view, "portrait" | "threequarter") {
            return None;
        }
        let h = self.recipe.height;
        let head = view == "portrait";
        let z = if head {
            rig::shape(v(0., 0., 1.72), &self.recipe).z
        } else {
            h * 0.535
        };
        Some(sculta_core::render::Camera {
            eye: [h * 0.69, -h * 2., z + h * 0.20],
            target: [0., 0., z],
            up: [0., 0., 1.],
            width: size,
            height: size,
            ortho_height: Some(h * if head { 0.53 } else { 1.27 }),
            fov_y_degrees: None,
        })
    }

    fn render(
        &self,
        cache: &mut Option<sculta_core::PolyMesh>,
        pose: Option<Clip>,
        phase: f64,
        size: usize,
        view: &str,
    ) -> Result<Vec<u8>, String> {
        use sculta_core::render;
        if !(128..=2048).contains(&size) || !(0.0..=1.0).contains(&phase) {
            return Err("size must be 128–2048 and phase 0–1".into());
        }
        let pose = self.pose(pose, phase);
        let world = pose.transforms(&self.rig);
        let mesh = cache.get_or_insert_with(|| self.topology());
        let mut verts = mesh.verts.iter_mut();
        for g in &self.groups {
            let weights = pose.weights(g.morph);
            for (a, out) in g.vertices.iter().zip(&mut verts) {
                *out = a.posed(&world, weights);
            }
        }
        match self.camera(size, view) {
            Some(camera) => render::render_camera_png_bytes(mesh, &camera),
            None => render::render_view_png_with_options(
                mesh,
                size,
                view,
                render::PreviewOptions {
                    hide_labels: true,
                    ..Default::default()
                },
            ),
        }
    }
    fn topology(&self) -> sculta_core::PolyMesh {
        use sculta_core::{Material, PolyMesh};
        let mut mesh = PolyMesh::new();
        mesh.verts.reserve(self.vertices());
        mesh.faces.reserve(self.triangles());
        mesh.smooth_angle_deg = Some(75.);
        mesh.weighted_normals = false;
        let mut materials = std::collections::BTreeMap::new();
        for g in &self.groups {
            let start = mesh.verts.len();
            mesh.verts.resize(start + g.vertices.len(), V::ZERO);
            for &[a, b, c] in &g.tris {
                let col = g.vertices[a].color.resolve(&self.palette);
                let mat = *materials.entry(col).or_insert_with(|| {
                    let [r, g, b] = rgb(col);
                    let i = mesh.materials.len();
                    mesh.materials.push(Material {
                        color: [r, g, b, 1.],
                        ..Default::default()
                    });
                    i as u16
                });
                let i = mesh.add_face(vec![start + a, start + b, start + c], 0, None);
                mesh.faces[i].mat_id = mat;
            }
        }

        mesh
    }
}

#[cfg(test)]
mod tests;
