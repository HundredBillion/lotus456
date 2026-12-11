//! The chart window: a chart's type, titles and range.

use eframe::egui;
use lotus_file::{Block, ChartSpec, ChartType};

pub const TYPES: [(ChartType, &str); 7] = [
    (ChartType::Bar, "Bar"),
    (ChartType::Line, "Line"),
    (ChartType::Area, "Area"),
    (ChartType::Mixed, "Mixed"),
    (ChartType::Pie, "Pie"),
    (ChartType::Xy, "XY"),
    (ChartType::Hlco, "HLCO"),
];

fn type_name(k: ChartType) -> &'static str {
    TYPES
        .iter()
        .find(|(t, _)| *t == k)
        .map_or("Other", |(_, n)| n)
}

/// Chart > Chart Properties, while open.
pub struct ChartWindow {
    /// Which chart (its place in `wb.charts()`).
    pub index: usize,
    spec: ChartSpec,
    titles: [String; 2],
    x_title: String,
    y_title: String,
    /// The charted range, as text; changing it charts the new range.
    range: String,
    old_range: String,
    error: Option<String>,
}

pub enum Outcome {
    Open,
    Closed,
    /// Apply this to the chart.
    Change(ChartSpec),
    Delete,
}

impl ChartWindow {
    pub fn new(index: usize, spec: ChartSpec) -> Self {
        let w = spec.whole();
        let range = format!("{}..{}", w.start, w.end);
        ChartWindow {
            index,
            titles: [
                spec.title[0].clone().unwrap_or_default(),
                spec.title[1].clone().unwrap_or_default(),
            ],
            x_title: spec.x_axis_title.clone().unwrap_or_default(),
            y_title: spec.y_axis_title.clone().unwrap_or_default(),
            old_range: range.clone(),
            range,
            spec,
            error: None,
        }
    }

    /// The chart as the window now has it.
    fn result(&self, wb: &lotus_file::Workbook) -> Result<ChartSpec, String> {
        let mut spec = self.spec.clone();
        if self.range.trim() != self.old_range {
            let t = self.range.trim().to_ascii_uppercase();
            let (a, b) = t.split_once("..").unwrap_or((&t, &t));
            let block = Block::new(
                a.parse().map_err(|e: String| e)?,
                b.parse().map_err(|e: String| e)?,
            );
            let fresh = ChartSpec::of_block(wb, block, spec.kind);
            spec.x = fresh.x;
            spec.series = fresh.series;
        }
        let opt = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
        spec.title = [opt(&self.titles[0]), opt(&self.titles[1])];
        spec.x_axis_title = opt(&self.x_title);
        spec.y_axis_title = opt(&self.y_title);
        Ok(spec)
    }

    pub fn show(&mut self, ctx: &egui::Context, wb: &lotus_file::Workbook) -> Outcome {
        let mut out = Outcome::Open;
        let mut open = true;
        egui::Window::new("Chart Properties")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                egui::Grid::new("chart").num_columns(2).show(ui, |ui| {
                    ui.label("Type");
                    egui::ComboBox::from_id_salt("chart type")
                        .selected_text(type_name(self.spec.kind))
                        .show_ui(ui, |ui| {
                            for (t, n) in TYPES {
                                ui.selectable_value(&mut self.spec.kind, t, n);
                            }
                        });
                    ui.end_row();
                    ui.label("Range");
                    ui.text_edit_singleline(&mut self.range);
                    ui.end_row();
                    ui.label("Title");
                    ui.text_edit_singleline(&mut self.titles[0]);
                    ui.end_row();
                    ui.label("Subtitle");
                    ui.text_edit_singleline(&mut self.titles[1]);
                    ui.end_row();
                    ui.label("X-axis title");
                    ui.text_edit_singleline(&mut self.x_title);
                    ui.end_row();
                    ui.label("Y-axis title");
                    ui.text_edit_singleline(&mut self.y_title);
                    ui.end_row();
                });
                if let Some(e) = &self.error {
                    ui.colored_label(egui::Color32::DARK_RED, e);
                }
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        match self.result(wb) {
                            Ok(spec) => out = Outcome::Change(spec),
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        out = Outcome::Closed;
                    }
                    ui.separator();
                    if ui.button("Delete Chart").clicked() {
                        out = Outcome::Delete;
                    }
                });
            });
        if !open {
            out = Outcome::Closed;
        }
        out
    }
}
