//! Self-tests of the loopback port allocator in `test_ports.rs`. They live here, not in that
//! file, because the integration tests include it with `#[path]` and would run them again.

use super::{Bound, claim_gateway_block, claim_pool_slice, reserve_exact, reserve_port};
use crate::test_ports::{
    NOT_OURS, OURS, PAIR_BAND, POOL, POOL_SIZE, POOL_START, Pool, SLICE_SIZE, SLICES, backend_port,
    build_directory, check_claim_directory, choose_claim_directory, claim_all, claim_bases,
    claim_directories, claim_for_this_process, claim_in_all, claim_path, current_uid, in_pool,
    listed_in, open_claim_file, reserve_gateway_port, slice_of, table_lists,
};
use crate::testkit::{TempDir, skip};
use crate::units::Port;
use std::collections::HashSet;
use std::fs::{File, TryLockError};
use std::net::TcpListener;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::Ordering;

#[test]
fn a_hundred_ports_are_distinct_in_range_and_bindable() {
    let mut seen = HashSet::new();
    for _ in 0..100 {
        let port = reserve_port();
        assert!(in_pool(port), "{port} is outside the pool");
        assert!(seen.insert(port), "{port} was returned twice");
        TcpListener::bind(("127.0.0.1", port)).expect("a returned port is bindable");
    }
}

/// The point of `Bound`: a port the kernel chose is **bound** the moment it is named, so there is
/// no instant at which another test — in this process, in a lane of the same worktree, or on the
/// host — could be handed the same number, and none is named before it stands.
///
/// Distinct numbers across threads are the kernel's doing and prove nothing about `Bound`. What
/// does: between `bind()` and `into_listener()` the number is occupied (a second bind of it
/// fails with `AddrInUse`), and the listener handed over is the one on that number. A `Bound`
/// that dropped its listener and bound again later, or bound a fresh `:0` at the hand-over, fails
/// one of the two.
#[test]
fn a_bound_port_is_occupied_from_the_bind_to_the_hand_over() {
    let threads: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                (0..5)
                    .map(|_| {
                        let bound = Bound::bind();
                        let port = bound.port();
                        assert_occupied(port);
                        let listener = bound.into_listener();
                        assert_eq!(
                            listener.local_addr().unwrap().port(),
                            port.get(),
                            "the listener handed over stands on the number `Bound` named"
                        );
                        assert_occupied(port);
                        (port, listener)
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();

    let mut seen = HashSet::new();
    // The listeners live here while the other threads bind, as they do in the tests these serve.
    let mut live: Vec<TcpListener> = Vec::new();
    for thread in threads {
        for (port, listener) in thread.join().unwrap() {
            assert!(seen.insert(port), "{port} was bound by two threads");
            live.push(listener);
        }
    }

    assert_eq!(seen.len(), 40, "a bound port is a port of its own");
}

/// The same port is refused to a second bind: only a live listener on it can say so.
fn assert_occupied(port: Port) {
    let second = TcpListener::bind(("127.0.0.1", port.get()));
    assert_eq!(
        second.err().map(|error| error.kind()),
        Some(std::io::ErrorKind::AddrInUse),
        "{port} is free: no listener holds it"
    );
}

/// `Bound::on` holds a port on the host it names, not only on the loopback.
#[test]
fn a_bound_world_port_is_occupied_and_reports_its_host() {
    let bound = Bound::on("0.0.0.0");
    assert_eq!(bound.host(), "0.0.0.0");
    let second = TcpListener::bind(("0.0.0.0", bound.port().get()));
    assert_eq!(
        second.err().map(|error| error.kind()),
        Some(std::io::ErrorKind::AddrInUse),
        "the world port is held"
    );
}

#[test]
fn concurrent_callers_never_share_a_port() {
    let threads: Vec<_> = (0..8)
        .map(|_| std::thread::spawn(|| (0..10).map(|_| reserve_port()).collect::<Vec<_>>()))
        .collect();
    let mut seen = HashSet::new();
    for thread in threads {
        for port in thread.join().unwrap() {
            assert!(seen.insert(port), "{port} was returned twice");
        }
    }
}

#[test]
fn private_gateway_ports_come_from_the_pool() {
    let mut seen = HashSet::new();
    for _ in 0..30 {
        let public = reserve_gateway_port();
        let private = backend_port(public);
        assert!(seen.insert(public), "{public} was returned twice");
        assert!(in_pool(private), "{private} is outside the pool");
        assert!(private < 32_768, "{private} is in the ephemeral range");
        assert_eq!(public, private - 10_000, "the public port derives from it");
        assert!(
            !in_pool(public),
            "{public} could be handed out as a pool port"
        );
        TcpListener::bind(("127.0.0.1", public)).expect("the public port is bindable");
        TcpListener::bind(("127.0.0.1", private)).expect("the backend port is bindable");
    }
}

const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:7A69 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 11 1 0 100 0 0 10 0\n   1: 0100007F:C350 0100007F:7A69 01 00000000:00000000 00:00000000 00000000  1000        0 12 1 0 100 0 0 10 0\n";
const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 13 1 0 100 0 0 10 0\n";

#[test]
fn a_table_lists_local_ports_only() {
    assert!(table_lists(TCP, 0x7A69));
    assert!(table_lists(TCP, 0xC350));
    assert!(!table_lists(TCP, 0x1F90));
    assert!(table_lists(TCP6, 0x1F90));
    // The remote port of a connection does not hold the local one, and the header is skipped.
    assert!(!table_lists("  sl  local_address\n", 0));
}

#[test]
fn a_host_without_ipv6_has_an_empty_tcp6_table() {
    let missing = || Err(std::io::ErrorKind::NotFound.into());
    assert_eq!(listed_in(Ok(TCP.into()), missing(), 0x7A69), Some(true));
    assert_eq!(listed_in(Ok(TCP.into()), missing(), 0x1F90), Some(false));
    assert_eq!(
        listed_in(Ok(TCP.into()), Ok(TCP6.into()), 0x1F90),
        Some(true)
    );
}

#[test]
fn an_unreadable_table_is_no_answer() {
    let denied = || Err(std::io::ErrorKind::PermissionDenied.into());
    assert_eq!(listed_in(denied(), Ok(TCP6.into()), 1), None);
    assert_eq!(
        listed_in(
            Err(std::io::ErrorKind::NotFound.into()),
            Ok(String::new()),
            1
        ),
        None
    );
    assert_eq!(listed_in(Ok(TCP.into()), denied(), 1), None);
}

// The next tests use their own pool, half a lap away from the shared one, so the ports they
// hand out and hold are not ones a parallel test is about to be handed.
fn private_pool() -> Pool {
    isolated_pool((POOL.start + POOL_SIZE / 2) % POOL_SIZE)
}

/// A pool of its own, in every sense: its own counters, its own marks, and its slice states
/// seeded to `OURS` so a draw never asks the shared claim directory for a slice. The claim is a
/// `flock`, and a **second** open file description of one lock file is a second holder even inside
/// one process, so a private pool that asks for a slice the process-global pool of this same test
/// binary holds is told `NOT_OURS`: in a loaded full-suite run that is how a pair draw ran out of
/// the band and how the ring of a self-test took the fallback. Seeded, the self-test measures what
/// it names — the ring, the marks, the band arithmetic — and not which slices the rest of the
/// process has claimed. `pool_at` is the fixture of the tests of the claim itself.
fn isolated_pool(start: u16) -> Pool {
    let pool = Pool::new(start);
    for state in &pool.slices {
        state.store(OURS, Ordering::SeqCst);
    }
    pool
}

#[test]
fn ports_in_use_are_skipped() {
    let pool = private_pool();
    let held: Vec<_> = (0..50)
        .filter_map(|drawn| {
            let port = pool.candidate(drawn);
            TcpListener::bind(("127.0.0.1", port))
                .ok()
                .map(|listener| (port, listener))
        })
        .collect();
    assert!(!held.is_empty());
    for _ in 0..50 {
        let port = pool.reserve();
        assert!(
            held.iter().all(|(held, _)| *held != port),
            "{port} is held by a listener"
        );
    }
}

#[test]
#[should_panic(expected = "the test port pool is exhausted")]
fn an_exhausted_pool_panics_instead_of_repeating_a_port() {
    let pool = private_pool();
    pool.drawn.store(POOL_SIZE, Ordering::SeqCst);
    pool.reserve();
}

// Linux lists every TCP socket in `/proc/net/tcp*`; the allocator reads them instead of binding a
// probe, which a forking test would copy into its child and keep busy until the child execs.
#[cfg(target_os = "linux")]
#[test]
fn reserving_a_port_creates_no_probe_socket() {
    // A live listener shows up in the table, so its absence below means something.
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let live = listener.local_addr().unwrap().port();
    let tcp = std::fs::read_to_string("/proc/net/tcp").expect("the kernel's socket table");
    assert!(table_lists(&tcp, live), "a live listener is listed");

    let port = reserve_port();

    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        // a host without IPv6 has no tcp6 table, which is an empty one
        let Ok(table) = std::fs::read_to_string(path) else {
            continue;
        };
        assert!(!table_lists(&table, port), "{path} lists {port}");
    }
}

// ---- slices: two processes never draw the same number -----------------------------------------
//
// A second open file description conflicts with the first one's `flock` even inside one process,
// so a second pool, or a lock taken here, stands in for another test binary.

/// A pool that starts drawing at the first port of `slice`.
fn pool_at(slice: usize) -> Pool {
    Pool::new(u16::try_from(slice).unwrap() * SLICE_SIZE)
}

/// The lock on the first slice at or after `from` that nobody holds, taken from outside the pool
/// under test, or `None` after the reason has been printed when this host has no claim
/// directory. A real parallel test binary may hold some slices.
fn foreign_hold(from: usize) -> Option<(usize, File)> {
    let foreign = claim_pool_slice(from);
    if foreign.is_none() {
        skip("this host has no usable claim directory for the port pool");
    }
    foreign
}

#[test]
fn a_slice_another_process_holds_is_never_drawn_from() {
    let Some((held, _foreign)) = foreign_hold(SLICES / 4) else {
        return;
    };
    let pool = pool_at(held);

    for _ in 0..usize::from(SLICE_SIZE) {
        let port = pool.reserve();
        assert_ne!(slice_of(port), held, "{port} is in a slice held elsewhere");
    }
}

#[test]
fn two_pools_never_hand_out_ports_of_one_slice() {
    // Both start at the same port, as two processes of one pid stride could.
    let Some((free, probe)) = foreign_hold(SLICES / 2) else {
        return;
    };
    drop(probe);
    let (first, second) = (pool_at(free), pool_at(free));

    let from_first: HashSet<_> = (0..10).map(|_| first.reserve()).collect();
    let from_second: HashSet<_> = (0..10).map(|_| second.reserve()).collect();

    let slices_of = |ports: &HashSet<u16>| -> HashSet<usize> {
        ports.iter().map(|port| slice_of(*port)).collect()
    };
    assert!(
        slices_of(&from_first).is_disjoint(&slices_of(&from_second)),
        "{from_first:?} and {from_second:?} share a slice"
    );
    assert!(from_first.is_disjoint(&from_second));
}

#[test]
fn a_pool_keeps_its_slice_locked_for_as_long_as_the_process_lives() {
    let Some((free, probe)) = foreign_hold(SLICES * 3 / 4) else {
        return;
    };
    drop(probe);
    let pool = pool_at(free);
    let port = pool.reserve();

    // The slice of the port, which is `free` unless a parallel test binary took it first.
    let file = open_claim_file(claim_directories().first().unwrap(), slice_of(port)).unwrap();

    assert!(
        matches!(file.try_lock(), Err(TryLockError::WouldBlock)),
        "the slice of {port} is not claimed"
    );
}

#[test]
fn threads_drawing_from_one_new_slice_never_share_a_port() {
    let Some((free, probe)) = foreign_hold(7) else {
        return;
    };
    drop(probe);
    let pool = std::sync::Arc::new(pool_at(free));
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let pool = std::sync::Arc::clone(&pool);
            std::thread::spawn(move || (0..8).map(|_| pool.reserve()).collect::<Vec<_>>())
        })
        .collect();

    let mut seen = HashSet::new();
    for thread in threads {
        for port in thread.join().unwrap() {
            assert!(seen.insert(port), "{port} was returned twice");
        }
    }
}

/// When every slice is held by someone, the pool does not stop: it draws from the slices that
/// are not its own, as it did before it had slices.
#[test]
fn a_pool_whose_slices_are_all_held_elsewhere_still_hands_out_distinct_ports() {
    let pool = pool_at(SLICES / 3);
    for state in &pool.slices {
        state.store(NOT_OURS, Ordering::SeqCst);
    }

    let ports: HashSet<_> = (0..20).map(|_| pool.reserve()).collect();

    assert_eq!(ports.len(), 20, "a port came out twice: {ports:?}");
    assert!(ports.iter().all(|port| in_pool(*port)));
}

#[test]
fn a_slice_that_cannot_be_claimed_is_not_ours() {
    // No directory at all.
    assert!(!claim_for_this_process(None, 3));

    let directory = TempDir::new("port-claims");
    // A lock file that is a directory cannot be opened for writing.
    std::fs::create_dir(claim_path(directory.path(), 4)).unwrap();
    assert!(!claim_for_this_process(Some(directory.path()), 4));
    // A lock file that is a link is not followed.
    std::os::unix::fs::symlink(directory.join("elsewhere"), claim_path(directory.path(), 5))
        .unwrap();
    assert!(!claim_for_this_process(Some(directory.path()), 5));
    assert!(
        !directory.join("elsewhere").exists(),
        "the link was followed"
    );

    // A usable one is claimed once; a second claim of the same file is another holder's.
    assert!(claim_for_this_process(Some(directory.path()), 6));
    assert!(!claim_for_this_process(Some(directory.path()), 6));
}

// ---- a public/backend pair of pool ports ------------------------------------------------------
//
// The gateway fixture that closes its listener and binds the port again asks for a public port
// that is a pool port itself, so the pair draw takes the public port and the backend port
// derived from it from the band of the pool where both lie. What follows are the self-tests of
// that draw: the shape of a pair, the marks that keep both of its numbers out of every later
// hand-out of the same pool, and the rule that a candidate which fails a check is not marked.

/// The pair draw as the self-tests ask for it: the pool's answer, and the caller's words when the
/// band has none to give. The pool itself answers `None` ([`Pool::try_reserve_pair`]) — that is
/// what lets the gateway fixture fall back to the pair-free draw — so the stop a test wants is
/// this caller's own sentence, and the rule the test measures (never a pair twice) is the pool's.
fn pair(pool: &Pool) -> (u16, u16) {
    pool.try_reserve_pair()
        .expect("the band of the pool where a public/backend pair lies is used up")
}

/// The first pair candidate of `pool` whose two ports this test can bind, with the draw number
/// it is the candidate of and the two listeners that hold the ports. `None`, after the reason
/// has been printed, when every candidate tried is already bound by someone else.
fn bind_the_first_free_pair(pool: &Pool) -> Option<(u16, u16, TcpListener, TcpListener)> {
    for drawn in 0..40u16 {
        let public = pool.pair_candidate(drawn);
        let private = backend_port(public);
        let Ok(public_listener) = TcpListener::bind(("127.0.0.1", public)) else {
            continue;
        };
        let Ok(private_listener) = TcpListener::bind(("127.0.0.1", private)) else {
            continue; // the public listener goes with the candidate: the pair is taken whole
        };
        return Some((public, drawn, public_listener, private_listener));
    }
    skip("every pair candidate this test tried is bound by someone else");
    None
}

#[test]
fn a_reserve_pair_is_two_pool_ports_apart_by_the_band_and_both_marked() {
    let pool = private_pool();

    let (public, private) = pair(&pool);

    assert!(in_pool(public), "{public} is outside the pool");
    assert!(in_pool(private), "{private} is outside the pool");
    assert_eq!(
        backend_port(public),
        private,
        "the backend port is the one derived from the public"
    );
    assert!(
        public - POOL_START < PAIR_BAND,
        "{public} is outside the band whose backend port is a pool port too"
    );
    assert_eq!(
        u32::from(private) - u32::from(public),
        u32::from(POOL_SIZE) - u32::from(PAIR_BAND),
        "the two ports of a pair are as far apart as the band is narrow, which is what keeps \
         both of them in the pool"
    );
    assert!(
        !pool.mark_taken(public),
        "{public} was handed out and is not marked"
    );
    assert!(
        !pool.mark_taken(private),
        "{private} was handed out and is not marked"
    );
}

/// The pair is taken **whole** or not at all: a band walk that finds a candidate's private half
/// handed out leaves its public half unmarked. Marking the half that was checked is the poisoning
/// this pins out — one walk of the band then marks a public port for every private port another
/// draw owns, and the pool is left with a band of marks and no pair to hand out.
#[test]
fn a_band_walk_that_finds_the_private_half_taken_leaves_the_public_half_unmarked() {
    let pool = private_pool();
    let public = pool.pair_candidate(0);
    let private = backend_port(public);
    // The private half of the first band candidate belongs to this pool already, as a `reserve`
    // draw of the same port would: the public half is untouched.
    assert!(
        pool.mark_taken(private),
        "{private} is this pool's to mark: its table starts empty"
    );

    let (taken, _) = pair(&pool);

    assert_ne!(
        taken, public,
        "the candidate whose private half is taken is skipped"
    );
    assert!(
        pool.mark_taken(public),
        "and its public half is left unmarked: {public} carries a mark from a walk that never \
         handed it out, which is the poisoning that leaves a band of marks and no pair to draw"
    );
}

#[test]
fn a_port_handed_out_is_never_handed_out_again_while_the_pool_lives() {
    let pool = private_pool();
    let (public, private) = pair(&pool);
    let mut handed = HashSet::new();

    // The ring of `reserve`, over the slices this pool holds.
    for _ in 0..100 {
        assert!(
            handed.insert(pool.reserve()),
            "the ring handed out a port twice"
        );
    }
    // The fallback ring, once no slice is the pool's: it walks the same ports.
    for state in &pool.slices {
        state.store(NOT_OURS, Ordering::SeqCst);
    }
    for _ in 0..50 {
        assert!(
            handed.insert(pool.reserve()),
            "the fallback handed out a port twice"
        );
    }

    assert!(
        !handed.contains(&public),
        "{public} came out of a ring twice"
    );
    assert!(
        !handed.contains(&private),
        "{private} came out of a ring twice"
    );
}

#[test]
fn a_rejected_pair_candidate_leaves_both_of_its_ports_unmarked() {
    let pool = private_pool();
    let Some((blocked, drawn, _public, _private)) = bind_the_first_free_pair(&pool) else {
        return;
    };
    pool.pair_drawn.store(drawn, Ordering::SeqCst);

    let (public, _) = pair(&pool);

    assert_ne!(public, blocked, "a bound public port was handed out");
    assert!(
        pool.mark_taken(blocked),
        "the rejected public port is marked: the fallback ring walks the same ports, and a ring \
         of marks leaves it nothing (the pool-exhaustion regression of the earlier run)"
    );
    assert!(
        pool.mark_taken(backend_port(blocked)),
        "the backend port of a rejected candidate is marked, and the pair draw marks the public \
         half first"
    );
}

#[test]
fn threads_taking_pairs_from_one_pool_never_share_a_port() {
    // A pool of this test's own: the four threads draw from one ring, one pair counter and one
    // table of marks, and no slice claim of the shared directory stands between them.
    let pool = std::sync::Arc::new(isolated_pool(0));
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let pool = std::sync::Arc::clone(&pool);
            std::thread::spawn(move || (0..5).map(|_| pair(&pool)).collect::<Vec<_>>())
        })
        .collect();

    let mut seen = HashSet::new();
    for thread in threads {
        for (public, private) in thread.join().unwrap() {
            assert!(seen.insert(public), "{public} was handed out twice");
            assert!(seen.insert(private), "{private} was handed out twice");
        }
    }

    assert_eq!(seen.len(), 40, "a pair is not two distinct ports");
}

#[test]
#[should_panic(expected = "the band of the pool where a public/backend pair lies is used up")]
fn an_exhausted_band_panics_instead_of_repeating_a_pair() {
    // Both walks of the band spent: the claimable one and the fallback over the slices the pool
    // does not hold. A pair of this pool is never a pair it handed out before.
    let pool = private_pool();
    pool.pair_drawn.store(PAIR_BAND, Ordering::SeqCst);
    pool.pair_fallback_drawn.store(PAIR_BAND, Ordering::SeqCst);

    // The pool's own answer is `None`; the caller that has no lesser draw stops.
    pool.try_reserve_pair()
        .expect("the band of the pool where a public/backend pair lies is used up");
}

// ---- the claim directory is not trusted blindly -----------------------------------------------

fn my_uid() -> u32 {
    current_uid().expect("the temporary directory takes a file")
}

#[test]
fn the_user_id_is_that_of_a_file_this_process_makes() {
    let directory = TempDir::new("port-claims");
    let file = directory.write("mine", b"");

    assert_eq!(my_uid(), std::fs::metadata(file).unwrap().uid());
}

#[test]
fn a_claim_directory_is_made_private_and_then_trusted() {
    let base = TempDir::new("port-claims");
    let claims = base.join("claims");

    check_claim_directory(&claims, my_uid()).unwrap();

    let mode = std::fs::metadata(&claims).unwrap().mode() & 0o777;
    assert_eq!(mode, 0o700);
    check_claim_directory(&claims, my_uid()).expect("a directory of this user stays trusted");
}

#[test]
fn a_claim_directory_is_made_one_level_deep_only() {
    let base = TempDir::new("port-claims");

    let error = check_claim_directory(&base.join("missing/claims"), my_uid()).unwrap_err();

    assert!(error.contains("cannot make"), "{error}");
    assert!(!base.join("missing").exists());
}

#[test]
fn a_link_in_place_of_the_claim_directory_is_refused() {
    let base = TempDir::new("port-claims");
    let target = base.join("elsewhere");
    std::fs::create_dir(&target).unwrap();
    let claims = base.join("claims");
    std::os::unix::fs::symlink(&target, &claims).unwrap();

    let error = check_claim_directory(&claims, my_uid()).unwrap_err();

    assert!(error.contains("is not a directory"), "{error}");
}

#[test]
fn a_file_in_place_of_the_claim_directory_is_refused() {
    let base = TempDir::new("port-claims");
    let claims = base.write("claims", b"");

    let error = check_claim_directory(&claims, my_uid()).unwrap_err();

    assert!(error.contains("is not a directory"), "{error}");
}

#[test]
fn a_claim_directory_of_another_user_is_refused() {
    let base = TempDir::new("port-claims");
    let claims = base.join("claims");
    check_claim_directory(&claims, my_uid()).unwrap();

    // The same directory seen by a process that runs as someone else.
    let error = check_claim_directory(&claims, my_uid() + 1).unwrap_err();

    assert!(error.contains("belongs to another user"), "{error}");
}

#[test]
fn a_claim_directory_that_others_can_write_is_refused() {
    let base = TempDir::new("port-claims");
    let claims = base.join("claims");
    check_claim_directory(&claims, my_uid()).unwrap();
    std::fs::set_permissions(&claims, std::fs::Permissions::from_mode(0o777)).unwrap();

    let error = check_claim_directory(&claims, my_uid()).unwrap_err();

    assert!(error.contains("writable by others"), "{error}");
}

/// The shared name is another's (here: a link): the lock files go to a directory named for the
/// user, which is made on the spot, not to the shared one and not nowhere.
#[test]
fn an_untrusted_shared_directory_falls_back_to_one_named_for_the_user() {
    let base = TempDir::new("port-claims");
    let target = base.join("elsewhere");
    std::fs::create_dir(&target).unwrap();
    let shared = base.join("claims");
    std::os::unix::fs::symlink(&target, &shared).unwrap();

    let chosen = choose_claim_directory(&shared).expect("the user's own directory is usable");

    assert_eq!(
        chosen,
        Path::new(&format!("{}-{}", shared.display(), my_uid()))
    );
    assert!(chosen.is_dir());
    assert!(
        std::fs::read_dir(&target).unwrap().next().is_none(),
        "nothing went through the link"
    );
}

#[test]
fn the_shared_directory_is_used_when_it_is_the_users() {
    let base = TempDir::new("port-claims");
    let shared = base.join("claims");

    assert_eq!(
        choose_claim_directory(&shared).as_deref(),
        Some(shared.as_path())
    );
}

// ---- a slice is held in every base, not in one of them ---------------------------------------

/// The build directory of the running test binary is two levels above the directory of its
/// executable, and it is the **first** base of the claim: a run whose `/tmp` is a private
/// namespace shares nothing with the host runs there, and a claim leaked into a base is cheap
/// when the base belongs to one set of runs only.
#[test]
fn the_first_claim_base_is_the_build_directory_of_this_binary() {
    let build = build_directory().expect("a test binary runs from a build directory");
    assert!(build.is_dir(), "{} is not a directory", build.display());
    let deps = std::env::current_exe()
        .expect("the path of this test binary")
        .parent()
        .expect("the directory of this test binary")
        .to_path_buf();
    assert!(
        deps.starts_with(&build),
        "{} is not below the build directory {}",
        deps.display(),
        build.display()
    );
    assert_eq!(
        claim_bases().first(),
        Some(&build.join("inference-brain-test-ports"))
    );
    assert!(
        claim_bases()
            .last()
            .is_some_and(|base| base.starts_with("/tmp/")),
        "the host-wide base is one of the bases"
    );
}

/// A slice counts as this process's only when the claim succeeds in **every** directory it
/// trusts: two runs that share one base and not the other are kept apart by the base they share,
/// which is what a single `/tmp`-named directory could not do for a sandboxed run.
#[test]
fn a_slice_claimed_in_one_directory_only_is_not_held() {
    let first = TempDir::new("port-claims");
    let second = TempDir::new("port-claims");
    let both = [first.path().to_path_buf(), second.path().to_path_buf()];

    // A free slice is claimed in both, and a second ask of the same slice is a second holder's.
    assert!(claim_in_all(&both, 11), "a free slice is claimed in both");
    assert!(
        !claim_in_all(&both, 11),
        "a claimed slice is not claimed again"
    );
    // One base held and the other free: the slice is not this pool's, and the draw of a pool
    // that asks for it is told so.
    let third = TempDir::new("port-claims");
    assert!(
        claim_for_this_process(Some(first.path()), 12),
        "the first base is free"
    );
    assert!(
        !claim_in_all(
            &[first.path().to_path_buf(), third.path().to_path_buf()],
            12
        ),
        "a slice held in one base is not held"
    );
    assert!(
        claim_in_all(&[third.path().to_path_buf()], 12),
        "and the base that is free is claimable on its own"
    );
}

/// No base at all is no claim at all: a pool that cannot lock anything draws from no slice, so
/// `claim_all` is `false` and never a silent `true` of an empty walk.
#[test]
fn a_process_with_no_claim_directory_holds_no_slice() {
    assert!(!claim_in_all(&[], 1), "no directory is no claim");
    assert!(
        !claim_for_this_process(None, 1),
        "a pool with no directory is told so"
    );
    // The directories a process trusts are the bases it claims in, and `decide` asks `claim_all`
    // for the whole list: a host where no base is usable holds no slice at all.
    if claim_directories().is_empty() {
        assert!(!claim_all(2), "a host with no usable base claims nothing");
    }
}

/// A block claimed for code that chooses a port at run time: its backend ports lie in one slice
/// of the pool that no draw hands out, its public ports outside the pool and each derived from
/// the one before the same way the gateway derives them.
#[test]
fn a_gateway_block_is_a_slice_no_draw_walks_into() {
    let Some(block) = claim_gateway_block(32) else {
        return skip("this host has no usable claim directory for the port pool");
    };

    let last = block.first.get() + 31;
    assert_eq!(slice_of(block.first.get()), slice_of(last), "one slice");
    assert!(in_pool(block.first.get()) && !in_pool(block.public.get()));
    assert_eq!(backend_port(block.public.get()), block.first.get());
    assert_eq!(backend_port(block.public.get() + 31), last);
    assert!(block.contains(Port::from(last)) && !block.contains(Port::from(last + 1)));
    for _ in 0..100 {
        let drawn = reserve_port();
        assert!(!block.range().contains(&drawn), "{drawn} is in the block");
    }
}

/// A port code under test chooses at run time is claimed out of the pool as a draw is: a port
/// another draw handed out is refused, the port taken is marked so no later draw hands it out, and
/// a port outside the pool is nobody's.
#[test]
fn a_port_chosen_at_run_time_is_claimed_once_and_never_a_port_a_draw_handed_out() {
    let drawn = reserve_port();
    assert!(!reserve_exact(drawn), "a drawn port is the drawer's");

    let outside = POOL_START + POOL_SIZE + 1;
    assert!(reserve_exact(outside), "outside the pool nothing is marked");
    assert!(reserve_exact(outside));

    let Some((slice, _held)) = claim_pool_slice(SLICES / 2) else {
        return skip("this host has no usable claim directory for the port pool");
    };
    let foreign = POOL_START + u16::try_from(slice).unwrap() * SLICE_SIZE;
    assert!(
        !reserve_exact(foreign),
        "a slice another holder has claimed is not this process's to take from"
    );
}
