//! The clipboard of the token door: the value goes on it, and thirty seconds later it goes off
//! again, unless the owner has put something else there by then.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use inference_brain::desktop::SecretSink;

use crate::clipboard::{Clipboard, HOLD, Pasteboard, TokenClipboard, fingerprint};
use crate::commands::ShellError;

/// A clipboard that is a fingerprint and a flag: nothing a test can read back is the text itself.
#[derive(Default)]
struct Board {
    held: AtomicU64,
    cleared: AtomicBool,
    unreadable: AtomicBool,
}

impl Pasteboard for Arc<Board> {
    fn put(&self, text: &str) -> Result<(), ShellError> {
        self.held.store(fingerprint(text), Ordering::SeqCst);
        self.cleared.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn holds(&self, print: u64) -> bool {
        !self.unreadable.load(Ordering::SeqCst) && self.held.load(Ordering::SeqCst) == print
    }

    fn clear(&self) -> Result<(), ShellError> {
        self.held.store(0, Ordering::SeqCst);
        self.cleared.store(true, Ordering::SeqCst);
        Ok(())
    }
}

fn door() -> (Clipboard<Arc<Board>>, Arc<Board>) {
    let board = Arc::new(Board::default());
    (Clipboard::new(Arc::clone(&board)), board)
}

#[test]
fn the_token_leaves_the_clipboard_after_its_hold_when_it_is_still_the_value() {
    let (door, board) = door();
    door.write("ib_test_canary_1").expect("the copy");
    let copied = Instant::now();

    door.expire(copied + HOLD / 2);
    assert!(
        !board.cleared.load(Ordering::SeqCst),
        "the token stays for its whole hold"
    );

    door.expire(copied + HOLD + Duration::from_secs(1));
    assert!(
        board.cleared.load(Ordering::SeqCst),
        "after the hold the clipboard is emptied"
    );
}

#[test]
fn something_else_on_the_clipboard_is_left_alone() {
    let (door, board) = door();
    door.write("ib_test_canary_2").expect("the copy");
    board
        .put("a line the owner copied since")
        .expect("the owner's copy");

    door.expire(Instant::now() + HOLD * 2);

    assert!(
        !board.cleared.load(Ordering::SeqCst),
        "only the token is taken back, never the owner's own text"
    );
}

#[test]
fn a_clipboard_that_cannot_be_read_is_not_cleared() {
    let (door, board) = door();
    door.write("ib_test_canary_3").expect("the copy");
    board.unreadable.store(true, Ordering::SeqCst);

    door.expire(Instant::now() + HOLD * 2);

    assert!(!board.cleared.load(Ordering::SeqCst));
}

#[test]
fn one_copy_is_cleared_once_and_a_second_copy_gets_its_own_hold() {
    let (door, board) = door();
    door.write("ib_test_canary_4").expect("the first copy");
    door.expire(Instant::now() + HOLD * 2);
    assert!(
        board.cleared.swap(false, Ordering::SeqCst),
        "the first copy is cleared"
    );

    door.expire(Instant::now() + HOLD * 3);
    assert!(
        !board.cleared.load(Ordering::SeqCst),
        "with nothing copied since, there is nothing to clear again"
    );
    door.write("ib_test_canary_5").expect("the second copy");
    door.expire(Instant::now() + HOLD / 2);
    assert!(
        !board.cleared.load(Ordering::SeqCst),
        "the second copy has its own thirty seconds"
    );
}

#[test]
fn the_fingerprint_tells_two_values_apart() {
    assert_eq!(
        fingerprint("ib_test_canary_6"),
        fingerprint("ib_test_canary_6")
    );
    assert_ne!(
        fingerprint("ib_test_canary_6"),
        fingerprint("ib_test_canary_7")
    );
}
