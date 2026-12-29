//! Preview opaque, indexed triangles with existing smooth normals. Skip the
//! polygon, crease and material passes when the producer already has them.
use super::{
    apply_ssao_and_silhouettes, encode_png, project, quad_view_specs, single_view, Camera, Frame,
    Vec3, ViewSpec, RENDER_POOL,
};
use crate::math::Aabb;

/// Parallel arrays of vertex positions, unit normals and display RGB in 0..1.
pub struct TrianglePreview<'a> {
    pub positions: &'a [Vec3],
    pub normals: &'a [Vec3],
    pub colors: &'a [[f32; 3]],
    pub indices: &'a [[usize; 3]],
}

impl TrianglePreview<'_> {
    /// Use the same framing as a label-free Sculta preview.
    pub fn view_png(&self, size: usize, view: &str) -> Result<Vec<u8>, String> {
        let size = size.clamp(128, 2048);
        let view = view.to_ascii_lowercase();
        if matches!(view.as_str(), "quad" | "all") {
            let mut bounds = Aabb::empty();
            for &p in self.positions {
                bounds.include(p);
            }
            self.render(size, size, &quad_view_specs(bounds.size(), size), None)
        } else {
            self.render(size, size, &[single_view(&view, size)?], None)
        }
    }

    /// Explicit orthographic framing. Return None when the input needs
    /// perspective or near-plane clipping by the full renderer.
    pub fn camera_png(&self, camera: &Camera) -> Result<Option<Vec<u8>>, String> {
        let f = Frame::from_vertices(camera, self.positions)?;
        if f.perspective || self.positions.iter().any(|&p| f.distance(p) < f.near) {
            return Ok(None);
        }
        let vp = (0, 0, camera.width as i32, camera.height as i32);
        self.render(camera.width, camera.height, &[("", f.axes, vp)], Some(&f))
            .map(Some)
    }

    fn render(
        &self,
        width: usize,
        height: usize,
        views: &[ViewSpec<'_>],
        frame: Option<&Frame>,
    ) -> Result<Vec<u8>, String> {
        let n = self.positions.len();
        if self.indices.is_empty()
            || self.normals.len() != n
            || self.colors.len() != n
            || self.positions.iter().any(|p| !p.is_finite())
            || self.indices.iter().flatten().any(|&i| i >= n)
        {
            return Err("invalid indexed triangle data".into());
        }
        let mut screen = vec![[0.; 3]; n];
        let mut shaded = vec![[0.; 3]; n];
        RENDER_POOL.with(|pool| {
            let mut fb = pool.borrow_mut();
            fb.reset(width, height);
            fb.alpha.clear();
            for (_, cam, vp) in views {
                let bounds = project(self.positions, &mut screen, cam, vp, frame, true);
                let key = (cam.right * 0.45 + cam.up * 0.65 - cam.fwd * 0.62).normalized();
                let fill = (-cam.right * 0.6 + cam.up * 0.3 - cam.fwd * 0.5).normalized();
                for ((dst, &normal), color) in shaded.iter_mut().zip(self.normals).zip(self.colors)
                {
                    let light = (0.32
                        + 0.08 * normal.z
                        + 0.52 * normal.dot(key).max(0.)
                        + 0.18 * normal.dot(fill).max(0.)) as f32;
                    *dst = color.map(|c| (c * light * 255.).clamp(0., 255.));
                }
                for &[a, b, c] in self.indices {
                    let p = self.positions[a];
                    if (self.positions[b] - p)
                        .cross(self.positions[c] - p)
                        .dot(cam.fwd)
                        >= 0.
                    {
                        continue;
                    }
                    fb.raster_tri_gouraud_lazy(
                        None, screen[a], screen[b], screen[c], *vp,
                        |rot| super::rotate_rgb(shaded[a], shaded[b], shaded[c], rot),
                    );
                }
                apply_ssao_and_silhouettes(&mut fb, bounds);
            }
            Ok(encode_png(&fb))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_views_and_malformed_buffers() {
        let mut mesh = TrianglePreview {
            positions: &[Vec3::ZERO, Vec3::X, Vec3::Z],
            normals: &[-Vec3::Y; 3],
            colors: &[[1., 0., 0.]; 3],
            indices: &[[0, 1, 2]],
        };
        let front = mesh.view_png(128, "front").unwrap();
        assert_ne!(front, mesh.view_png(128, "back").unwrap());
        assert!(mesh.view_png(128, "quad").unwrap().starts_with(b"\x89PNG"));
        assert!(mesh.view_png(128, "flat").is_err());
        mesh.indices = &[[0, 1, 3]];
        assert!(mesh.view_png(128, "front").is_err());
        mesh.indices = &[[0, 1, 2]];
        mesh.normals = &[];
        assert!(mesh.view_png(128, "front").is_err());
    }
}
