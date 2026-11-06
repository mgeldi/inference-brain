//! The day figures as plain logic (T-09L): the counts of each name the port routed, the routed
//! switches of the day, the refusals of a rule, and the roll of the local day. The subject is a
//! counter, a clock and a zone, not a process or a socket, so this module builds on every target;
//! the same figures over a real listener are in `role_usage_tests`.
//!
//! The clock **and the zone** are injected. The day boundaries of the roll tests are fixed
//! numbers over a fixed offset (a local midnight that is not the UTC midnight, a DST change day, a
//! clock stepped back and forward), so a day index that ignores the offset fails them in every time
//! zone. One smoke test keeps the host's own zone, and finds its midnight by asking the zone.

use super::role_usage::{Clock, MAX_NAMES, OTHER_NAMES, Offset, RoleUsage, Switched, day_of};
use crate::platform::local_offset;
use crate::protocol::role_usage::RoleUsageDto;
use crate::sync::LockExt;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

/// The counters over a clock the test owns, in the host's own zone: the seconds of a fixed
/// synthetic instant.
fn counters() -> (Arc<RoleUsage>, Arc<Mutex<u64>>) {
    let now = Arc::new(Mutex::new(1_700_000_000_000));
    let read = Arc::clone(&now);
    let clock: Clock = Arc::new(move || *read.lock_recover());
    (RoleUsage::with_clock(clock), now)
}

/// The counters over a clock **and a zone** the test owns: `zone` answers the offset from UTC, in
/// seconds, at the Unix second it is asked for.
fn counters_in(
    start_ms: u64,
    zone: impl Fn(i64) -> i64 + Send + Sync + 'static,
) -> (Arc<RoleUsage>, Arc<Mutex<u64>>) {
    let now = Arc::new(Mutex::new(start_ms));
    let read = Arc::clone(&now);
    let clock: Clock = Arc::new(move || *read.lock_recover());
    let offset: Offset = Arc::new(zone);
    (RoleUsage::with_sources(clock, offset), now)
}

/// Moves the clock of `counters_in` to `at_ms` and counts one request of `name` there.
fn request_at(counters: &RoleUsage, clock: &Mutex<u64>, at_ms: u64, name: &str) {
    *clock.lock_recover() = at_ms;
    counters.note_request(name);
}

/// The first instant, at whole hours from `from_ms`, whose day in the host's own zone is a later
/// day than `from_ms`'s. The hour step carries a machine over a DST shift of up to +-2 h.
fn next_local_day_ms(from_ms: u64) -> u64 {
    let day = day_of(from_ms, &local_offset);
    let hour = u64::try_from(Duration::from_secs(3_600).as_millis()).unwrap_or(3_600_000);
    let mut probe = from_ms.saturating_add(hour);
    for _ in 0..48 {
        if day_of(probe, &local_offset) > day {
            return probe;
        }
        probe = probe.saturating_add(hour);
    }
    panic!("a local day is never 48 hours long");
}

/// The day's requests, as the document names them.
fn requests(dto: &RoleUsageDto) -> Vec<(String, u64)> {
    dto.requests
        .iter()
        .map(|(name, count)| (name.clone(), *count))
        .collect()
}

#[test]
fn each_role_name_is_counted_apart_and_a_bare_model_name_with_them() {
    let (counters, _clock) = counters();

    counters.note_request("orchestrator");
    counters.note_request("orchestrator");
    counters.note_request("worker");
    counters.note_request("aster-7b");

    let seen = counters.dto();
    assert_eq!(
        requests(&seen),
        vec![
            ("aster-7b".to_owned(), 1),
            ("orchestrator".to_owned(), 2),
            ("worker".to_owned(), 1),
        ],
        "the counts stand under the name the client sent, and the map is in name order"
    );
    assert_eq!(
        seen.requests_total, seen.requests,
        "the same day: the totals and the day agree"
    );
}

#[test]
fn the_switch_of_the_day_names_the_pairs_it_moved_and_the_role_that_asked() {
    let (counters, _clock) = counters();

    counters.note_switch(&Switched {
        from: Some("aster-7b".to_owned()),
        from_mode: None,
        to: "borealis-35b".to_owned(),
        to_mode: Some("thinking".to_owned()),
        role: Some("orchestrator".to_owned()),
    });

    let seen = counters.dto();
    assert_eq!(seen.switches.today, 1);
    assert_eq!(seen.switches.since_start, 1);
    let last = seen.switches.last.expect("the day has a last switch");
    assert_eq!(
        last.at_ms, 1_700_000_000_000,
        "the wall clock of the moment"
    );
    assert_eq!(last.from.as_deref(), Some("aster-7b"));
    assert_eq!(last.from_mode, None);
    assert_eq!(last.to, "borealis-35b");
    assert_eq!(last.to_mode.as_deref(), Some("thinking"));
    assert_eq!(last.role.as_deref(), Some("orchestrator"));
    assert_eq!(
        seen.switches.refused, 0,
        "a switch that landed is not a refusal"
    );
}

#[test]
fn a_switch_from_a_launch_that_runs_nothing_names_no_from() {
    let (counters, _clock) = counters();

    counters.note_switch(&Switched {
        from: None,
        from_mode: None,
        to: "aster-7b".to_owned(),
        to_mode: None,
        role: Some("worker".to_owned()),
    });

    let last = counters.dto().switches.last.expect("one switch landed");
    assert_eq!(last.from, None, "a cold start names no model it moved from");
    assert_eq!(last.to, "aster-7b");
}

#[test]
fn the_last_switch_of_the_day_is_the_newest_one() {
    let (counters, clock) = counters();

    counters.note_switch(&Switched {
        from: Some("a".to_owned()),
        from_mode: None,
        to: "b".to_owned(),
        to_mode: None,
        role: Some("b".to_owned()),
    });
    *clock.lock_recover() = 1_700_000_005_000;
    counters.note_switch(&Switched {
        from: Some("b".to_owned()),
        from_mode: Some("fast".to_owned()),
        to: "a".to_owned(),
        to_mode: Some("fast".to_owned()),
        role: Some("role-a".to_owned()),
    });

    let seen = counters.dto();
    assert_eq!(seen.switches.today, 2);
    let last = seen.switches.last.expect("two switches landed");
    assert_eq!(last.at_ms, 1_700_000_005_000, "the newest one stands");
    assert_eq!(last.from.as_deref(), Some("b"));
    assert_eq!(last.to, "a");
    assert_eq!(last.role.as_deref(), Some("role-a"));
}

#[test]
fn a_refusal_of_a_rule_counts_beside_the_switches_and_not_as_one() {
    let (counters, _clock) = counters();

    counters.note_refused();
    counters.note_refused();
    counters.note_switch(&Switched {
        from: Some("a".to_owned()),
        from_mode: None,
        to: "b".to_owned(),
        to_mode: None,
        role: None,
    });

    let seen = counters.dto();
    assert_eq!(seen.switches.today, 1, "a refusal is no switch");
    assert_eq!(
        seen.switches.refused, 2,
        "the dwell and the cap both refused"
    );
    assert_eq!(seen.switches.refused_since_start, 2);
    assert_eq!(
        seen.switches.last.expect("the one switch").to,
        "b",
        "a refusal names no last switch: only one that landed does"
    );
}

#[test]
fn a_request_of_a_name_is_kept_since_the_start_as_well_as_for_the_day() {
    let (counters, clock) = counters();

    counters.note_request("worker");
    // The next day's instant is computed **before** the clock is written: a write whose left
    // side holds the guard would deadlock the read on the right side.
    let next = next_local_day_ms(*clock.lock_recover());
    *clock.lock_recover() = next;
    counters.note_request("worker");
    counters.note_request("orchestrator");

    let seen = counters.dto();
    assert_eq!(
        requests(&seen),
        vec![("orchestrator".to_owned(), 1), ("worker".to_owned(), 1)],
        "the new day counts from nothing"
    );
    assert_eq!(
        seen.requests_total.get("worker").copied(),
        Some(2),
        "since the start keeps both days: {seen:?}"
    );
    assert_eq!(seen.requests_total.get("orchestrator").copied(), Some(1));
}

#[test]
fn the_day_rolls_at_the_local_midnight_and_takes_the_switches_with_it() {
    let (counters, clock) = counters();
    let today = *clock.lock_recover();

    counters.note_request("worker");
    counters.note_switch(&Switched {
        from: Some("a".to_owned()),
        from_mode: None,
        to: "b".to_owned(),
        to_mode: None,
        role: Some("b".to_owned()),
    });
    counters.note_refused();
    assert_eq!(counters.dto().switches.today, 1, "the day before");

    *clock.lock_recover() = next_local_day_ms(today);
    counters.note_request("worker");

    let seen = counters.dto();
    assert_eq!(seen.switches.today, 0, "yesterday's switch is not today's");
    assert_eq!(seen.switches.refused, 0, "nor yesterday's refusal");
    assert_eq!(seen.switches.last, None, "nor yesterday's last switch");
    assert_eq!(seen.switches.since_start, 1, "the totals stand");
    assert_eq!(seen.switches.refused_since_start, 1);
    assert_eq!(requests(&seen), vec![("worker".to_owned(), 1)]);
}

#[test]
fn a_read_after_the_midnight_shows_an_empty_day_with_no_event() {
    let (counters, clock) = counters();
    let today = *clock.lock_recover();

    counters.note_request("worker");
    counters.note_switch(&Switched {
        from: Some("a".to_owned()),
        from_mode: None,
        to: "b".to_owned(),
        to_mode: None,
        role: Some("b".to_owned()),
    });

    *clock.lock_recover() = next_local_day_ms(today);

    let seen = counters.dto();
    assert!(
        seen.requests.is_empty(),
        "a read alone rolls the day: {seen:?}"
    );
    assert_eq!(seen.switches.today, 0);
    assert_eq!(seen.switches.refused, 0);
    assert_eq!(seen.switches.last, None);
    assert_eq!(
        seen.requests_total.get("worker").copied(),
        Some(1),
        "the day is empty, the run is not"
    );
}

#[test]
fn an_empty_document_is_what_a_port_that_routed_nothing_answers() {
    let (counters, _clock) = counters();

    let seen = counters.dto();
    assert!(seen.requests.is_empty());
    assert!(seen.requests_total.is_empty());
    assert_eq!(
        seen.switches,
        crate::protocol::role_usage::SwitchUsageDto::default()
    );
}

#[test]
fn a_name_longer_than_the_ports_bound_is_cut_like_every_echoed_name() {
    let (counters, _clock) = counters();
    let long = "r".repeat(400);

    counters.note_request(&long);

    let seen = counters.dto();
    let keys: Vec<&String> = seen.requests.keys().collect();
    assert_eq!(keys.len(), 1, "one name, cut: {keys:?}");
    let kept = keys[0];
    assert!(
        kept.chars().count() <= 129,
        "the port's own bound: {} chars",
        kept.chars().count()
    );
    assert!(kept.ends_with('\u{2026}'), "the cut says so: {kept}");
}

/// Counts one request of `name` at each of `instants_ms` in a zone of the test and returns the
/// day's requests after each: the shape of every boundary assertion below.
fn days_at(
    zone: impl Fn(i64) -> i64 + Send + Sync + 'static,
    instants_ms: &[u64],
) -> Vec<Vec<(String, u64)>> {
    let (counters, clock) = counters_in(instants_ms[0], zone);
    instants_ms
        .iter()
        .enumerate()
        .map(|(n, at_ms)| {
            request_at(&counters, &clock, *at_ms, &format!("n{n}"));
            requests(&counters.dto())
        })
        .collect()
}

#[test]
fn the_day_rolls_at_the_midnight_of_the_zone_and_not_at_the_utc_midnight() {
    // 2023-11-15T00:00:00Z is the Unix second 1_700_006_400. A zone one hour east has its midnight
    // an hour earlier, at 23:00:00Z; a zone five hours west has it at 05:00:00Z.
    let utc_midnight_ms = 1_700_006_400_000;
    let east = 1_700_002_800_000;
    let west = 1_700_024_400_000;

    // East: the millisecond before 23:00:00Z is still the day before, and the instant is the next.
    assert_eq!(
        days_at(|_| 3_600, &[east - 1, east, utc_midnight_ms]),
        vec![
            vec![("n0".to_owned(), 1)],
            vec![("n1".to_owned(), 1)],
            vec![("n1".to_owned(), 1), ("n2".to_owned(), 1)],
        ],
        "east: the roll comes at 23:00Z, and the UTC midnight an hour later rolls nothing"
    );
    // West: the UTC midnight is mid-afternoon of the day before, and the roll comes at 05:00:00Z.
    assert_eq!(
        days_at(|_| -18_000, &[west - 1, west, west + 1_000]),
        vec![
            vec![("n0".to_owned(), 1)],
            vec![("n1".to_owned(), 1)],
            vec![("n1".to_owned(), 1), ("n2".to_owned(), 1)],
        ],
        "west: the roll comes at 05:00Z"
    );
    assert_eq!(
        days_at(|_| -18_000, &[utc_midnight_ms - 1, utc_midnight_ms]),
        vec![
            vec![("n0".to_owned(), 1)],
            vec![("n0".to_owned(), 1), ("n1".to_owned(), 1)],
        ],
        "west: the UTC midnight is no boundary of the zone"
    );
}

#[test]
fn a_dst_change_day_rolls_at_neither_end_of_the_shift_but_at_the_next_local_midnight() {
    // Europe/Berlin, autumn 2023: at 01:00:00Z (1_698_541_200) the clocks go from 03:00 CEST back
    // to 02:00 CET, so the 29th of October is 25 hours long. Its midnight is 22:00:00Z of the 28th
    // (offset +7200), the next one 23:00:00Z of the 29th (offset +3600).
    let shift_s = 1_698_541_200;
    let berlin = move |seconds: i64| if seconds < shift_s { 7_200 } else { 3_600 };
    let midnight = 1_698_530_400_000;
    let next_midnight = 1_698_620_400_000;
    let shift = 1_698_541_200_000;

    assert_eq!(
        days_at(
            berlin,
            &[
                midnight - 1,
                midnight,
                shift - 1,
                shift,
                next_midnight - 1,
                next_midnight,
            ]
        ),
        vec![
            vec![("n0".to_owned(), 1)],
            vec![("n1".to_owned(), 1)],
            vec![("n1".to_owned(), 1), ("n2".to_owned(), 1)],
            vec![
                ("n1".to_owned(), 1),
                ("n2".to_owned(), 1),
                ("n3".to_owned(), 1),
            ],
            vec![
                ("n1".to_owned(), 1),
                ("n2".to_owned(), 1),
                ("n3".to_owned(), 1),
                ("n4".to_owned(), 1),
            ],
            vec![("n5".to_owned(), 1)],
        ],
        "the shift itself rolls nothing, and the 25-hour day ends at 23:00Z of the 29th"
    );

    // Spring 2023: at 01:00:00Z of the 26th of March (1_679_792_400) the clocks go from 02:00 CET to
    // 03:00 CEST, so the day is 23 hours long: it starts at 23:00:00Z of the 25th (offset +3600)
    // and ends at 22:00:00Z of the 26th (offset +7200).
    let shift_s = 1_679_792_400;
    let berlin = move |seconds: i64| if seconds < shift_s { 3_600 } else { 7_200 };
    let midnight = 1_679_785_200_000;
    let shift = 1_679_792_400_000;
    let next_midnight = 1_679_868_000_000;
    assert_eq!(
        days_at(
            berlin,
            &[
                midnight - 1,
                midnight,
                shift,
                next_midnight - 1,
                next_midnight
            ]
        ),
        vec![
            vec![("n0".to_owned(), 1)],
            vec![("n1".to_owned(), 1)],
            vec![("n1".to_owned(), 1), ("n2".to_owned(), 1)],
            vec![
                ("n1".to_owned(), 1),
                ("n2".to_owned(), 1),
                ("n3".to_owned(), 1),
            ],
            vec![("n4".to_owned(), 1)],
        ],
        "the 23-hour day ends at 22:00Z of the 26th"
    );
}

#[test]
fn a_clock_stepped_back_over_midnight_or_forward_over_days_starts_that_day_afresh() {
    // One hour east: 2023-11-15 local starts at 23:00:00Z of the 14th (1_700_002_800).
    let day_n = 1_700_002_800_000 - 3_600_000; // the 14th, 22:00Z: local day N
    let day_n1 = 1_700_002_800_000 + 3_600_000; // 00:00Z of the 15th: local day N+1
    let (counters, clock) = counters_in(day_n, |_| 3_600);

    request_at(&counters, &clock, day_n1, "worker");
    counters.note_refused();
    assert_eq!(
        counters.dto().switches.refused,
        1,
        "the day before the step"
    );

    // The clock is stepped back over the midnight: the earlier day is a different day, and it
    // counts from nothing. The day is never a mix of two.
    request_at(&counters, &clock, day_n, "orchestrator");
    let seen = counters.dto();
    assert_eq!(
        requests(&seen),
        vec![("orchestrator".to_owned(), 1)],
        "the day of the earlier instant starts afresh"
    );
    assert_eq!(
        seen.switches.refused, 0,
        "and takes the refusal of the other day with it"
    );
    assert_eq!(seen.switches.refused_since_start, 1, "the totals stand");
    assert_eq!(seen.requests_total.get("worker").copied(), Some(1));

    // And forward over three days: the same, the other way.
    request_at(&counters, &clock, day_n1 + 3 * 86_400_000, "coder");
    let seen = counters.dto();
    assert_eq!(requests(&seen), vec![("coder".to_owned(), 1)]);
    assert_eq!(
        seen.requests_total.len(),
        3,
        "all three names are in the run: {seen:?}"
    );
}

#[test]
fn the_clock_and_the_zone_are_read_before_the_leaf_is_taken() {
    let usage_slot: Arc<OnceLock<Weak<RoleUsage>>> = Arc::new(OnceLock::new());
    let seen: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let looked = {
        let usage_slot = Arc::clone(&usage_slot);
        let seen = Arc::clone(&seen);
        move || {
            if let Some(usage) = usage_slot.get().and_then(Weak::upgrade) {
                seen.lock_recover().push(usage.leaf_is_free());
            }
        }
    };
    let look_clock = looked.clone();
    let clock: Clock = Arc::new(move || {
        look_clock();
        1_700_000_000_000
    });
    let offset: Offset = Arc::new(move |_| {
        looked();
        0
    });
    let usage = RoleUsage::with_sources(clock, offset);
    assert!(usage_slot.set(Arc::downgrade(&usage)).is_ok());

    usage.note_request("worker");
    usage.note_switch(&Switched {
        from: None,
        from_mode: None,
        to: "worker".to_owned(),
        to_mode: None,
        role: None,
    });
    usage.note_refused();
    let _ = usage.dto();

    let seen = seen.lock_recover();
    assert_eq!(
        seen.len(),
        8,
        "four notes, each reads the clock and the zone once: {seen:?}"
    );
    assert!(
        seen.iter().all(|free| *free),
        "the clock and the zone (localtime_r) are read with the leaf free: {seen:?}"
    );
}

#[test]
fn a_map_holds_at_most_the_bounded_number_of_names_and_still_adds_up() {
    let (counters, _clock) = counters();
    let total = MAX_NAMES + 44;

    for n in 0..total {
        counters.note_request(&format!("name-{n:04}"));
    }
    counters.note_request("name-0000");

    let seen = counters.dto();
    assert_eq!(
        seen.requests.len(),
        MAX_NAMES + 1,
        "the names and the one place for the rest"
    );
    assert_eq!(
        seen.requests.get(OTHER_NAMES).copied(),
        Some(44),
        "what came past the bound is counted together"
    );
    assert_eq!(
        seen.requests.get("name-0000").copied(),
        Some(2),
        "a name inside the bound still counts apart"
    );
    assert_eq!(
        seen.requests.values().sum::<u64>(),
        u64::try_from(total + 1).unwrap_or(u64::MAX),
        "the sum of the day is the sum of its requests"
    );
    assert_eq!(
        seen.requests_total.len(),
        MAX_NAMES + 1,
        "the run's map is bounded the same way"
    );
}
