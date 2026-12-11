//! A script's dialog box on screen: the dialog editor's layout (twips,
//! 15 to a pixel) drawn with egui, and what the user does in it sent back
//! to the script as a [`DialogAction`].

use std::collections::HashMap;

use eframe::egui::{self, Align2, Color32, Key, Rect, Stroke, Vec2};
use lotus_file::scripts::ControlClass;
use lotus_macro::dialogs::{DialogAction, DialogState};

/// Twips to pixels.
const TWIPS: f32 = 15.0;

/// What the window keeps between frames while a dialog is up.
#[derive(Default)]
pub struct DialogBufs {
    /// Text being typed in text and combo boxes, by control.
    pub texts: HashMap<usize, String>,
    /// An action to send with the next state (a click that came with a
    /// text change: the text goes first).
    pub pending: Option<DialogAction>,
}

impl DialogBufs {
    /// The answer to send now, given what the user did this frame.
    fn answer(&mut self, d: &DialogState, act: Option<DialogAction>) -> Option<DialogAction> {
        let act = act?;
        // Text typed and not sent yet goes first; the action after.
        let typed = self
            .texts
            .iter()
            .find(|(c, t)| d.controls.get(**c).is_some_and(|k| k.caption != **t))
            .map(|(c, t)| (*c, t.clone()));
        if let Some((c, t)) = typed {
            if !matches!(&act, DialogAction::Text(x, _) if *x == c) {
                self.pending = Some(act);
            }
            self.texts.clear();
            return Some(DialogAction::Text(c, t));
        }
        self.texts.clear();
        Some(act)
    }
}

/// Put `w` at the left of `r` (as Windows draws labels, check boxes and
/// option buttons), centred up and down.
fn left(ui: &mut egui::Ui, r: Rect, w: impl egui::Widget) -> egui::Response {
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(r)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| ui.add(w),
    )
    .inner
}

fn px(t: i32) -> f32 {
    t as f32 / TWIPS
}

/// Draw dialog `d`; Some(action) when the user did something.
pub fn show(ctx: &egui::Context, d: &DialogState, bufs: &mut DialogBufs) -> Option<DialogAction> {
    if let Some(a) = bufs.pending.take() {
        return Some(a);
    }
    let mut act = None;
    let size = Vec2::new(px(d.width).max(120.0), (px(d.height) - 24.0).max(40.0));
    let mut open = true;
    egui::Window::new(if d.caption.is_empty() {
        d.name.as_str()
    } else {
        d.caption.as_str()
    })
    .id(egui::Id::unique(("script-dialog", d.name.as_str())))
    .collapsible(false)
    .resizable(false)
    .open(&mut open)
    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
    .show(ctx, |ui| {
        // 1-2-3 draws dialogs in 8-point MS Sans Serif (11 pixels).
        let st = ui.style_mut();
        for f in st.text_styles.values_mut() {
            f.size = 11.0;
        }
        st.spacing.button_padding = Vec2::new(3.0, 1.0);
        st.spacing.interact_size.y = 14.0;
        st.spacing.icon_width = 12.0;
        st.spacing.icon_width_inner = 6.0;
        let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let at = |c: usize| {
            let (x, y) = d.place(c);
            let k = &d.controls[c];
            Rect::from_min_size(
                area.min + Vec2::new(px(x), px(y)),
                Vec2::new(px(k.width), px(k.height)),
            )
        };
        // Frames first, so their controls draw over them.
        for (c, k) in d.controls.iter().enumerate() {
            if k.class == ControlClass::Frame && k.visible {
                let r = at(c);
                let p = ui.painter();
                p.rect_stroke(
                    r.shrink(2.0).translate(Vec2::new(0.0, 4.0)),
                    2.0,
                    Stroke::new(1.0, Color32::GRAY),
                    egui::StrokeKind::Inside,
                );
                let font = egui::TextStyle::Body.resolve(ui.style());
                let g = p.layout_no_wrap(k.caption.clone(), font, ui.visuals().text_color());
                let tr = Rect::from_min_size(
                    r.min + Vec2::new(8.0, 0.0),
                    g.size() + Vec2::new(4.0, 0.0),
                );
                p.rect_filled(tr, 0.0, ui.visuals().window_fill());
                p.galley(tr.min + Vec2::new(2.0, 0.0), g, ui.visuals().text_color());
            }
        }
        for c in d.tab_order() {
            let k = &d.controls[c];
            if !k.visible {
                continue;
            }
            let r = at(c);
            ui.add_enabled_ui(k.enabled, |ui| match k.class {
                ControlClass::CommandButton => {
                    let text = if k.default {
                        egui::RichText::new(&k.caption).strong()
                    } else {
                        egui::RichText::new(&k.caption)
                    };
                    if ui.put(r, egui::Button::new(text)).clicked() {
                        act = Some(DialogAction::Click(c));
                    }
                }
                ControlClass::CheckBox => {
                    let mut on = k.value != 0;
                    if left(ui, r, egui::Checkbox::new(&mut on, &k.caption)).clicked() {
                        act = Some(DialogAction::Click(c));
                    }
                }
                ControlClass::OptionButton => {
                    if left(ui, r, egui::RadioButton::new(k.value != 0, &k.caption)).clicked() {
                        act = Some(DialogAction::Click(c));
                    }
                }
                ControlClass::TextBox => {
                    let buf = bufs.texts.entry(c).or_insert_with(|| k.caption.clone());
                    let resp = ui.put(r, egui::TextEdit::singleline(buf));
                    if resp.lost_focus() && *buf != k.caption {
                        act = Some(DialogAction::Text(c, buf.clone()));
                    }
                }
                ControlClass::ComboBox => {
                    let mut chosen = None;
                    ui.put(r, |ui: &mut egui::Ui| {
                        egui::ComboBox::from_id_salt(("combo", c))
                            .selected_text(k.caption.as_str())
                            .width(r.width())
                            .show_ui(ui, |ui| {
                                for (i, it) in k.items.iter().enumerate() {
                                    if ui.selectable_label(i as i32 == k.list_index, it).clicked() {
                                        chosen = Some(i as i32);
                                    }
                                }
                            })
                            .response
                    });
                    if let Some(i) = chosen {
                        act = Some(DialogAction::Pick(c, i));
                    }
                }
                ControlClass::ListBox => {
                    let p = ui.painter();
                    p.rect_filled(r, 0.0, ui.visuals().extreme_bg_color);
                    p.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0, Color32::GRAY),
                        egui::StrokeKind::Inside,
                    );
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(2.0)));
                    egui::ScrollArea::vertical()
                        .id_salt(("list", c))
                        .max_height(r.height() - 4.0)
                        .show(&mut child, |ui| {
                            ui.set_width(r.width() - 8.0);
                            for (i, it) in k.items.iter().enumerate() {
                                if ui.selectable_label(i as i32 == k.list_index, it).clicked() {
                                    act = Some(DialogAction::Pick(c, i as i32));
                                }
                            }
                        });
                }
                ControlClass::Label => {
                    left(ui, r, egui::Label::new(k.caption.as_str()).extend());
                }
                ControlClass::Image => {
                    let p = ui.painter();
                    p.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0, Color32::GRAY),
                        egui::StrokeKind::Inside,
                    );
                    if ui
                        .interact(r, ui.scope_id().with(("image", c)), egui::Sense::click())
                        .clicked()
                    {
                        act = Some(DialogAction::Click(c));
                    }
                }
                ControlClass::Frame | ControlClass::Other(_) => {}
            });
        }
    });
    let enter = ctx.input(|i| i.key_pressed(Key::Enter));
    let default = d.controls.iter().position(|k| {
        k.class == ControlClass::CommandButton && k.default && k.enabled && k.visible
    });
    match &act {
        None if ctx.input(|i| i.key_pressed(Key::Escape)) || !open => {
            act = Some(DialogAction::Close)
        }
        None if enter => act = default.map(DialogAction::Click),
        // Enter in a text box: the text, then the default button.
        Some(DialogAction::Text(..)) if enter => bufs.pending = default.map(DialogAction::Click),
        _ => {}
    }
    bufs.answer(d, act)
}
