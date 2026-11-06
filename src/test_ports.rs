//! Race-free loopback ports for tests that hand a port number to code that binds it later.
//!
//! Binding `127.0.0.1:0`, reading the port and dropping the listener "reserves" nothing: the
//! kernel picks from the ephemeral range, which parallel tests also use for the source port of
//! every outgoing connection, so the number can be taken again before the code under test binds
//! it (`Address already in use`). `reserve_port` draws from a range below the ephemeral range
//! and never hands out a number twice, so only an unrelated process can still collide.
//!
//! A candidate is checked against the kernel's socket table, not by binding it. A probe listener
//! that exists while another test forks is copied into the child and keeps the port busy until
//! that child execs, which fails the caller's own bind right after the probe.
//!
//! Test binaries of other checkouts, and the gate, run at the same time as this one, and a port
//! that was drawn but not yet bound is in no socket table. So the pool is cut into
//! [`SLICES`] slices of [`SLICE_SIZE`] ports, and a process draws only from slices whose lock
//! file it holds (`flock`, taken on first use and kept until the process exits, which also
//! releases it after a crash). Two processes never hand out the same number, however their draws
//! interleave.
//!
//! The lock files live in a directory named [`CLAIM_NAME`] under every base this process can use
//! (see [`claim_directories`]): the host-wide one under `/tmp`, whose namespace of loopback ports
//! is the host's and which `check.sh` empties and inspects, and the one beside the build directory
//! of the running test binary. A slice counts as held only when the claim succeeds in **every**
//! usable base ([`claim_all`]), so runs that share a `/tmp` are kept apart by the `/tmp` claims,
//! and a run whose `/tmp` is a private namespace (an agent's sandbox) is kept apart from the host
//! runs of the same worktree by the build directory's. The files are empty and stay; nothing else
//! is written there.
//!
//! Capacity: a process holds a slice for every [`SLICE_SIZE`] ports it draws, so the unit-test
//! process, which draws about seven hundred, holds fifteen of the 240 slices. When a process has
//! seen every slice held, by itself or by others, it falls back to the ports of the slices others
//! hold, which is what the pool did before it had slices, and says so on standard error. A lock
//! that cannot be made (a directory that is not this user's, a read-only `/tmp`) leaves its slice
//! unclaimed and is reported the same way; it is never counted as held.
//!
//! Two draws of the same process never hand out the same number, and a drawn port that is not
//! bound yet is in no socket table, so the pool marks every port it hands out: a marked port is
//! not handed out again. [`reserve_gateway_port_claimed`] draws a public port together with the
//! backend port derived from it, from the band of the pool where both of them lie, and marks and
//! claims both for the rest of the process: what that guarantees is that the listeners of that
//! test sit on two numbers the pool hands to nobody else here, for the whole life of the
//! listeners, including the moment in which one of them is closed and bound again. The pool
//! reaches no further: it says nothing about a process that ignores it, and a listener inherited
//! across a `fork` by a parallel test of the same process keeps its port whatever its number is,
//! so that recorded cause of the rebind flake is not proven fixed by it (tracker `T-018` stays
//! open). A pair whose slices are all claimed by someone else — the process-global pool of one
//! test binary claims a slice for every 50 ports it draws, and to `flock` a second open
//! description of one lock file is a second holder, in the same process — falls back to the band
//! ports of the slices it does not hold, as [`Pool::reserve`] does, and is never a pair it handed
//! out: a walk of the band marks nothing it did not hand out.
//!
//! A test that can bind the port it names takes it from the kernel at the ask:
//! `testkit::Bound` (self-tests in `testkit/ports_tests.rs`) binds `127.0.0.1:0` and keeps the
//! listener, and the gateway's `serve_on` (test builds only) listens on that listener, so no
//! number is handed out before it is bound. This pool is what is left for the ports that must be
//! known **before** anything binds them: one written into a child's command line, one whose
//! backend port the test binds at the number derived from the public one — the pair
//! [`reserve_gateway_port_claimed`] takes — and one at which nothing may listen, where a
//! bind-and-read-and-drop reserves nothing.
//!
//! This file depends on `std` only. The unit-test crate declares it as a module and the
//! integration tests include it with `#[path = "../src/test_ports.rs"]`. Its self-tests live in
//! `testkit/ports_tests.rs`, so they run once, in the unit-test crate.

use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::net::TcpListener;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, Ordering};
use std::sync::{LazyLock, OnceLock};

/// First port of the pool; Linux's default ephemeral range starts at 32768.
pub(crate) const POOL_START: u16 = 20_000;
pub(crate) const POOL_SIZE: u16 = 12_000;

const _: () = assert!(
    POOL_START as u32 + POOL_SIZE as u32 <= 32_768,
    "the pool overlaps the ephemeral range"
);

/// How many ports one process claims at a time.
pub(crate) const SLICE_SIZE: u16 = 50;
pub(crate) const SLICES: usize = (POOL_SIZE / SLICE_SIZE) as usize;

const _: () = assert!(
    POOL_SIZE.is_multiple_of(SLICE_SIZE),
    "the pool is a whole number of slices"
);

/// How far [`backend_port`] moves a public port; the same permutation
/// `inference_gateway::private_port` uses.
const PORT_OFFSET: u16 = 10_000;

/// The width of the band of public ports whose backend port is in the pool too:
/// `backend_port` stays below `POOL_START + POOL_SIZE` while the public port is below
/// `POOL_START + PAIR_BAND`, so a public/backend pair of pool ports can only be drawn there.
pub(crate) const PAIR_BAND: u16 = POOL_SIZE - PORT_OFFSET;

const _: () = assert!(
    PAIR_BAND > 0,
    "the pool has ports whose pair is in the pool"
);
const _: () = assert!(
    PAIR_BAND.is_multiple_of(SLICE_SIZE),
    "the band is a whole number of slices"
);

/// The host-wide base of the slice lock files, and the name of the directory made under each base
/// this process can use.
const CLAIM_DIRECTORY: &str = "/tmp/inference-brain-test-ports";
const CLAIM_NAME: &str = "inference-brain-test-ports";

/// The build directory of the running test binary: `<build>/<profile>/deps/<executable>` is where
/// it stands, so two levels above the directory of the executable. Every run whose binaries come
/// from one build directory sees the same path there, whatever its own `/tmp` is.
pub(crate) fn build_directory() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let deps = exe.parent()?;
    let profile = deps.parent()?;
    Some(profile.parent()?.to_path_buf())
}

/// The bases the claim directory is looked for in, in the order in which a claim is cheap to
/// leak into: a claim taken in one base and lost in a later one stays taken in the first for the
/// life of the process, so the base of one set of runs (the build directory) goes before the base
/// every process on the host shares (`/tmp`).
pub(crate) fn claim_bases() -> Vec<PathBuf> {
    let shared = PathBuf::from(CLAIM_DIRECTORY);
    match build_directory() {
        Some(build) => vec![build.join(CLAIM_NAME), shared],
        None => vec![shared],
    }
}

/// The directories of the slice lock files this process trusts: one per usable base of
/// [`claim_bases`], each chosen as [`choose_claim_directory`] chooses it and saying why it is not
/// when a base has none. A process with no usable base has no claim at all.
pub(crate) fn claim_directories() -> &'static [PathBuf] {
    static DIRECTORIES: OnceLock<Vec<PathBuf>> = OnceLock::new();
    DIRECTORIES.get_or_init(|| {
        claim_bases()
            .iter()
            .filter_map(|base| choose_claim_directory(base))
            .collect()
    })
}

/// The claim on `slice` in every one of `directories`: `false` when there is no directory to
/// claim in, and when any one of them is held by someone else. Two processes that share only one
/// of the two directories are kept apart by that one; a process that claimed only one of them
/// hands its ports out again to the runs that use the other.
pub(crate) fn claim_in_all(directories: &[PathBuf], slice: usize) -> bool {
    !directories.is_empty()
        && directories
            .iter()
            .all(|directory| claim_for_this_process(Some(directory), slice))
}

/// The claim on `slice` for the rest of the process, in every directory this process trusts.
pub(crate) fn claim_all(slice: usize) -> bool {
    claim_in_all(claim_directories(), slice)
}

/// Says `message` on standard error the first time `said` is still false.
fn say_once(said: &AtomicBool, message: &str) {
    if !said.swap(true, Ordering::SeqCst) {
        eprintln!("test ports: {message}");
    }
}

/// The user id this process acts as: what a file it creates is owned by. Learned from an
/// unnamed file in the temporary directory, which nothing keeps, so it needs no system call of
/// its own and leaves nothing behind.
pub(crate) fn current_uid() -> Option<u32> {
    tempfile::tempfile()
        .ok()?
        .metadata()
        .ok()
        .map(|metadata| metadata.uid())
}

/// Makes `path` if it is not there and says why it cannot be trusted with lock files, if it
/// cannot: it must be a real directory (not a link to one), owned by `uid`, and closed to
/// everyone else for writing, so that nobody else can plant a link inside it either.
/// `DirBuilder` makes one level only, with mode 0700; a directory that is already there is
/// looked at, not adopted.
pub(crate) fn check_claim_directory(path: &Path, uid: u32) -> Result<(), String> {
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(format!("cannot make {}: {error}", path.display())),
    }
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|error| format!("cannot look at {}: {error}", path.display()))?;
    if !metadata.file_type().is_dir() {
        return Err(format!("{} is not a directory", path.display()));
    }
    if metadata.uid() != uid {
        return Err(format!("{} belongs to another user", path.display()));
    }
    if metadata.mode() & 0o022 != 0 {
        return Err(format!("{} is writable by others", path.display()));
    }
    Ok(())
}

/// The directory the lock files go in: the shared one when it is this user's, else one with
/// the user id in its name; `None`, with a reason on standard error, when neither can be trusted.
pub(crate) fn choose_claim_directory(shared: &Path) -> Option<PathBuf> {
    let Some(uid) = current_uid() else {
        eprintln!("test ports: no cross-process claim, the user id is unknown");
        return None;
    };
    let own = PathBuf::from(format!("{}-{uid}", shared.display()));
    let mut reasons = Vec::new();
    for candidate in [shared.to_path_buf(), own] {
        match check_claim_directory(&candidate, uid) {
            Ok(()) => return Some(candidate),
            Err(reason) => reasons.push(reason),
        }
    }
    eprintln!("test ports: no cross-process claim: {}", reasons.join("; "));
    None
}

/// The slice a pool port belongs to.
pub(crate) fn slice_of(port: u16) -> usize {
    usize::from((port - POOL_START) / SLICE_SIZE)
}

/// The file whose lock is the claim on `slice` in `directory`.
pub(crate) fn claim_path(directory: &Path, slice: usize) -> PathBuf {
    directory.join(format!("slice-{slice}.lock"))
}

/// Opens (creating it if need be) the lock file of `slice`, which must be a regular file when it
/// is already there.
pub(crate) fn open_claim_file(directory: &Path, slice: usize) -> std::io::Result<File> {
    let path = claim_path(directory, slice);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.file_type().is_file() => {
            return Err(std::io::Error::other(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)
}

/// Takes the claim on `slice` for the rest of the process. `false` when another process holds it
/// and when the claim cannot be made at all (no usable directory, a lock file that does not
/// open or lock): such a slice is not this process's, and the reason is said once.
pub(crate) fn claim_for_this_process(directory: Option<&Path>, slice: usize) -> bool {
    static SAID: AtomicBool = AtomicBool::new(false);
    let Some(directory) = directory else {
        return false;
    };
    let file = match open_claim_file(directory, slice) {
        Ok(file) => file,
        Err(error) => {
            say_once(&SAID, &format!("slice {slice} cannot be claimed: {error}"));
            return false;
        }
    };
    match file.try_lock() {
        Ok(()) => {
            // Kept open on purpose: the lock lives as long as the descriptor, and the process
            // exit that closes it is what frees the slice for the next process.
            std::mem::forget(file);
            true
        }
        Err(TryLockError::WouldBlock) => false,
        Err(TryLockError::Error(error)) => {
            say_once(&SAID, &format!("slice {slice} cannot be locked: {error}"));
            false
        }
    }
}

/// Takes the claim on `slice` in every directory this process trusts ([`claim_all`]) and records
/// the outcome in `state`, which the caller moved to `DECIDING`: the threads that wait for it read
/// the answer there.
fn decide(state: &AtomicU8, slice: usize) -> bool {
    let ours = claim_all(slice);
    state.store(if ours { OURS } else { NOT_OURS }, Ordering::SeqCst);
    ours
}

/// What a pool knows about a slice.
const UNDECIDED: u8 = 0;
const DECIDING: u8 = 1;
/// What a pool records for a slice it holds the claim on. The self-tests of the allocator seed
/// their own pools with it, so that the ring and the marks they measure are not decided by which
/// slices the process-global pool has claimed (see `testkit/ports_tests.rs`).
pub(crate) const OURS: u8 = 2;
pub(crate) const NOT_OURS: u8 = 3;

/// Whether `table`, the text of `/proc/net/tcp` or `/proc/net/tcp6`, lists a socket in any
/// state whose local port is `port`.
pub(crate) fn table_lists(table: &str, port: u16) -> bool {
    let suffix = format!(":{port:04X}");
    table.lines().skip(1).any(|line| {
        line.split_whitespace()
            .nth(1)
            .is_some_and(|local| local.ends_with(&suffix))
    })
}

/// Whether the kernel's socket tables list `port`, or `None` when they cannot answer. A host
/// without IPv6 has no `/proc/net/tcp6`, which is an empty table; any other unreadable table is
/// no answer.
pub(crate) fn listed_in(
    tcp: std::io::Result<String>,
    tcp6: std::io::Result<String>,
    port: u16,
) -> Option<bool> {
    let tcp = tcp.ok()?;
    let tcp6 = match tcp6 {
        Ok(table) => table,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return None,
    };
    Some(table_lists(&tcp, port) || table_lists(&tcp6, port))
}

#[cfg(target_os = "linux")]
fn listed(port: u16) -> Option<bool> {
    listed_in(
        std::fs::read_to_string("/proc/net/tcp"),
        std::fs::read_to_string("/proc/net/tcp6"),
        port,
    )
}

#[cfg(not(target_os = "linux"))]
fn listed(_port: u16) -> Option<bool> {
    None
}

/// Whether nothing holds `port` on loopback. Linux lists every TCP socket in `/proc/net/tcp*`, so
/// no probe socket is created; elsewhere (or when `/proc/net/tcp` cannot be read) it binds and
/// drops.
fn is_free(port: u16) -> bool {
    match listed(port) {
        Some(listed) => !listed,
        None => TcpListener::bind(("127.0.0.1", port)).is_ok(),
    }
}

pub(crate) struct Pool {
    /// Where this pool starts drawing. Test binaries may run concurrently, so each starts at a
    /// stride of its pid instead of at the same port.
    pub(crate) start: u16,
    /// Candidates drawn so far. It only grows, so every draw maps to a distinct port.
    pub(crate) drawn: AtomicU16,
    /// Candidates drawn from the band where a public/backend pair of pool ports lies, for
    /// [`Pool::try_reserve_pair`]. It only grows, so a number of the band is handed out once.
    pub(crate) pair_drawn: AtomicU16,
    /// The pair band, walked a second time by the fallback of [`Pool::try_reserve_pair`], which takes
    /// the ports of the band slices this pool does not hold. It only grows, so a band number is
    /// handed out once by the fallback too, and a band walked twice is the exhaustion that panics.
    pub(crate) pair_fallback_drawn: AtomicU16,
    /// Candidates drawn from the slices that are not this pool's, once its own are used up.
    fallback_drawn: AtomicU16,
    /// Per pool port: already handed out to a test of this process. A port that was handed out
    /// and is not bound yet is in no socket table, so this, not the kernel, is what keeps one
    /// number from going to two tests of the same process. Only what is handed out is marked,
    /// with one known leak: a pair whose second mark fails leaves its public port marked, which
    /// costs this pool one number of its 12 000 and never duplicates one.
    taken: [AtomicBool; POOL_SIZE as usize],
    /// Per slice: not looked at yet, being looked at by a thread, held by this pool, or not
    /// this pool's (held by another process or pool, or not claimable).
    pub(crate) slices: [AtomicU8; SLICES],
}

impl Pool {
    pub(crate) const fn new(start: u16) -> Self {
        Self {
            start,
            drawn: AtomicU16::new(0),
            pair_drawn: AtomicU16::new(0),
            pair_fallback_drawn: AtomicU16::new(0),
            fallback_drawn: AtomicU16::new(0),
            taken: [const { AtomicBool::new(false) }; POOL_SIZE as usize],
            slices: [const { AtomicU8::new(UNDECIDED) }; SLICES],
        }
    }

    pub(crate) fn candidate(&self, drawn: u16) -> u16 {
        POOL_START + (self.start + drawn) % POOL_SIZE
    }

    /// The public port of the `drawn`-th pair candidate, from the band of the pool whose backend
    /// ports are pool ports too. The band is entered half way in, which only spreads the first
    /// draws of two processes of the same pid stride: what makes a number of the band go out
    /// once is the mark of [`Pool::try_reserve_pair`], not this offset.
    pub(crate) fn pair_candidate(&self, drawn: u16) -> u16 {
        POOL_START + (self.start + PAIR_BAND / 2 + drawn) % PAIR_BAND
    }

    /// Whether this pool holds the claim on `slice`, taking it on the first ask. A thread that
    /// finds another thread taking it waits for the outcome, so the answer is never "ours" for a
    /// slice that turns out to be someone else's.
    fn holds(&self, slice: usize) -> bool {
        let state = &self.slices[slice];
        loop {
            match state.compare_exchange(UNDECIDED, DECIDING, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return decide(state, slice),
                Err(OURS) => return true,
                Err(NOT_OURS) => return false,
                Err(_) => std::thread::yield_now(),
            }
        }
    }

    /// Marks pool port `port` as the one a draw hands out; `false` when another draw marked it
    /// first, and then the candidate is dropped. A candidate that fails a check is never marked:
    /// the fallback path walks the same ring, and a ring full of marks would leave it nothing.
    pub(crate) fn mark_taken(&self, port: u16) -> bool {
        !self.taken[usize::from(port - POOL_START)].swap(true, Ordering::SeqCst)
    }

    /// Whether `port` already carries this pool's mark — the **read** of a mark, which writes
    /// nothing. The pair draw consults it before it marks, so a scan of the band that finds a
    /// candidate's private half handed out leaves its public half unmarked too: without the read,
    /// one walk of the band marks a public port for every marked private one, and ends with the
    /// band's public side poisoned and no pair left to take. That is the shape of the flake the
    /// self-tests measured: the pair draw has no claim to fall back to once its own marks fill the
    /// band.
    pub(crate) fn is_taken(&self, port: u16) -> bool {
        self.taken[usize::from(port - POOL_START)].load(Ordering::SeqCst)
    }

    pub(crate) fn reserve(&self) -> u16 {
        while let Ok(drawn) = self
            .drawn
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |drawn| {
                (drawn < POOL_SIZE).then_some(drawn + 1)
            })
        {
            let port = self.candidate(drawn);
            if self.holds(slice_of(port)) && is_free(port) && self.mark_taken(port) {
                return port;
            }
        }
        self.reserve_from_other_slices()
    }

    /// The pair draw: a public port of the band and the backend port derived from it, both pool
    /// ports, from a counter that only grows and marked as taken when they are handed out, so that
    /// no later draw of this pool — `reserve`, its fallback, or another pair — hands either number
    /// to another test of this process. The slice of each is claimed for the rest of the process,
    /// as `reserve` claims the slice of what it hands out, and both ports must be free.
    ///
    /// A candidate that fails a check is dropped **unmarked**, on both of its halves: the pair is
    /// taken whole, and a walk of the band that marked the half it only checked would leave the
    /// band's public side full of marks and the next draw with nothing to take. That is the shape
    /// the first measured runs of the rebind fixture showed, alongside the edge the band has: a
    /// pool whose **band** slices are all claimed by someone else — the process-global pool of the
    /// same unit-test process claims a slice for every 50 ports it draws, and to `flock` a second
    /// open description of one lock file is a second holder, in one process — has no claim to draw
    /// from. Like [`Pool::reserve`], it then walks the band a second time over the ports of the
    /// slices that are **not** its own: a slower, less certain draw, the one the pool made before
    /// it had slices.
    ///
    /// `None` says the band was walked twice and every pair of it is bound, marked by this pool, or
    /// in a slice this pool holds. The pool never hands out a pair it handed out before, which is
    /// what the two growing counters make impossible, and the exhaustion is an answer rather than a
    /// stop: the one caller in the harness has a lesser draw to take
    /// ([`reserve_gateway_port_claimed`]'s pair-free path, whose protection is its own retry loop).
    /// A caller with no such fallback says so itself — see
    /// `testkit::ports_tests::an_exhausted_band_panics_instead_of_repeating_a_pair`. The two known
    /// leaks are unchanged: a public half marked and lost at the private mark costs this pool one
    /// number of the band, and a listener inherited across a `fork` by a parallel test holds its
    /// port whatever its number is (tracker `T-018` stays open).
    pub(crate) fn try_reserve_pair(&self) -> Option<(u16, u16)> {
        while let Ok(drawn) =
            self.pair_drawn
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |drawn| {
                    (drawn < PAIR_BAND).then_some(drawn + 1)
                })
        {
            if let Some(pair) = self.pair_at(drawn, true) {
                return Some(pair);
            }
        }
        self.reserve_pair_from_other_slices()
    }

    /// The pair of the band's `drawn`-th candidate, and `own` says whether the slices of the two
    /// ports must be this pool's. A candidate that fails a check is `None`, unmarked: the band is
    /// walked again by the fallback counter, and a band of marks would leave that walk nothing.
    /// `own` is `false` only on the fallback, where a slice the pool does not hold is accepted
    /// once, exactly as [`Pool::reserve_from_other_slices`] accepts one.
    fn pair_at(&self, drawn: u16, own: bool) -> Option<(u16, u16)> {
        let public = self.pair_candidate(drawn);
        let private = backend_port(public);
        let (first, second) = (slice_of(public), slice_of(private));
        let slices_held = if own {
            self.holds(first) && self.holds(second)
        } else {
            self.slices[first].load(Ordering::SeqCst) == NOT_OURS
                && self.slices[second].load(Ordering::SeqCst) == NOT_OURS
        };
        if !slices_held || !is_free(public) || !is_free(private) {
            return None;
        }
        // The pair is taken whole: a candidate with a half this pool already handed out is dropped
        // **unmarked**, which is what keeps a walk of the band from poisoning the side it checks.
        if self.is_taken(public) || self.is_taken(private) {
            return None;
        }
        // The marks come last: two draws of this pool never share a number. A mark that fails is
        // the race with another thread of this process, and the public half of that candidate
        // stays marked — the one-number leak the header names, which costs this pool a port of its
        // band and never duplicates one.
        if !self.mark_taken(public) || !self.mark_taken(private) {
            return None;
        }
        assert_eq!(
            public_port(private),
            public,
            "public_port inverts backend_port"
        );
        Some((public, private))
    }

    /// The whole band was drawn and no slice of it is this pool's: pair from the band's ports that
    /// are not, as [`Pool::reserve_from_other_slices`] does for a single port. `None` when that
    /// second walk is spent too — every pair of the band is then bound, marked by this pool, or in
    /// a slice this pool holds, and the walk that repeats a pair is the failure the counters exist
    /// to make impossible.
    fn reserve_pair_from_other_slices(&self) -> Option<(u16, u16)> {
        static SAID: AtomicBool = AtomicBool::new(false);
        say_once(
            &SAID,
            "every slice of the pair band is held; drawing pairs from the band slices others hold",
        );
        while let Ok(drawn) =
            self.pair_fallback_drawn
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |drawn| {
                    (drawn < PAIR_BAND).then_some(drawn + 1)
                })
        {
            if let Some(pair) = self.pair_at(drawn, false) {
                return Some(pair);
            }
        }
        None
    }

    /// The whole ring was looked at: every slice is this pool's or not. Take the ports of the
    /// ones that are not, as the pool did before it had slices, so a run with many processes
    /// slows down into the old odds of a collision instead of stopping. Never a port of a slice
    /// this pool holds: those were handed out by `reserve`.
    fn reserve_from_other_slices(&self) -> u16 {
        static SAID: AtomicBool = AtomicBool::new(false);
        say_once(
            &SAID,
            "every slice of the pool is held; drawing from the slices others hold",
        );
        loop {
            let drawn = self
                .fallback_drawn
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |drawn| {
                    (drawn < POOL_SIZE).then_some(drawn + 1)
                })
                .expect("the test port pool is exhausted");
            let port = self.candidate(drawn);
            let state = self.slices[slice_of(port)].load(Ordering::SeqCst);
            if state == NOT_OURS && is_free(port) && self.mark_taken(port) {
                return port;
            }
        }
    }
}

pub(crate) static POOL: LazyLock<Pool> = LazyLock::new(|| {
    Pool::new(
        u16::try_from(u64::from(std::process::id()) * 509 % u64::from(POOL_SIZE))
            .expect("a remainder of the pool size fits the pool's integer"),
    )
});

/// Whether `port` lies in the pool, where only `reserve_port` may hand it out.
pub(crate) fn in_pool(port: u16) -> bool {
    (POOL_START..POOL_START + POOL_SIZE).contains(&port)
}

/// A loopback port nothing is using, outside the ephemeral range and never returned twice by
/// this process. The caller binds it later; nothing else in this process will.
pub(crate) fn reserve_port() -> u16 {
    POOL.reserve()
}

/// The port the gateway's backend listens on for a public port; the same permutation as
/// `inference_gateway::private_port`, which a unit test of the main crate compares it with
/// (this file cannot call the crate it is shared into).
pub(crate) fn backend_port(public: u16) -> u16 {
    u16::try_from((u32::from(public) - 1 + u32::from(PORT_OFFSET)) % 65_535 + 1)
        .expect("a value in 1..=65535 fits u16")
}

/// The public port whose backend port is `private`: the inverse of `backend_port`.
fn public_port(private: u16) -> u16 {
    u16::try_from((u32::from(private) - 1 + u32::from(65_535 - PORT_OFFSET)) % 65_535 + 1)
        .expect("a value in 1..=65535 fits u16")
}

/// A public inference port for a test that runs the real gateway, which also binds the backend
/// port derived from it. The backend (private) port is the one drawn from the pool: it lies
/// below the ephemeral range, the pool marks it, and no other test of this process is handed it.
/// The public port derived from it must be free and outside the pool, or a later `reserve_port`
/// could hand the same number to another test; a draw that fails that is dropped (it was never
/// bound).
///
/// The public port of that kind lies outside the pool, so no mark and no slice claim covers it:
/// it is checked free once, when it is drawn, and any process on the host may take it after that.
/// A test that closes the listener on it and binds that port again leaves it open in the moment
/// between the two binds, so it asks [`reserve_gateway_port_claimed`] for a public port that is a
/// pool port too.
pub(crate) fn reserve_gateway_port() -> u16 {
    reserve_gateway_port_claimed(false)
}

/// The same, and with `claimed` the pair is drawn from [`Pool::try_reserve_pair`]: the public port is
/// a pool port then, and so is the backend port derived from it. Both are marked and both live in
/// a slice this process has claimed, so from the draw until this process exits no draw of this
/// pool hands either number to another test of it, and a listener closed and bound again on one
/// of the two finds the number claimed on its side of the pool for that whole life. That is all
/// it guarantees: a process that ignores the pool takes a number of the band as easily as one
/// outside it, and a listener inherited across a `fork` by a parallel test of this process holds
/// its port whatever its number is, so the recorded fork cause of the rebind flake is not proven
/// fixed by this (tracker `T-018` stays open).
pub(crate) fn reserve_gateway_port_claimed(claimed: bool) -> u16 {
    // why: one function and a `bool`, not two functions: the integration-test crates include
    // this file with `#[path]` and call only `reserve_gateway_port`, so an entry point that only
    // the unit crate used would be dead in them, where a `#[expect(dead_code)]` cannot be
    // justified (style rule 13, and no blanket `allow(dead_code)`).
    static SAID: AtomicBool = AtomicBool::new(false);
    if claimed {
        return match POOL.try_reserve_pair() {
            Some((public, _private)) => public,
            // The band has no pair to give: take the draw the fixture used before the pair
            // existed, whose public port is outside the pool and is checked free once. The test
            // keeps its own retry loop, which is what waits a forked child out; what is lost here
            // is the mark on the pair, and the run says so once.
            None => {
                say_once(
                    &SAID,
                    "the pair band of the pool is used up; drawing an unclaimed gateway port",
                );
                reserve_gateway_port()
            }
        };
    }
    loop {
        let private = reserve_port();
        let public = public_port(private);
        if !in_pool(public) && is_free(public) {
            assert_eq!(
                backend_port(public),
                private,
                "public_port inverts backend_port"
            );
            return public;
        }
    }
}
