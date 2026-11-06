//! `resolve_symlink`: where a write has to go for a user's link to survive it.
use super::*;
use crate::testkit::{TempDir, entry_names};
use std::os::unix::fs::symlink;

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).unwrap().is_symlink()
}

#[test]
fn a_path_that_is_no_link_is_left_as_it_is() {
    let temp = TempDir::new("resolve-plain");
    let file = temp.write("app.toml", b"x");
    let missing = temp.join("not-yet.toml");

    assert_eq!(resolve_symlink(&file), file);
    assert_eq!(resolve_symlink(&missing), missing);
    assert_eq!(resolve_symlink(temp.path()), temp.path());
}

#[test]
fn a_chain_of_links_resolves_to_the_file_it_ends_at() {
    let temp = TempDir::new("resolve-chain");
    let target = temp.write("dotfiles/app.toml", b"x");
    symlink(&target, temp.join("inner.toml")).unwrap();
    let link = temp.join("app.toml");
    symlink("inner.toml", &link).unwrap();

    assert_eq!(
        resolve_symlink(&link),
        std::fs::canonicalize(&target).unwrap()
    );
}

#[test]
fn a_link_to_a_missing_file_resolves_into_its_directory_when_that_exists() {
    let temp = TempDir::new("resolve-dangling");
    std::fs::create_dir(temp.join("dotfiles")).unwrap();
    let link = temp.join("app.toml");
    symlink("dotfiles/app.toml", &link).unwrap();

    assert_eq!(resolve_symlink(&link), temp.join("dotfiles/app.toml"));
}

#[test]
fn a_link_into_a_directory_that_does_not_exist_is_left_for_the_write_to_replace() {
    let temp = TempDir::new("resolve-no-directory");
    let link = temp.join("app.toml");
    symlink("dotfiles/ib/app.toml", &link).unwrap();
    let chained = temp.join("chained.toml");
    symlink("app.toml", &chained).unwrap();

    assert_eq!(resolve_symlink(&link), link);
    assert_eq!(resolve_symlink(&chained), chained);
    // The write replaces the link and creates nothing the user's tooling is about to create.
    write_atomic(&resolve_symlink(&link), b"x", Mode::Private).unwrap();
    assert!(!is_link(&link));
    assert!(!temp.join("dotfiles").exists());
}

#[test]
fn an_atomic_write_to_the_resolved_path_replaces_the_target_and_keeps_the_link() {
    let temp = TempDir::new("resolve-write");
    let target = temp.write("dotfiles/app.toml", b"old");
    let link = temp.join("app.toml");
    symlink(&target, &link).unwrap();

    write_atomic(&resolve_symlink(&link), b"new", Mode::Private).unwrap();

    assert!(is_link(&link), "the link was replaced by a regular file");
    assert_eq!(std::fs::read(&target).unwrap(), b"new");
    assert!(!is_link(&target));
    assert_eq!(entry_names(&temp.join("dotfiles")), ["app.toml"]);
    assert_eq!(entry_names(temp.path()), ["app.toml", "dotfiles"]);
}

#[test]
fn without_resolving_a_write_replaces_the_link_itself() {
    // The reason the callers that serve a user's own files resolve first: this is what the
    // atomic write does to a link it is handed.
    let temp = TempDir::new("resolve-contrast");
    let target = temp.write("dotfiles/app.toml", b"old");
    let link = temp.join("app.toml");
    symlink(&target, &link).unwrap();

    write_atomic(&link, b"new", Mode::Private).unwrap();

    assert!(!is_link(&link));
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
}
