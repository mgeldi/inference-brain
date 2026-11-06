//! A path as a TOML value, for the catalog and `app.toml` text a test writes by hand.
//!
//! A Windows path is full of backslashes, which a basic string (`"..."`) reads as escapes, so
//! `format!("\"{}\"", path.display())` writes a file the parser refuses. The `toml` crate's own
//! string writer picks the quoting that reads back as the same path on every platform.

use std::path::Path;

/// `path` as the right-hand side of a TOML key, quotes included: `model_dir = {toml_path}`. A
/// path that is not valid UTF-8 is written with its lossy form, which a synthetic fixture never
/// needs.
pub(crate) fn toml_path(path: &Path) -> String {
    toml::Value::String(path.to_string_lossy().into_owned()).to_string()
}
