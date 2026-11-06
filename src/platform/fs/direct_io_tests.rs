//! Direct I/O on an open file, the errors that mean "this filesystem has none", and the advice
//! to drop cached pages.
use super::*;
use crate::testkit::{TempDir, target_dir};
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;

/// The open file's status flags as the kernel reports them (`/proc/self/fdinfo`, octal).
#[cfg(target_os = "linux")]
fn has_direct_flag(file: &File) -> bool {
    use std::os::fd::AsRawFd;
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd())).unwrap();
    let flags = info
        .lines()
        .find_map(|line| line.strip_prefix("flags:"))
        .unwrap();
    let flags = i32::from_str_radix(flags.trim(), 8).unwrap();
    flags & libc::O_DIRECT != 0
}

#[test]
fn direct_io_unsupported_recognises_the_two_refusals_and_nothing_else() {
    assert!(direct_io_unsupported(&io::Error::from_raw_os_error(
        libc::EINVAL
    )));
    assert!(direct_io_unsupported(&io::Error::from_raw_os_error(
        libc::EOPNOTSUPP
    )));
    assert!(!direct_io_unsupported(&io::Error::from_raw_os_error(
        libc::ENOSPC
    )));
    assert!(!direct_io_unsupported(&io::Error::from_raw_os_error(
        libc::EBADF
    )));
    assert!(!direct_io_unsupported(&io::Error::other("not an OS error")));
}

/// Whether the filesystem holding `directory` takes `O_DIRECT`, asked of the kernel by opening a
/// file with the flag: the answer does not come from the code under test. `EINVAL` and
/// `EOPNOTSUPP` are the two ways a filesystem says it has none; anything else is an error.
#[cfg(target_os = "linux")]
fn filesystem_takes_o_direct(directory: &Path) -> io::Result<bool> {
    let probe = directory.join("o-direct-probe");
    let opened = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_DIRECT)
        .open(&probe);
    // A filesystem that refuses the flag at open may still have made the file.
    // best effort: a probe that stays is deleted with the directory it is in
    let _ = std::fs::remove_file(&probe);
    match opened {
        Ok(_) => Ok(true),
        Err(error) if matches!(error.raw_os_error(), Some(libc::EINVAL | libc::EOPNOTSUPP)) => {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

/// Linux only: the kernel's own report of the flag, on a filesystem that has direct I/O.
#[cfg(target_os = "linux")]
#[test]
fn direct_io_is_switched_on_and_off_on_an_open_file() {
    let temp = TempDir::new_in(&target_dir(), "direct-io-toggle");
    let file = File::create(temp.join("file")).unwrap();
    assert!(!has_direct_flag(&file));

    // Whether `target/` can take direct I/O is a fact about the machine (tmpfs on older kernels,
    // some overlay and network filesystems refuse it), asked of the kernel directly. Once it
    // says yes, `enable_direct_io` has to say yes too.
    if !filesystem_takes_o_direct(temp.path()).unwrap() {
        return crate::testkit::skip("the filesystem holding target/ has no direct I/O");
    }
    assert!(
        enable_direct_io(&file).unwrap(),
        "a filesystem that opens files with O_DIRECT supports direct I/O"
    );
    assert!(has_direct_flag(&file), "the flag is on");
    disable_direct_io(&file).unwrap();
    assert!(!has_direct_flag(&file), "the flag is off again");
}

/// procfs has no direct I/O: the refusal is an answer, and the file stays as it was.
#[cfg(target_os = "linux")]
#[test]
fn enable_direct_io_answers_false_where_the_filesystem_has_none() {
    let file = File::open("/proc/self/status").unwrap();

    assert!(!enable_direct_io(&file).unwrap());
    assert!(!has_direct_flag(&file));
}

#[test]
fn enable_and_disable_direct_io_report_a_real_failure() {
    // An `O_PATH` descriptor allows no status-flag change: EBADF, which is not a refusal.
    let temp = TempDir::new("direct-io-badf");
    temp.write("file", b"x");
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH)
        .open(temp.join("file"))
        .unwrap();

    let error = enable_direct_io(&file).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::EBADF));
    assert_eq!(
        disable_direct_io(&file).unwrap_err().raw_os_error(),
        Some(libc::EBADF)
    );
}

#[test]
fn discard_cached_accepts_a_written_range_and_clamps_a_huge_one() {
    let temp = TempDir::new("direct-io-discard");
    let path = temp.write("file", [7; 8192]);
    let file = File::open(path).unwrap();

    discard_cached(&file, 0, 4096).unwrap();
    discard_cached(&file, 4096, 4096).unwrap();
    // Past the largest offset the system has: clamped, not wrapped into a negative offset.
    discard_cached(&file, u64::MAX, u64::MAX).unwrap();
}

#[test]
fn discard_cached_reports_a_descriptor_that_cannot_be_advised() {
    let (reader, _writer) = std::io::pipe().unwrap();
    let pipe = File::from(OwnedFd::from(reader));

    let error = discard_cached(&pipe, 0, 4096).unwrap_err();

    assert_eq!(error.raw_os_error(), Some(libc::ESPIPE));
}
