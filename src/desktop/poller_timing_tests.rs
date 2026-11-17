//! The poller's turn, timed: every part of a turn leaves a sample under its name once the probes
//! are installed and on. The figures are the machine's; the test asks that they exist.

use super::daemon_fixture_tests::{Answers, FakeDaemon, Harness, RecordingSink};
use super::events::EventSink;
use super::poller::{Paces, Poller, PollerOptions};
use super::timing::{Kind, Timing, install};
use crate::testkit::{PATIENCE, wait_until};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn a_turn_of_the_poller_leaves_a_sample_for_each_of_its_parts() {
    let probes = install(Timing::on());
    let harness = Harness::new("poller-timing");
    let fake = FakeDaemon::serving(&harness, Answers::up());
    let sink = RecordingSink::shared();
    let paces = Paces {
        live: Duration::from_millis(20),
        normal: Duration::from_millis(20),
        ..Paces::DOCUMENTED
    };
    let options = PollerOptions::of(
        harness.socket.clone(),
        Arc::clone(&sink) as Arc<dyn EventSink>,
        paces,
    );
    let poller = Poller::start(options);
    fake.wait_for_polls(2);
    let parts = ["poll", "fetch", "answer", "revive", "product", "turn"];
    wait_until("a sample of every part of the turn", PATIENCE, || {
        parts.iter().all(|part| {
            probes
                .stats(Kind::Poller, part)
                .is_some_and(|stats| stats.count >= 1)
        })
    });
    poller.stop();
    let turn = probes.stats(Kind::Poller, "turn").expect("the whole turn");
    let poll = probes.stats(Kind::Poller, "poll").expect("the poll");
    assert!(
        turn.max >= poll.p50,
        "a turn holds its poll: {turn:?} against {poll:?}"
    );
    let lines = probes.lines("test");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("kind=poller name=turn count=")),
        "the table names the turn: {lines:?}"
    );
    // the fake daemon is stopped before the directory that holds its socket goes
    drop(fake);
    drop(harness);
}
