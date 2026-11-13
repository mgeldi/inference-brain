//! `replace` on Windows against a target that a reader holds open: NTFS refuses the replacement
//! while the handle lives, so a reader that lets go soon is waited out and one that stays is not.
use super::replace;
use crate::testkit::TempDir;
use std::fs;
use std::time::Duration;

/// How long a replacement is watched to show it neither finished nor failed while refused; well
/// inside the 1.3 s that `replace` waits.
const OBSERVATION: Duration = Duration::from_millis(150);

#[test]
fn a_reader_that_closes_the_target_soon_is_waited_out() {
    let temp = TempDir::new("fs-replace-reader");
    let (source, target) = (temp.join("source"), temp.join("target"));
    fs::write(&source, b"new").unwrap();
    fs::write(&target, b"old").unwrap();
    let reader = fs::File::open(&target).unwrap();
    let result = std::thread::scope(|scope| {
        let replacing = scope.spawn(|| replace(&source, &target));
        // negative assertion: bounded observation window
        std::thread::sleep(OBSERVATION);
        assert!(
            !replacing.is_finished(),
            "a refused replacement is retried, not reported"
        );
        drop(reader);
        replacing.join().unwrap()
    });
    result.unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert!(!source.exists());
}

#[test]
fn a_reader_that_keeps_the_target_open_still_refuses_it() {
    let temp = TempDir::new("fs-replace-held");
    let (source, target) = (temp.join("source"), temp.join("target"));
    fs::write(&source, b"new").unwrap();
    fs::write(&target, b"old").unwrap();
    let reader = fs::File::open(&target).unwrap();
    let error = replace(&source, &target).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    drop(reader);
    assert_eq!(fs::read(&target).unwrap(), b"old");
    assert_eq!(fs::read(&source).unwrap(), b"new");
}
