//! The `nvidia-smi` queries that are asked from the fullest down: a driver refuses a whole query
//! for one field it does not know, so a shorter query is asked next and the missing columns read
//! as unknown. `ask_down` is the one walk; the board (`board_query`, whose level is kept for the
//! process) and the one-time inventory (`inventory_csv`) use it.
//!
//! Invariant: only a shorter query that answered is kept. A refusal of every query (a driver that
//! is resetting refuses them all) keeps nothing, so one hiccup costs no field for good. Every
//! platform; Windows reads the board and the energy counter here only.

use super::{energy_mj, run_nvidia_smi, run_nvidia_smi_at};
use crate::platform::gpu::nvml;
use crate::platform::host::GpuError;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Asks `queries` from `first` down: a refusal (an exit status, `GpuError::Failed`) moves to the
/// next one, any other answer ends the walk. The level that gave the answer, and the answer; on a
/// refusal of every query, the last one's. `queries` is never empty.
fn ask_down(
    queries: &[&str],
    first: usize,
    mut ask: impl FnMut(&str) -> Result<String, GpuError>,
) -> (usize, Result<String, GpuError>) {
    let mut level = first.min(queries.len().saturating_sub(1));
    loop {
        match ask(queries[level]) {
            Err(GpuError::Failed(_)) if level + 1 < queries.len() => level += 1,
            answer => return (level, answer),
        }
    }
}

/// The board queries, fullest first: with the energy counter, without it, and the fields every
/// driver knows. A row of the shorter ones leaves the missing columns unknown.
const BOARD_QUERIES: [&str; 3] = [
    "--query-gpu=index,name,utilization.gpu,utilization.memory,memory.total,memory.used,memory.free,temperature.gpu,power.draw,power.limit,clocks.current.graphics,clocks.current.memory,clocks_event_reasons.active,total_energy_consumption",
    "--query-gpu=index,name,utilization.gpu,utilization.memory,memory.total,memory.used,memory.free,temperature.gpu,power.draw,power.limit,clocks.current.graphics,clocks.current.memory,clocks_event_reasons.active",
    "--query-gpu=index,name,utilization.gpu,utilization.memory,memory.total,memory.used,memory.free,temperature.gpu,power.draw,power.limit",
];

/// The first of [`BOARD_QUERIES`] this process's driver answered; the fullest until a shorter one
/// answered where a fuller one was refused.
static BOARD_QUERY: AtomicUsize = AtomicUsize::new(0);

/// The board's line, asked with the fullest query the driver answers. A shorter query that answers
/// where the kept one was refused is kept for good; a timeout or a missing program is the caller's
/// error.
pub(super) fn board_query() -> Result<String, GpuError> {
    board_query_with(&BOARD_QUERY, |query| {
        run_nvidia_smi(&[query, "--format=csv,noheader,nounits"])
    })
}

/// [`board_query`] on the level `kept` and the runner `ask`, which a test names.
pub(super) fn board_query_with(
    kept: &AtomicUsize,
    ask: impl FnMut(&str) -> Result<String, GpuError>,
) -> Result<String, GpuError> {
    let (level, answer) = ask_down(&BOARD_QUERIES, kept.load(Ordering::Relaxed), ask);
    if answer.is_ok() {
        kept.fetch_max(level, Ordering::Relaxed);
    }
    answer
}

/// Whether the driver may know the energy counter: no board query without it has had to be asked.
fn energy_counter_known() -> bool {
    BOARD_QUERY.load(Ordering::Relaxed) == 0
}

/// The counter a model's answers are timed against: [`energy_mj`], and on Windows, which has no
/// NVML path at all, one bounded `nvidia-smi` read of it. Without it no answer of a model was ever
/// measured there and the energy page had no average per model. Only the reads of a
/// running model ask for it; the ledger's second-by-second meter keeps [`energy_mj`] and works the
/// board out of its power where there is no counter, so an idle daemon spawns nothing more.
pub(crate) fn answer_energy_mj() -> Option<u64> {
    if !cfg!(windows) || nvml::handle().is_some() {
        return energy_mj();
    }
    // A driver that refused the counter in the board query is not asked for it again. A failure
    // of this read alone decides nothing: it may be a driver reset, not a refused field.
    if !energy_counter_known() {
        return None;
    }
    let answer = run_nvidia_smi(&[
        "--query-gpu=total_energy_consumption",
        "--format=csv,noheader,nounits",
    ]);
    answer.ok()?.lines().next()?.trim().parse().ok()
}

/// How long the one look at the installed cards may take. A driver that has not been asked
/// since boot needs seconds to answer; past this the host reports no cards.
const INVENTORY_TIMEOUT: Duration = Duration::from_secs(10);

/// The queries of the inventory: name, total memory in MiB, driver version and compute
/// capability; and the same without `compute_cap`, for a driver that does not know it.
const INVENTORY_QUERIES: [&str; 2] = [
    "--query-gpu=name,memory.total,driver_version,compute_cap",
    "--query-gpu=name,memory.total,driver_version",
];

/// The cards the `nvidia-smi` at `program` lists, as its `csv,noheader,nounits` text with the
/// name, total memory in MiB, driver version and compute capability of each: for the one-time
/// inventory of the host, which names the executable it found. Bounded like every other
/// `nvidia-smi` call.
///
/// A driver that has no `compute_cap` column refuses the query; that one failure (an exit status,
/// not a timeout or a missing program) is answered by the same query without the column, whose
/// rows are one column shorter. The reader of the rows takes a missing column as not stated. Each
/// question has its own `INVENTORY_TIMEOUT`, so the call takes twice that at most, and a refused
/// field answers at once. Nothing is kept: the inventory is asked once.
pub(crate) fn inventory_csv(program: &Path) -> Result<String, GpuError> {
    let ask = |query: &str| {
        run_nvidia_smi_at(
            program.as_os_str(),
            &[query, "--format=csv,noheader,nounits"],
            INVENTORY_TIMEOUT,
        )
    };
    ask_down(&INVENTORY_QUERIES, 0, ask).1
}
