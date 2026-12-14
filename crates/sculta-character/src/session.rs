//! One active character. Derived data lives only as long as its inputs.
use crate::{glb, Character, Clip, Recipe};
use std::sync::{Arc, Mutex, OnceLock};

struct Draft {
    colors: Vec<[f32; 3]>,
    indices: Vec<[usize; 3]>,
}
impl Draft {
    fn new(model: &Character) -> Self {
        let mut colors = Vec::with_capacity(model.vertices());
        let mut indices = Vec::with_capacity(model.triangles());
        for g in &model.groups {
            let offset = colors.len();
            indices.extend(g.tris.iter().map(|tri| tri.map(|i| offset + i)));
            colors.extend(
                g.vertices
                    .iter()
                    .map(|a| crate::rgb(a.color.resolve(&model.palette))),
            );
        }
        Self { colors, indices }
    }
}

pub struct Session {
    draft: Arc<OnceLock<Draft>>,
    pub(crate) model: Character,
    prepared: Option<Arc<glb::Prepared>>,
    bytes: Arc<OnceLock<Vec<u8>>>,
    topology: Arc<Mutex<Option<sculta_core::PolyMesh>>>,
}

impl Session {
    /// Validate and create geometry. No texture or GLB work until requested.
    pub fn new(recipe: Recipe) -> Result<Self, String> {
        Ok(Self {
            model: Character::build(recipe, false)?,
            prepared: None,
            bytes: Default::default(),
            topology: Default::default(),
            draft: Default::default(),
        })
    }

    pub fn recipe(&self) -> &Recipe {
        self.model.recipe()
    }

    /// Stage an independent revision. Immutable parts can be shared even if
    /// a later export fails and the caller keeps the old revision.
    pub fn revised(&self, recipe: Recipe) -> Result<Self, String> {
        let old = &self.model;
        let mut model = Character::assemble(recipe, Some(old))?;
        let same_geometry = model.groups.len() == old.groups.len()
            && model
                .groups
                .iter()
                .zip(&old.groups)
                .all(|(a, b)| Arc::ptr_eq(a, b));
        // Extra meshes use solid materials, so editing them leaves the
        // paintable texture untouched. The built-ins always come first.
        let builtins = |m: &Character| m.groups.len() - m.recipe.extras.len();
        let same_atlas = same_geometry
            || (builtins(old) == builtins(&model)
                && model
                    .groups
                    .iter()
                    .zip(&old.groups)
                    .take(builtins(old))
                    .all(|(a, b)| Arc::ptr_eq(a, b)));
        let same_texture = model.recipe.texture == old.recipe.texture;
        if same_texture && same_atlas {
            model.atlas = old.atlas.clone();
            if !crate::anatomy::same_paint(&model.palette, &old.palette) {
                model.atlas.png = Arc::default();
            }
        }
        let same_materials = model.recipe.extras == old.recipe.extras;
        let prepared = if same_geometry && same_materials && same_texture {
            self.prepared.clone()
        } else {
            None
        };
        let bytes = if model.recipe == old.recipe {
            Arc::clone(&self.bytes)
        } else {
            Default::default()
        };
        let reuse_preview = same_geometry && model.palette == old.palette;
        let draft = if reuse_preview {
            Arc::clone(&self.draft)
        } else {
            Default::default()
        };
        let topology = if reuse_preview {
            Arc::clone(&self.topology)
        } else {
            Default::default()
        };
        Ok(Self {
            model,
            prepared,
            bytes,
            topology,
            draft,
        })
    }
    /// Update from a complete recipe, retaining the previous state on error.
    pub fn update(&mut self, recipe: Recipe) -> Result<(), String> {
        *self = self.revised(recipe)?;
        Ok(())
    }
    pub fn atlas_png(&mut self) -> Result<&[u8], String> {
        self.model.texture()?;
        Ok(self.model.atlas_png())
    }
    pub fn glb(&mut self) -> Result<&[u8], String> {
        self.model.texture()?;
        let prepared = self
            .prepared
            .get_or_insert_with(|| Arc::new(glb::Prepared::new(&self.model)));
        Ok(self.bytes.get_or_init(|| prepared.export(&self.model)))
    }
    pub fn preview(
        &self,
        pose: Option<Clip>,
        phase: f64,
        size: usize,
        view: &str,
    ) -> Result<Vec<u8>, String> {
        let mut topology = self.topology.lock().map_err(|_| "preview unavailable")?;
        self.model.render(&mut topology, pose, phase, size, view)
    }
    /// Approximate smooth shading using skinned bind normals. Geometry,
    /// expressions and camera framing match the full preview.
    pub fn draft(
        &self,
        pose: Option<Clip>,
        phase: f64,
        size: usize,
        view: &str,
    ) -> Result<Vec<u8>, String> {
        if !(128..=2048).contains(&size) || !(0.0..=1.).contains(&phase) {
            return Err("size must be 128–2048 and phase 0–1".into());
        }
        let data = self.draft.get_or_init(|| Draft::new(&self.model));
        let sample = self.model.pose(pose, phase);
        let world = sample.transforms(&self.model.rig);
        let mut positions = Vec::with_capacity(data.colors.len());
        let mut normals = Vec::with_capacity(data.colors.len());
        for g in &self.model.groups {
            let weights = sample.weights(g.morph);
            for a in &g.vertices {
                positions.push(a.posed(&world, weights));
                let b = a.bind;
                let n = world[b.0].0.rot(a.n);
                normals.push(if b.2 == 0. || b.0 == b.1 {
                    n
                } else {
                    n.lerp(world[b.1].0.rot(a.n), b.2).normalized()
                });
            }
        }
        let preview = sculta_core::render::TrianglePreview {
            positions: &positions,
            normals: &normals,
            colors: &data.colors,
            indices: &data.indices,
        };
        if let Some(camera) = self.model.camera(size, view) {
            if let Some(bytes) = preview.camera_png(&camera)? {
                return Ok(bytes);
            }
            self.preview(pose, phase, size, view)
        } else {
            preview.view_png(size, view)
        }
    }
    pub fn joint_positions(
        &self,
        pose: Option<Clip>,
        phase: f64,
    ) -> Result<[[f64; 3]; crate::rig::COUNT], String> {
        self.model.joint_positions(pose, phase)
    }
}
