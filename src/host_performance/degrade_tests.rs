//! A hold the PC cannot give under [`HoldPolicy::BestEffort`]: the acquisition still succeeds, the
//! lease is a lease without a hold, the one notice is in plain words and says so once, and the
//! monitor does not keep knocking at a bus that is not there. Under [`HoldPolicy::Required`] the
//! same failure is the error it always was.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The system's own text for a bus that is not there: the words must not carry it.
const BUS_TEXT: &str = "system D-Bus unavailable: no such file or directory";

#[derive(Debug)]
struct Absent {
    attempts: Arc<AtomicUsize>,
    available: Arc<std::sync::atomic::AtomicBool>,
}

impl ProfileProvider for Absent {
    fn hold(&mut self) -> Result<u32, ProviderError> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        if self.available.load(Ordering::SeqCst) {
            Ok(1)
        } else {
            Err(BUS_TEXT.into())
        }
    }
    fn release(&mut self, _cookie: u32) {}
    fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError> {
        Ok(("performance".into(), vec![1]))
    }
}

struct Host {
    host: HostPerformance,
    attempts: Arc<AtomicUsize>,
    available: Arc<std::sync::atomic::AtomicBool>,
}

fn host(policy: HoldPolicy) -> Host {
    let attempts = Arc::new(AtomicUsize::new(0));
    let available = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let host = HostPerformance::test_provider(Box::new(Absent {
        attempts: Arc::clone(&attempts),
        available: Arc::clone(&available),
    }))
    .with_policy(policy);
    Host {
        host,
        attempts,
        available,
    }
}

#[test]
fn a_hold_the_pc_cannot_give_is_a_lease_without_one_under_best_effort() {
    let fixture = host(HoldPolicy::BestEffort);

    let lease = fixture.host.acquire();

    assert!(lease.is_ok(), "the start is not refused");
}

#[test]
fn the_notice_is_plain_words_and_comes_once_however_many_starts() {
    let fixture = host(HoldPolicy::BestEffort);

    let first = fixture.host.acquire().unwrap();
    let second = fixture.host.acquire().unwrap();
    drop((first, second));
    let notices = fixture.host.notices();

    assert_eq!(notices.len(), 1, "{notices:?}");
    let (level, message) = &notices[0];
    assert_eq!(*level, NoticeLevel::Degraded);
    assert!(message.contains("performance power profile"), "{message}");
    for raw in ["D-Bus", "unavailable", "no such file", "HoldRequired"] {
        assert!(!message.contains(raw), "`{raw}` in the words: {message}");
    }
}

#[test]
fn the_next_start_tries_the_hold_again_and_a_hold_that_works_is_a_hold() {
    let fixture = host(HoldPolicy::BestEffort);
    drop(fixture.host.acquire().unwrap());
    let before = fixture.attempts.load(Ordering::SeqCst);

    fixture.available.store(true, Ordering::SeqCst);
    let lease = fixture.host.acquire().unwrap();

    assert_eq!(fixture.attempts.load(Ordering::SeqCst), before + 1);
    assert_eq!(fixture.host.0.0.lock_recover().cookie, Some(1));
    drop(lease);
    // The service came back and went again: the failure is news again.
    fixture.available.store(false, Ordering::SeqCst);
    drop(fixture.host.acquire().unwrap());
    assert_eq!(fixture.host.notices().len(), 2);
}

#[test]
fn the_monitor_does_not_knock_at_a_bus_that_is_not_there() {
    let fixture = host(HoldPolicy::BestEffort);
    let lease = fixture.host.acquire().unwrap();
    let before = fixture.attempts.load(Ordering::SeqCst);

    for _ in 0..5 {
        fixture.host.0.maintain();
    }

    assert_eq!(fixture.attempts.load(Ordering::SeqCst), before);
    assert_eq!(fixture.host.notices().len(), 1, "no second notice either");
    drop(lease);
}

#[test]
fn a_required_hold_that_cannot_be_given_is_the_error_it_always_was() {
    let fixture = host(HoldPolicy::Required);

    let error = fixture.host.acquire().unwrap_err();

    assert!(matches!(error, HostPerfError::HoldRequired(_)), "{error}");
    assert!(error.to_string().contains(BUS_TEXT), "{error}");
    assert!(fixture.host.notices().is_empty());
}

#[test]
fn the_default_of_a_host_is_the_old_behaviour_and_the_catalog_default_is_best_effort() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let available = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let host = HostPerformance::test_provider(Box::new(Absent {
        attempts,
        available,
    }));

    // `ib performance-run` asks for protection, so a host built with no policy refuses.
    assert!(host.acquire().is_err());
    assert_eq!(HoldPolicy::default(), HoldPolicy::BestEffort);
}
