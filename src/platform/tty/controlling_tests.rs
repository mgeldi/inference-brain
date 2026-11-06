//! The controlling terminal, opened but never read or written: a test run has whatever session
//! its caller has, with a terminal or without one.
use super::*;
use std::io::IsTerminal;

#[test]
fn the_controlling_terminal_is_a_terminal_when_the_session_has_one() {
    // Without a session (a service, a CI job) the open fails, and that failure is the answer.
    if let Ok(terminal) = open_controlling_terminal() {
        assert!(terminal.is_terminal());
    }
}
