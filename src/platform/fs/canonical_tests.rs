//! `canonical_path`: the resolved place, spelled as a person would spell it.

use super::{canonical_path, ordinary_path};
use crate::testkit::TempDir;
use std::path::{Component, PathBuf};

#[test]
fn the_answer_is_the_place_without_a_verbatim_prefix() {
    let temp = TempDir::new("canonical-plain");
    temp.write("below/file.txt", b"x");
    let spelled_out = temp.join("below").join("..").join("below").join("file.txt");

    let canonical = canonical_path(&spelled_out).expect("the file is there");

    assert!(
        canonical
            .components()
            .all(|part| !matches!(part, Component::ParentDir | Component::CurDir)),
        "the dots are resolved: {}",
        canonical.display()
    );
    assert!(
        !canonical.to_string_lossy().starts_with(r"\\?\"),
        "the ordinary form: {}",
        canonical.display()
    );
    assert_eq!(
        canonical,
        canonical_path(&temp.join("below").join("file.txt")).expect("the file is there")
    );
    assert!(canonical.ends_with("below/file.txt"));
}

#[test]
fn a_path_that_is_not_there_is_the_error_of_the_system() {
    let temp = TempDir::new("canonical-missing");

    let error = canonical_path(&temp.join("nothing")).expect_err("nothing is there");

    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn an_ordinary_path_drops_only_a_verbatim_prefix_it_can_drop() {
    let plain = PathBuf::from("data").join("root");
    assert_eq!(ordinary_path(plain.clone()), plain);
    #[cfg(windows)]
    {
        assert_eq!(
            ordinary_path(PathBuf::from(r"\\?\C:\data\x\root")),
            PathBuf::from(r"C:\data\x\root")
        );
        // A device name only the verbatim form can name keeps it.
        let device = PathBuf::from(r"\\?\C:\dir\NUL");
        assert_eq!(ordinary_path(device.clone()), device);
        // The product's data root, and so every runtime registered below it, is spelled the
        // ordinary way.
        let paths = crate::product::ProductPaths::from_root(PathBuf::from(r"\\?\C:\data\root"));
        assert_eq!(paths.runtimes, PathBuf::from(r"C:\data\root\runtimes"));
    }
}
