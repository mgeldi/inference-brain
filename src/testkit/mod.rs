//! Shared fixtures for unit tests: temporary directories, waiting, a loopback HTTP server and a
//! fake backend. Test builds only.
//!
//! `tempdir`, `wait` and `http` depend on `std` (and `tempfile`) only, so the integration
//! tests in `tests/` include them with `#[path]`, as they do `test_ports.rs`; they must not
//! name another module of the crate. `backend` is in-crate only.
//!
//! # Which helper replaces what
//!
//! Every item below is `crate::testkit::<item>`; search for the left-hand pattern in a test
//! module and replace it.
//!
//! - `TempDir::new(label)` replaces every hand-rolled temporary directory: `TempFixture`,
//!   `Temporary`, `TestDirectory`, a `Fixture` with a path, `fn temp_dir()`, and
//!   `std::env::temp_dir().join(format!("..{pid}{nanos}"))` with or without a `Drop`. It is
//!   random, removed on drop and on panic, and `.path()` replaces a `path` field. `.join(rel)`
//!   builds a path inside it; `.write(rel, bytes)` creates parents and the file, and replaces
//!   `create_dir_all` plus `fs::write`.
//!   **Lifetime rule:** the directory exists only while the `TempDir` value does.
//!   `TempDir::new(..).path().to_path_buf()` deletes the directory at once, so a helper that used
//!   to return a `PathBuf` must return the `TempDir` (callers use `.path()`), and a test keeps
//!   its `TempDir` in a binding until the end. Labels are neutral words with no path separator.
//!   `TempDir::new_in(base, label)` is the same below a directory you name, for code under test
//!   that refuses tmpfs (the conversation archive): pass `target_dir()`, the repository's
//!   disk-backed `target/`, never a hand-built `target/<name>-{nanos}` path.
//! - `wait_until(what, timeout, condition)` replaces `for _ in 0..N { if ..; sleep }` loops and
//!   the local `wait_for_log`, `wait_for_status`, `wait_for_condition` helpers; `wait_for`
//!   (`probe` returns `Some(value)`) replaces the ones that hand back what they found, such as
//!   `wait_for_status` returning the status text. Use `PATIENCE` (30 s) as the budget for an
//!   event that must happen; it is a ceiling, so it costs nothing on a passing run.
//!   `wait_for_describing(what, timeout, probe)` (`probe` returns `Ok(value)` or `Err(what it
//!   saw)`) replaces a `catch_unwind` around a wait that re-reads the state to explain the
//!   failure: the timeout panic itself carries the last `Err` text, such as a status or a log.
//!   `wait_for_file_contains(path, needle)` replaces the `wait_for_log` family that polls a file.
//!   A *negative* assertion (nothing may happen) cannot wait for the absence of an event: it
//!   keeps a short fixed sleep marked `// negative assertion: bounded observation window`.
//! - `serve_once(responses)` with `http_ok(body)` replaces a local `TcpListener` thread that
//!   reads one request and writes `HTTP/1.1 200 OK\r\nContent-Length: ..`; the returned
//!   `LocalServer` has `.port` and `.requests()`. It is not for a server that chooses its
//!   answer from the request or must sit on a port the code under test already knows; those stay
//!   hand-written.
//! - `read_request_line_and_body(&mut reader)` replaces the hand-written loop that reads a request
//!   line, the headers up to the blank line and a `Content-Length` body off a socket, for a fake
//!   backend that picks its answer from the request; `read_head_and_body` is the same with the
//!   whole head (request line and headers) instead of the request line. Unix-only.
//!   `read_stream_request(&mut stream)` is `read_head_and_body` on a `TcpStream`, and
//!   `read_stream_request_text` the same request as one string (head, blank line, body), for the
//!   fake that only matches on what it was sent.
//! - `backend::config_with_fake_server(temp, script)` replaces `test_config_with_fake_server*`;
//!   `backend::ready_script(log)` is the usual `script`; `backend::write_fake_server(path,
//!   script)` replaces the local `write_fake_server` and the `set_mode(0o755)` blocks. All three
//!   are Unix-only (bash scripts). `isolate_cache_dirs(config, temp)` (also reachable as
//!   `backend::isolate_cache_dirs`) works on every platform.
//! - `environment(&[(name, value)])` replaces a local `fn environment` that hands a resolver one
//!   variable per pair: a test of a path resolver (`user_catalog_path_in`, `install_roots_in`)
//!   names the variables it needs and reads no real home, config or cache directory. An empty
//!   value is a variable set empty, which every resolver reads as unset.
//! - `credentials::FakeSecretTool::install(temp, &[(name, value)])` replaces the real keyring for
//!   the thread that built it, until it drops: a test of anything that resolves `@credential:`
//!   values reads the table, and `.asked_for()` says which names were looked up. Unix-only.
//!   `credentials::StandInSource::storing(&[(name, value)])` is the same table as a source a
//!   `Supervisor` takes (`use_keyring(source.keyring())`), for a test whose credentials are read on
//!   the lifecycle worker's thread, which the thread-local fake does not reach; its
//!   `storing_and_watching` runs a hook at each read, and `forget` removes a credential.
//! - `toml_path(&path)` is a path as the value of a TOML key, quotes included, for the catalog or
//!   `app.toml` text a test writes by hand: `format!("model_dir = {}", toml_path(&dir))` replaces
//!   `format!("model_dir = \"{}\"", dir.display())`, which a Windows path (backslashes read as
//!   escapes) turns into a file the parser refuses.
//! - `is_running(pid)` replaces a local `fn is_running` that reads `/proc/<pid>/stat` (a zombie is
//!   not running); `leader_with_worker()` replaces `Family::spawn` and `leader_with_descendant`:
//!   a process-group leader plus a background `sleep` worker that outlives it. Both Unix-only.
//!   `leader_with_escapee(leader_script, worker_script)` is the same with the worker in a process
//!   group of its own, as Strata's workers are, and a script for each to run first, before the
//!   worker's PID is printed (`trap '' TERM;` for one that ignores SIGTERM).
//! - `raw_pty()` replaces a hand-made `libc::openpty`: a pseudo-terminal in raw mode as
//!   `(master, slave)` files, for code that asks `isatty`, flushes a terminal's queued input or
//!   reads a terminal's answer. Unix-only.
//! - `zero_backlog(&listener)` replaces a hand-made `libc::listen(fd, 0)`: after one pending
//!   connection that is never accepted, the next `connect` stalls. Unix-only.
//! - `poison(&mutex)` replaces a thread that panics while holding the lock; `poison_rwlock(&lock)`
//!   does the same for a `RwLock`.
//! - `reserve_port()` replaces binding `127.0.0.1:0`, reading the port and dropping the listener
//!   (Unix-only). Tests that run the real gateway use `crate::test_ports::reserve_gateway_port`.
//!   It stays for the ports that must be known **before** anything binds them: one written into a
//!   child's command line, one a gateway derives its backend port from, and one at which nothing
//!   may listen (a refused connection). A port the test binds itself takes `Bound` below.
//! - `Bound::bind()` (Unix-only) is a loopback port the **kernel** chose and a listener that
//!   holds it: `port()` is the number, `host()` the host it stands on, `into_listener()` hands the
//!   binding to the code that serves it — the gateway's `serve_on` (test builds) takes it for a
//!   public port. Use it wherever the test can bind before anything names the port: no number
//!   exists here before it is bound. Where a **child** binds the port, or the test binds a port
//!   derived from the one it names (the gateway's backend port), the number must be known first:
//!   that stays a `test_ports` draw, `reserve_port` or the claimed pair
//!   `reserve_gateway_port_claimed(true)`.
//! - `linger::linger_on(port, Reuse::{Unflagged, Address, Port})` leaves a loopback port the way a
//!   stopped engine leaves it: nothing listens, a connection of the closed server side lingers for
//!   the kernel's minute, and a bind with another reuse flag than the listener's meets
//!   `AddrInUse` (Unix-only; the table is in the header of `supervisor/backend_port.rs`).
//! - `claim_gateway_block(width)` (Unix-only) claims a slice of the pool and a block of `width`
//!   consecutive backend ports in it, with the public ports they are derived from, for code under
//!   test that **chooses** a port at run time (the supervisor's backend port, taken from the window
//!   after the derived one when that lingers): no draw of any run hands out a port of the block,
//!   and `None` means this host has no claim directory. `reserve_exact(port)` is the same for one
//!   port, out of the pool: it is what a test supervisor's window asks when the test claimed no
//!   block, `false` for a port another test drew or another process's slice holds, and a port it
//!   claims is marked so no draw hands it out later.
//! - `error_chain(&error)` is an error and then each of its sources, joined with `": "`, the way a
//!   reporter that walks the chain prints it: a test that wants a message printed once counts it
//!   in this text. It replaces a local loop over `source()`.
//! - `mode_launch_from_body(text)` is the launch a `POST /mode` body asks for, parsed and built the
//!   way the route does it; the test starts from the wire text instead of a `ModeRequest`.
//! - `measured(|| ..)` runs a closure on a thread of its own and hands back its answer with the
//!   peak live bytes that thread allocated inside the call (the counting allocator at the foot of
//!   `testkit/alloc.rs`): the pin of a cost model against what a parse really builds. It measures
//!   requested layout sizes, not the allocator's chunks, so it is a lower bound of the memory,
//!   and a `realloc` is seen as its new block **beside** the old one, which is above what a
//!   large-block remap costs: the direction `counted >= measured` is pinned in.
//! - `plan_of(&command)` is the `LaunchPlan` of a `LaunchCommand` a test wrote by hand, for the
//!   code that takes a plan (the prompt cache's `prepare`, the context table's `offer`) instead of a
//!   command. On every platform: it reads the shared fixture catalog and starts nothing.
//! - `Gguf::new()` builds a synthetic GGUF document in bytes for the model-file reader: `number`,
//!   `integer`, `integers`, `string`, `array` and `entry` add a metadata field each (an `entry`
//!   states the value bytes as the test chose, so a declared length with nothing behind it is
//!   possible; `integers` is a per-layer array), `tensor` a tensor-info record (the header counts
//!   them), `tensor_count` a count the header states instead, `tail` bytes after the tables,
//!   `bytes` the document and `metadata_end` the offset its key/value table ends at.
//!   `synthetic_gguf(&[(key, value)])` is the one-integer-per-key shape the context-probe
//!   fixtures use. `WHOLE_GGUF` is the smallest whole GGUF (a header that states no key and no
//!   tensor): the file a test registers as a model, which the add refuses when it is no GGUF.
//! - `park_the_archive()` stands the host's **archive step** of a conversation preparation still —
//!   the moment the tree is parsed, its room given back, and the live context not yet asked for —
//!   and hands back the sender that lets it go; `stand_still_at_the_archive()` is the step's own
//!   wait, unarmed and unhurried in every ordinary run. Unix-only, like the host tests that read
//!   the budget inside that window.
//! - `finishes(what, work)` runs `work` on a thread of its own and returns its value, or panics after
//!   `PATIENCE`: the way to test that a read or an open does not wait for something that never comes,
//!   so that a regression fails the test instead of hanging it. `make_fifo(path)` makes the named
//!   pipe such a test reads or opens (no writer: an open for reading would wait for one). Unix-only
//!   for the FIFO.
//! - `sized(&file, bytes)` replaces `file.set_len(bytes)` for a synthetic file of a large size
//!   (model weights): it is sparse on every platform, where Windows would otherwise take real
//!   clusters for the whole size.
//! - `Tally` (a `static` of the code that counts, `note(name)` there and `count(name)` in the test) with
//!   `first_line(text)` as the name of a text: the pin of "once per call" for a costly step of a
//!   shared process, such as the parse of a catalog text, without a wall-clock budget. The test
//!   names its text with a first line no other test uses, and counts only what carries it.
//! - `skip(reason)` ends a test whose host lacks something it needs (a tool such as `df` or
//!   `mkfifo`, direct I/O on `target/`, a writable `/dev/shm`) and prints why: `return skip(..)`.
//!   A check of the code under test never skips; only a fact about the machine does. It also
//!   appends `<test name>: <reason>` to the file named by `CHECK_SKIP_LOG` when that is set, which
//!   `scripts/check.sh` does for each test step, so the gate lists the skips even though libtest
//!   hides the stderr of a passing test. Unix-only, like the tests that need such a fact.

mod alloc;
#[cfg(unix)]
pub(crate) mod backend;
mod cache_dirs;
#[cfg(unix)]
pub(crate) mod credentials;
pub(crate) mod gguf;
mod hang;
mod http;
#[cfg(unix)]
pub(crate) mod linger;
mod modes;
mod plan;
#[cfg(unix)]
mod ports;
#[cfg(unix)]
mod request;
mod tempdir;
mod toml_path;
mod wait;

#[cfg(unix)]
mod gates;
#[cfg(unix)]
mod linger_tests;
#[cfg(unix)]
mod ports_tests;
#[cfg(unix)]
mod process;
#[cfg(unix)]
mod pty;
#[cfg(unix)]
mod script_tests;
#[cfg(unix)]
mod skip_tests;
#[cfg(unix)]
mod socket;
mod sparse;
#[cfg(unix)]
mod stream_request_tests;
mod tally;
mod tests;

pub(crate) use alloc::measured;
pub(crate) use cache_dirs::isolate_cache_dirs;
#[cfg(unix)]
pub(crate) use gates::{park_the_archive, stand_still_at_the_archive};
#[cfg(unix)]
pub(crate) use gguf::synthetic_gguf;
pub(crate) use gguf::{Gguf, WHOLE_GGUF};
pub(crate) use hang::finishes;
#[cfg(unix)]
pub(crate) use hang::make_fifo;
pub(crate) use http::{LocalServer, http_ok, serve_once};
pub(crate) use modes::mode_launch_from_body;
pub(crate) use plan::plan_of;
#[cfg(unix)]
pub(crate) use ports::{Bound, GatewayBlock, claim_gateway_block, claim_pool_slice, reserve_exact};
#[cfg(unix)]
pub(crate) use process::{is_running, leader_with_escapee, leader_with_worker};
#[cfg(unix)]
pub(crate) use pty::raw_pty;
#[cfg(unix)]
pub(crate) use request::{
    read_head_and_body, read_request_line_and_body, read_stream_request, read_stream_request_text,
};
#[cfg(unix)]
pub(crate) use socket::zero_backlog;
pub(crate) use sparse::sized;
pub(crate) use tally::{Tally, first_line};
pub(crate) use tempdir::{TempDir, target_dir};
pub(crate) use toml_path::toml_path;
pub(crate) use wait::{
    PATIENCE, wait_for, wait_for_describing, wait_for_file_contains, wait_until,
};

#[cfg(unix)]
pub(crate) use crate::test_ports::reserve_port;

use crate::sync::{LockExt, RwLockExt};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Mutex, RwLock};

/// `error` and then each of its sources, joined with `": "`: what a reporter that walks the chain
/// prints. A message that a variant shows and its source shows again is in it twice.
pub(crate) fn error_chain(error: &dyn std::error::Error) -> String {
    let mut parts = vec![error.to_string()];
    let mut link = error.source();
    while let Some(source) = link {
        parts.push(source.to_string());
        link = source.source();
    }
    parts.join(": ")
}

/// The environment variable `scripts/check.sh` sets to a file for each test step. [`skip`]
/// appends a line to it, so that the gate can list the tests the host could not run.
#[cfg(unix)]
const SKIP_LOG_VARIABLE: &str = "CHECK_SKIP_LOG";

/// Ends the test that calls it (`return skip(reason)`) because the host cannot run it, and says
/// why on standard error, where the harness shows it for a failing run and under `--nocapture`,
/// and in the skip log of the gate when there is one.
/// A test that skips is a pass, so the reason must name a missing fact about the machine and
/// never a result of the code under test.
#[cfg(unix)]
pub(crate) fn skip(reason: &str) {
    eprintln!("skipped: {reason}");
    let log = std::env::var_os(SKIP_LOG_VARIABLE).map(std::path::PathBuf::from);
    record_skip(log.as_deref(), std::thread::current().name(), reason);
}

/// Appends `<test>: <reason>` as one line to `log`, when there is one. libtest names the thread
/// of a test after it; a thread without a name is recorded as `<unnamed test>`.
#[cfg(unix)]
fn record_skip(log: Option<&std::path::Path>, test: Option<&str>, reason: &str) {
    use std::io::Write;
    let Some(log) = log else { return };
    let line = format!(
        "{}: {}\n",
        test.unwrap_or("<unnamed test>"),
        reason.replace('\n', " ")
    );
    // best effort: a skip that cannot be recorded is still a skip, and it was said on stderr
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .and_then(|mut file| file.write_all(line.as_bytes()));
}

/// The names in `dir`, sorted: what a test compares a directory against.
pub(crate) fn entry_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// An environment of named pairs, for a resolver that takes its environment as an argument: the
/// test names the variables it needs, and no test reads the real home, config or cache directory.
/// A pair with an empty value is a variable set empty, which most resolvers read as unset.
pub(crate) fn environment<'a>(
    pairs: &'a [(&'a str, &'a str)],
) -> impl Fn(&str) -> Option<std::ffi::OsString> + 'a {
    move |key| {
        pairs
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| std::ffi::OsString::from(*value))
    }
}

/// Poisons `mutex`: a panic while its guard is held, caught here, leaves it poisoned the way a
/// crashed lock holder would.
pub(crate) fn poison<T>(mutex: &Mutex<T>) {
    // best effort: the unwind is the point; the payload is only the marker thrown below
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let _guard = mutex.lock_recover();
        resume_unwind(Box::new("poisoning the mutex on purpose"));
    }));
}

/// Poisons `lock` the way [`poison`] poisons a mutex: a panic while the write guard is held.
pub(crate) fn poison_rwlock<T>(lock: &RwLock<T>) {
    // best effort: the unwind is the point; the payload is only the marker thrown below
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let _guard = lock.write_recover();
        resume_unwind(Box::new("poisoning the read-write lock on purpose"));
    }));
}
