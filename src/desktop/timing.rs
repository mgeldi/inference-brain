//! The timing probes of the desktop shell: how long each command, each event and each turn of the
//! poller takes, and how long the start took, kept in memory and said to `desktop.log` on request.
//! Off unless `INFERENCE_BRAIN_TIMING=1` is in the environment; the daemon has no probe (a line on
//! its standard error during its start is what the shell shows as the reason a daemon died).
//!
//! Start at [`install`], which the shell calls once, first thing in `run`, with
//! [`Timing::from_env`]: the variable is read there and nowhere else. The code that is timed asks
//! [`active`], which is one atomic load and, while the probes are off, `None`; [`time`] and
//! [`Stopwatch`] are the two shapes of that ask. [`Timing::lines`] is the table, one line per
//! name, and [`Timing::startup_line`] is the start-up timeline; the library does not log, so the
//! shell says both (`desktop::shell_log`) when the window closes and at exit.
//!
//! A name is a [`Kind`] and a `&'static str`: the command's own name, the channel of an event, a
//! part of the poller's turn, so a sample allocates nothing. Each name keeps its last
//! [`KEPT`] samples (p50 and p95 are over those; `count` and `max` are over all of them), plus the
//! payload sizes of an event when the shell gives them.
//!
//! What a reader must not break: one mutex holds all the samples and the marks, taken through
//! `LockExt` and never held across anything but a push or a copy; a probe that is off records
//! nothing and takes no lock; and the time of a sample is the wall of the thing timed (a command
//! includes the wait for a lock it takes), never a sum made here. Platform neutral: `Instant`
//! and text.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::sync::LockExt;

/// The variable that switches the probes on: `1`, and nothing else.
pub const TIMING_ENV: &str = "INFERENCE_BRAIN_TIMING";
/// How many samples a name keeps for its percentiles.
pub const KEPT: usize = 1024;

/// What a sample is a sample of; the first word of its place in the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// One command of the window, named by the command: the call on the pool for blocking work.
    Command,
    /// One event of the core: its payload made and handed to the toolkit, named by the channel.
    Event,
    /// The part of an event that makes its payload, by the channel.
    Payload,
    /// A part of the poller's turn, by the part.
    Poller,
    /// A fact of the window: `page_paint`, from the build of a page to the page's own report.
    Window,
}

impl Kind {
    /// The word of the table.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Event => "event",
            Self::Payload => "payload",
            Self::Poller => "poller",
            Self::Window => "window",
        }
    }
}

/// The samples of one name.
#[derive(Default)]
struct Series {
    /// All samples taken, kept or not.
    count: u64,
    /// The longest of all of them, in nanoseconds.
    longest: u64,
    /// The last [`KEPT`] times, in nanoseconds.
    times: VecDeque<u64>,
    /// The last [`KEPT`] payload sizes, in bytes; empty for a name that has none.
    sizes: VecDeque<u64>,
    /// The largest of all sizes.
    largest: u64,
}

/// Puts `value` at the end of a ring of [`KEPT`] and drops the oldest when it is full.
fn keep(ring: &mut VecDeque<u64>, value: u64) {
    if ring.len() >= KEPT {
        ring.pop_front();
    }
    ring.push_back(value);
}

/// The nearest-rank percentile of an ascending series: the smallest value that `percent` per cent
/// of the series is at or below. An empty series has none and answers 0.
fn percentile(sorted: &[u64], percent: usize) -> u64 {
    let rank = sorted.len().saturating_mul(percent).div_ceil(100).max(1);
    sorted.get(rank - 1).copied().unwrap_or(0)
}

/// Sorted copy of a ring.
fn sorted(ring: &VecDeque<u64>) -> Vec<u64> {
    let mut values: Vec<u64> = ring.iter().copied().collect();
    values.sort_unstable();
    values
}

/// What a name's samples add up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    /// All samples taken.
    pub count: u64,
    /// The median of the last [`KEPT`].
    pub p50: Duration,
    /// The 95th percentile of the last [`KEPT`].
    pub p95: Duration,
    /// The longest of all.
    pub max: Duration,
    /// The payload sizes, for a name that was given some.
    pub bytes: Option<ByteStats>,
}

/// The payload sizes of a name, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteStats {
    /// The median of the last [`KEPT`].
    pub p50: u64,
    /// The 95th percentile of the last [`KEPT`].
    pub p95: u64,
    /// The largest of all.
    pub max: u64,
}

impl Series {
    fn stats(&self) -> Stats {
        let times = sorted(&self.times);
        let sizes = sorted(&self.sizes);
        Stats {
            count: self.count,
            p50: Duration::from_nanos(percentile(&times, 50)),
            p95: Duration::from_nanos(percentile(&times, 95)),
            max: Duration::from_nanos(self.longest),
            bytes: (!sizes.is_empty()).then(|| ByteStats {
                p50: percentile(&sizes, 50),
                p95: percentile(&sizes, 95),
                max: self.largest,
            }),
        }
    }
}

/// What is kept: the series by name, and the marks of the start.
#[derive(Default)]
struct Book {
    series: BTreeMap<(Kind, &'static str), Series>,
    /// The marks of the start in the order they were made, each the time since `began`.
    marks: Vec<(&'static str, Duration)>,
    /// The steps of the core's own start, as the core measured them.
    start: Option<StartTimes>,
}

/// The figures of the core's own start that the library measures and keeps, in the order it
/// takes the steps: the shell says them with its own marks (`Timing::startup_line`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartTimes {
    /// Everything before the daemon: `app.toml`, the lock, the preferences and the product service.
    pub prepare: Duration,
    /// The open of the product service, which is inside `prepare`: the hardware inventory and the
    /// catalog.
    pub service_open: Duration,
    /// The attach to a daemon that answers, or the start of the idle one and its first answer.
    pub daemon: Duration,
    /// The product service's attach to the daemon, waited for.
    pub attach: Duration,
    /// The first look at which catalog the daemon runs: one status read.
    pub look: Duration,
}

/// The probes of one process.
pub struct Timing {
    on: bool,
    /// The instant the marks count from: the start of the process's first line of Rust.
    began: Instant,
    book: Mutex<Book>,
    /// The start-up line was handed out.
    startup_said: AtomicBool,
}

impl Timing {
    fn new(on: bool) -> Self {
        Self {
            on,
            began: Instant::now(),
            book: Mutex::new(Book::default()),
            startup_said: AtomicBool::new(false),
        }
    }

    /// Probes that record.
    pub fn on() -> Self {
        Self::new(true)
    }

    /// Probes that record nothing.
    pub fn off() -> Self {
        Self::new(false)
    }

    /// The probes a value of [`TIMING_ENV`] asks for: on for `1`, off for anything else or none.
    pub fn from_setting(value: Option<&str>) -> Self {
        Self::new(value.map(str::trim) == Some("1"))
    }

    /// The probes the environment of this process asks for; the one read of the variable.
    pub fn from_env() -> Self {
        Self::from_setting(std::env::var(TIMING_ENV).ok().as_deref())
    }

    /// Whether the probes record.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// One sample of `elapsed` under `name`.
    pub fn record(&self, kind: Kind, name: &'static str, elapsed: Duration) {
        if !self.on {
            return;
        }
        let nanos = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        let mut book = self.book.lock_recover();
        let series = book.series.entry((kind, name)).or_default();
        series.count = series.count.saturating_add(1);
        series.longest = series.longest.max(nanos);
        keep(&mut series.times, nanos);
    }

    /// One payload size under `name`, beside the sample [`Timing::record`] takes of the same event.
    pub fn record_bytes(&self, kind: Kind, name: &'static str, bytes: usize) {
        if !self.on {
            return;
        }
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        let mut book = self.book.lock_recover();
        let series = book.series.entry((kind, name)).or_default();
        series.largest = series.largest.max(bytes);
        keep(&mut series.sizes, bytes);
    }

    /// The figures of one name, when it has samples.
    pub fn stats(&self, kind: Kind, name: &str) -> Option<Stats> {
        let book = self.book.lock_recover();
        book.series
            .iter()
            .find(|((have, named), _)| *have == kind && *named == name)
            .map(|(_, series)| series.stats())
    }

    /// Notes that the start reached `name` now, counted from the start of the process. The first
    /// mark of a name stays: a window built again does not move the start.
    pub fn mark(&self, name: &'static str) {
        if !self.on {
            return;
        }
        let at = self.began.elapsed();
        let mut book = self.book.lock_recover();
        if book.marks.iter().all(|(known, _)| *known != name) {
            book.marks.push((name, at));
        }
    }

    /// The table: one line per name, said as `at` says (`exit`, `window_closed`), in the order
    /// kind then name. The words are `key=value`, a space apart, so a script splits them:
    /// `timing at=exit kind=command name=dashboard count=12 p50_ms=0.031 p95_ms=0.080
    /// max_ms=0.412`, and for a name with payload sizes `bytes_p50=26112 bytes_p95=26240
    /// bytes_max=26311` after them. Empty while the probes are off or have nothing.
    pub fn lines(&self, at: &str) -> Vec<String> {
        if !self.on {
            return Vec::new();
        }
        let book = self.book.lock_recover();
        book.series
            .iter()
            .map(|((kind, name), series)| line_of(at, *kind, name, &series.stats()))
            .collect()
    }

    /// Keeps the steps of the core's own start, for the start-up line.
    pub fn set_start(&self, times: StartTimes) {
        if self.on {
            self.book.lock_recover().start = Some(times);
        }
    }

    /// The start-up timeline as one line, once: `timing at=startup`, the steps the core measured
    /// as `<step>_ms` (their length: `prepare`, `service_open`, `daemon`, `attach`, `look`), the
    /// marks of the shell as `<mark>_at_ms` (since the process began: `toolkit`, `core`, `tray`,
    /// `window`, `ready`), and `page_paint_ms`, how long the page took from its build to its
    /// report. It is handed out the first time it is asked for after the mark `ready`, and never
    /// again.
    pub fn startup_line(&self, painted: Option<Duration>) -> Option<String> {
        if !self.on {
            return None;
        }
        let (marks, times) = {
            let book = self.book.lock_recover();
            (book.marks.clone(), book.start)
        };
        if marks.iter().all(|(name, _)| *name != "ready") {
            return None;
        }
        if self.startup_said.swap(true, Ordering::AcqRel) {
            return None;
        }
        let steps = times.map_or_else(Vec::new, |times| {
            vec![
                ("prepare", times.prepare),
                ("service_open", times.service_open),
                ("daemon", times.daemon),
                ("attach", times.attach),
                ("look", times.look),
            ]
        });
        let mut words = vec!["timing".to_owned(), "at=startup".to_owned()];
        words.extend(
            steps
                .into_iter()
                .map(|(name, took)| format!("{name}_ms={}", millis(took))),
        );
        words.extend(
            marks
                .iter()
                .map(|(name, at)| format!("{name}_at_ms={}", millis(*at))),
        );
        if let Some(painted) = painted {
            words.push(format!("page_paint_ms={}", millis(painted)));
        }
        Some(words.join(" "))
    }
}

/// Milliseconds with three decimals, from whole microseconds: `1.234`.
fn millis(span: Duration) -> String {
    let micros = span.as_micros();
    format!("{}.{:03}", micros / 1000, micros % 1000)
}

/// One line of the table.
fn line_of(at: &str, kind: Kind, name: &str, stats: &Stats) -> String {
    let sizes = stats.bytes.map_or_else(String::new, |bytes| {
        format!(
            " bytes_p50={} bytes_p95={} bytes_max={}",
            bytes.p50, bytes.p95, bytes.max
        )
    });
    format!(
        "timing at={at} kind={} name={name} count={} p50_ms={} p95_ms={} max_ms={}{sizes}",
        kind.as_str(),
        stats.count,
        millis(stats.p50),
        millis(stats.p95),
        millis(stats.max),
    )
}

/// The probes of this process, once the shell has said what the environment asks for.
static GLOBAL: OnceLock<Timing> = OnceLock::new();

/// Makes `timing` the process's probes, unless some were made already: the first call wins and
/// every call answers the probes in force. The shell calls it with [`Timing::from_env`] at the top
/// of `run`; a test calls it with [`Timing::on`].
pub fn install(timing: Timing) -> &'static Timing {
    GLOBAL.get_or_init(|| timing)
}

/// The probes of this process when they are installed and on: one atomic load, and `None` when the
/// shell never installed any or the variable is not `1`.
pub fn active() -> Option<&'static Timing> {
    GLOBAL.get().filter(|timing| timing.on)
}

/// Runs `run`, and files its wall time under `kind` and `name` while the probes are on. While they
/// are off it is `run()` and the load of [`active`].
pub fn time<T>(kind: Kind, name: &'static str, run: impl FnOnce() -> T) -> T {
    let watch = Stopwatch::start();
    let answer = run();
    watch.stop(kind, name);
    answer
}

/// A clock that runs only while the probes are on, for a span that is not one call: it is started
/// where the span begins and stopped where it ends.
pub struct Stopwatch(Option<(&'static Timing, Instant)>);

impl Stopwatch {
    /// Starts now; a stopwatch of probes that are off takes no reading.
    pub fn start() -> Self {
        Self(active().map(|timing| (timing, Instant::now())))
    }

    /// The time since the start, when the probes are on.
    pub fn elapsed(&self) -> Option<Duration> {
        self.0.map(|(_, began)| began.elapsed())
    }

    /// Files the time since the start under `kind` and `name`.
    pub fn stop(self, kind: Kind, name: &'static str) {
        self.stop_by(kind, || name);
    }

    /// [`Stopwatch::stop`] with a name that is worked out only when the probes are on.
    pub fn stop_by(self, kind: Kind, name: impl FnOnce() -> &'static str) {
        if let Some((timing, began)) = self.0 {
            timing.record(kind, name(), began.elapsed());
        }
    }
}

/// Keeps the steps of the core's own start, when the probes are on ([`Timing::set_start`]).
pub fn keep_start(times: StartTimes) {
    if let Some(timing) = active() {
        timing.set_start(times);
    }
}

/// Notes that the start reached `name`, when the probes are on ([`Timing::mark`]).
pub fn mark(name: &'static str) {
    if let Some(timing) = active() {
        timing.mark(name);
    }
}

/// The name of a command from the type name of the closure its wrapper hands to the pool:
/// `crate::commands::core::app_info::{{closure}}::{{closure}}` is `app_info`. The toolkit's wrappers
/// are `async fn`s, and the closures inside an `async fn` are named after it, so no wrapper says its
/// own name. A type name with no closure in it names the function itself.
///
/// `std::any::type_name` is a diagnostic and its text is not promised; the test of the command layer
/// runs every command of the table and fails on a name that is not one.
pub fn function_of(type_name: &'static str) -> &'static str {
    let path = type_name
        .split_once("::{{closure}}")
        .map_or(type_name, |(path, _)| path);
    path.rsplit_once("::").map_or(path, |(_, name)| name)
}
