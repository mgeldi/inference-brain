//! Creating a file that must not exist yet: a file that is there when the content is published,
//! even one that appeared after the check, is never replaced.
use super::*;
use crate::testkit::TempDir;

#[test]
fn publish_new_moves_the_file_when_the_name_is_free() {
    let temp = TempDir::new("publish-new-free");
    let source = temp.write("staged", "new");
    let destination = temp.join("target");

    publish_new(&source, &destination).unwrap();

    assert_eq!(std::fs::read_to_string(&destination).unwrap(), "new");
    assert!(!source.exists(), "the staged name is gone");
}

#[test]
fn publish_new_leaves_a_taken_name_and_the_source_alone() {
    let temp = TempDir::new("publish-new-taken");
    let source = temp.write("staged", "new");
    let taken = temp.write("target", "older");

    let error = publish_new(&source, &taken).unwrap_err();

    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "older");
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "new");
}

#[cfg(unix)]
#[test]
fn publish_new_does_not_follow_a_dangling_link_at_the_name() {
    let temp = TempDir::new("publish-new-link");
    let source = temp.write("staged", "new");
    let link = temp.join("target");
    std::os::unix::fs::symlink(temp.join("nowhere"), &link).unwrap();

    let error = publish_new(&source, &link).unwrap_err();

    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert!(!temp.join("nowhere").exists());
}

/// The window between the caller's check and the publication: the name is taken by someone else
/// in the guard, after the content was staged.
#[test]
fn a_file_that_appears_before_publication_is_not_replaced_and_no_temporary_is_left() {
    let temp = TempDir::new("write-new-race");
    let target = temp.join("catalog.toml");

    let error = write_new_guarded(&target, b"mine", Mode::Shared, |_| {
        std::fs::write(&target, "theirs")
    })
    .unwrap_err();

    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "theirs");
    let hidden: Vec<_> = std::fs::read_dir(temp.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert!(hidden.is_empty(), "{hidden:?}");
}

#[test]
fn write_new_guarded_publishes_a_free_name_and_a_refusing_guard_publishes_nothing() {
    let temp = TempDir::new("write-new-free");
    let target = temp.join("catalog.toml");

    let refused = write_new_guarded(&target, b"mine", Mode::Shared, |_| {
        Err(std::io::Error::other("no"))
    });
    assert!(refused.is_err());
    assert!(!target.exists());

    write_new_guarded(&target, b"mine", Mode::Shared, |_| Ok(())).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "mine");
}
