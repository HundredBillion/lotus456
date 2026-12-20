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

/// Replace a workbook only after the complete write succeeds in its directory.
pub fn replace_file(
    path: &std::path::Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let (temp, target) = stage_file(path, true, write)?;
    temp.persist(target)?;
    Ok(())
}

fn stage_file(
    path: &std::path::Path,
    follow_link: bool,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<(tempfile::NamedTempFile, std::path::PathBuf)> {
    let target = if follow_link {
        match path.canonicalize() {
            Ok(target) => target,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if path.is_symlink() {
                    return Err(e);
                }
                path.to_owned()
            }
            Err(e) => return Err(e),
        }
    } else {
        path.to_owned()
    };
    let mut temp = tempfile::NamedTempFile::new_in(
        target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new(".")),
    )?;
    if let Ok(metadata) = target.metadata() {
        if !metadata.is_file() || metadata.permissions().readonly() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "workbook destination must be a writable file",
            ));
        }
        std::fs::OpenOptions::new().write(true).open(&target)?;
        temp.as_file().set_permissions(metadata.permissions())?;
    }
    write(temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    Ok((temp, target))
}

/// Save serialized workbook bytes using the same replacement as desktop Save.
pub fn save_bytes(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    replace_file(path, |file| std::io::Write::write_all(file, bytes))
}

/// Copy the previous workbook into a distinct backup before replacing it.
pub fn save_bytes_with_backup(
    source: &std::path::Path,
    bytes: &[u8],
    backup: &std::path::Path,
) -> std::io::Result<()> {
    save_bytes_with_backup_using(source, bytes, backup, |staged, target| {
        staged.persist(target).map(|_| ()).map_err(|e| e.error)
    })
}

fn save_bytes_with_backup_using(
    source: &std::path::Path,
    bytes: &[u8],
    backup: &std::path::Path,
    replace: impl FnOnce(tempfile::NamedTempFile, &std::path::Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let (staged, original) = stage_file(source, true, |out| std::io::Write::write_all(out, bytes))?;
    if backup.is_symlink() || backup.canonicalize().is_ok_and(|p| p == original) {
        return Err(std::io::Error::other("backup must be a separate file"));
    }
    let (copy, backup_path) = stage_file(backup, false, |out| {
        let mut input = std::fs::File::open(&original)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode =
                out.metadata()?.permissions().mode() & input.metadata()?.permissions().mode();
            out.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        std::io::copy(&mut input, out).map(|_| ())
    })?;
    replace(staged, &original)?;
    if let Err(error) = copy.persist(backup_path) {
        let cause = error.error;
        return match error.file.keep() {
            Ok((_, path)) => Err(std::io::Error::new(
                cause.kind(),
                format!("Workbook saved, but backup failed: {cause}. Previous workbook preserved at {}", path.display()),
            )),
            Err(error) => Err(std::io::Error::other(format!(
                "Workbook saved, but backup failed: {cause}; could not preserve staged backup: {error}"
            ))),
        };
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod backup_tests {
    use super::*;
    #[test]
    fn failed_final_replace_preserves_both_previous_generations() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("budget.123");
        let bak = dir.path().join("budget.bak");
        std::fs::write(&src, b"prior").unwrap();
        std::fs::write(&bak, b"older").unwrap();
        let result = save_bytes_with_backup_using(&src, b"new", &bak, |_, _| {
            Err(std::io::Error::other("injected replacement failure"))
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(&src).unwrap(), b"prior");
        assert_eq!(std::fs::read(&bak).unwrap(), b"older");
    }

    #[test]
    fn backup_failure_keeps_previous_workbook_after_save() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("budget.123");
        let bak = dir.path().join("budget.bak");
        let old = dir.path().join("old.bak");
        std::fs::write(&src, b"prior").unwrap();
        std::fs::write(&bak, b"older").unwrap();
        let result = save_bytes_with_backup_using(&src, b"new", &bak, |staged, target| {
            std::fs::rename(&bak, &old)?;
            std::fs::create_dir(&bak)?;
            staged.persist(target).map(|_| ()).map_err(|e| e.error)
        });
        let message = result.unwrap_err().to_string();
        assert!(message.contains("Previous workbook preserved at"));
        assert_eq!(std::fs::read(&src).unwrap(), b"new");
        assert_eq!(std::fs::read(&old).unwrap(), b"older");
        assert!(std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .any(|entry| {
                entry.file_name().to_string_lossy().starts_with(".tmp")
                    && std::fs::read(entry.path()).ok().as_deref() == Some(b"prior")
            }));
    }

    #[test]
    fn backup_preserves_private_permissions_and_survives_rejected_save() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("budget.123");
        let bak = dir.path().join("budget.bak");
        std::fs::write(&src, b"prior").unwrap();
        std::fs::write(&bak, b"older").unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(save_bytes_with_backup(&src, b"new", &bak).is_err());
        assert_eq!(std::fs::read(&bak).unwrap(), b"older");
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o644)).unwrap();
        save_bytes_with_backup(&src, b"new", &bak).unwrap();
        assert_eq!(std::fs::read(&bak).unwrap(), b"prior");
        assert_eq!(
            std::fs::metadata(&bak).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    #[test]
    fn backup_alias_cannot_replace_source_or_follow_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("budget.wk4");
        let bak = dir.path().join("budget.bak");
        std::fs::write(&src, b"original").unwrap();
        std::os::unix::fs::symlink(&src, &bak).unwrap();
        assert!(save_bytes_with_backup(&src, b"new", &bak).is_err());
        assert!(save_bytes_with_backup(&bak, b"new", &src).is_err());
        assert_eq!(std::fs::read(src).unwrap(), b"original");
    }
}
