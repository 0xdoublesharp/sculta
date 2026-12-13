//! A deterministic, opt-in humanoid asset generator for Sculta.
mod anatomy;
mod atlas;
mod geometry;
mod glb;
mod rig;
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
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accessory {
    pub bone: String,
    pub code: String,
    pub color: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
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
    pub skin: String,
    pub hair_color: String,
    pub iris: String,
    pub coat: String,
    pub accent: String,
    pub leather: String,
    pub trousers: String,
    pub detail: Detail,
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
            skin: "#c78058".into(),
            hair_color: "#442333".into(),
            iris: "#2bb6a5".into(),
            coat: "#19777b".into(),
            accent: "#f26432".into(),
            leather: "#65322a".into(),
            trousers: "#27324b".into(),
            detail: Detail::Standard,
            clips: vec![Clip::Idle, Clip::Walk, Clip::Run, Clip::Wave],
            extras: vec![],
        }
    }
}
impl Recipe {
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
            if !NAMES.contains(&item.bone.as_str()) {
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
    groups: Vec<Group>,
}
impl Character {
    pub fn generate(recipe: Recipe) -> Result<Self, String> {
        Self::build(recipe, true)
    }
    // Preview requests use vertex colors directly and need no UVs or texture.
    fn build(recipe: Recipe, textured: bool) -> Result<Self, String> {
        recipe.validate()?;
        let rig = rig::skeleton(&recipe);
        let mut groups = anatomy::generate(&recipe, &rig)?;
        for g in &mut groups {
            g.finish()?;
        }
        let atlas = if textured {
            atlas::pack(&mut groups)?
        } else {
            atlas::Atlas::default()
        };
        Ok(Self {
            recipe,
            rig,
            groups,
            atlas,
        })
    }
    pub fn recipe(&self) -> &Recipe {
        &self.recipe
    }
    fn pose(&self, clip: Option<Clip>, phase: f64) -> Pose {
        let mut pose = Pose::sample(clip, phase, self.recipe.height);
        if matches!(clip, Some(Clip::Walk | Clip::Run)) {
            let world = pose.transforms(&self.rig);
            let floor = self
                .groups
                .iter()
                .filter(|g| g.name == "Boots")
                .flat_map(|g| &g.vertices)
                .filter(|a| a.p.z == 0.)
                .map(|a| a.posed(&world, pose.face).z)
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
        glb::export(self)
    }
    pub fn atlas_png(&self) -> &[u8] {
        &self.atlas.png
    }
    pub fn chart_sizes(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.atlas.tiles.iter().map(|t| {
            if t.rotated {
                (4 * t.h, 4 * t.w)
            } else {
                (4 * t.w, 4 * t.h)
            }
        })
    }
    pub fn preview(
        &self,
        pose: Option<Clip>,
        phase: f64,
        size: usize,
        view: &str,
    ) -> Result<Vec<u8>, String> {
        use sculta_core::{render, Material, PolyMesh};
        if !(128..=2048).contains(&size) || !(0.0..=1.0).contains(&phase) {
            return Err("size must be 128–2048 and phase 0–1".into());
        }
        let pose = self.pose(pose, phase);
        let world = pose.transforms(&self.rig);
        let mut mesh = PolyMesh::new();
        mesh.smooth_angle_deg = Some(75.);
        mesh.weighted_normals = false;
        let mut materials = std::collections::BTreeMap::new();
        for g in &self.groups {
            let start = mesh.verts.len();
            for a in &g.vertices {
                mesh.verts.push(a.posed(&world, pose.face));
            }
            for &[a, b, c] in &g.tris {
                let col = g.vertices[a].color;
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
        match view {
            "portrait" | "threequarter" => {
                let h = self.recipe.height;
                let head = view == "portrait";
                let z = if head {
                    rig::shape(v(0., 0., 1.72), &self.recipe).z
                } else {
                    h * 0.535
                };
                render::render_camera_png_bytes(
                    &mesh,
                    &render::Camera {
                        eye: [h * 0.69, -h * 2., z + h * 0.20],
                        target: [0., 0., z],
                        up: [0., 0., 1.],
                        width: size,
                        height: size,
                        ortho_height: Some(h * if head { 0.53 } else { 1.27 }),
                        fov_y_degrees: None,
                    },
                )
            }
            _ => render::render_view_png_with_options(
                &mesh,
                size,
                view,
                render::PreviewOptions {
                    hide_labels: true,
                    transparent: false,
                },
            ),
        }
    }
}

#[cfg(test)]
mod tests;
