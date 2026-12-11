use lotus_file::Workbook;
use std::path::PathBuf;

/// An unset sample directory skips optional tests. Once configured, the
/// requested workbook must exist and decode successfully.
pub fn sample(name: &str) -> Option<(PathBuf, Workbook)> {
    let root = PathBuf::from(std::env::var_os("LOTUS456_SAMPLES")?);
    let mut dirs = vec![root.clone()];
    while let Some(dir) = dirs.pop() {
        let entries = dir
            .read_dir()
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        for entry in entries {
            let entry = entry.unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                dirs.push(path);
            } else if entry.file_name().eq_ignore_ascii_case(name) {
                let bytes =
                    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                let file =
                    lotus_file::read(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                return Some((path, file.workbook));
            }
        }
    }
    panic!("missing {name} under {}", root.display());
}
