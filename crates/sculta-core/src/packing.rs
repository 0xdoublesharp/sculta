//! The same single-sheet solver for authored character tiles and fast LSCM layouts.
use bin_packing::two_d::{
    solve_2d, RectDemand2D, Sheet2D, TwoDAlgorithm, TwoDOptions, TwoDProblem,
};

/// Integer offsets and quarter-turn flags in input order. A partial sheet is a miss.
pub fn pack_square(sizes: &[(u32, u32)], side: u32) -> Option<Vec<(u32, u32, bool)>> {
    if sizes.is_empty()
        || sizes
            .iter()
            .any(|&(w, h)| w == 0 || h == 0 || w > side || h > side)
    {
        return None;
    }
    let problem = TwoDProblem {
        sheets: vec![Sheet2D {
            name: "atlas".into(),
            width: side,
            height: side,
            quantity: Some(1),
            cost: 1.,
            kerf: 0,
            edge_kerf_relief: false,
        }],
        demands: sizes
            .iter()
            .enumerate()
            .map(|(i, &(width, height))| RectDemand2D {
                name: i.to_string(),
                width,
                height,
                quantity: 1,
                can_rotate: true,
            })
            .collect(),
    };
    let solution = solve_2d(
        problem,
        TwoDOptions {
            algorithm: TwoDAlgorithm::MaxRectsBestShortSideFit,
            seed: Some(13),
            ..Default::default()
        },
    )
    .ok()?;
    let [sheet] = solution.layouts.as_slice() else {
        return None;
    };
    if !solution.unplaced.is_empty() || sheet.placements.len() != sizes.len() {
        return None;
    }
    // Names carry source indices through sorting, rotation and equal dimensions.
    let mut result = vec![None; sizes.len()];
    for p in &sheet.placements {
        let i = p.name.parse::<usize>().ok()?;
        let &(w, h) = sizes.get(i)?;
        let (w, h) = if p.rotated { (h, w) } else { (w, h) };
        if (p.width, p.height) != (w, h) || p.x > side - w || p.y > side - h || result[i].is_some()
        {
            return None;
        }
        result[i] = Some((p.x, p.y, p.rotated));
    }
    result.into_iter().collect()
}

/// Round padded rectangles outwards. Rounding down could introduce UV overlaps.
pub(crate) fn fast_layout(
    sizes: &[(f64, f64)],
    bin: f64,
    pad: f64,
    _policy: &crate::uv_policy::UvPolicy,
) -> Option<Vec<(f64, f64, bool)>> {
    const SIDE: u32 = 1_000_000;
    let scale = f64::from(SIDE) / bin;
    let units = |x: f64| ((x + pad) * scale).ceil().max(1.) as u32;
    let dims: Vec<_> = sizes.iter().map(|&(w, h)| (units(w), units(h))).collect();
    let pos = |x| f64::from(x) / scale + pad * 0.5;
    Some(
        pack_square(&dims, SIDE)?
            .into_iter()
            .map(|(x, y, r)| (pos(x), pos(y), r))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::pack_square;
    #[test]
    fn placement_preserves_source_indices_and_bounds() {
        for n in [4, 12, 50, 120, 555] {
            let sizes: Vec<_> = (0..n)
                .map(|i| (3 + (i * 11) % 29, 4 + (i * 7) % 22))
                .collect();
            let packed = pack_square(&sizes, 512).unwrap();
            assert_eq!(packed, pack_square(&sizes, 512).unwrap());
            let mut used = vec![false; 512 * 512];
            for ((x, y, rotated), (w, h)) in packed.into_iter().zip(sizes) {
                let (w, h) = if rotated { (h, w) } else { (w, h) };
                assert!(x + w <= 512 && y + h <= 512);
                for j in y..y + h {
                    for i in x..x + w {
                        assert!(!std::mem::replace(&mut used[(j * 512 + i) as usize], true));
                    }
                }
            }
        }
        assert!(pack_square(&[(6, 6), (6, 6)], 10).is_none());
        assert!(pack_square(&[(0, 1)], 10).is_none());
    }
}
