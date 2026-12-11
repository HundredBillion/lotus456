//! Lotus 456: the desktop app. `lotus456 [FILE]` opens a 1-2-3 file.

// A window app on Windows: no console window opens beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod chart_paint;
mod chart_ui;
mod fonts;
mod macro_run;
mod paint;
mod prefs;
mod print_ui;
mod script_dialog;
mod session;
mod ui;
mod updates;
mod versions_ui;

fn main() -> eframe::Result {
    if !updates::is_child() && updates::start_installed(std::env::args_os().skip(1)).is_ok() {
        return Ok(());
    }
    lotus_calc::intl::set(lotus_calc::intl::system());
    prefs::Prefs::load().apply();
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 700.0])
            .with_title("Lotus 456"),
        ..Default::default()
    };
    eframe::run_native(
        "Lotus 456",
        options,
        Box::new(move |_cc| Ok(Box::new(ui::App::new(path)))),
    )
}
