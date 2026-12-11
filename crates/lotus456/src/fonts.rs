//! Typefaces for cell text. 1-2-3 files name Windows fonts (Arial, Times
//! New Roman); the app uses those when the system has them, or the
//! Liberation fonts that share their metrics, and otherwise egui's own
//! font with a drawn-over bold.

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use lotus_print::fonts::{paths, Family};
use std::sync::Arc;

/// Which cell faces were found.
#[derive(Debug, Clone, Copy, Default)]
pub struct Faces {
    sans: bool,
    sans_bold: bool,
    serif: bool,
    serif_bold: bool,
}

/// Load the system fonts into `ctx`.
pub fn install(ctx: &egui::Context) -> Faces {
    let mut defs = FontDefinitions::default();
    let mut add = |name: &str, paths: &[&str]| -> bool {
        let Some(bytes) = paths.iter().find_map(|p| std::fs::read(p).ok()) else {
            return false;
        };
        defs.font_data
            .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
        // Fall back to egui's fonts for characters the face lacks.
        let mut chain = vec![name.to_string()];
        chain.extend(defs.families[&FontFamily::Proportional].iter().cloned());
        defs.families.insert(FontFamily::Name(name.into()), chain);
        true
    };
    let faces = Faces {
        sans: add("sans", paths(Family::Sans, false, false)),
        sans_bold: add("sans-bold", paths(Family::Sans, true, false)),
        serif: add("serif", paths(Family::Serif, false, false)),
        serif_bold: add("serif-bold", paths(Family::Serif, true, false)),
    };
    ctx.set_fonts(defs);
    faces
}

impl Faces {
    /// The family for a 1-2-3 typeface name, and whether bold still has to
    /// be drawn over (no bold face).
    pub fn family(&self, typeface: Option<&str>, bold: bool) -> (FontFamily, bool) {
        let serif = Family::of(typeface) == Family::Serif;
        let (have, have_bold, name) = if serif && self.serif {
            (self.serif, self.serif_bold, "serif")
        } else {
            (self.sans, self.sans_bold, "sans")
        };
        match (have, bold) {
            (false, _) => (FontFamily::Proportional, bold),
            (true, true) if have_bold => (FontFamily::Name(format!("{name}-bold").into()), false),
            (true, b) => (FontFamily::Name(name.into()), b),
        }
    }
}
