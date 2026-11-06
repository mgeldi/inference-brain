//! The byte cap of the scans and the digest: a reader that never ends is cut short, and a text
//! found before the cap is still a verdict. The files themselves are in `hostile_files`. The
//! endless reads run on a thread of their own (`finishes`), so that a missing cap fails the test
//! instead of spinning it.

use super::*;
use crate::backends::builds::rules::{digest_within, stream_find_within};
use crate::testkit::finishes;

const LIMIT: u64 = 1 << 20;

#[test]
fn a_scan_stops_at_the_cap_unless_it_has_found_everything_by_then() {
    let kind = finishes("a scan of a reader that never ends", || {
        stream_find_within(&mut io::repeat(b'x'), &[b"needle"], LIMIT)
            .unwrap_err()
            .kind()
    });
    assert_eq!(kind, io::ErrorKind::FileTooLarge);

    // A text found before the cap is a verdict, whatever follows.
    let found = finishes("a scan that has found its text", || {
        let mut found_first = io::Cursor::new(b"a needle".to_vec()).chain(io::repeat(b'x'));
        stream_find_within(&mut found_first, &[b"needle"], LIMIT).unwrap()
    });
    assert_eq!(found, [true]);

    // A reader that ends at the cap is read to its end like any other.
    let mut ends = io::Cursor::new(vec![b'x'; 1 << 10]);
    assert_eq!(
        stream_find_within(&mut ends, &[b"needle"], 1 << 10).unwrap(),
        [false]
    );
}

#[test]
fn a_digest_stops_at_the_cap() {
    let kind = finishes("the digest of a reader that never ends", || {
        digest_within(&mut io::repeat(0), LIMIT).unwrap_err().kind()
    });
    assert_eq!(kind, io::ErrorKind::FileTooLarge);

    assert_eq!(
        digest_within(&mut &b"a"[..], 1).unwrap(),
        0xaf63_dc4c_8601_ec8c,
        "FNV-1a 64 of one byte, the digest of a file at the cap"
    );
    assert_eq!(
        digest_within(&mut &b"ab"[..], 1).unwrap_err().kind(),
        io::ErrorKind::FileTooLarge
    );
}
