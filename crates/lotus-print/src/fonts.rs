//! Finding the typefaces 1-2-3 files name. Files name Windows fonts
//! (Arial, Times New Roman); these are used when the system has them, or
//! the Liberation fonts that share their metrics.

/// The two families cell text is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Sans,
    Serif,
}

impl Family {
    /// The family for a 1-2-3 typeface name.
    pub fn of(typeface: Option<&str>) -> Family {
        let serif = typeface.is_some_and(|t| {
            let t = t.to_ascii_lowercase();
            t.contains("times") || t.contains("roman") || t.contains("serif") && !t.contains("sans")
        });
        if serif {
            Family::Serif
        } else {
            Family::Sans
        }
    }
}

/// Where a face may be, most wanted first.
pub fn paths(family: Family, bold: bool, italic: bool) -> &'static [&'static str] {
    match (family, bold, italic) {
        (Family::Sans, false, false) => &[
            "C:\\Windows\\Fonts\\arial.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/usr/share/fonts/TTF/arial.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
        ],
        (Family::Sans, true, false) => &[
            "C:\\Windows\\Fonts\\arialbd.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/usr/share/fonts/TTF/arialbd.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf",
        ],
        (Family::Sans, false, true) => &[
            "C:\\Windows\\Fonts\\ariali.ttf",
            "/System/Library/Fonts/Supplemental/Arial Italic.ttf",
            "/usr/share/fonts/TTF/ariali.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Italic.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Italic.ttf",
        ],
        (Family::Sans, true, true) => &[
            "C:\\Windows\\Fonts\\arialbi.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold Italic.ttf",
            "/usr/share/fonts/TTF/arialbi.ttf",
            "/usr/share/fonts/liberation/LiberationSans-BoldItalic.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-BoldItalic.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-BoldItalic.ttf",
        ],
        (Family::Serif, false, false) => &[
            "C:\\Windows\\Fonts\\times.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
            "/usr/share/fonts/TTF/times.ttf",
            "/usr/share/fonts/liberation/LiberationSerif-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
            "/usr/share/fonts/liberation-serif/LiberationSerif-Regular.ttf",
        ],
        (Family::Serif, true, false) => &[
            "C:\\Windows\\Fonts\\timesbd.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman Bold.ttf",
            "/usr/share/fonts/TTF/timesbd.ttf",
            "/usr/share/fonts/liberation/LiberationSerif-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf",
            "/usr/share/fonts/liberation-serif/LiberationSerif-Bold.ttf",
        ],
        (Family::Serif, false, true) => &[
            "C:\\Windows\\Fonts\\timesi.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman Italic.ttf",
            "/usr/share/fonts/TTF/timesi.ttf",
            "/usr/share/fonts/liberation/LiberationSerif-Italic.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Italic.ttf",
            "/usr/share/fonts/liberation-serif/LiberationSerif-Italic.ttf",
        ],
        (Family::Serif, true, true) => &[
            "C:\\Windows\\Fonts\\timesbi.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman Bold Italic.ttf",
            "/usr/share/fonts/TTF/timesbi.ttf",
            "/usr/share/fonts/liberation/LiberationSerif-BoldItalic.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-BoldItalic.ttf",
            "/usr/share/fonts/liberation-serif/LiberationSerif-BoldItalic.ttf",
        ],
    }
}

/// The bytes of the first face found.
pub fn load(family: Family, bold: bool, italic: bool) -> Option<Vec<u8>> {
    paths(family, bold, italic)
        .iter()
        .find_map(|p| std::fs::read(p).ok())
}
