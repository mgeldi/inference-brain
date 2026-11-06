//! Which Python interpreter a managed Python engine is installed with.
//!
//! The engine's wheels exist for a range of CPython versions only (`python_lock::PythonRange`), and a
//! newer interpreter finds no wheel and fails deep inside pip, so the choice is made before anything
//! is downloaded. A path the caller names is taken as it is; without one the search tries
//! `python3.<minor>` for each supported minor, newest first, then `python3` and `python`.
//!
//! The version is read from the interpreter's own file name (`python3.14`, which a link such as
//! `/usr/bin/python3` resolves to), because the plan is made without running anything. A name that
//! says no version is accepted here and asked at install time, which runs the interpreter once
//! (`archive::python_env`). Start at [`choose`].
use super::RecipeError;
use super::python_lock::PythonRange;
use std::path::{Path, PathBuf};

/// The interpreter for an engine whose wheels exist for `range`: the file `variant` names, else
/// the first interpreter on `PATH` that is not known to be outside the range.
pub(super) fn choose(variant: Option<&str>, range: PythonRange) -> Result<PathBuf, RecipeError> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    choose_in(variant, range, &path)
}

/// [`choose`] over the folders of `path`, a list as `PATH` writes it.
fn choose_in(
    variant: Option<&str>,
    range: PythonRange,
    path: &std::ffi::OsStr,
) -> Result<PathBuf, RecipeError> {
    if let Some(named) = variant.filter(|value| !value.is_empty()) {
        let python = PathBuf::from(named);
        if !python.is_file() {
            return Err(RecipeError::PythonMissing { path: python });
        }
        return within(python, range);
    }
    let mut refused = None;
    for name in candidates(range) {
        let Some(found) = super::find_program_in(path, &name) else {
            continue;
        };
        match within(found, range) {
            Ok(python) => return Ok(python),
            Err(error) => {
                refused.get_or_insert(error);
            }
        }
    }
    Err(refused.unwrap_or_else(|| RecipeError::PythonNotFound {
        wanted: range.words(),
    }))
}

/// The names the search tries, in order.
fn candidates(range: PythonRange) -> Vec<String> {
    let versioned = (range.low..=range.high)
        .rev()
        .map(|minor| format!("python3.{minor}"));
    versioned
        .chain(["python3".to_owned(), "python".to_owned()])
        .collect()
}

/// `python` when its name does not put it outside `range`.
fn within(python: PathBuf, range: PythonRange) -> Result<PathBuf, RecipeError> {
    match minor_of(&python) {
        Some(minor) if !range.contains(minor) => Err(RecipeError::PythonOutOfRange {
            found: format!("3.{minor}"),
            wanted: range.words(),
        }),
        _ => Ok(python),
    }
}

/// The CPython minor version a file name states (`python3.12` is 12), `None` for a name that
/// states none (`python`, `python3`, an interpreter inside an environment).
fn minor_of(python: &Path) -> Option<u8> {
    let name = python.file_name()?.to_str()?;
    let digits = name.strip_prefix("python3.")?;
    let end = digits
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    const RANGE: PythonRange = PythonRange { low: 10, high: 13 };

    #[test]
    fn a_name_states_its_minor_or_nothing() {
        for (name, minor) in [
            ("python3.12", Some(12)),
            ("/usr/bin/python3.14", Some(14)),
            ("python3.13t", Some(13)),
            ("python3", None),
            ("python", None),
            ("python3.x", None),
            ("pypy3.10", None),
        ] {
            assert_eq!(minor_of(Path::new(name)), minor, "{name}");
        }
    }

    #[test]
    fn the_search_tries_the_supported_minors_newest_first_then_the_plain_names() {
        assert_eq!(
            candidates(RANGE),
            [
                "python3.13",
                "python3.12",
                "python3.11",
                "python3.10",
                "python3",
                "python"
            ]
        );
    }

    #[test]
    fn a_named_interpreter_outside_the_range_is_refused_before_anything_is_downloaded() {
        let tmp = TempDir::new("python-choice");
        let new = tmp.write("python3.14", b"x");
        let error = choose(new.to_str(), RANGE).unwrap_err();
        assert!(
            matches!(error, RecipeError::PythonOutOfRange { .. }),
            "{error}"
        );
        assert_eq!(
            error.to_string(),
            "Python 3.14 cannot run this engine; it needs Python 3.10 to 3.13"
        );
        let fine = tmp.write("python3.12", b"x");
        assert_eq!(choose(fine.to_str(), RANGE).unwrap(), fine);
        let unnamed = tmp.write("python3", b"x");
        assert_eq!(
            choose(unnamed.to_str(), RANGE).unwrap(),
            unnamed,
            "a name without a version is asked at install time"
        );
    }

    #[test]
    fn a_missing_interpreter_is_named() {
        let error = choose(Some("/no/such/dir/python3"), RANGE).unwrap_err();
        assert!(
            matches!(error, RecipeError::PythonMissing { .. }),
            "{error}"
        );
    }

    /// A folder that is the whole `PATH` of a PC that has the interpreters named in `names`; a name
    /// that starts with `->` is a link to the file named after it, as `python3` is on a distribution.
    #[cfg(unix)]
    fn pc_with(tmp: &TempDir, names: &[&str]) -> std::ffi::OsString {
        let bin = tmp.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for name in names {
            match name.split_once("->") {
                Some((link, target)) => {
                    std::os::unix::fs::symlink(target, bin.join(link)).unwrap();
                }
                None => {
                    tmp.write(format!("bin/{name}"), b"x");
                }
            }
        }
        bin.into_os_string()
    }

    #[cfg(unix)]
    #[test]
    fn the_search_takes_the_newest_supported_python_on_the_path() {
        let tmp = TempDir::new("python-choice-path");
        let path = pc_with(
            &tmp,
            &[
                "python3.12",
                "python3.13",
                "python3.14",
                "python3->python3.14",
            ],
        );
        let found = choose_in(None, RANGE, &path).unwrap();
        assert_eq!(
            found.file_name().unwrap(),
            "python3.13",
            "not the python3 that is 3.14"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_pc_with_only_python_3_14_is_refused_in_words_and_nothing_is_picked() {
        let tmp = TempDir::new("python-choice-only-314");
        // Python 3.14 as a distribution ships it: `python3` and `python` are links to it.
        let path = pc_with(
            &tmp,
            &["python3.14", "python3->python3.14", "python->python3"],
        );
        let error = choose_in(None, RANGE, &path).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Python 3.14 cannot run this engine; it needs Python 3.10 to 3.13"
        );
        assert_eq!(error.fault_code(), Some("python_unsupported"));
    }

    #[test]
    fn a_pc_without_any_python_is_told_the_range_it_needs() {
        let tmp = TempDir::new("python-choice-none");
        std::fs::create_dir_all(tmp.join("bin")).unwrap();
        let error = choose_in(None, RANGE, tmp.join("bin").as_os_str()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "no Python 3.10 to 3.13 was found on this PC; install one and try again"
        );
        assert_eq!(error.fault_code(), Some("python_not_found"));
        let result = crate::product::ProductError::from(error)
            .job_result()
            .unwrap();
        assert_eq!(
            result,
            serde_json::json!({"error_code": "python_not_found", "wanted": "3.10 to 3.13"})
        );
    }
}
