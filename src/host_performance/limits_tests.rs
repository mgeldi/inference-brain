//! The hold a failed acquisition gives up, pulled out of `acquire` by the function-limit
//! refactor.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A provider that counts how often it is told to idle; its hold works or fails as built.
#[derive(Debug)]
struct Counting {
    idles: Arc<AtomicUsize>,
    holds: bool,
}

impl ProfileProvider for Counting {
    fn hold(&mut self) -> Result<u32, ProviderError> {
        if self.holds {
            Ok(1)
        } else {
            Err("refused".into())
        }
    }
    fn release(&mut self, _cookie: u32) {}
    fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError> {
        Ok(("performance".into(), vec![1]))
    }
    fn idle(&mut self) {
        self.idles.fetch_add(1, Ordering::SeqCst);
    }
}

fn state_with(idles: &Arc<AtomicUsize>, leases: usize) -> State {
    State {
        provider: Some(Box::new(Counting {
            idles: Arc::clone(idles),
            holds: true,
        })),
        cookie: Some(7),
        leases,
        reported: None,
        notices: Vec::new(),
        policy: HoldPolicy::Required,
        degraded: false,
    }
}

#[test]
fn a_hold_nobody_leases_is_forgotten_and_the_provider_may_idle() {
    let idles = Arc::new(AtomicUsize::new(0));
    let mut state = state_with(&idles, 0);

    state.drop_unused_hold();

    assert_eq!(state.cookie, None);
    assert_eq!(idles.load(Ordering::SeqCst), 1);
}

#[test]
fn a_hold_with_a_lease_behind_it_is_kept() {
    let idles = Arc::new(AtomicUsize::new(0));
    let mut state = state_with(&idles, 1);

    state.drop_unused_hold();

    assert_eq!(state.cookie, Some(7));
    assert_eq!(idles.load(Ordering::SeqCst), 0);
}

#[test]
fn a_refused_first_acquisition_leaves_the_provider_idle_and_the_error_to_the_caller() {
    let idles = Arc::new(AtomicUsize::new(0));
    let host = HostPerformance::test_provider(Box::new(Counting {
        idles: Arc::clone(&idles),
        holds: false,
    }));

    let error = host.acquire().unwrap_err();

    assert!(matches!(error, HostPerfError::HoldRequired(_)), "{error}");
    assert_eq!(idles.load(Ordering::SeqCst), 1);
    assert_eq!(host.0.0.lock_recover().leases, 0);
}
