//! WIN-160: an engine adopted from the folder the product installed it in keeps the whole version
//! the folder is named after (`0.1.45-poly.7`, `0.2.2+g9866a699f`), where the files inside state
//! only the release.

use super::{Place, Run, detect, with_folder_suffix};
use crate::backend_kind::BackendKind;
use crate::backends::adapter::adapter;
use crate::testkit::TempDir;
use std::path::Path;

#[test]
fn the_folder_named_after_the_whole_version_keeps_its_suffix() {
    let with =
        |text: &str, folder: &str| with_folder_suffix(text.to_owned(), Some(Path::new(folder)));
    assert_eq!(
        with("0.1.45", "/rt/polystrata/0.1.45-poly.7"),
        "0.1.45-poly.7"
    );
    assert_eq!(
        with("0.2.2", "/rt/freetoken/0.2.2+g9866a699f"),
        "0.2.2+g9866a699f"
    );
    // A folder of another name, or one that only starts like the version, says nothing.
    assert_eq!(with("0.1.45", "/rt/polystrata/checkout"), "0.1.45");
    assert_eq!(with("0.1.4", "/rt/polystrata/0.1.45-poly.7"), "0.1.4");
    assert_eq!(with("0.1.45", "/rt/polystrata/0.1.45-"), "0.1.45");
    assert_eq!(with("0.1.45", "/rt/polystrata/0.1.45 copy"), "0.1.45");
    assert_eq!(with_folder_suffix("0.1.45".to_owned(), None), "0.1.45");
}

#[test]
fn polystrata_adopted_from_its_install_folder_is_the_version_it_was_installed_as() {
    let temp = TempDir::new("version-poly-folder");
    let python = temp.write("0.1.45-poly.7/python/python.exe", "");
    temp.write(
        "0.1.45-poly.7/engine-poly/BUILD.json",
        r#"{"version": "0.1.45"}"#,
    );
    let runtime = temp.join("0.1.45-poly.7");
    let found = detect(
        adapter(BackendKind::PolyStrata).program(),
        &Place {
            program: &python,
            runtime_dir: Some(&runtime),
        },
        Run::Never,
    );
    assert_eq!(
        found.version.map(|version| version.text).as_deref(),
        Some("0.1.45-poly.7")
    );
}
