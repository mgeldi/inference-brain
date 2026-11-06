//! What a GPU lease borrower holds of the card, and which model a lent card was last asked for.
//!
//! A borrower's memory is held by its children as a rule (an engine started through a launcher, a
//! speech process), not by the process the lease names. The daemon marks every GPU process that is a
//! live holder's process or a descendant of it with `lease_holder`; this module sums the marked
//! processes of each holder into its [`Loan`], the way the window does, and leaves the rest as the
//! "others". A daemon that marks nothing leaves the older reading: the holder's own process, found
//! by its PID. Never by a likeness of names, and never a process counted for two holders.
//!
//! The model last asked for (`remembered_model`, else the failed one, else the transition's) is
//! only a record while a borrower holds the card and none of the daemon's own models is loaded: the
//! cockpit shows it apart, as "not loaded", and never as what is on the card.

use super::model::{Holder, get_str, get_u64};
use crate::protocol::status::{HolderDto, StatusDto, TransitionDto};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::BTreeSet;

/// How many of the biggest non-model GPU processes are listed by name.
const GPU_OTHERS_SHOWN: usize = 3;
/// What a holder that gave no name is called.
pub(super) const UNNAMED_HOLDER: &str = "a client";
/// The word the daemon writes for a failed model it could not name: no name.
const UNKNOWN_MODEL: &str = "unknown";

/// What one borrower holds of the card: the sum of the processes the daemon attributes to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Loan {
    /// The holder's name (`a client` when it gave none).
    pub holder: String,
    pub mib: u64,
}

/// The card's memory that is not the model's, split into what borrowers hold and the rest.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Split {
    /// The largest three processes that are neither the model nor a loan, biggest first.
    pub others: Vec<Holder>,
    /// What the rest of those processes hold together.
    pub others_rest_mib: u64,
    /// Everything that is neither the model nor a loan.
    pub others_mib: u64,
    /// One loan per holder that has a process marked as its own, in the order the holders asked.
    pub loans: Vec<Loan>,
}

impl Split {
    /// Everything the card holds besides the model: the loans and the others.
    pub(super) fn held_mib(&self) -> u64 {
        self.others_mib
            .saturating_add(self.loans.iter().map(|loan| loan.mib).sum::<u64>())
    }
}

/// One process of the daemon's list that is not the model.
struct Process {
    pid: Option<u32>,
    name: Option<String>,
    mib: u64,
    lease_holder: Option<String>,
}

fn process(item: &Value) -> Option<Process> {
    if item["is_model"].as_bool() == Some(true) {
        return None;
    }
    Some(Process {
        pid: get_u64(item, "pid").and_then(|pid| u32::try_from(pid).ok()),
        name: get_str(item, "name"),
        mib: get_u64(item, "used_mib")?,
        lease_holder: item
            .get("lease_holder")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

/// The processes that hold GPU memory besides the model, split into the loans of the lease holders
/// and the others, largest first. Without a process list (an old daemon, or `nvidia-smi` only) the
/// others are what the used memory has beyond the model's, and there is no loan to name.
pub(super) fn split(
    gpu: &Value,
    holders: &[HolderDto],
    used_mib: Option<u64>,
    model_mib: Option<u64>,
) -> Split {
    let Some(listed) = gpu["processes"].as_array() else {
        let beyond_model = used_mib.map_or(0, |used| used.saturating_sub(model_mib.unwrap_or(0)));
        return Split {
            others_mib: beyond_model,
            ..Split::default()
        };
    };
    let processes: Vec<Process> = listed.iter().filter_map(process).collect();
    let (loans, claimed) = loans_of(&processes, holders);
    let mut others: Vec<Holder> = processes
        .iter()
        .enumerate()
        .filter(|(index, _)| !claimed.contains(index))
        .map(|(_, process)| Holder {
            name: process.name.clone(),
            mib: process.mib,
        })
        .collect();
    others.sort_by(|left, right| {
        (Reverse(left.mib), &left.name).cmp(&(Reverse(right.mib), &right.name))
    });
    let others_mib = others.iter().map(|holder| holder.mib).sum();
    let rest = others
        .split_off(others.len().min(GPU_OTHERS_SHOWN))
        .iter()
        .map(|holder| holder.mib)
        .sum();
    Split {
        others,
        others_rest_mib: rest,
        others_mib,
        loans,
    }
}

/// The indexes of the processes that satisfy `wanted` and are not claimed yet.
fn unclaimed(
    processes: &[Process],
    claimed: &BTreeSet<usize>,
    wanted: impl Fn(&Process) -> bool,
) -> Vec<usize> {
    processes
        .iter()
        .enumerate()
        .filter(|(index, process)| !claimed.contains(index) && wanted(process))
        .map(|(index, _)| index)
        .collect()
}

/// One loan per holder name, and the indexes of the processes they account for. A holder's loan is
/// the sum of the processes marked with its name; when none is marked (a daemon that marks
/// nothing) it is the holder's own process, found by PID, among the processes no holder is marked
/// on. A holder that has no process holds nothing and gets no loan.
fn loans_of(processes: &[Process], holders: &[HolderDto]) -> (Vec<Loan>, BTreeSet<usize>) {
    let mut claimed = BTreeSet::new();
    let mut loans: Vec<Loan> = Vec::new();
    let mut named: Vec<&str> = Vec::new();
    for holder in holders {
        let name = holder.holder.as_str();
        if named.contains(&name) {
            continue;
        }
        named.push(name);
        let marked = unclaimed(processes, &claimed, |process| {
            process.lease_holder.as_deref() == Some(name)
        });
        let own = if marked.is_empty() {
            let pids: Vec<u32> = holders
                .iter()
                .filter(|other| other.holder == name)
                .map(|other| other.pid)
                .collect();
            unclaimed(processes, &claimed, |process| {
                process.lease_holder.is_none() && process.pid.is_some_and(|pid| pids.contains(&pid))
            })
        } else {
            marked
        };
        if own.is_empty() {
            continue;
        }
        loans.push(Loan {
            holder: if name.is_empty() {
                UNNAMED_HOLDER.to_string()
            } else {
                name.to_string()
            },
            mib: own.iter().map(|index| processes[*index].mib).sum(),
        });
        claimed.extend(own);
    }
    (loans, claimed)
}

/// The model the daemon was last asked for, by key: the one it remembers, else the one that failed,
/// else the one of its transition record (the dashboard's own `transition`, else the status's). The
/// order of the window's reading of the same record. `None` when it was asked for none.
pub(super) fn last_requested(
    status: &StatusDto,
    transition: Option<&TransitionDto>,
) -> Option<String> {
    let named = |word: Option<&str>| word.filter(|word| !word.is_empty()).map(str::to_owned);
    named(status.hibernation.remembered_model.as_deref())
        .or_else(|| {
            named(
                status
                    .recovery
                    .as_ref()
                    .map(|recovery| recovery.failed_model.as_str())
                    .filter(|model| *model != UNKNOWN_MODEL),
            )
        })
        .or_else(|| {
            let record = transition.or(status.transition.as_ref());
            named(record.and_then(|record| record.requested_model.as_deref()))
        })
}
