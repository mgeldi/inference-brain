//! The package directories beside a Python engine's program, without running its interpreter.
use super::program::WINDOWS_PYTHON;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_LISTED: usize = 4096;

/// `site-packages` folders of an environment: `lib/python3.x/` and `lib64/python3.x/` on Unix,
/// `Lib/` on Windows.
pub(crate) fn site_packages(program: &Path) -> Vec<PathBuf> {
    let Some(folder) = program.parent() else {
        return Vec::new();
    };
    let environment = if program.ends_with(WINDOWS_PYTHON) {
        folder
    } else if let Some(parent) = folder.parent() {
        parent
    } else {
        return Vec::new();
    };
    let mut found = vec![environment.join("Lib").join("site-packages")];
    for library in ["lib", "lib64"] {
        let Ok(entries) = fs::read_dir(environment.join(library)) else {
            continue;
        };
        found.extend(entries.flatten().take(MAX_LISTED).filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()
                .is_some_and(|name| name.starts_with("python"))
                .then(|| entry.path().join("site-packages"))
        }));
    }
    found.retain(|folder| folder.is_dir());
    found
}
