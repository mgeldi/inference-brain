//! What the public port counted of **one local day**: the requests of each name a client sent as
//! `model`, and the routed switches (how many landed, the last one, how many a rule refused).
//! The Roles screen reads it (T-09L); the wire type is `protocol::role_usage` and the read is
//! `GET /gateway/usage`.
//!
//! Start at [`RoleUsage`]: one leaf, [`RoleUsage::note_request`] at the gate's admission (the same
//! set of requests [`super::counters`] counts as started — a request refused **before** admission
//! is in no count), [`RoleUsage::note_switch`] where a routed switch landed (`switching`), and
//! [`RoleUsage::note_refused`] where a rule of the port turned one away: the dwell, the per-minute
//! cap and the backoff. [`RoleUsage::dto`] is the whole document as the control plane publishes it.
//!
//! **The day is the local day.** Its index is `(the Unix seconds + this machine's local offset at
//! that instant) / 86 400` ([`day_of`], the same day number the terminal UI counts), and a day's
//! figures are dropped when an event, or a read, lands in a **different** index: the next day, and
//! also an earlier one, because a system clock stepped back over a midnight (an NTP correction of a
//! wrong future date) must not mix two days either. The figures **since the start** stand beside
//! the day's: the day rolls, they do not. A read rolls the day too, so a daemon that served no
//! request over a midnight answers with an empty day and not with yesterday. Both sources of the
//! index are injected ([`Clock`], [`Offset`]), which is how the tests put a midnight, a DST shift
//! and a clock step at fixed instants.
//!
//! **Nothing is persisted.** The port persists no figures of its own — its whole state is the
//! memory of the run (the request counters, the slot ledger, the switch window) — so a restart of
//! the **daemon** starts the day again, and with it the totals: restarting it at 23:50 loses the
//! day from 00:00 to 23:50 and every day before it, and the ten minutes after the restart are
//! counted afresh. An app that attaches to a daemon that keeps running loses nothing.
//!
//! The keys are names the port **routed**: a name the catalog has no row for is a 404 before
//! admission and is never counted, so the map holds the catalog's own names — a role name, a key,
//! an alias, a served id — and not the text of a client, and its size is bounded by the catalog.
//! The one exception is a port with `[settings].gateway_routing = "loaded"`, which serves a name
//! the catalog has no row for with the model that runs: the map then holds that text of the
//! client, which is what tells the owner what a client calls the model. Every name is cut by
//! [`super::routing::echoed`], the one bound the port puts on client text it repeats (R-M3-36).
//! As a second bound that does not rest on the exact matching of the routing table, a map holds at
//! most [`MAX_NAMES`] names; a name past it is counted under [`OTHER_NAMES`], so the sum of a day
//! stays the sum of its requests.
//!
//! Locks: one leaf, taken for one statement, never across an `.await`, a host call, the fence, the
//! drain, disk or network, and it takes no other lock (the leaf rule of `inference_gateway`'s
//! header). What the request path does under it is a bump of counters and nothing else: the
//! clock, the day index (`localtime_r` takes libc's own lock and may read the zone file) and the
//! cut of the name are all done **before** the lock, and what the lock replaces (the previous
//! day, the previous last switch) is dropped **after** it. The one allocation under it is the
//! first sighting of a name, which is bounded by [`MAX_NAMES`]; the read copies the two maps once
//! per publish. The switch's record is written on the host call's blocking task, which is why the
//! pair the endpoint moved **from** travels in the guard that carries the fence (R-M3-21): nothing
//! of the gate is read under this lock.

use super::GatewayPorts;
use super::routing::echoed;
use crate::clock::unix_ms;
use crate::platform::local_offset;
use crate::protocol::role_usage::{LastSwitchDto, RoleUsageDto, SwitchUsageDto};
use crate::sync::LockExt;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The width of a day, in seconds: the divisor of the day number.
const DAY_SECONDS: i64 = 86_400;
/// The milliseconds of a second, for a wall clock read as whole seconds.
const MS_PER_SECOND: u64 = 1_000;
/// The most names one map holds. The catalog bounds the real figure far below it; this is the
/// bound that stands if a later change makes the routing table match more than it does today.
pub(super) const MAX_NAMES: usize = 256;
/// The name every request past [`MAX_NAMES`] is counted under: a single ellipsis, which the cut of
/// [`echoed`] only ever writes at the end of a longer name. The Roles screen finds no role by it.
pub(super) const OTHER_NAMES: &str = "\u{2026}";

/// The clock of the counters: Unix milliseconds. Production reads the system clock; a test injects
/// one it moves itself, which is how the midnight boundary is proven.
pub(super) type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The offset of the local time from UTC, in seconds, at the Unix second it is asked for.
/// Production asks the host's own zone ([`local_offset`]); a test injects one with a fixed offset
/// or a DST shift of its own, so a midnight that differs from the UTC midnight is a fixed number.
pub(super) type Offset = Arc<dyn Fn(i64) -> i64 + Send + Sync>;

/// The local day `at_ms` stands in: whole days since the epoch, shifted by `offset` at that
/// instant. An offset the host cannot tell is `0`, which is the day the UTC clock counts.
pub(super) fn day_of(at_ms: u64, offset: &dyn Fn(i64) -> i64) -> i64 {
    let seconds = i64::try_from(at_ms / MS_PER_SECOND).unwrap_or(i64::MAX);
    seconds
        .saturating_add(offset(seconds))
        .div_euclid(DAY_SECONDS)
}

/// One routed switch, as the port that made it hands it over: the pair the endpoint moved from and
/// to, and the name of the request that asked for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Switched {
    /// The model the endpoint moved away from; `None` while it ran no launch of its own.
    pub(super) from: Option<String>,
    /// The mode that ran there, `None` when the launch ran no mode of its own.
    pub(super) from_mode: Option<String>,
    /// The model the endpoint moved to.
    pub(super) to: String,
    /// The mode the switch carried, `None` for a name that asked no mode.
    pub(super) to_mode: Option<String>,
    /// The name the request carried: a role name when a role caused the switch, and the key,
    /// alias or served id when the client sent one of those.
    pub(super) role: Option<String>,
}

impl Switched {
    /// The switch as the document states it, at the moment it landed.
    fn at(&self, at_ms: u64) -> LastSwitchDto {
        LastSwitchDto {
            at_ms,
            from: self.from.clone(),
            from_mode: self.from_mode.clone(),
            to: self.to.clone(),
            to_mode: self.to_mode.clone(),
            role: self.role.as_deref().map(echoed),
        }
    }
}

/// The figures of one local day.
#[derive(Debug, Default)]
struct Day {
    /// The day these figures belong to, as [`day_of`] numbers it.
    index: i64,
    /// Admitted requests, by the name the client sent.
    requests: BTreeMap<String, u64>,
    /// Routed switches that landed.
    switches: u64,
    /// The last one of them.
    last: Option<LastSwitchDto>,
    /// Routed switches a rule of the port turned away.
    refused: u64,
}

/// The whole state: the day, and the totals the day does not carry.
#[derive(Debug, Default)]
struct State {
    day: Day,
    /// Admitted requests since the port was built, by name.
    requests_total: BTreeMap<String, u64>,
    /// Switches that landed since the port was built.
    switches_total: u64,
    /// Refusals of a rule since the port was built.
    refused_total: u64,
}

impl State {
    /// Drops the day's figures when `index` is a **different** day, and hands them back so the
    /// caller drops them after it has let go of the lock; the totals stand.
    fn roll(&mut self, index: i64) -> Option<Day> {
        (self.day.index != index).then(|| {
            std::mem::replace(
                &mut self.day,
                Day {
                    index,
                    ..Day::default()
                },
            )
        })
    }

    /// The document of a state whose day is the day being read.
    fn dto(&self) -> RoleUsageDto {
        RoleUsageDto {
            requests: self.day.requests.clone(),
            requests_total: self.requests_total.clone(),
            switches: SwitchUsageDto {
                today: self.day.switches,
                since_start: self.switches_total,
                last: self.day.last.clone(),
                refused: self.day.refused,
                refused_since_start: self.refused_total,
            },
        }
    }
}

/// The port's figures of the day and of the run.
pub(super) struct RoleUsage {
    state: Mutex<State>,
    clock: Clock,
    offset: Offset,
}

impl RoleUsage {
    /// Counters on the system clock and this machine's zone, with an empty day and no totals.
    pub(super) fn new() -> Arc<Self> {
        Self::with_clock(Arc::new(unix_ms))
    }

    /// The same over `clock`, which a test moves, in this machine's zone.
    pub(super) fn with_clock(clock: Clock) -> Arc<Self> {
        Self::with_sources(clock, Arc::new(local_offset))
    }

    /// The same over a `clock` and a zone (`offset`) the test owns: the day boundary and the
    /// moment of a switch are read from them and from nothing else. This is the one home of the
    /// three constructors.
    pub(super) fn with_sources(clock: Clock, offset: Offset) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            clock,
            offset,
        })
    }

    /// The moment, and the local day it stands in: both read **before** any lock is taken
    /// (`localtime_r` takes libc's lock and may read the zone file on its first call).
    fn now(&self) -> (u64, i64) {
        let at_ms = (self.clock)();
        (at_ms, day_of(at_ms, &*self.offset))
    }

    /// Runs `bump` on the state with the day rolled to `day`. The lock is held for `bump` and
    /// nothing else; the day it replaced is dropped after the lock is let go.
    fn counting<R>(&self, day: i64, bump: impl FnOnce(&mut State) -> R) -> R {
        let (result, stale) = {
            let mut state = self.state.lock_recover();
            let stale = state.roll(day);
            (bump(&mut state), stale)
        };
        drop(stale);
        result
    }

    /// Counts one admitted request under the name the client sent as `model`.
    pub(super) fn note_request(&self, name: &str) {
        let (_, day) = self.now();
        let key = echoed(name);
        self.counting(day, |state| {
            add(&mut state.day.requests, &key);
            add(&mut state.requests_total, &key);
        });
    }

    /// Counts one routed switch that landed, and keeps it as the last of the day.
    pub(super) fn note_switch(&self, switched: &Switched) {
        let (at_ms, day) = self.now();
        let last = switched.at(at_ms);
        let previous = self.counting(day, |state| {
            state.day.switches = state.day.switches.saturating_add(1);
            state.switches_total = state.switches_total.saturating_add(1);
            state.day.last.replace(last)
        });
        drop(previous);
    }

    /// Counts one routed switch a rule of the port turned away: the dwell, the per-minute cap or
    /// the backoff. Once per attempt, by the leader that asked the rule: the joiners of one
    /// refused attempt are answered by its refusal and add nothing.
    pub(super) fn note_refused(&self) {
        let (_, day) = self.now();
        self.counting(day, |state| {
            state.day.refused = state.day.refused.saturating_add(1);
            state.refused_total = state.refused_total.saturating_add(1);
        });
    }

    /// The document as it stands at the clock's moment, with the day rolled to it.
    pub(super) fn dto(&self) -> RoleUsageDto {
        let (_, day) = self.now();
        self.counting(day, |state| state.dto())
    }
}

/// One request more under `key`, which is already cut as every name the port repeats is cut. A
/// name the map holds is a bump and allocates nothing; a new one is inserted, unless the map
/// holds [`MAX_NAMES`] already, and then it is counted under [`OTHER_NAMES`].
fn add(counts: &mut BTreeMap<String, u64>, key: &str) {
    if let Some(count) = counts.get_mut(key) {
        *count = count.saturating_add(1);
        return;
    }
    let key = if counts.len() < MAX_NAMES {
        key
    } else {
        OTHER_NAMES
    };
    let count = counts.entry(key.to_owned()).or_insert(0);
    *count = count.saturating_add(1);
}

#[cfg(test)]
impl RoleUsage {
    /// Whether the leaf is free at this instant: a test's eye on whether the clock and the zone
    /// are read while the lock is held.
    pub(super) fn leaf_is_free(&self) -> bool {
        self.state.try_lock_recover().is_some()
    }
}

impl GatewayPorts {
    /// What the port counted of the current local day: the requests of every name it routed, and
    /// the routed switches — how many landed, the last one, and how many a rule refused. The body
    /// of `GET /gateway/usage`.
    pub(crate) fn role_usage(&self) -> RoleUsageDto {
        self.role_usage.dto()
    }
}
