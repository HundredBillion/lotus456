//! Drawing 1-2-3's cell colours: text colours, fills (solid, hatched and
//! graded) and border lines.

use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Shape, Stroke, TextureHandle};
use lotus_file::colors::{rgb, Fill, GradientFrom, Line, LineStyle, Pattern};
use std::collections::HashMap;

/// A palette colour, or `None` for transparent.
pub fn color(index: u16) -> Option<Color32> {
    rgb(index).map(|[r, g, b]| Color32::from_rgb(r, g, b))
}

/// Hatch textures, made once per pattern and colour pair.
#[derive(Default)]
pub struct Tiles(HashMap<Fill, TextureHandle>);

impl Tiles {
    fn get(&mut self, ctx: &egui::Context, fill: Fill, tile: [u8; 8]) -> &TextureHandle {
        self.0.entry(fill).or_insert_with(|| {
            let fg = color(fill.pattern_color).unwrap_or(Color32::TRANSPARENT);
            let bg = color(fill.background).unwrap_or(Color32::TRANSPARENT);
            let pixels = (0..64)
                .map(|i| {
                    if tile[i / 8] & (0x80 >> (i % 8)) != 0 {
                        fg
                    } else {
                        bg
                    }
                })
                .collect();
            let img = egui::ColorImage::new([8, 8], pixels);
            ctx.load_texture("fill", img, egui::TextureOptions::NEAREST_REPEAT)
        })
    }
}

pub use lotus_print::is_plain_white;

/// Paint `fill` over `cell`.
pub fn fill(painter: &egui::Painter, tiles: &mut Tiles, cell: Rect, fill: Fill) {
    let fg = color(fill.pattern_color);
    let bg = color(fill.background);
    match fill.pattern() {
        None => {}
        Some(Pattern::Tile(t)) if t == [0xFF; 8] => {
            if let Some(c) = fg {
                painter.rect_filled(cell, 0.0, c);
            }
        }
        Some(Pattern::Tile(t)) if t == [0; 8] => {
            if let Some(c) = bg {
                painter.rect_filled(cell, 0.0, c);
            }
        }
        Some(Pattern::Tile(t)) => {
            let ctx = painter.ctx();
            let tex = tiles.get(ctx, fill, t).id();
            // Tiles line up with the window's pixels, as in 1-2-3.
            let ppp = ctx.pixels_per_point();
            let uv = Rect::from_min_max(
                (cell.min.to_vec2() * ppp / 8.0).to_pos2(),
                (cell.max.to_vec2() * ppp / 8.0).to_pos2(),
            );
            painter.image(tex, cell, uv, Color32::WHITE);
        }
        Some(Pattern::Gradient(from)) => {
            let (Some(fg), Some(bg)) = (fg, bg) else {
                return;
            };
            let mid = fg.lerp_to_gamma(bg, 0.5);
            // Corner colours: top-left, top-right, bottom-right, bottom-left.
            let corners = match from {
                GradientFrom::Top => [fg, fg, bg, bg],
                GradientFrom::Bottom => [bg, bg, fg, fg],
                GradientFrom::Left => [fg, bg, bg, fg],
                GradientFrom::Right => [bg, fg, fg, bg],
                GradientFrom::TopRight => [mid, fg, mid, bg],
                GradientFrom::BottomLeft => [mid, bg, mid, fg],
            };
            let mut m = Mesh::default();
            for (p, c) in [
                cell.left_top(),
                cell.right_top(),
                cell.right_bottom(),
                cell.left_bottom(),
            ]
            .into_iter()
            .zip(corners)
            {
                m.colored_vertex(p, c);
            }
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            painter.add(Shape::mesh(m));
        }
    }
}

/// Draw a border line from `a` to `b` (horizontal or vertical).
pub fn line(painter: &egui::Painter, a: Pos2, b: Pos2, l: Line) {
    let Some(c) = color(l.color) else {
        return;
    };
    // On pixel centres, so 1-pixel lines stay sharp.
    let snap = |p: Pos2| {
        Pos2::new(
            painter.round_to_pixel_center(p.x),
            painter.round_to_pixel_center(p.y),
        )
    };
    let (a, b) = (snap(a), snap(b));
    let thin = Stroke::new(1.0, c);
    let pts = [a, b];
    match l.style {
        LineStyle::Thin | LineStyle::Other(_) => {
            painter.line_segment(pts, thin);
        }
        LineStyle::Thick => {
            painter.line_segment(pts, Stroke::new(2.0, c));
        }
        LineStyle::Double => {
            // One pixel either side of the edge, as 1-2-3 draws it.
            let off = if a.y == b.y {
                egui::vec2(0.0, 1.0)
            } else {
                egui::vec2(1.0, 0.0)
            };
            painter.line_segment([a - off, b - off], thin);
            painter.line_segment([a + off, b + off], thin);
        }
        LineStyle::FineDash => {
            painter.extend(Shape::dashed_line(&pts, thin, 3.0, 2.0));
        }
        LineStyle::Dotted => {
            painter.extend(Shape::dashed_line(&pts, thin, 1.0, 1.0));
        }
        LineStyle::Dashed => {
            painter.extend(Shape::dashed_line(&pts, thin, 9.0, 5.0));
        }
        LineStyle::DashDot => {
            painter.extend(Shape::dashed_line_with_offset(
                &pts,
                thin,
                &[8.0, 2.0],
                &[3.0, 3.0],
                0.0,
            ));
        }
    }
}
