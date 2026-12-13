//! A single paintable sRGB texture. Pack via bin-packing on a four-pixel grid.
//! Charts share no pixels. Each includes a four-pixel color bleed on each edge.
use crate::Group;
use sculta_core::packing::pack_square;
use std::{ops::Range, sync::Arc};
pub struct Chart {
    pub range: Range<usize>,
    pub width: f64,
    pub height: f64,
}
pub const SIZE: usize = 1024;
const CELL: usize = 4;
const GRID: usize = SIZE / CELL;
#[derive(Default, Debug, Clone, Copy)]
pub struct Tile {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub rotated: bool,
}

fn layout(sizes: &[(usize, usize)]) -> Option<Vec<Tile>> {
    let cells: Vec<_> = sizes.iter().map(|&(w, h)| (w as u32, h as u32)).collect();
    Some(
        pack_square(&cells, GRID as u32)?
            .into_iter()
            .zip(sizes)
            .map(|((x, y, rotated), &(w, h))| {
                let (w, h) = if rotated { (h, w) } else { (w, h) };
                Tile {
                    x: x as usize,
                    y: y as usize,
                    w,
                    h,
                    rotated,
                }
            })
            .collect(),
    )
}
#[derive(Default, Clone)]
pub struct Atlas {
    pub png: Arc<[u8]>,
    pub tiles: Arc<[Tile]>,
    pub passes: usize,
}
impl Tile {
    pub fn uv(&self, [u, v]: [f32; 2]) -> [f32; 2] {
        let [u, v] = if self.rotated { [1. - v, u] } else { [u, v] };
        let map = |x: usize, w: usize, u: f32| ((x + 1) as f32 + (w - 2) as f32 * u) / GRID as f32;
        [map(self.x, self.w, u), map(self.y, self.h, v)]
    }
}

pub fn pack(groups: &[Arc<Group>]) -> Result<Atlas, String> {
    let dims: Vec<_> = groups
        .iter()
        .flat_map(|g| g.charts.iter().map(|c| (c.width, c.height)))
        .collect();
    let area: f64 = dims.iter().map(|(w, h)| w * h).sum();
    let mut density = GRID as f64 * (0.73 / area).sqrt();
    let mut passes = 0;
    let mut tiles = None;
    for _ in 0..16 {
        let units = |v: f64| (v * density).ceil().max(1.) as usize + 2;
        let sizes: Vec<_> = dims.iter().map(|&(w, h)| (units(w), units(h))).collect();
        density *= 0.93;
        if sizes.iter().map(|(w, h)| w * h).sum::<usize>() > GRID * GRID {
            continue;
        }
        passes += 1;
        tiles = layout(&sizes);
        if tiles.is_some() {
            break;
        }
    }
    let tiles = tiles.ok_or("could not fit character texture")?;
    let mut occupied = [false; GRID * GRID];
    for t in &tiles {
        for y in t.y..t.y + t.h {
            for x in t.x..t.x + t.w {
                if std::mem::replace(&mut occupied[y * GRID + x], true) {
                    return Err("overlapping charts".into());
                }
            }
        }
    }
    Ok(Atlas {
        tiles: tiles.into(),
        passes,
        ..Default::default()
    })
}

impl Atlas {
    // Tile boundaries lie on the CELL grid. Paint one row of every band
    // and let the encoder repeat it, including bleed and unused space.
    pub fn paint(&mut self, groups: &[Arc<Group>], palette: &[u32]) -> Result<(), String> {
        let mut pixels = vec![0; SIZE * GRID * 3];
        let inks = groups
            .iter()
            .flat_map(|g| g.charts.iter().map(|c| g.vertices[c.range.start].color));
        for (t, ink) in self.tiles.iter().zip(inks) {
            let color = ink.resolve(palette).to_be_bytes();
            for y in t.y..t.y + t.h {
                let start = (y * SIZE + t.x * CELL) * 3;
                for pixel in pixels[start..start + t.w * CELL * 3].as_chunks_mut::<3>().0 {
                    pixel.copy_from_slice(&color[1..]);
                }
            }
        }
        self.png = Arc::from(sculta_core::render::encode_rgb_png_bands(
            SIZE, GRID, CELL, pixels,
        )?);
        Ok(())
    }
}
