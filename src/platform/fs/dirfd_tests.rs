//! The directory-anchored calls: each one acts on the entry in the directory it was given, and
//! refuses to follow a symlink in the last component.
use super::*;
use crate::testkit::TempDir;
use std::ffi::OsStr;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

fn open_dir(path: &Path) -> File {
    open_dir_nofollow(path).unwrap()
}

fn mode_of(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777
}

fn os(name: &str) -> &OsStr {
    OsStr::new(name)
}

// ---- open_dir_nofollow ----------------------------------------------------------------------

#[test]
fn open_dir_nofollow_opens_a_directory() {
    let temp = TempDir::new("dirfd-open-dir");
    temp.write("inside", b"x");
    let dir = open_dir(temp.path());
    // The descriptor is the directory: an entry opened through it is the one inside.
    let mut text = String::new();
    open_nofollow_at(&dir, os("inside"), OpenAt::Read)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "x");
}

#[test]
fn open_dir_nofollow_refuses_a_symlink_and_a_file() {
    let temp = TempDir::new("dirfd-open-dir-refused");
    let real = temp.join("real");
    std::fs::create_dir(&real).unwrap();
    symlink(&real, temp.join("link")).unwrap();
    temp.write("file", b"x");

    assert!(open_dir_nofollow(&temp.join("link")).is_err());
    assert!(open_dir_nofollow(&temp.join("file")).is_err());
    assert_eq!(
        open_dir_nofollow(&temp.join("missing")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

// ---- open_nofollow_at -----------------------------------------------------------------------

#[test]
fn open_nofollow_at_opens_a_directory_below_the_given_one() {
    let temp = TempDir::new("dirfd-open-subdir");
    std::fs::create_dir(temp.join("sub")).unwrap();
    temp.write("sub/file", b"x");
    let sub = open_nofollow_at(&open_dir(temp.path()), os("sub"), OpenAt::Directory).unwrap();

    assert!(open_nofollow_at(&sub, os("file"), OpenAt::Read).is_ok());
}

#[test]
fn open_nofollow_at_refuses_a_symlink_whatever_the_way() {
    let temp = TempDir::new("dirfd-open-link");
    let target = temp.write("target", b"original");
    std::fs::create_dir(temp.join("target-dir")).unwrap();
    symlink(&target, temp.join("link")).unwrap();
    symlink(temp.join("target-dir"), temp.join("dir-link")).unwrap();
    let dir = open_dir(temp.path());

    for how in [OpenAt::Read, OpenAt::Append, OpenAt::Write] {
        assert!(
            open_nofollow_at(&dir, os("link"), how).is_err(),
            "{how:?} followed a symlink"
        );
    }
    assert!(open_nofollow_at(&dir, os("dir-link"), OpenAt::Directory).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"original");
}

#[test]
fn open_nofollow_at_append_creates_a_private_file_and_appends() {
    let temp = TempDir::new("dirfd-append");
    let dir = open_dir(temp.path());

    let mut file = open_nofollow_at(&dir, os("log"), OpenAt::Append).unwrap();
    file.write_all(b"one\n").unwrap();
    drop(file);
    let mut file = open_nofollow_at(&dir, os("log"), OpenAt::Append).unwrap();
    file.write_all(b"two\n").unwrap();

    assert_eq!(std::fs::read(temp.join("log")).unwrap(), b"one\ntwo\n");
    assert_eq!(
        mode_of(&temp.join("log")) & 0o077,
        0,
        "group or other access"
    );
}

#[test]
fn open_nofollow_at_read_does_not_create_and_write_does_not_truncate_or_create() {
    let temp = TempDir::new("dirfd-read-write");
    temp.write("kept", b"content");
    let dir = open_dir(temp.path());

    for how in [OpenAt::Read, OpenAt::Write] {
        assert_eq!(
            open_nofollow_at(&dir, os("absent"), how)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound,
            "{how:?}"
        );
    }
    assert!(!temp.join("absent").exists());
    let mut file = open_nofollow_at(&dir, os("kept"), OpenAt::Write).unwrap();
    file.write_all(b"X").unwrap();
    assert_eq!(
        std::fs::read(temp.join("kept")).unwrap(),
        b"Xontent",
        "opened for writing in place, neither truncated nor appended"
    );
}

#[test]
fn open_nofollow_at_create_new_makes_a_private_file_and_never_replaces_one() {
    let temp = TempDir::new("dirfd-create-new");
    let dir = open_dir(temp.path());

    let mut file = open_nofollow_at(&dir, os("fresh"), OpenAt::CreateNew).unwrap();
    file.write_all(b"data").unwrap();
    assert_eq!(
        mode_of(&temp.join("fresh")) & 0o077,
        0,
        "group or other access"
    );

    let error = open_nofollow_at(&dir, os("fresh"), OpenAt::CreateNew).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    // A link left where the file should go is not created through either.
    symlink(temp.join("elsewhere"), temp.join("planted")).unwrap();
    let error = open_nofollow_at(&dir, os("planted"), OpenAt::CreateNew).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(!temp.join("elsewhere").exists());
}

#[test]
fn open_nofollow_at_does_not_wait_for_a_fifo() {
    let temp = TempDir::new("dirfd-fifo");
    let fifo = temp.join("pipe");
    match std::process::Command::new("mkfifo").arg(&fifo).status() {
        Ok(status) if status.success() => {}
        Ok(status) => return crate::testkit::skip(&format!("`mkfifo` failed here: {status}")),
        Err(error) => return crate::testkit::skip(&format!("`mkfifo` cannot be run: {error}")),
    }
    let dir = open_dir(temp.path());
    // Opening a FIFO that has no writer would block for ever without the non-blocking flag; the
    // open runs on a thread so that a regression fails this test instead of hanging it.
    let (sender, receiver) = std::sync::mpsc::channel();
    let reading = dir.try_clone().unwrap();
    std::thread::spawn(move || {
        // The opened read end is dropped here, before the result is sent: the test's write-only
        // open below must find no reader, and a temporary inside the `send` call would outlive it.
        let opened = open_nofollow_at(&reading, os("pipe"), OpenAt::Read).is_ok();
        // best effort: the receiver only goes away when the test has already failed
        let _ = sender.send(opened);
    });
    let opened = receiver.recv_timeout(crate::testkit::PATIENCE);
    assert_eq!(
        opened,
        Ok(true),
        "a FIFO without a writer must open at once"
    );
    // With no reader, a write-only open is refused at once as well.
    assert!(open_nofollow_at(&dir, os("pipe"), OpenAt::Append).is_err());
}

#[test]
fn open_nofollow_at_refuses_a_name_with_a_nul_byte() {
    let temp = TempDir::new("dirfd-nul");
    let dir = open_dir(temp.path());

    let error = open_nofollow_at(&dir, os("a\0b"), OpenAt::Append).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(temp.path().read_dir().unwrap().next().is_none());
}

#[test]
fn a_descriptor_opened_here_is_closed_on_exec() {
    let temp = TempDir::new("dirfd-cloexec");
    temp.write("file", b"x");
    let dir = open_dir(temp.path());
    for how in [OpenAt::Read, OpenAt::Directory] {
        let name = if how == OpenAt::Directory {
            "."
        } else {
            "file"
        };
        let file = open_nofollow_at(&dir, os(name), how).unwrap();
        let flags = fd_flags(&file);
        assert_ne!(flags & libc::FD_CLOEXEC, 0, "{how:?} leaks into a child");
    }
}

fn fd_flags(file: &File) -> libc::c_int {
    use std::os::fd::AsRawFd;
    // SAFETY: `file` owns an open descriptor; `F_GETFD` reads no memory.
    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) }
}

// ---- make_dir_at ----------------------------------------------------------------------------

#[test]
fn make_dir_at_creates_a_private_directory_whatever_the_umask() {
    let temp = TempDir::new("dirfd-mkdir");
    let dir = open_dir(temp.path());

    assert!(make_dir_at(&dir, os("made")).unwrap());

    assert!(temp.join("made").is_dir());
    assert_eq!(
        mode_of(&temp.join("made")) & 0o077,
        0,
        "group or other access"
    );
}

#[test]
fn make_dir_at_leaves_an_existing_directory_untouched_and_says_so() {
    let temp = TempDir::new("dirfd-mkdir-existing");
    let existing = temp.join("shared");
    std::fs::create_dir(&existing).unwrap();
    std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o755)).unwrap();
    temp.write("shared/keep", b"x");
    let dir = open_dir(temp.path());

    assert!(!make_dir_at(&dir, os("shared")).unwrap());

    assert_eq!(mode_of(&existing), 0o755);
    assert!(existing.join("keep").exists());
}

#[test]
fn make_dir_at_reports_every_other_failure() {
    let temp = TempDir::new("dirfd-mkdir-fails");
    let directory = open_dir(temp.path());
    let plain = File::open(temp.write("plain", b"x")).unwrap();

    assert!(make_dir_at(&plain, os("child")).is_err());
    assert_eq!(
        make_dir_at(&directory, os("a\0b")).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    // A name that is a symlink to a missing target is "already there", never created through.
    symlink(temp.join("nowhere"), temp.join("dangling")).unwrap();
    assert!(!make_dir_at(&directory, os("dangling")).unwrap());
    assert!(!temp.join("nowhere").exists());
}

// ---- rename_at ------------------------------------------------------------------------------

#[test]
fn rename_at_moves_an_entry_and_replaces_the_target() {
    let temp = TempDir::new("dirfd-rename");
    temp.write("from", b"new");
    temp.write("to", b"old");
    let dir = open_dir(temp.path());

    rename_at(&dir, os("from"), os("to")).unwrap();

    assert!(!temp.join("from").exists());
    assert_eq!(std::fs::read(temp.join("to")).unwrap(), b"new");
}

#[test]
fn rename_at_renames_a_symlink_itself() {
    let temp = TempDir::new("dirfd-rename-link");
    let target = temp.write("target", b"x");
    symlink(&target, temp.join("link")).unwrap();
    let dir = open_dir(temp.path());

    rename_at(&dir, os("link"), os("moved")).unwrap();

    assert!(
        std::fs::symlink_metadata(temp.join("moved"))
            .unwrap()
            .is_symlink()
    );
    assert!(target.exists());
}

#[test]
fn rename_at_reports_a_missing_source_as_not_found() {
    let temp = TempDir::new("dirfd-rename-missing");
    temp.write("to", b"old");
    let dir = open_dir(temp.path());

    let error = rename_at(&dir, os("absent"), os("to")).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert_eq!(std::fs::read(temp.join("to")).unwrap(), b"old");
    assert_eq!(
        rename_at(&dir, os("a\0b"), os("to")).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}

// ---- unlink_at ------------------------------------------------------------------------------

#[test]
fn unlink_at_removes_a_file() {
    let temp = TempDir::new("dirfd-unlink");
    temp.write("gone", b"x");
    temp.write("kept", b"x");
    let dir = open_dir(temp.path());

    unlink_at(&dir, os("gone")).unwrap();

    assert!(!temp.join("gone").exists());
    assert!(temp.join("kept").exists());
}

#[test]
fn unlink_at_removes_a_symlink_and_not_what_it_points_to() {
    let temp = TempDir::new("dirfd-unlink-link");
    let target = temp.write("target", b"x");
    symlink(&target, temp.join("link")).unwrap();
    let dir = open_dir(temp.path());

    unlink_at(&dir, os("link")).unwrap();

    assert!(std::fs::symlink_metadata(temp.join("link")).is_err());
    assert!(target.exists());
}

#[test]
fn unlink_at_refuses_a_directory_and_reports_a_missing_entry() {
    let temp = TempDir::new("dirfd-unlink-refused");
    std::fs::create_dir(temp.join("sub")).unwrap();
    let dir = open_dir(temp.path());

    assert!(unlink_at(&dir, os("sub")).is_err());
    assert!(temp.join("sub").is_dir());
    assert_eq!(
        unlink_at(&dir, os("absent")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        unlink_at(&dir, os("a\0b")).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}

// ---- stat_nofollow_at -----------------------------------------------------------------------

#[test]
fn stat_nofollow_at_names_a_regular_file_by_device_and_inode() {
    let temp = TempDir::new("dirfd-stat");
    let file = temp.write("file", b"x");
    let dir = open_dir(temp.path());

    let stat = stat_nofollow_at(&dir, os("file")).unwrap();

    let metadata = std::fs::metadata(&file).unwrap();
    assert!(stat.is_regular_file);
    assert_eq!((stat.device, stat.inode), (metadata.dev(), metadata.ino()));
}

#[test]
fn stat_nofollow_at_describes_a_symlink_itself() {
    let temp = TempDir::new("dirfd-stat-link");
    let target = temp.write("target", b"x");
    symlink(&target, temp.join("link")).unwrap();
    let dir = open_dir(temp.path());

    let link = stat_nofollow_at(&dir, os("link")).unwrap();
    let file = stat_nofollow_at(&dir, os("target")).unwrap();

    assert!(!link.is_regular_file, "a link is not a regular file");
    assert_ne!(
        link.inode, file.inode,
        "the link's own inode, not its target's"
    );
}

#[test]
fn stat_nofollow_at_says_a_directory_is_not_a_regular_file_and_reports_failures() {
    let temp = TempDir::new("dirfd-stat-dir");
    std::fs::create_dir(temp.join("sub")).unwrap();
    let dir = open_dir(temp.path());

    assert!(!stat_nofollow_at(&dir, os("sub")).unwrap().is_regular_file);
    assert_eq!(
        stat_nofollow_at(&dir, os("absent")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        stat_nofollow_at(&dir, os("a\0b")).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}
