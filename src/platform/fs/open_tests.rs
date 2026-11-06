//! `open_write_nofollow`: a file opened to be written in place, never through a link.
use super::*;
use crate::testkit::TempDir;
use std::io::Write;
use std::os::unix::fs::symlink;

#[test]
fn a_regular_file_opens_for_writing_without_being_truncated_or_created() {
    let temp = TempDir::new("open-nofollow-regular");
    let file = temp.write("log", b"keep this");

    let mut opened = open_write_nofollow(&file).unwrap();
    opened.write_all(b"KE").unwrap();
    drop(opened);

    assert_eq!(std::fs::read(&file).unwrap(), b"KEep this");
    let missing = temp.join("absent");
    let error = open_write_nofollow(&missing).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!missing.exists());
}

#[test]
fn a_link_at_the_path_is_refused_and_its_target_left_alone() {
    let temp = TempDir::new("open-nofollow-link");
    let target = temp.write("target", b"untouched");
    let link = temp.join("link");
    symlink(&target, &link).unwrap();

    let error = open_write_nofollow(&link).unwrap_err();

    assert_eq!(error.raw_os_error(), Some(libc::ELOOP), "{error:?}");
    assert_eq!(std::fs::read(&target).unwrap(), b"untouched");
}

#[test]
fn a_link_to_nothing_is_refused_too() {
    let temp = TempDir::new("open-nofollow-dangling");
    let link = temp.join("dangling");
    symlink(temp.join("nowhere"), &link).unwrap();

    assert!(open_write_nofollow(&link).is_err());
    assert!(!temp.join("nowhere").exists());
}
