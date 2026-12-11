//! Charts on screen: lotus-print's chart layout drawn with egui.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, Vec2};
use lotus_print::chart::{render, Canvas, ChartData, Rgb, VAlign};
use lotus_print::Align;

struct Screen<'a> {
    p: &'a egui::Painter,
}

fn rgb([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn rect(r: lotus_print::Rect) -> Rect {
    Rect::from_min_max(Pos2::new(r.x0, r.y0), Pos2::new(r.x1, r.y1))
}

impl Canvas for Screen<'_> {
    fn fill_rect(&mut self, r: lotus_print::Rect, c: Rgb) {
        self.p.rect_filled(rect(r), 0.0, rgb(c));
    }
    fn stroke_rect(&mut self, r: lotus_print::Rect, c: Rgb, width: f32) {
        self.p.rect_stroke(
            rect(r),
            0.0,
            Stroke::new(width, rgb(c)),
            egui::StrokeKind::Inside,
        );
    }
    fn polygon(&mut self, pts: &[(f32, f32)], fill: Rgb, outline: Option<(Rgb, f32)>) {
        let pts = pts.iter().map(|&(x, y)| Pos2::new(x, y)).collect();
        let stroke = outline.map_or(Stroke::NONE, |(c, w)| Stroke::new(w, rgb(c)));
        self.p.add(Shape::convex_polygon(pts, rgb(fill), stroke));
    }
    fn polyline(&mut self, pts: &[(f32, f32)], c: Rgb, width: f32) {
        let pts = pts.iter().map(|&(x, y)| Pos2::new(x, y)).collect();
        self.p.add(Shape::line(pts, Stroke::new(width, rgb(c))));
    }
    fn text(
        &mut self,
        at: (f32, f32),
        h: Align,
        v: VAlign,
        text: &str,
        size: f32,
        bold: bool,
        upward: bool,
    ) {
        let ink = Color32::BLACK;
        let g = self
            .p
            .layout_no_wrap(text.to_string(), FontId::proportional(size), ink);
        let at = Pos2::new(at.0, at.1);
        if upward {
            // Rotated a quarter turn back, centred on `at`.
            let s = g.size();
            let pos = at + Vec2::new(-s.y / 2.0, s.x / 2.0);
            self.p.add(
                egui::epaint::TextShape::new(pos, g, ink).with_angle(-std::f32::consts::FRAC_PI_2),
            );
            return;
        }
        let anchor = match (h, v) {
            (Align::Left, VAlign::Top) => Align2::LEFT_TOP,
            (Align::Left, VAlign::Center) => Align2::LEFT_CENTER,
            (Align::Left, VAlign::Bottom) => Align2::LEFT_BOTTOM,
            (Align::Center, VAlign::Top) => Align2::CENTER_TOP,
            (Align::Center, VAlign::Center) => Align2::CENTER_CENTER,
            (Align::Center, VAlign::Bottom) => Align2::CENTER_BOTTOM,
            (Align::Right, VAlign::Top) => Align2::RIGHT_TOP,
            (Align::Right, VAlign::Center) => Align2::RIGHT_CENTER,
            (Align::Right, VAlign::Bottom) => Align2::RIGHT_BOTTOM,
        };
        let pos = anchor.anchor_size(at, g.size()).min;
        self.p.galley(pos, g.clone(), ink);
        if bold {
            self.p.galley(pos + Vec2::new(0.6, 0.0), g, ink);
        }
    }
    fn text_width(&mut self, text: &str, size: f32) -> f32 {
        self.p
            .layout_no_wrap(text.to_string(), FontId::proportional(size), Color32::BLACK)
            .size()
            .x
    }
}

/// Draw `d` filling `frame`; `scale` sizes the text (1.0 = 100%).
pub fn draw(p: &egui::Painter, frame: Rect, d: &ChartData, scale: f32) {
    let r = lotus_print::Rect::new(frame.min.x, frame.min.y, frame.max.x, frame.max.y);
    render(&mut Screen { p }, r, d, scale);
}
