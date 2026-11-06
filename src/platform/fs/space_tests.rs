//! Free space and the kind of filesystem holding a path.
use super::*;
use crate::testkit::TempDir;

#[test]
fn free_bytes_is_nonzero_on_tmp() {
    assert!(free_bytes(&std::env::temp_dir()).unwrap() > 0);
}

/// What GNU `df` reports as the free bytes of the filesystem holding `path`. `Err` is the reason
/// this host has no such oracle: no `df`, or one that does not know `-B1 --output=avail`
/// (BusyBox). A `df` that knows the options and still fails is a failure, not a missing tool.
#[cfg(target_os = "linux")]
fn df_available_bytes(path: &Path) -> Result<u64, String> {
    let output = std::process::Command::new("df")
        .args(["-B1", "--output=avail"])
        .arg(path)
        .output()
        .map_err(|error| format!("`df` cannot be run: {error}"))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        let dialect = ["unrecognized option", "invalid option", "illegal option"]
            .iter()
            .any(|words| stderr.contains(words));
        assert!(dialect, "df failed: {} {}", output.status, stderr.trim());
        return Err(format!(
            "this `df` does not take the options: {}",
            stderr.trim()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .nth(1)
        .and_then(|line| line.trim().parse().ok())
        .ok_or_else(|| format!("`df` answered something else than a byte count: {text:?}"))
}

/// `df` is the oracle: the filesystem's free space in bytes, as its own tool counts it. The two
/// are read a moment apart on a live filesystem, so they agree within a margin; a wrong block
/// size or field would be off by orders of magnitude. A host without a `df` that answers this
/// way has no oracle, and the test says so and ends.
#[cfg(target_os = "linux")]
#[test]
fn free_bytes_agrees_with_df() {
    let temp = TempDir::new_in(&crate::testkit::target_dir(), "space-free-df");
    let file = temp.write("file", [1; 4096]);

    for path in [temp.path(), file.as_path()] {
        let expected = match df_available_bytes(path) {
            Ok(bytes) => bytes,
            Err(reason) => return crate::testkit::skip(&reason),
        };

        let free = free_bytes(path).unwrap();

        assert!(
            free.abs_diff(expected) <= 64 * 1024 * 1024 + expected / 10,
            "{}: free_bytes {free}, df {expected}",
            path.display()
        );
    }
}

#[test]
fn free_bytes_reports_a_path_that_does_not_exist() {
    let temp = TempDir::new("space-free-missing");

    let error = free_bytes(&temp.join("absent")).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[cfg(unix)]
#[test]
fn a_path_with_a_nul_byte_is_invalid_input_and_never_truncated() {
    let error = free_bytes(Path::new("/tmp\0/elsewhere")).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::testkit::target_dir;

    #[test]
    fn a_disk_directory_is_other() {
        let temp = TempDir::new_in(&target_dir(), "space-kind-disk");

        assert_eq!(filesystem_kind(temp.path()).unwrap(), FilesystemKind::Other);
    }

    #[test]
    fn procfs_is_other() {
        assert_eq!(
            filesystem_kind(Path::new("/proc")).unwrap(),
            FilesystemKind::Other
        );
    }

    /// `/dev/shm` is a tmpfs wherever it exists; a host without it has nothing to check here.
    #[test]
    fn the_shared_memory_directory_is_tmpfs() {
        let shm = Path::new("/dev/shm");
        if !shm.is_dir() {
            return crate::testkit::skip("this host has no /dev/shm");
        }

        assert_eq!(filesystem_kind(shm).unwrap(), FilesystemKind::Tmpfs);
    }

    #[test]
    fn filesystem_kind_reports_a_path_that_does_not_exist_or_cannot_be_passed() {
        let temp = TempDir::new("space-kind-missing");

        assert_eq!(
            filesystem_kind(&temp.join("absent")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            filesystem_kind(Path::new("/tmp\0/x")).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
