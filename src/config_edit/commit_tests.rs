//! Publishing an edit: what the staged copy is allowed to be while it is written, and what the
//! catalog ends up as.
use super::*;
use crate::platform::fs::injection::{fail_directory_sync, observe_staged};
use crate::testkit::TempDir;
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

const CATALOG: &str = "[[models]]\nkey = 'target'\ncontext = 1\n";
const EDITED: &str = "[[models]]\nkey = 'target'\ncontext = 42\n";

fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

fn catalog_with_mode(temp: &TempDir, mode: u32) -> PathBuf {
    let path = temp.write("models.toml", CATALOG);
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn the_staged_copy_is_never_wider_than_owner_only_and_the_catalog_keeps_its_mode() {
    for original in [0o600, 0o640, 0o644] {
        let temp = TempDir::new("config-edit-staged-mode");
        let path = catalog_with_mode(&temp, original);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let observer = {
            let seen = Rc::clone(&seen);
            observe_staged(move |staged| seen.borrow_mut().push(mode_of(staged)))
        };

        let edit = PreparedConfigEdit::context(&path, "target", 42).unwrap();
        edit.commit().map_err(|error| error.to_string()).unwrap();
        drop(observer);

        assert_eq!(
            *seen.borrow(),
            [0o600],
            "the staged copy of a {original:o} catalog"
        );
        assert_eq!(mode_of(&path), original);
        assert_eq!(fs::read_to_string(&path).unwrap(), EDITED);
    }
}

// ---- the ways a commit can fail ----------------------------------------------------------------

/// The names in `dir` that a finished or failed commit should not have left: staged copies and
/// validation copies are hidden files.
fn hidden_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// Gives a directory its permissions back when dropped, so that it can be removed after a
/// failed assertion too.
struct Writable<'a>(&'a Path);

impl Drop for Writable<'_> {
    fn drop(&mut self) {
        // best effort: the directory is removed next; a failure here only leaks a test file.
        let _ = fs::set_permissions(self.0, fs::Permissions::from_mode(0o700));
    }
}

/// Makes `dir` read-only until the guard is dropped. `None` when the permission bits do not
/// stop this user (root): the failure cannot be made, and the directory is writable again.
fn make_read_only(dir: &Path) -> Option<Writable<'_>> {
    fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
    let restore = Writable(dir);
    if fs::write(dir.join(".permission-probe"), b"").is_ok() {
        crate::testkit::skip("directory permissions do not bind this user");
        return None;
    }
    Some(restore)
}

#[test]
fn a_catalog_changed_during_the_edit_is_refused_and_keeps_the_other_writers_content() {
    let temp = TempDir::new("config-edit-changed");
    let path = catalog_with_mode(&temp, 0o644);
    let edit = PreparedConfigEdit::context(&path, "target", 42).unwrap();
    let other = "[[models]]\nkey = 'target'\ncontext = 7\n# an editor got here first\n";
    fs::write(&path, other).unwrap();

    let error = edit.commit().unwrap_err();

    assert!(!error.published());
    assert!(error.to_string().contains("changed during edit"), "{error}");
    assert_eq!(fs::read_to_string(&path).unwrap(), other);
    assert_eq!(hidden_files(temp.path()), Vec::<String>::new());
}

#[test]
fn a_catalog_in_a_directory_that_cannot_be_written_stays_as_it_was() {
    let temp = TempDir::new("config-edit-read-only");
    let path = catalog_with_mode(&temp, 0o644);
    let edit = PreparedConfigEdit::context(&path, "target", 42).unwrap();
    let Some(read_only) = make_read_only(temp.path()) else {
        return;
    };

    let error = edit.commit().unwrap_err();
    drop(read_only);

    assert!(!error.published(), "{error}");
    assert!(error.to_string().starts_with("publish config: "), "{error}");
    assert_eq!(fs::read_to_string(&path).unwrap(), CATALOG);
    assert_eq!(hidden_files(temp.path()), Vec::<String>::new());
}

#[test]
fn a_refused_rename_leaves_the_catalog_as_it_was_and_publishes_nothing() {
    let temp = TempDir::new("config-edit-rename");
    let path = catalog_with_mode(&temp, 0o644);
    let edit = PreparedConfigEdit::context(&path, "target", 42).unwrap();
    if make_read_only(temp.path()).is_none() {
        return;
    }
    // The staged copy is complete and the catalog still matches what was read when the
    // directory turns read-only: the only thing left to fail is the rename.
    let directory = temp.path().to_path_buf();
    let observer = observe_staged(move |_| {
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o500)).unwrap();
    });
    let restore = Writable(temp.path());

    let error = edit.commit().unwrap_err();
    drop(observer);
    drop(restore);

    assert!(!error.published(), "{error}");
    assert!(error.to_string().starts_with("publish config: "), "{error}");
    assert_eq!(fs::read_to_string(&path).unwrap(), CATALOG);
}

#[test]
fn a_directory_sync_failure_after_the_rename_reports_the_catalog_as_published() {
    let temp = TempDir::new("config-edit-dir-sync");
    let path = catalog_with_mode(&temp, 0o644);
    let edit = PreparedConfigEdit::context(&path, "target", 42).unwrap();

    let injection = fail_directory_sync();
    let error = edit.commit().unwrap_err();
    drop(injection);

    assert!(error.published());
    assert!(
        error
            .to_string()
            .contains("directory synchronization failed"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), EDITED);
    assert_eq!(hidden_files(temp.path()), Vec::<String>::new());
}
