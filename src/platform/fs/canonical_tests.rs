//! `canonical_path`: the resolved place, spelled as a person would spell it.

use super::canonical_path;
use crate::testkit::TempDir;
use std::path::Component;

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
