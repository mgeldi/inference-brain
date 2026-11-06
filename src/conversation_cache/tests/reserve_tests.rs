//! The room of an identity the archive keeps, and the token that hands it back: the live
//! context's reserve rides the context, retires with it into `suspended`, and leaves when the
//! archive lets go (BC-13). The fixtures are the parent module's, reached through `use super::*`.

use super::*;

/// A drop token the archive can hold and a test can see: the opaque room of a live context is
/// released exactly when the context it pays for stops being held.
#[derive(Debug, Default)]
struct Released(std::sync::atomic::AtomicBool);

impl Drop for Released {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A clone of a live context holds no memory the charge does not name (R-M3-56): the identity is
/// **shared** — `Active::context` is an `Arc<RequestContext>` — so capturing a predecessor,
/// retiring it into `suspended`, parking it in `pending_legacy` and continuing it from a request's
/// completion all copy a pointer, not the digest chain and not a kept prompt text. Measured with
/// the counting allocator: sixteen clones of a context whose chain is 2 000 digests allocate far
/// below **one** deep copy of that chain, and every clone's identity is the same allocation.
#[test]
fn a_clone_of_the_live_context_shares_the_identity_it_charges() {
    let temp = disk_temp();
    let dir = temp.path().to_path_buf();
    let launch = launch(&dir, 1);
    let mut cache = ConversationCache::new(
        dir,
        CacheLimits {
            max_contexts: 4,
            max_bytes: 64 * 1024,
        },
    );
    // A chain of 2 000 items: the identity is many tens of kilobytes of digest strings, and one
    // deep copy of it is the number a clone must stay far under.
    let messages = serde_json::Value::Array(
        (0..2_000)
            .map(|_| serde_json::json!({"role":"user","content":"a"}))
            .collect(),
    );
    let a = request(None, messages);
    assert_eq!(a.chain_len(), 2_000, "the chain the identity is made of");
    cache.prepare_context(&launch, &a, None).unwrap();
    let active = cache.active.clone().expect("the live context");
    assert!(
        Arc::ptr_eq(&active.context, &a),
        "the live context holds the identity that was built, not a copy of it"
    );

    let (clones, peak) = crate::testkit::measured(move || {
        let mut kept = Vec::new();
        for _ in 0..16 {
            kept.push(active.clone());
        }
        kept
    });
    let one_deep_copy = clones[0].context.identity_bytes();
    assert!(
        peak < one_deep_copy / 4,
        "16 clones of a live context allocated {peak} bytes, below a quarter of one deep copy of          its identity ({one_deep_copy}): the chain is shared, not copied"
    );
    for clone in &clones {
        assert!(
            Arc::ptr_eq(&clone.context, &clones[0].context),
            "every clone points at the same identity"
        );
    }
}

/// The room of the identity the archive keeps is an opaque token that rides the **live
/// context**: it is given back when a matching request replaces that context, it rides the
/// context into `suspended` when the context is retired (the bytes are still resident), and it
/// leaves with the archive. The archive names no budget type and does no accounting: the
/// token's `Drop` is the release, and it happens at the end of the memory's life (R-M3-52).
#[test]
fn the_reserve_of_a_live_context_leaves_with_the_context_it_pays_for() {
    let temp = disk_temp();
    let dir = temp.path().to_path_buf();
    // The one native action this test asks for: the capture of the retired context.
    let native = Native::new(dir.clone(), 1, false);
    let launch = launch(&dir, native.port);
    let mut cache = ConversationCache::new(
        dir,
        CacheLimits {
            max_contexts: 4,
            max_bytes: 64 * 1024,
        },
    );
    let messages = serde_json::json!([{"role":"user","content":"A"}]);
    let a = request(Some("A"), messages.clone());
    let same = request(Some("A"), messages);

    let first = std::sync::Arc::new(Released::default());
    let first_gone = std::sync::Arc::downgrade(&first);
    let state = cache
        .prepare_context(&launch, &a, Some(first))
        .unwrap()
        .state;
    assert_eq!(state, CacheState::Cold);
    assert!(
        first_gone.upgrade().is_some(),
        "the token of a live context is not given back while the context is live"
    );

    // A request of the same conversation: the live context is replaced in place, and the room
    // of the context it replaces is handed back at once.
    let second = std::sync::Arc::new(Released::default());
    let second_gone = std::sync::Arc::downgrade(&second);
    let state = cache
        .prepare_context(&launch, &same, Some(second))
        .unwrap()
        .state;
    assert_eq!(
        state,
        CacheState::Live,
        "the same conversation continues live"
    );
    assert!(
        first_gone.upgrade().is_none(),
        "the replaced context gives its room back with its bytes"
    );
    assert!(second_gone.upgrade().is_some());

    // Retirement: the context is still resident, in `suspended`, and so is its room.
    cache.capture_active(&launch).unwrap();
    assert!(
        second_gone.upgrade().is_some(),
        "the reserve rides the context it pays for into `suspended`"
    );

    // The archive is the last holder: forgetting it is the release.
    drop(cache);
    assert!(
        second_gone.upgrade().is_none(),
        "the room of an identity leaves when the archive that kept it goes"
    );
    native.join();
}
