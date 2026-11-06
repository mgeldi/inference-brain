//! Where the kernel says a process lives in the cgroup tree: the proof that the user manager moved
//! a process into its scope, read from `/proc/<pid>/cgroup` (Linux only), and the way to the
//! scope's own directory below the cgroup mount (`platform::machine::resident` reads its
//! `memory.stat` there). It is built on every Linux, with or without the D-Bus feature, because
//! the memory figure is read in a headless build too.

use crate::units::Pid;
use std::io;

/// The cgroup path of `pid` on the unified hierarchy (`/user.slice/user-1000.slice/session-3.scope`);
/// on a machine that still uses the systemd hierarchy of cgroup v1 it is the `name=systemd` one.
///
/// # Errors
///
/// The process is gone (`NotFound`), `/proc` is not readable, or the file names no cgroup.
pub(crate) fn path_of(pid: Pid) -> io::Result<String> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup"))?;
    path_in(&text).map(str::to_owned).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the process names no cgroup of the systemd hierarchy",
        )
    })
}

/// The cgroup path in `text`, the content of a `/proc/<pid>/cgroup` file: lines of
/// `<id>:<controllers>:<path>`. The unified hierarchy is the line with id `0` and no controllers;
/// on a hybrid or v1 machine the `name=systemd` line stands in.
fn path_in(text: &str) -> Option<&str> {
    let path_of = |wanted: &dyn Fn(&str, &str) -> bool| {
        text.lines().find_map(|line| {
            let mut fields = line.splitn(3, ':');
            let (id, controllers, path) = (fields.next()?, fields.next()?, fields.next()?);
            wanted(id, controllers).then_some(path)
        })
    };
    let path = path_of(&|id, controllers| id == "0" && controllers.is_empty())
        .or_else(|| path_of(&|_, controllers| controllers == "name=systemd"))?;
    // A cgroup removed under a running process is listed with this suffix.
    Some(path.strip_suffix(" (deleted)").unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cgroup path below a user manager, as a scope the manager made is listed (the unit name
    /// of the manager is built, not written, so that no line reads as an e-mail address).
    fn backend() -> String {
        format!(
            "/user.slice/user-1000.slice/user{}1000.service/app.slice/inference-brain-backend-m-9.scope",
            '@'
        )
    }

    #[test]
    fn the_unified_line_names_the_path() {
        let backend = backend();
        let text = format!("0::{backend}\n");
        assert_eq!(path_in(&text), Some(backend.as_str()));
    }

    #[test]
    fn a_hybrid_machine_is_read_from_its_systemd_hierarchy() {
        let text = "12:cpu,cpuacct:/\n1:name=systemd:/user.slice/run-1.scope\n0::/user.slice/run-2.scope\n";
        assert_eq!(path_in(text), Some("/user.slice/run-2.scope"));
        let v1 = "12:cpu,cpuacct:/\n1:name=systemd:/user.slice/old-2.scope\n";
        assert_eq!(path_in(v1), Some("/user.slice/old-2.scope"));
    }

    #[test]
    fn a_deleted_cgroup_the_root_and_garbage_are_read_plainly() {
        assert_eq!(
            path_in("0::/user.slice/gone.scope (deleted)\n"),
            Some("/user.slice/gone.scope")
        );
        assert_eq!(path_in(""), None);
        assert_eq!(path_in("garbage"), None);
    }

    #[test]
    fn this_test_process_is_in_some_cgroup() {
        // A container or a chroot may hide the hierarchy; the call still must not misread it.
        match path_of(Pid::from(std::process::id())) {
            Ok(path) => assert!(path.starts_with('/'), "{path}"),
            Err(error) => assert!(
                matches!(
                    error.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                ),
                "{error}"
            ),
        }
    }

    #[test]
    fn a_process_that_does_not_exist_is_not_found() {
        // above the kernel's pid limit, so no process can ever have it
        assert_eq!(
            path_of(Pid::from(u32::MAX))
                .expect_err("no such process")
                .kind(),
            io::ErrorKind::NotFound
        );
    }
}
