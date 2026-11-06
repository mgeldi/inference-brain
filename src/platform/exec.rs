//! Finding and testing executables: a name looked up on a `PATH` string, and whether a file may be
//! run by the current user.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub(crate) fn find_executable_on_path(
    name: &OsStr,
    executable_path: Option<&OsStr>,
) -> Option<PathBuf> {
    let executable_path = executable_path?;
    let cwd = std::env::current_dir().ok()?;
    std::env::split_paths(executable_path)
        .map(|directory| {
            if directory.as_os_str().is_empty() {
                cwd.join(name)
            } else if directory.is_absolute() {
                directory.join(name)
            } else {
                cwd.join(directory).join(name)
            }
        })
        .find(|candidate| is_executable_file(candidate))
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `path` is a `CString` (NUL-terminated, no interior NUL) that outlives the call;
        // `faccessat` only reads it, and `AT_FDCWD` makes it an ordinary path lookup.
        unsafe { libc::faccessat(libc::AT_FDCWD, path.as_ptr(), libc::X_OK, libc::AT_EACCESS) == 0 }
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::TempDir;
    use crate::testkit::backend::write_fake_server;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn finds_an_executable_on_a_synthetic_path() {
        let temp = TempDir::new("platform-exec");
        let skipped = temp.join("skipped");
        let searched = temp.join("searched");
        // The first directory holds a file of the same name without the execute bits.
        temp.write("skipped/tool", "#!/bin/sh\n");
        write_fake_server(&searched.join("tool"), "#!/bin/sh\n");
        let path = std::env::join_paths([&skipped, &searched]).unwrap();

        assert_eq!(
            find_executable_on_path(OsStr::new("tool"), Some(&path)),
            Some(searched.join("tool"))
        );
        assert_eq!(
            find_executable_on_path(OsStr::new("absent"), Some(&path)),
            None
        );
        assert_eq!(find_executable_on_path(OsStr::new("tool"), None), None);
    }

    #[test]
    fn rejects_a_directory_and_a_non_executable_file() {
        let temp = TempDir::new("platform-exec");
        let directory = temp.join("directory");
        std::fs::create_dir(&directory).unwrap();
        let plain = temp.write("plain", "#!/bin/sh\n");
        let tool = temp.join("tool");
        write_fake_server(&tool, "#!/bin/sh\n");

        assert!(is_executable_file(&tool));
        assert!(!is_executable_file(&directory));
        assert!(!is_executable_file(&plain));
        assert!(!is_executable_file(&temp.join("missing")));
    }

    #[test]
    fn executable_for_other_only_is_rejected_for_current_non_root_owner() {
        // SAFETY: `geteuid` takes no arguments, touches no memory and cannot fail.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let temp = TempDir::new("platform-exec");
        let program = temp.write("other-only", "#!/bin/sh\n");
        let mut permissions = std::fs::metadata(&program).unwrap().permissions();
        permissions.set_mode(0o001);
        std::fs::set_permissions(&program, permissions).unwrap();

        assert!(!is_executable_file(&program));
    }
}
