//! This PC's system memory bandwidth, **measured on it** once, for the pair estimate that places a
//! model on the processor or keeps the experts of a mixture of experts in system memory.
//!
//! `speed` has always assumed 60 GB/s, a figure that fits one DDR5 dual-channel desktop. PCs differ
//! by a factor of five and more (DDR4 dual channel ≈ 35–40, a workstation with eight channels
//! ≈ 200), so the honest figure is the one this machine gives. Start at [`Job::bandwidth`], the one
//! call the product service makes for a ranked snapshot; [`measure`] is the reading itself.
//!
//! **The measurement.** One buffer of [`DEFAULT_BYTES`] `u64` words, reserved with `try_reserve_exact`
//! (a reservation that fails is a `MembwError`, never an abort), filled once, then read [`PASSES`]
//! times by scoped threads — each over its own contiguous slice, the sum of its words kept by
//! `black_box` so the read is what runs — and the fastest pass counts. Half the logical processors,
//! at least one. A few hundred milliseconds on a real PC; no `unsafe`.
//!
//! **Once per hardware fingerprint.** [`fingerprint`] states the hardware the figure belongs to, out
//! of what the inventory offers; `<data root>/hardware/memory-bandwidth.json` keeps one
//! fingerprint's figure (`{ fingerprint, gbps, measured_ms }`, atomic and private, rule 7) and a
//! fingerprint that has one is never measured again. A figure outside [`MIN_GBPS`]..=[`MAX_GBPS`] is
//! a machine that was thrashing or a clock that lied: said once, kept nowhere.
//!
//! **What it never does.** It measures on **one** thread of its own, at most one at a time, started
//! by the first ranked snapshot that has no figure for this hardware, and never while a model serves
//! (the service's `model_serving` answer: a service nobody told says yes, so the shipped product
//! measures when the shell says no model serves). The snapshot that starts it is computed at once
//! with the fallback, and the next one has the figure. No test process measures: the product service
//! refuses the measurement there (`service::system_bandwidth`), and a unit test of this module
//! injects a [`Runner`].
//!
//! Locks: `slot` (the last look) and `running` (the one thread) are never held together —
//! `bandwidth` reads the file with no lock, stores under `slot`, releases it, and only then takes
//! `running` to start a thread; the thread writes the file before it touches `slot`.

use crate::clock::saturating_ms;
use crate::product::storage;
use crate::product::storage_error::StorageError;
use crate::product::types::HardwareInventory;
use crate::sync::LockExt;
use serde::{Deserialize, Serialize};
use std::hint::black_box;
use std::io::Read;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The buffer one measurement reads, bytes: long enough that the reading, and not the starting of
/// the threads, is what the pass measures.
pub(crate) const DEFAULT_BYTES: u64 = 512 * 1_048_576;
/// The passes of one measurement; the fastest counts.
pub(crate) const PASSES: usize = 3;
/// Below this a figure is not a memory: a pass that reads 512 MiB at a quarter of a gigabyte a
/// second says the PC was swapping, not that its memory is that slow.
pub(crate) const MIN_GBPS: f64 = 5.0;
/// Above this a figure is not system memory: it is a card's, or a clock that measured nothing.
pub(crate) const MAX_GBPS: f64 = 2000.0;

/// The directory of the hardware's own figures, under the product data root.
const HARDWARE_DIR: &str = "hardware";
/// The file of this PC's system memory bandwidth, under it.
const CACHE_FILE: &str = "memory-bandwidth.json";
/// The most of that file that is read: the record is a few lines, so a bigger file is not a record.
const MAX_RECORD_BYTES: u64 = 64 * 1024;

const MIB: u64 = 1_048_576;
const WORD_BYTES: u64 = 8;
const GB: f64 = 1e9;
/// The word every buffer word is filled with: not zero, so that the pages are real memory, and
/// small, so that the sum of a whole buffer cannot overflow.
const WORD_FILL: u64 = 1;

/// Why this PC was not measured.
#[derive(Debug, thiserror::Error)]
pub(crate) enum MembwError {
    #[error("cannot reserve the {words} words of the memory-bandwidth measurement")]
    Allocation { words: usize },
    #[error("{bytes} bytes cannot be read by {threads} threads: at least one word each")]
    TooLittle { bytes: u64, threads: usize },
    #[error("{bytes} bytes do not fit the words of this machine")]
    TooLarge { bytes: u64 },
    #[error("the clock measured no time for the pass over {bytes} bytes")]
    NoTime { bytes: u64 },
    #[error("cannot write {}: {source}", .path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: StorageError,
    },
}

/// One measurement: the figure, and how long it took in milliseconds — the time the whole of
/// [`PASSES`] took, which is what a reader wants to know about a figure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Figure {
    pub(crate) gbps: f64,
    pub(crate) measured_ms: u64,
}

impl Figure {
    /// Whether this is a figure a real system memory can reach: outside it the measurement is
    /// discarded and nothing is written.
    fn in_bounds(&self) -> bool {
        self.gbps >= MIN_GBPS && self.gbps <= MAX_GBPS
    }
}

/// What the cache file keeps: one fingerprint's figure. A file a restart reads back, so it is
/// written atomically (rule 7).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Record {
    pub(crate) fingerprint: String,
    pub(crate) gbps: f64,
    pub(crate) measured_ms: u64,
}

impl Record {
    pub(crate) fn of(fingerprint: &str, figure: Figure) -> Self {
        Self {
            fingerprint: fingerprint.to_owned(),
            gbps: figure.gbps,
            measured_ms: figure.measured_ms,
        }
    }

    /// The figure of this record, when it is one a real system memory reaches: the file of the
    /// product's own is read back with the same bounds a measurement is kept with.
    fn figure(&self) -> Option<Figure> {
        let figure = Figure {
            gbps: self.gbps,
            measured_ms: self.measured_ms,
        };
        figure.in_bounds().then_some(figure)
    }
}

/// A measurement a job runs: the reading of the machine in production, and the figure a test hands
/// in. A runner is called on the job's own thread, never on the caller's.
pub(crate) type Runner = Arc<dyn Fn() -> Result<Figure, MembwError> + Send + Sync>;

/// What the last look at one hardware fingerprint answered: the figure, and `None` for "this
/// hardware has none" — asked, measuring, measured and discarded, and a PC nothing may be measured
/// on: all of them no figure, and none of them asked again.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    fingerprint: String,
    gbps: Option<f64>,
}

struct State {
    runner: Runner,
    /// The last look, kept because the window's watch asks for the snapshot several times a second
    /// and a file read per call is not what this cache is for.
    slot: Mutex<Option<Kept>>,
    /// The measurement thread, if one runs: at most one at a time, and rule 6 keeps its handle.
    running: Mutex<Option<JoinHandle<()>>>,
    started: AtomicUsize,
    finished: AtomicUsize,
}

/// The measurement of this PC's system memory: asked of a ranked snapshot, kept under the data
/// root, run once per hardware fingerprint on one thread of its own.
#[derive(Clone)]
pub(crate) struct Job {
    state: Arc<State>,
}

impl Default for Job {
    fn default() -> Self {
        Self::with_runner(Arc::new(measure_now))
    }
}

impl Job {
    /// The job of a test: `runner` answers the figure, so no unit test reads 512 MiB.
    pub(crate) fn with_runner(runner: Runner) -> Self {
        Self {
            state: Arc::new(State {
                runner,
                slot: Mutex::new(None),
                running: Mutex::new(None),
                started: AtomicUsize::new(0),
                finished: AtomicUsize::new(0),
            }),
        }
    }

    /// The bandwidth of the system memory of `hardware`, GB/s: the figure this PC measured, when
    /// `<data root>/hardware/memory-bandwidth.json` keeps one for it, and `None` — the figure
    /// `speed` assumes — for everything else, including the first look at a PC that is being
    /// measured now.
    ///
    /// A fingerprint with no figure starts one measurement, on a thread of its own, unless
    /// `serving` says a model serves: the reading of half a gigabyte a pass has no business beside
    /// a model that is answering.
    pub(crate) fn bandwidth(
        &self,
        root: &Path,
        hardware: &HardwareInventory,
        serving: &dyn Fn() -> bool,
    ) -> Option<f64> {
        let stamp = fingerprint(hardware);
        if let Some(kept) = self.kept(&stamp) {
            return kept;
        }
        let path = cache_file(root);
        let found = read_record(&path)
            .filter(|record| record.fingerprint == stamp)
            .map(|record| record.gbps);
        // Kept only once it is settled: a figure, or a measurement started. A first look while a
        // model serves keeps nothing, so a later look, with no model serving, still measures.
        if found.is_some() {
            self.state.keep(&stamp, found);
        } else if !serving() {
            self.state.keep(&stamp, None);
            self.start(stamp, path);
        }
        found
    }

    /// How many measurement threads this job has started. Said by the start itself, so a test sees
    /// it the moment `bandwidth` answers; production never counts what it does not gate on.
    #[cfg(test)]
    pub(crate) fn started(&self) -> usize {
        self.state.started.load(Ordering::Relaxed)
    }

    /// How many of them ended: file written, figure discarded, or the measurement failed.
    #[cfg(test)]
    pub(crate) fn finished(&self) -> usize {
        self.state.finished.load(Ordering::Relaxed)
    }

    /// What the last look at `stamp` answered; `None` when this fingerprint has not been looked at.
    fn kept(&self, stamp: &str) -> Option<Option<f64>> {
        let slot = self.state.slot.lock_recover();
        slot.as_ref()
            .filter(|kept| kept.fingerprint == stamp)
            .map(|kept| kept.gbps)
    }

    /// One measurement thread at a time: a handle of one that is still running is kept, and the
    /// fingerprint it was started for is kept as asked, so a job never runs two of them and never
    /// starts a second for hardware whose measurement ended without a figure.
    fn start(&self, stamp: String, path: PathBuf) {
        let mut running = self.state.running.lock_recover();
        if running.as_ref().is_some_and(|handle| !handle.is_finished()) {
            return;
        }
        self.state.started.fetch_add(1, Ordering::Relaxed);
        let state = Arc::clone(&self.state);
        let spawned = std::thread::Builder::new()
            .name("ib-memory-bandwidth".into())
            .spawn(move || state.measure(&stamp, &path));
        match spawned {
            Ok(handle) => *running = Some(handle),
            Err(source) => {
                // The thread the system will not start is a fact a person can act on: said once.
                eprintln!(
                    "[inference-brain] the memory bandwidth of this PC was not measured: {source}"
                );
            }
        }
    }
}

impl State {
    /// What this fingerprint answers now.
    fn keep(&self, stamp: &str, gbps: Option<f64>) {
        *self.slot.lock_recover() = Some(Kept {
            fingerprint: stamp.to_owned(),
            gbps,
        });
    }

    /// The measurement, on the job's thread: run the runner, keep what is a figure (in the slot
    /// first, then in the file, written with no lock held), say what is not. The count of the
    /// threads that ended is the last thing this does, which is what a test waits for.
    fn measure(&self, stamp: &str, path: &Path) {
        match (self.runner)() {
            Ok(figure) if figure.in_bounds() => {
                // The figure counts for this process first, then the file keeps it for the next:
                // whoever sees the file sees the figure too, and a file that cannot be written
                // still leaves the measurement in use until the service ends.
                self.keep(stamp, Some(figure.gbps));
                if let Err(error) = write_record(path, &Record::of(stamp, figure)) {
                    eprintln!(
                        "[inference-brain] the measured memory bandwidth of this PC could not \
                         be kept: {error}"
                    );
                }
            }
            Ok(figure) => eprintln!(
                "[inference-brain] the measured memory bandwidth of this PC ({:.1} GB/s) is \
                 outside {MIN_GBPS}..={MAX_GBPS} GB/s and is discarded",
                figure.gbps
            ),
            Err(error) => {
                eprintln!("[inference-brain] the memory bandwidth of this PC: {error}");
            }
        }
        self.finished.fetch_add(1, Ordering::Relaxed);
    }
}

/// The threads of a measurement on this PC: half the logical processors, at least one. Half, so
/// that the reading stays out of the way of a PC that is being used for something else.
pub(crate) fn default_threads() -> NonZeroUsize {
    let half = std::thread::available_parallelism().map_or(1, |threads| threads.get() / 2);
    NonZeroUsize::new(half.max(1)).unwrap_or(NonZeroUsize::MIN)
}

/// One measurement of this PC, with the time it took: the production [`Runner`].
fn measure_now() -> Result<Figure, MembwError> {
    let started = Instant::now();
    let gbps = measure(default_threads(), DEFAULT_BYTES)?;
    Ok(Figure {
        gbps,
        measured_ms: saturating_ms(started.elapsed().as_millis()),
    })
}

/// This PC's system memory bandwidth, GB/s: `bytes` of words read by `threads` scoped threads,
/// [`PASSES`] times, the fastest pass counting.
pub(crate) fn measure(threads: NonZeroUsize, bytes: u64) -> Result<f64, MembwError> {
    measure_with(threads, bytes, reserve_words)
}

/// [`measure`] over the reservation seam `reserve`, so that a test shows what a reservation that
/// cannot be made answers, without asking the machine for the bytes.
pub(crate) fn measure_with(
    threads: NonZeroUsize,
    bytes: u64,
    reserve: impl Fn(usize) -> Result<Vec<u64>, MembwError>,
) -> Result<f64, MembwError> {
    let words = words_of(threads, bytes)?;
    let buffer = reserve(words)?;
    let mut best = Duration::MAX;
    for _ in 0..PASSES {
        let started = Instant::now();
        read_slices(&buffer, threads.get());
        best = best.min(started.elapsed());
    }
    let seconds = best.as_secs_f64();
    if seconds == 0.0 {
        return Err(MembwError::NoTime { bytes });
    }
    let read = u64::try_from(words)
        .unwrap_or(u64::MAX)
        .saturating_mul(WORD_BYTES);
    Ok(read as f64 / seconds / GB) // why: `cast_precision_loss` is allowed (Cargo.toml)
}

/// The whole words of a buffer of `bytes`: the bytes rounded down to whole words, and at least one
/// word for every thread that is to read one.
fn words_of(threads: NonZeroUsize, bytes: u64) -> Result<usize, MembwError> {
    let whole = bytes - bytes % WORD_BYTES;
    let words = usize::try_from(whole / WORD_BYTES).map_err(|_| MembwError::TooLarge { bytes })?;
    if words < threads.get() {
        return Err(MembwError::TooLittle {
            bytes,
            threads: threads.get(),
        });
    }
    Ok(words)
}

/// The reservation of the real machine: `words` words, reserved in one bounded step —
/// `try_reserve_exact` answers an error where a plain allocation would abort the process — and
/// filled once.
fn reserve_words(words: usize) -> Result<Vec<u64>, MembwError> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(words)
        .map_err(|_| MembwError::Allocation { words })?;
    buffer.resize(words, WORD_FILL);
    Ok(buffer)
}

/// `slice` read once by `threads` scoped threads, each over its own contiguous part.
fn read_slices(slice: &[u64], threads: usize) {
    let size = slice.len().div_ceil(threads);
    std::thread::scope(|scope| {
        for chunk in slice.chunks(size) {
            scope.spawn(move || read_chunk(chunk));
        }
    });
}

/// The one thing a thread does with its part of the buffer: read every word of it. `black_box` keeps
/// the sum, which nothing else reads, from being optimised away with the reading.
fn read_chunk(chunk: &[u64]) {
    black_box(sum_of(chunk));
}

/// The sum of every word of `chunk`, each word read once.
fn sum_of(chunk: &[u64]) -> u64 {
    chunk
        .iter()
        .fold(0_u64, |sum, word| black_box(sum).wrapping_add(*word))
}

/// The hardware one figure belongs to, out of the facts the inventory offers: the operating system
/// and its architecture, the logical processor count, and the system memory in MiB.
///
/// The inventory states no processor model name — its `notes` say only what could not be read — so
/// these are the facts it offers that a memory bandwidth belongs to. The cards are not among them:
/// a card's bandwidth is `gpus`' by its name, and a card does not change what system memory reads.
pub(crate) fn fingerprint(hardware: &HardwareInventory) -> String {
    let ram_mib = hardware
        .memory_bytes
        .map_or_else(|| "unknown".to_owned(), |bytes| (bytes / MIB).to_string());
    format!(
        "{};{};threads={};ram_mib={ram_mib}",
        hardware.os, hardware.architecture, hardware.cpu_threads
    )
}

/// The file of the data root that keeps this PC's figure.
pub(crate) fn cache_file(root: &Path) -> PathBuf {
    root.join(HARDWARE_DIR).join(CACHE_FILE)
}

/// The record of `path`: `None` when the file is not there, is too big to be a record, does not
/// parse, or states a figure no memory reaches. The file is the product's own; a figure in it that
/// cannot be true is not believed, and the PC is measured again.
pub(crate) fn read_record(path: &Path) -> Option<Record> {
    let text = read_bounded(path)?;
    let record = serde_json::from_str::<Record>(&text).ok()?;
    record.figure().is_some().then_some(record)
}

/// The text of `path`, read up to one byte past [`MAX_RECORD_BYTES`] so that a bigger file is
/// refused without being read whole.
fn read_bounded(path: &Path) -> Option<String> {
    let mut text = String::new();
    let read = std::fs::File::open(path)
        .ok()?
        .take(MAX_RECORD_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    u64::try_from(read)
        .is_ok_and(|bytes| bytes <= MAX_RECORD_BYTES)
        .then_some(text)
}

/// `record`, written atomically and private to the user, its directories made private too
/// (`storage::write_json_atomic`, rule 7: a restart reads this file back).
pub(crate) fn write_record(path: &Path, record: &Record) -> Result<(), MembwError> {
    storage::write_json_atomic(path, record).map_err(|source| MembwError::Write {
        path: path.to_path_buf(),
        source,
    })
}
