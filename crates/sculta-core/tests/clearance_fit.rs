use sculta_core::{
    math::Vec3,
    primitives::make_box,
    spatial::{classify_contact, clearance, section_z, ContactKind},
    PolyMesh,
};

fn bar(x: f64, y: f64, z: f64, at: Vec3) -> PolyMesh {
    let mut mesh = make_box(x, y, z, 0);
    mesh.translate(at);
    mesh
}

fn check_contact(a: &PolyMesh, b: &PolyMesh, expected: ContactKind) {
    for (p, q) in [(a, b), (b, a)] {
        let report = clearance(p, q);
        assert_eq!(report.intersecting, expected == ContactKind::Intersecting, "{report:?}");
        assert_eq!(report.flush_contact, expected == ContactKind::FlushContact, "{report:?}");
        assert_eq!(report.min_distance, 0.0);
        assert_eq!(classify_contact(p, q, 3e-4, None), (expected, 0.0));
    }
}

#[test]
fn thin_insert_inside_a_large_block_is_an_intersection() {
    let block = make_box(300.0, 300.0, 40.0, 0);
    let shim = make_box(1.0, 1.0, 0.035, 1);
    check_contact(&block, &shim, ContactKind::Intersecting);
}

#[test]
fn scaled_cube_overlap_and_contact_are_distinct() {
    for side in [1.0, 1e-4, 5e-8] {
        let a = make_box(side, side, side, 0);
        let mut b = bar(side, side, side, Vec3::new(0.5, 0.5, -0.5) * side);
        check_contact(&a, &b, ContactKind::Intersecting);
        b.translate(Vec3::new(0.0, 0.0, -0.5 * side));
        check_contact(&a, &b, ContactKind::FlushContact);
    }
}

#[test]
fn a_corner_overlap_on_triangulation_seams_is_detected() {
    let mut a = make_box(2.0, 2.0, 2.0, 0);
    a.rotate_deg(90.0, 0.0, 0.0);
    let b = bar(2.0, 2.0, 2.0, Vec3::new(1.9, 1.9, 0.0));
    check_contact(&a, &b, ContactKind::Intersecting);
}

#[test]
fn scaled_crossing_edges_preserve_a_positive_gap() {
    for side in [1.0, 1e-4, 5e-8] {
        let w = 0.2 * side;
        let gap = 1e-4 * side;
        let a = make_box(side, w, w, 0);
        let b = bar(w, side, w, Vec3::new(0.0, 0.0, w + gap));
        for (p, q) in [(&a, &b), (&b, &a)] {
            let distance = clearance(p, q).min_distance;
            assert!((distance - gap).abs() < 1e-10 * side, "{distance} vs {gap}");
            assert_eq!(classify_contact(p, q, 3e-4, None), (ContactKind::NearGap, distance));
        }
    }
}

#[test]
fn a_thin_shim_can_sit_on_or_pierce_the_surface() {
    for angle in [0.0, 30.0] {
        let mut block = make_box(300.0, 300.0, 40.0, 0);
        block.rotate_deg(0.0, angle, 0.0);
        for (depth, expected) in [(0.0, ContactKind::FlushContact), (0.02, ContactKind::Intersecting)] {
            let mut shim = bar(1.0, 1.0, 0.035, Vec3::new(0.0, 0.0, 20.0175 - depth));
            shim.rotate_deg(0.0, angle, 0.0);
            check_contact(&block, &shim, expected);
        }
        let mut lifted = bar(1.0, 1.0, 0.035, Vec3::new(0.0, 0.0, 20.0175 + 1e-6));
        lifted.rotate_deg(0.0, angle, 0.0);
        let (kind, distance) = classify_contact(&block, &lifted, 3e-4, None);
        assert_eq!(kind, ContactKind::NearGap);
        assert!((distance - 1e-6).abs() < 1e-10);
        assert_eq!(clearance(&block, &lifted).min_distance, distance);
    }
}

#[test]
fn rotating_a_flush_joint_preserves_contact() {
    for angle in [0.0, 30.0, 45.0] {
        let mut a = make_box(10.0, 10.0, 2.0, 0);
        let mut b = bar(4.0, 4.0, 2.0, Vec3::new(1.0, 0.0, -2.0));
        a.rotate_deg(0.0, angle, 0.0);
        b.rotate_deg(0.0, angle, 0.0);
        check_contact(&a, &b, ContactKind::FlushContact);
    }
}

#[test]
fn section_area_is_independent_of_world_position() {
    let cube = bar(1.0, 1.0, 1.0, Vec3::new(1e8, 1e8, 0.0));
    let section = section_z(&cube, 0.0);
    assert_eq!(section.loops, 1);
    assert_eq!(section.perimeter, 4.0);
    assert_eq!(section.area, 1.0);
}

#[test]
fn section_preserves_many_independent_holes_and_outlines() {
    let ring = sculta_core::primitives::make_pipe(1.0, 0.5, 2.0, 32, 0).expect("ring");
    let array = sculta_core::ops::array_linear(&ring, 32, Vec3::new(3.0, 0.0, 0.0), false, 1)
        .expect("ring array");
    let half_angle = std::f64::consts::PI / 32.0;
    let ring_area = 16.0 * (2.0 * half_angle).sin() * (1.0 - 0.5_f64.powi(2));
    let ring_perimeter = 64.0 * half_angle.sin() * (1.0 + 0.5);
    let actual = section_z(&array, 0.17);
    assert_eq!(actual.loops, 64);
    assert!((actual.area - 32.0 * ring_area).abs() < 1e-9);
    assert!((actual.perimeter - 32.0 * ring_perimeter).abs() < 1e-9);
}

#[test]
fn transverse_face_piercing_has_a_shared_witness() {
    let mut a = bar(1.0, 0.08, 0.10, Vec3::ZERO);
    let mut b = bar(0.08, 1.0, 0.06, Vec3::new(0.08, 0.10, 0.005));
    for rotation in [0.0, 17.0, 82.0] {
        a.rotate_deg(rotation, 7.0, 3.0);
        b.rotate_deg(rotation, 7.0, 3.0);
        for (p, q) in [(&a, &b), (&b, &a)] {
            let hit = clearance(p, q);
            assert!(hit.intersecting);
            assert_eq!(hit.min_distance, 0.0);
            assert_eq!(hit.closest_a, hit.closest_b);
        }
    }
}

#[test]
fn contact_coplanar_and_positive_gap() {
    let a = bar(1.0, 0.08, 0.10, Vec3::ZERO);
    for (z, gap) in [(0.08, 0.0), (0.081, 0.001), (0.09, 0.01)] {
        let b = bar(0.08, 1.0, 0.06, Vec3::new(0.08, 0.10, z));
        let hit = clearance(&a, &b);
        assert!(!hit.intersecting, "coplanar touch or positive gap must not report intersecting");
        assert_eq!(hit.flush_contact, gap == 0.0);
        assert!((hit.min_distance - gap).abs() < 1e-10);
    }
}

#[test]
fn issue_142_flush_stacked_parts_report_contact_not_intersecting() {
    let mut a = make_box(10.0, 10.0, 2.0, 1);
    a.translate(Vec3::new(0.0, 0.0, 1.0)); // z in [0, 2]
    let mut b = make_box(10.0, 10.0, 2.0, 2);
    b.translate(Vec3::new(0.0, 0.0, 3.0)); // z in [2, 4]

    let rep = clearance(&a, &b);
    assert!(!rep.intersecting, "flush stacked boxes must not report intersecting");
    assert!(rep.flush_contact, "flush stacked boxes must report flush_contact");
    assert_eq!(rep.min_distance, 0.0);
    let s = rep.summary("a", "b");
    assert!(s.contains("CONTACT") && !s.contains("INTERSECTING"), "summary={s}");

    // Cylinder placed flush on top via place_on_mesh (same as `cyl(2, 5) | on(a)`).
    let mut cyl = sculta_core::primitives::make_cylinder(2.0, 5.0, 32, 3);
    sculta_core::spatial::place_on_mesh(&mut cyl, &a, 0.0);
    let crep = clearance(&a, &cyl);
    assert!(!crep.intersecting, "on(a) cylinder must not report intersecting");
    assert!(crep.flush_contact, "on(a) cylinder must report flush_contact");
    assert_eq!(crep.min_distance, 0.0);
    let cs = crep.summary("a", "b");
    assert!(cs.contains("CONTACT") && !cs.contains("INTERSECTING"), "summary={cs}");

    // Actual penetration still reports INTERSECTING.
    let mut pen = make_box(10.0, 10.0, 2.0, 4);
    pen.translate(Vec3::new(0.0, 0.0, 2.5)); // z in [1.5, 3.5], overlaps [1.5, 2.0]
    let prep = clearance(&a, &pen);
    assert!(prep.intersecting, "overlapping boxes must report intersecting");
    assert!(!prep.flush_contact);
    assert!(prep.summary("a", "pen").contains("INTERSECTING"));
}

#[test]
fn contact_band_scales_with_part_size() {
    for (size, gap) in [(1e-3, 1e-6), (1.0, 1e-6), (1e6, 1e-3)] {
        let a = make_box(size, size, size, 0);
        let mut b = make_box(size, size, size, 1);
        b.translate(Vec3::new(size + gap, 0.0, 0.0));
        let hit = clearance(&a, &b);
        assert!(
            !hit.intersecting,
            "size={size}: a {gap} gap must stay clear"
        );
        let rel = (hit.min_distance - gap).abs() / gap;
        assert!(
            rel < 1e-6,
            "size={size}: distance {} vs gap {gap}",
            hit.min_distance
        );

        let mut touching = make_box(size, size, size, 2);
        touching.translate(Vec3::new(size, 0.0, 0.0));
        // Zero distance, not `intersecting`: flush contact may get its own contact kind.
        assert_eq!(
            clearance(&a, &touching).min_distance,
            0.0,
            "size={size}: exact contact must report zero distance"
        );
    }
}

#[test]
fn contained_islands_are_independent_of_order() {
    let outer = bar(0.5, 0.5, 0.5, Vec3::ZERO);
    let inner = bar(0.03, 0.08, 0.01, Vec3::new(0.1, 0.1, 0.1));
    let mut islands = bar(0.05, 0.05, 0.05, Vec3::new(1.0, 0.0, 0.0));
    assert!(!clearance(&islands, &outer).intersecting);
    islands.append_mesh(&inner);
    assert!(clearance(&islands, &outer).intersecting);
    assert!(clearance(&outer, &islands).intersecting);
}

#[test]
fn empty_mesh_has_no_contact() {
    let empty = PolyMesh::new();
    let mesh = make_box(1.0, 1.0, 1.0, 0);
    for (a, b) in [(&empty, &mesh), (&mesh, &empty)] {
        let hit = clearance(a, b);
        assert!(!hit.intersecting);
        assert!(hit.min_distance.is_infinite());
    }
}

#[test]
fn translated_boxes_agree_with_analytical_distance() {
    let a = bar(0.9, 0.07, 0.11, Vec3::ZERO);
    for x in [-0.51_f64, -0.4, 0.0, 0.07, 0.49, 0.65] {
        for y in [-0.4_f64, 0.09, 0.6] {
            for z in [-0.16_f64, -0.02, 0.01, 0.09] {
                let b = bar(0.09, 0.83, 0.05, Vec3::new(x, y, z));
                let distance = Vec3::new(
                    (x.abs() - 0.495).max(0.0),
                    (y.abs() - 0.45).max(0.0),
                    (z.abs() - 0.08).max(0.0),
                )
                .len();
                let result = clearance(&a, &b);
                assert_eq!(result.intersecting, distance == 0.0);
                assert!((result.min_distance - distance).abs() < 1e-8);
            }
        }
    }
}
