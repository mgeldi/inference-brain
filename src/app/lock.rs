//! One tray app per user.
use super::error::AppError;
use std::fs::File;

use std::path::Path;

/// Hold the returned file for the app's lifetime; the lock ends with it.
pub(crate) fn acquire(path: &Path) -> Result<File, AppError> {
    if let Some(parent) = path.parent() {
        crate::platform::fs::private_directory(parent).map_err(|source| {
            AppError::LockDirectory {
                path: parent.to_path_buf(),
                source,
            }
        })?;
    }
    let file =
        crate::platform::fs::private_file(path, crate::platform::fs::PrivateOpen::OpenOrCreate)
            .map_err(|source| AppError::OpenLock {
                path: path.to_path_buf(),
                source,
            })?;
    if crate::platform::fs::lock_exclusive(&file).is_err() {
        return Err(AppError::AlreadyRunning {
            path: path.to_path_buf(),
        });
    }
    Ok(file)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    #[test]
    fn a_second_lock_fails_and_dropping_releases_it() {
        let temp = TempDir::new("app-lock");
        // the parent does not exist yet: `acquire` creates it
        let path = temp.join("state/app.lock");
        let first = acquire(&path).unwrap();
        assert!(matches!(
            acquire(&path).unwrap_err(),
            AppError::AlreadyRunning { .. }
        ));
        drop(first);
        // A test child forked by a parallel test can briefly inherit the
        // descriptor (CLOEXEC only closes it at exec), so retry for a moment.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut second = acquire(&path);
        while second.is_err() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
            second = acquire(&path);
        }
        assert!(second.is_ok(), "{second:?}");
    }
}
