//! Range > Version Manager: a named range's versions (make one, show one,
//! delete one, comment on one) and the file's version groups (make one
//! from the versions showing, show one, delete one), as 1-2-3's Version
//! Manager does them.

use eframe::egui;
use lotus_file::versions::Versions;

/// The Version Manager window, while open.
#[derive(Default)]
pub struct VersionWindow {
    /// The named range whose versions are listed.
    pub range: String,
    /// The version selected (for its comment).
    selected: Option<String>,
    comment: String,
    new_version: String,
    new_group: String,
}

/// What the user asked for.
pub enum Action {
    NewVersion(String, Option<String>),
    Show(String, String),
    Delete(String, String),
    Comment(String, String, String),
    NewGroup(Option<String>),
    ShowGroup(String),
    DeleteGroup(String),
}

pub enum Outcome {
    Open,
    Closed,
    Do(Action),
}

impl VersionWindow {
    pub fn new(range: String) -> Self {
        VersionWindow {
            range,
            ..Default::default()
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, names: &[String], v: &Versions) -> Outcome {
        let mut out = Outcome::Open;
        let mut open = true;
        egui::Window::new("Version Manager")
            .open(&mut open)
            .collapsible(false)
            .show(ctx, |ui| {
                if names.is_empty() {
                    ui.label("Versions are of named ranges: name a range first (Range > Name).");
                    return;
                }
                egui::ComboBox::from_label("Range")
                    .selected_text(&self.range)
                    .show_ui(ui, |ui| {
                        for n in names {
                            if ui.selectable_label(&self.range == n, n).clicked() {
                                self.range = n.clone();
                                self.selected = None;
                            }
                        }
                    });
                let range = v.range(&self.range);
                let current = range.and_then(|r| r.current.clone());
                match range {
                    Some(r) if !r.versions.is_empty() => {
                        egui::Grid::new("versions").striped(true).show(ui, |ui| {
                            ui.strong("Version");
                            ui.strong("By");
                            ui.strong("Comment");
                            ui.label("");
                            ui.end_row();
                            for ver in &r.versions {
                                let is_current = current.as_deref() == Some(ver.name.as_str());
                                let label = if is_current {
                                    format!("▶ {}", ver.name)
                                } else {
                                    ver.name.clone()
                                };
                                let picked = self.selected.as_deref() == Some(ver.name.as_str());
                                if ui.selectable_label(picked, label).clicked() {
                                    self.selected = Some(ver.name.clone());
                                    self.comment = ver.history.comment.clone().unwrap_or_default();
                                }
                                ui.label(&ver.history.modifier);
                                ui.label(ver.history.comment.as_deref().unwrap_or(""));
                                ui.horizontal(|ui| {
                                    if ui.button("Show").clicked() {
                                        out = Outcome::Do(Action::Show(
                                            r.name.clone(),
                                            ver.name.clone(),
                                        ));
                                    }
                                    // 1-2-3 keeps the version showing.
                                    let del =
                                        ui.add_enabled(!is_current, egui::Button::new("Delete"));
                                    if del.clicked() {
                                        out = Outcome::Do(Action::Delete(
                                            r.name.clone(),
                                            ver.name.clone(),
                                        ));
                                    }
                                });
                                ui.end_row();
                            }
                        });
                        if let Some(sel) = self.selected.clone() {
                            ui.horizontal(|ui| {
                                ui.label(format!("Comment on {sel}:"));
                                ui.text_edit_singleline(&mut self.comment);
                                if ui.button("Set").clicked() {
                                    out = Outcome::Do(Action::Comment(
                                        r.name.clone(),
                                        sel,
                                        self.comment.clone(),
                                    ));
                                }
                            });
                        }
                    }
                    _ => {
                        ui.label("This range has no versions yet.");
                    }
                }
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_version).hint_text("Version name"),
                    );
                    if ui.button("New Version").clicked() {
                        let name = self.new_version.trim();
                        let name = (!name.is_empty()).then(|| name.to_string());
                        out = Outcome::Do(Action::NewVersion(self.range.clone(), name));
                        self.new_version.clear();
                    }
                });
                ui.label("A new version holds what is in the range now, and shows.");

                ui.separator();
                ui.strong("Version groups");
                if v.groups.is_empty() {
                    ui.label("None yet.");
                }
                egui::Grid::new("groups").striped(true).show(ui, |ui| {
                    for g in &v.groups {
                        ui.label(&g.name);
                        let members: Vec<String> = g
                            .members
                            .iter()
                            .map(|m| format!("{}: {}", m.range, m.version))
                            .collect();
                        ui.label(members.join(", "));
                        ui.horizontal(|ui| {
                            if ui.button("Show").clicked() {
                                out = Outcome::Do(Action::ShowGroup(g.name.clone()));
                            }
                            if ui.button("Delete").clicked() {
                                out = Outcome::Do(Action::DeleteGroup(g.name.clone()));
                            }
                        });
                        ui.end_row();
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_group).hint_text("Group name"));
                    if ui.button("New Group").clicked() {
                        let name = self.new_group.trim();
                        let name = (!name.is_empty()).then(|| name.to_string());
                        out = Outcome::Do(Action::NewGroup(name));
                        self.new_group.clear();
                    }
                });
                ui.label("A new group holds the version showing in each range with versions.");
            });
        if !open {
            return Outcome::Closed;
        }
        out
    }
}
