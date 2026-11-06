//! A counting allocator for the test build: the peak of what one thread allocates, measured.
//!
//! A cost model that says "the tree of this body is at most N bytes" can only be checked against
//! the allocation itself. This is the second half of that check: the crate's test binary swaps
//! `System` for a wrapper that adds the layout's size to a **thread-local** tally while a window
//! is open on that thread, and reads off the high-water mark of live bytes when it closes. Every
//! other thread keeps allocating through the same `System` calls with its tally dark, so a test
//! that measures a parse sees that parse: the suite's four thousand other tests are not in the
//! number, and the number is not in their way.
//!
//! What is counted is the size of each `Layout` handed to `alloc`, which is what the caller asked
//! for. The allocator's own chunk slack (a request of `n` bytes is served by a chunk of
//! `align16(n + 8)`, at least 32) is **not** in the number, so a model that charges that slack
//! measures as an over-estimate against this and still bounds the real memory. That is the
//! direction the pinning tests need: `counted >= measured` is the claim they can make from here,
//! and it is the claim the constants of `inference_gateway::budget::parse_cost` are made to satisfy.
//!
//! Two consequences of counting **requested** sizes, and both are in the safe direction (M-N5):
//!
//! * `realloc` is not overridden, so the default of the trait runs `alloc` + copy + `dealloc`: a
//!   vector growing by doubling is seen with its **old block and its new block alive at once**,
//!   which is above what a large-block remap costs the real allocator. The array model charges
//!   that transient (the peak of `n` elements is its slots, the capacity's other half and the
//!   block the last doubling copied out of), and the measurement sees it;
//! * the chunk arithmetic a small string pays — `align16(n + 9)`, floored at 32 — is **not**
//!   visible here, so the slack constants are pinned where they can be: `size_of` in
//!   `a_constant_is_never_smaller_than_the_type_it_stands_for`, and the string floor in
//!   `a_prefix_digest_fits_its_constant`.
//!
//! `measured` is the whole of the API: it runs a closure on a thread of its own, opens the window
//! there, and hands back its answer with the peak.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// The counting wrapper around `System`, installed as the crate's allocator in test builds.
pub(crate) struct Counting;

/// The state of the thread's tally: dark outside a window, and counting inside one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Meter {
    /// Open: the allocations of this thread are being tallied.
    on: bool,
    /// Bytes live now, of the allocations this window saw.
    live: usize,
    /// The most that was live at once.
    peak: usize,
    /// How many allocations the window saw.
    allocs: usize,
}

thread_local! {
    /// The window of this thread. A `Cell` of a `Copy` struct with no `Drop`: the thread-local
    /// registers no destructor, so the allocator's every call reaches it without allocation and
    /// after the thread's teardown.
    static METER: Cell<Meter> = const { Cell::new(Meter { on: false, live: 0, peak: 0, allocs: 0 }) };
}

// SAFETY: `Counting` holds no state, so it is `Sync` and its methods touch only the calling
// thread's `METER`; every layout it is given is forwarded to `System` unchanged, and the tally is
// arithmetic on `usize` with saturating steps, which cannot fail.
unsafe impl GlobalAlloc for Counting {
    /// # Safety
    ///
    /// The caller upholds the global-allocator contract: `layout` is a valid layout and the
    /// returned block is uninitialised, owned by the caller, and freed with the same layout.
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: `layout` is the caller's, passed through untouched.
        let block = unsafe { System.alloc(layout) };
        if !block.is_null() {
            tally(layout.size(), true);
        }
        block
    }

    /// # Safety
    ///
    /// The caller upholds the global-allocator contract: `block` came from `alloc` with this very
    /// `layout`, is not in use, and is not used again.
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        tally(layout.size(), false);
        // SAFETY: the block and layout belong to `System`, which allocated them.
        unsafe { System.dealloc(block, layout) };
    }
}

/// The calling thread's window, if one is open: `size` bytes came in (`up`) or went out. A dark
/// thread's every call is one load of a thread-local `Cell` and a return.
fn tally(size: usize, up: bool) {
    METER.with(|meter| {
        let seen = meter.get();
        if !seen.on {
            return;
        }
        meter.set(step(seen, size, up));
    });
}

/// The tally after one block of `size` bytes arrives (`up`) or leaves.
fn step(mut seen: Meter, size: usize, up: bool) -> Meter {
    if up {
        seen.live = seen.live.saturating_add(size);
        seen.peak = seen.peak.max(seen.live);
        seen.allocs += 1;
    } else {
        seen.live = seen.live.saturating_sub(size);
    }
    seen
}

/// The peak live bytes of `run`'s own allocations, and its answer.
///
/// The window opens on a thread `measured` spawns, so the tally holds this closure's allocations
/// and nothing of the tests that run beside it. Bytes allocated **before** the call on the worker
/// thread (the closure's box) are freed after the window closes, which can only lower `live`
/// towards zero, never raise the peak.
pub(crate) fn measured<T>(run: impl FnOnce() -> T + Send + 'static) -> (T, usize)
where
    T: Send + 'static,
{
    let worker = std::thread::spawn(move || {
        METER.with(|meter| {
            meter.set(Meter {
                on: true,
                live: 0,
                peak: 0,
                allocs: 0,
            })
        });
        let answer = run();
        let seen = METER.with(|meter| meter.get());
        METER.with(|meter| meter.set(Meter::default()));
        (answer, seen.peak, seen.allocs)
    });
    let (answer, peak, _allocs) = worker.join().unwrap();
    (answer, peak)
}

/// The crate's allocator in test builds: every allocation of a thread with a window open is
/// tallied; every other allocation goes straight to `System`.
#[global_allocator]
static COUNTING: Counting = Counting;
