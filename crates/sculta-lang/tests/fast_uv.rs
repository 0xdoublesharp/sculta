use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

#[test]
fn fast_uv_is_explicit_and_deterministic() {
    let mut scene = Scene::new();
    let script = "m = box(2, 1.5, 1) | unwrap(45, 0.01, fast=true)";
    let result = eval_script(&mut scene, Dialect::Pipe, script);
    #[cfg(not(feature = "fast-uv"))]
    assert!(result.unwrap_err().to_string().contains("fast-uv"));
    #[cfg(feature = "fast-uv")]
    {
        result.unwrap();
        let first = scene.merged_mesh(Some("m")).unwrap();
        let mut other = Scene::new();
        eval_script(&mut other, Dialect::Pipe, &script.replace("unwrap", "uv")).unwrap();
        let second = other.merged_mesh(Some("m")).unwrap();
        assert_eq!(first.faces.len(), 6);
        for (i, face) in first.faces.iter().enumerate() {
            assert_eq!(face.uvs, second.faces[i].uvs);
            assert_eq!(face.uvs.len(), face.verts.len());
            assert!(face.uvs.iter().flatten().all(|x| (0.0..=1.0).contains(x)));
            for other in &first.faces[..i] {
                let separated = (0..2).any(|axis| {
                    let interval = |uv: &[[f32; 2]]| {
                        uv.iter()
                            .map(|v| v[axis])
                            .fold((1.0_f32, 0.0_f32), |(lo, hi), x| (lo.min(x), hi.max(x)))
                    };
                    let (a, b) = interval(&face.uvs);
                    let (c, d) = interval(&other.uvs);
                    (a - d).max(c - b) >= 0.01 - 1e-6
                });
                assert!(separated);
            }
        }
    }
}
