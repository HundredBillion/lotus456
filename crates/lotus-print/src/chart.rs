//! A chart's contents, ready to draw: titles, category labels, series
//! names and values (calculated now), and a value axis with round steps.
//! The app draws these on screen; printing can use the same.

use crate::sheet;
use lotus_calc::{Engine, Value};
use lotus_file::charts::{Chart, ChartType, SeriesType};
use lotus_file::{Block, Workbook};

#[derive(Debug, Clone, PartialEq)]
pub struct SeriesData {
    pub name: String,
    pub values: Vec<Option<f64>>,
    pub kind: SeriesType,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChartData {
    pub kind: ChartType,
    /// Title lines (typed, or from cells).
    pub title: Vec<String>,
    /// Category labels along the X axis (pie: slice names).
    pub categories: Vec<String>,
    /// X values for an XY chart.
    pub x_values: Vec<Option<f64>>,
    pub series: Vec<SeriesData>,
    pub x_title: String,
    pub y_title: String,
    pub axis: Axis,
}

/// The value axis: from `min` to `max` in steps of `step`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl Axis {
    /// Round limits and step covering `lo..=hi` in about five steps,
    /// starting at zero when all values are on one side of it.
    pub fn nice(lo: f64, hi: f64) -> Axis {
        let (mut lo, mut hi) = (lo.min(0.0), hi.max(0.0));
        if (hi - lo).abs() < f64::EPSILON {
            hi = lo + 1.0;
        }
        let raw = (hi - lo) / 5.0;
        let mag = 10f64.powf(raw.log10().floor());
        let step = [1.0, 2.0, 2.5, 5.0, 10.0]
            .iter()
            .map(|m| m * mag)
            .find(|s| *s >= raw)
            .unwrap_or(10.0 * mag);
        lo = (lo / step).floor() * step;
        hi = (hi / step).ceil() * step;
        Axis {
            min: lo,
            max: hi,
            step,
        }
    }

    /// The tick values.
    pub fn ticks(&self) -> Vec<f64> {
        let n = ((self.max - self.min) / self.step).round() as usize;
        (0..=n).map(|i| self.min + i as f64 * self.step).collect()
    }
}

fn cells(b: Block) -> Vec<lotus_file::Address> {
    b.addresses().collect()
}

fn text(wb: &Workbook, eng: &Engine, b: Option<Block>) -> Option<String> {
    let a = b?.start;
    let t = sheet::cell_text(wb, eng, a, 40)?.text;
    Some(t.trim().to_string()).filter(|t| !t.is_empty())
}

/// What `chart` shows, with the workbook's current values.
pub fn data(wb: &Workbook, chart: &Chart) -> ChartData {
    let eng = Engine::new(wb);
    let number = |a| match eng.value(a) {
        Value::Number(n) => Some(n),
        _ => None,
    };
    let categories: Vec<String> = chart
        .x
        .map(|b| {
            cells(b)
                .into_iter()
                .map(|a| {
                    sheet::cell_text(wb, &eng, a, 20)
                        .map(|t| t.text.trim().to_string())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    let x_values = chart
        .x
        .map(|b| cells(b).into_iter().map(number).collect())
        .unwrap_or_default();
    let series: Vec<SeriesData> = chart
        .series
        .iter()
        .enumerate()
        .map(|(i, s)| SeriesData {
            name: text(wb, &eng, s.legend).unwrap_or_else(|| format!("Series {}", i + 1)),
            values: cells(s.data).into_iter().map(number).collect(),
            kind: s.kind,
        })
        .collect();
    let mut title = Vec::new();
    for i in 0..2 {
        if let Some(t) = text(wb, &eng, chart.title_cells[i]).or_else(|| chart.title[i].clone()) {
            title.push(t);
        }
    }
    // Area charts stack their series; the axis must reach the top.
    let stacked = chart.kind == ChartType::Area;
    let (mut lo, mut hi) = (0f64, 0f64);
    let n = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    for k in 0..n {
        let mut sum = 0.0;
        for s in &series {
            if let Some(v) = s.values.get(k).copied().flatten() {
                if stacked {
                    sum += v;
                    hi = hi.max(sum);
                } else {
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
        }
    }
    ChartData {
        kind: chart.kind,
        title,
        categories,
        x_values,
        series,
        x_title: chart.x_axis_title.clone().unwrap_or_default(),
        y_title: chart.y_axis_title.clone().unwrap_or_default(),
        axis: Axis::nice(lo, hi),
    }
}

/// 1-2-3's colours for series A, B, C...: red, green, blue, yellow,
/// magenta, cyan.
pub const SERIES_RGB: [[u8; 3]; 6] = [
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [255, 0, 255],
    [0, 255, 255],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_axes() {
        assert_eq!(
            Axis::nice(10.0, 49.0),
            Axis {
                min: 0.0,
                max: 50.0,
                step: 10.0
            }
        );
        assert_eq!(Axis::nice(0.0, 23.0).step, 5.0);
        assert_eq!(Axis::nice(-3.0, 7.0).min, -4.0);
        assert_eq!(Axis::nice(0.0, 0.0).ticks().len(), 6);
    }
}

// ------------------------------------------------------------ drawing --

use crate::{Align, Rect};

pub type Rgb = [u8; 3];

/// Where text sits relative to its point, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Center,
    Bottom,
}

/// What a chart is drawn on: the screen or a PDF page. Coordinates run
/// right and down.
pub trait Canvas {
    fn fill_rect(&mut self, r: Rect, rgb: Rgb);
    fn stroke_rect(&mut self, r: Rect, rgb: Rgb, width: f32);
    /// A convex polygon.
    fn polygon(&mut self, pts: &[(f32, f32)], fill: Rgb, outline: Option<(Rgb, f32)>);
    fn polyline(&mut self, pts: &[(f32, f32)], rgb: Rgb, width: f32);
    /// Text placed by `at` and the alignment; `upward` text reads from
    /// bottom to top, centred on `at`.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        at: (f32, f32),
        h: Align,
        v: VAlign,
        text: &str,
        size: f32,
        bold: bool,
        upward: bool,
    );
    fn text_width(&mut self, text: &str, size: f32) -> f32;
}

const INK: Rgb = [0, 0, 0];

fn series_rgb(i: usize) -> Rgb {
    SERIES_RGB[i % SERIES_RGB.len()]
}

/// A tick label: whole numbers plain, others with up to two decimals.
pub fn short(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Draw `d` filling `frame` the way 1-2-3 9.8 lays a chart out: titles at
/// the top, legend on the right, value axis with grid lines on the left,
/// categories along the bottom. `u` is the canvas's units per screen
/// pixel at 100% (1.0 on screen, 0.75 for points).
pub fn render(c: &mut dyn Canvas, frame: Rect, d: &ChartData, u: f32) {
    c.fill_rect(frame, [255, 255, 255]);
    c.stroke_rect(frame, INK, u);
    let small = 9.0 * u;
    let pad = 8.0 * u;
    let mut area = Rect::new(
        frame.x0 + pad,
        frame.y0 + pad,
        frame.x1 - pad,
        frame.y1 - pad,
    );
    let cx = (area.x0 + area.x1) / 2.0;
    for (i, t) in d.title.iter().enumerate() {
        let size = if i == 0 { 14.0 } else { 11.0 } * u;
        c.text(
            (cx, area.y0),
            Align::Center,
            VAlign::Top,
            t,
            size,
            i == 0,
            false,
        );
        area.y0 += size * 1.25 + 2.0 * u;
    }
    area.y0 += 4.0 * u;

    // Legend: series names, or for a pie the categories.
    let legend: Vec<(String, Rgb)> = if d.kind == ChartType::Pie {
        d.categories
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), series_rgb(i)))
            .collect()
    } else {
        d.series
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.clone(), series_rgb(i)))
            .collect()
    };
    let legend_w = legend
        .iter()
        .map(|(n, _)| c.text_width(n, small))
        .fold(0.0f32, f32::max)
        + 18.0 * u;
    if !legend.is_empty() && area.x1 - area.x0 > legend_w * 3.0 {
        let row = 12.0 * u;
        let top = (area.y0 + area.y1) / 2.0 - row * legend.len() as f32 / 2.0;
        let x = area.x1 - legend_w;
        for (i, (name, rgb)) in legend.iter().enumerate() {
            let y = top + i as f32 * row;
            let sw = Rect::new(x, y + 2.0 * u, x + 8.0 * u, y + 10.0 * u);
            c.fill_rect(sw, *rgb);
            c.stroke_rect(sw, INK, 0.5 * u);
            c.text(
                (x + 12.0 * u, y + 6.0 * u),
                Align::Left,
                VAlign::Center,
                name,
                small,
                false,
                false,
            );
        }
        area.x1 -= legend_w + 6.0 * u;
    }
    if area.x1 - area.x0 < 20.0 * u || area.y1 - area.y0 < 20.0 * u {
        return;
    }
    if d.kind == ChartType::Pie {
        pie(c, area, d, small, u);
    } else {
        axes(c, area, d, small, u);
    }
}

fn pie(c: &mut dyn Canvas, area: Rect, d: &ChartData, small: f32, u: f32) {
    let Some(s) = d.series.first() else { return };
    let values: Vec<f64> = s.values.iter().map(|v| v.unwrap_or(0.0).max(0.0)).collect();
    let total: f64 = values.iter().sum();
    if total <= 0.0 {
        return;
    }
    let r = ((area.x1 - area.x0).min(area.y1 - area.y0) / 2.0 - 14.0 * u).max(5.0 * u);
    let (cx, cy) = ((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0);
    let at = |a: f64, r: f32| (cx + a.cos() as f32 * r, cy + a.sin() as f32 * r);
    let mut a0 = 0.0f64;
    for (i, v) in values.iter().enumerate() {
        let sweep = v / total * std::f64::consts::TAU;
        // Clockwise from three o'clock, as 1-2-3 draws it; slices over a
        // half turn are drawn in two convex halves.
        let parts = if sweep > std::f64::consts::PI { 2 } else { 1 };
        for part in 0..parts {
            let (s0, sw) = (
                a0 + sweep * part as f64 / parts as f64,
                sweep / parts as f64,
            );
            let steps = ((sw * 24.0).ceil() as usize).max(2);
            let mut pts = vec![(cx, cy)];
            pts.extend((0..=steps).map(|k| at(s0 + sw * k as f64 / steps as f64, r)));
            c.polygon(&pts, series_rgb(i), Some((INK, 0.5 * u)));
        }
        let mid = a0 + sweep / 2.0;
        c.text(
            at(mid, r + 10.0 * u),
            Align::Center,
            VAlign::Center,
            &format!("{:.1}%", v / total * 100.0),
            small,
            false,
            false,
        );
        a0 += sweep;
    }
}

#[allow(clippy::needless_range_loop)] // k indexes values and positions together
fn axes(c: &mut dyn Canvas, area: Rect, d: &ChartData, small: f32, u: f32) {
    let ticks = d.axis.ticks();
    let label_w = ticks
        .iter()
        .map(|t| c.text_width(&short(*t), small))
        .fold(0.0f32, f32::max);
    let y_title = if d.y_title.is_empty() { 0.0 } else { 12.0 * u };
    let x_title = if d.x_title.is_empty() { 0.0 } else { 12.0 * u };
    let plot = Rect::new(
        area.x0 + y_title + label_w + 6.0 * u,
        area.y0 + 4.0 * u,
        area.x1 - 4.0 * u,
        area.y1 - 14.0 * u - x_title,
    );
    if plot.x1 - plot.x0 < 10.0 * u || plot.y1 - plot.y0 < 10.0 * u {
        return;
    }
    let y_of = |v: f64| {
        let t = ((v - d.axis.min) / (d.axis.max - d.axis.min)) as f32;
        plot.y1 - t * (plot.y1 - plot.y0)
    };
    for t in &ticks {
        let y = y_of(*t);
        c.polyline(&[(plot.x0, y), (plot.x1, y)], INK, u);
        c.text(
            (plot.x0 - 4.0 * u, y),
            Align::Right,
            VAlign::Center,
            &short(*t),
            small,
            false,
            false,
        );
    }
    c.stroke_rect(plot, INK, u);
    if !d.y_title.is_empty() {
        c.text(
            (area.x0 + 5.0 * u, (plot.y0 + plot.y1) / 2.0),
            Align::Center,
            VAlign::Center,
            &d.y_title,
            small,
            false,
            true,
        );
    }
    if !d.x_title.is_empty() {
        c.text(
            ((plot.x0 + plot.x1) / 2.0, area.y1),
            Align::Center,
            VAlign::Bottom,
            &d.x_title,
            small,
            false,
            false,
        );
    }
    let n = d
        .series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(0)
        .max(d.categories.len());
    if n == 0 {
        return;
    }
    let width = plot.x1 - plot.x0;
    // XY: X positions from the X values; areas edge to edge; else the
    // middle of each category's slot.
    let xs: Vec<f32> = if d.kind == ChartType::Xy {
        let vals: Vec<f64> = d.x_values.iter().flatten().copied().collect();
        let (lo, hi) = vals
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        let span = if hi > lo { hi - lo } else { 1.0 };
        (0..n)
            .map(|k| {
                let v = d.x_values.get(k).copied().flatten().unwrap_or(lo);
                plot.x0 + ((v - lo) / span) as f32 * width
            })
            .collect()
    } else if d.kind == ChartType::Area && n > 1 {
        (0..n)
            .map(|k| plot.x0 + width / (n - 1) as f32 * k as f32)
            .collect()
    } else {
        (0..n)
            .map(|k| plot.x0 + width / n as f32 * (k as f32 + 0.5))
            .collect()
    };
    if d.kind != ChartType::Xy {
        for (k, cat) in d.categories.iter().enumerate().take(n) {
            c.text(
                (xs[k], plot.y1 + 3.0 * u),
                Align::Center,
                VAlign::Top,
                cat,
                small,
                false,
                false,
            );
        }
    }
    let value = |i: usize, k: usize| {
        d.series
            .get(i)
            .and_then(|s| s.values.get(k).copied().flatten())
    };
    let kind_of = |s: &SeriesData| match d.kind {
        ChartType::Bar => SeriesType::Bar,
        ChartType::Line | ChartType::Xy => SeriesType::Line,
        ChartType::Area => SeriesType::Area,
        ChartType::Hlco => SeriesType::Hlco,
        _ => s.kind,
    };

    if d.kind == ChartType::Area {
        // Stacked, each series on the ones before it.
        let mut base = vec![0.0f64; n];
        for (i, _) in d.series.iter().enumerate() {
            let top: Vec<f64> = (0..n)
                .map(|k| base[k] + value(i, k).unwrap_or(0.0))
                .collect();
            for k in 0..n.saturating_sub(1) {
                let quad = [
                    (xs[k], y_of(base[k])),
                    (xs[k], y_of(top[k])),
                    (xs[k + 1], y_of(top[k + 1])),
                    (xs[k + 1], y_of(base[k + 1])),
                ];
                c.polygon(&quad, series_rgb(i), None);
            }
            let line: Vec<(f32, f32)> = (0..n).map(|k| (xs[k], y_of(top[k]))).collect();
            c.polyline(&line, INK, u);
            base = top;
        }
        return;
    }
    if d.kind == ChartType::Hlco {
        // Series A high, B low, C close, D open.
        let tick = 6.0 * u;
        for k in 0..n {
            if let (Some(h), Some(l)) = (value(0, k), value(1, k)) {
                c.polyline(
                    &[(xs[k], y_of(h)), (xs[k], y_of(l))],
                    series_rgb(0),
                    2.0 * u,
                );
            }
            if let Some(v) = value(2, k) {
                c.polyline(
                    &[(xs[k], y_of(v)), (xs[k] + tick, y_of(v))],
                    series_rgb(2),
                    2.0 * u,
                );
            }
            if let Some(v) = value(3, k) {
                c.polyline(
                    &[(xs[k] - tick, y_of(v)), (xs[k], y_of(v))],
                    series_rgb(3),
                    2.0 * u,
                );
            }
        }
        return;
    }
    // Bars side by side in each category, then lines with markers.
    let bars: Vec<usize> = (0..d.series.len())
        .filter(|&i| kind_of(&d.series[i]) == SeriesType::Bar)
        .collect();
    let zero = y_of(0f64.clamp(d.axis.min, d.axis.max));
    if !bars.is_empty() {
        let group = width / n as f32 * 0.7;
        let w = group / bars.len() as f32;
        for (j, &i) in bars.iter().enumerate() {
            for k in 0..n {
                let Some(v) = value(i, k) else { continue };
                let x0 = xs[k] - group / 2.0 + j as f32 * w;
                let (y0, y1) = (zero.min(y_of(v)), zero.max(y_of(v)));
                let r = Rect::new(x0, y0, x0 + w, y1);
                c.fill_rect(r, series_rgb(i));
                c.stroke_rect(r, INK, 0.5 * u);
            }
        }
    }
    for (i, s) in d.series.iter().enumerate() {
        if kind_of(s) != SeriesType::Line {
            continue;
        }
        let pts: Vec<(f32, f32)> = (0..n)
            .filter_map(|k| Some((xs[k], y_of(value(i, k)?))))
            .collect();
        if pts.len() > 1 {
            c.polyline(&pts, series_rgb(i), 1.5 * u);
        }
        for (x, y) in pts {
            let m = Rect::new(x - 2.5 * u, y - 2.5 * u, x + 2.5 * u, y + 2.5 * u);
            c.fill_rect(m, series_rgb(i));
            c.stroke_rect(m, INK, 0.5 * u);
        }
    }
}
