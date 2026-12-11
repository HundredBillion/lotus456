//! Read and write Lotus 1-2-3 worksheet files.
//!
//! Supports .wks/.wk1 (Release 1A/2), .wk3 (Release 3), .wk4 (Release 4/5)
//! and .123/.12m (1-2-3 97, Millennium Edition, 9.x): cell values, labels,
//! formulas, sheet names, named ranges, column widths, number formats and
//! (.123) cell styles, fills and borders.
//! Formulas are decoded into an expression tree ([`formula::Expr`]) that
//! prints back in 1-2-3 syntax. Macros are stored as labels, so they come
//! through as text cells.
//!
//! [`write`] saves a workbook as .123, .wk4, .wk3 or .wk1. A workbook read
//! from a .123 file is saved as .123 from that file, so whatever Lotus 456
//! does not model (charts, Version Manager versions...) is kept
//! ([`keeps_original`]).
//!
//! ```no_run
//! let bytes = std::fs::read("budget.123").unwrap();
//! let file = lotus_file::read(&bytes).unwrap();
//! for (i, sheet) in file.workbook.sheets.iter().enumerate() {
//!     println!("{}: {} cells", sheet.display_name(i as u8), sheet.cells.len());
//! }
//! ```

pub mod address;
mod charset_tables;
mod chart_templates;
mod chart_write;
pub mod charts;
pub mod colors;
mod container;
pub mod edit;
pub mod encode;
mod format_table;
pub mod formula;
pub mod functions;
mod functions_table;
pub mod number;
pub mod parse;
pub mod print;
mod reader;
pub mod scripts;
mod skeleton_123;
pub mod styling;
pub mod text;
pub mod versions;
pub mod workbook;
pub mod writer;

pub use address::{Address, CellRef};
pub use charts::{Chart, ChartSpec, ChartType, Series, SeriesType};
pub use edit::{Block, Clip, EditError};
pub use reader::{read, LotusFile, ReadError};
pub use styling::{Edges, StyleChange};
pub use workbook::{
    Cell, Embedded, ExtendedFormat, FileFormat, FormatKind, HAlign, LabelPrefix, Layer, NamedRange,
    NumberFormat, Original, Ranges, Sheet, Style, VAlign, Workbook, SAVED_ERR, SAVED_NA,
};
pub use writer::{keeps_original, write, SaveFormat, WriteError};
