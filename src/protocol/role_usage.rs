//! The `role_usage` document: what the public inference port counted of the **current local day**,
//! per the name a client sent as `model`, and of the routed switches of that day (T-09L).
//!
//! The body of `GET /gateway/usage`. The port counts the requests it **admitted** (the same rule as
//! [`super::request_telemetry`]: a request it turned away before admission is in no count) under
//! the name the client sent — a **role** name, a key, an alias, a served id, and on a port with
//! `gateway_routing = "loaded"` any name at all — and the switches of
//! the day are the routed switches that **moved an endpoint** (the host's `Switched` answer), with
//! the pair they moved from and to and the name that asked for them. `refused` counts the switches
//! a rule of the port turned away: the dwell (a minimum run time), the per-minute cap and the
//! backoff.
//!
//! The day is the **local** day: the counters roll at the first event of a different local day
//! (the next one, and an earlier one when the clock was stepped back), and at every read, so the
//! figures never mix two days. Nothing here is persisted: a daemon restart
//! starts the day again, as it starts the port's other counters afresh.
//!
//! `requests_total` and `switches.since_start` are the same figures since the port was built, kept
//! beside the day's so a reader can tell a quiet day from a fresh daemon. The window reads the
//! day's keys only (`desktop/ui/src/api/roleUsage.ts`).
//!
//! The keys are the window's contract and the goldens' (`tests/fixtures/protocol/gateway-usage-*.json`):
//! `requests` is a map of the name to the count, and a name with no request is **absent**, never a
//! zero.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What one role name, a key, an alias or a served id costs, of the day and since the start.
pub(crate) type RoleCounts = BTreeMap<String, u64>;

/// The last routed switch of the day: when it landed (wall milliseconds) and between which pairs,
/// with the name of the request that asked for it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LastSwitchDto {
    /// Milliseconds since the epoch, of the moment the switch landed.
    pub at_ms: u64,
    /// The model the endpoint moved **from**; `None` (`null` on the wire) when it ran no launch of
    /// its own, as on a cold start.
    pub from: Option<String>,
    /// The mode that ran there, `None` when the launch ran no mode of its own.
    pub from_mode: Option<String>,
    /// The model the endpoint moved **to**.
    pub to: String,
    /// The mode the switch carried, `None` when the name asked for no mode of its own.
    pub to_mode: Option<String>,
    /// The name the request carried — a role name when a role caused it, the model's own name
    /// when a key, an alias or a served id did.
    pub role: Option<String>,
}

/// The routed switches: of the current local day, and the last one of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SwitchUsageDto {
    /// Switches that landed today.
    pub today: u64,
    /// Switches that landed since the port was built.
    pub since_start: u64,
    /// The last one that landed today; `None` while the day has seen none.
    pub last: Option<LastSwitchDto>,
    /// Switches a rule of the port turned away today: the dwell, the per-minute cap, the backoff.
    pub refused: u64,
    /// The same refusals since the port was built.
    pub refused_since_start: u64,
}

/// The body of `GET /gateway/usage`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct RoleUsageDto {
    /// Requests of the current local day, by the name the client sent as `model`.
    pub requests: RoleCounts,
    /// The same counts since the port was built.
    pub requests_total: RoleCounts,
    /// The routed switches of the day, and the ones since the start.
    pub switches: SwitchUsageDto,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::to_json;

    /// The document of a day that saw two roles, one bare model name, two switches and one refusal.
    fn document() -> RoleUsageDto {
        RoleUsageDto {
            requests: [
                ("orchestrator".to_owned(), 412),
                ("worker".to_owned(), 1284),
                ("aster".to_owned(), 7),
            ]
            .into_iter()
            .collect(),
            requests_total: [("worker".to_owned(), 5000)].into_iter().collect(),
            switches: SwitchUsageDto {
                today: 2,
                since_start: 9,
                last: Some(LastSwitchDto {
                    at_ms: 1_700_000_000_000,
                    from: Some("worker".to_owned()),
                    from_mode: Some("fast".to_owned()),
                    to: "orchestrator".to_owned(),
                    to_mode: None,
                    role: Some("orchestrator".to_owned()),
                }),
                refused: 1,
                refused_since_start: 4,
            },
        }
    }

    #[test]
    fn the_document_writes_the_keys_the_window_reads() {
        let json = to_json(&document());
        for key in [
            "\"requests\"",
            "\"requests_total\"",
            "\"switches\"",
            "\"today\"",
            "\"since_start\"",
            "\"last\"",
            "\"refused\"",
            "\"at_ms\"",
            "\"from\"",
            "\"from_mode\"",
            "\"to\"",
            "\"to_mode\"",
            "\"role\"",
        ] {
            assert!(json.contains(key), "{key} missing from {json}");
        }
        assert!(
            json.contains("\"worker\":1284"),
            "the counts stand under the name: {json}"
        );
    }

    #[test]
    fn a_name_with_no_request_is_absent_never_a_zero() {
        let json = to_json(&RoleUsageDto {
            requests: [("worker".to_owned(), 3)].into_iter().collect(),
            ..RoleUsageDto::default()
        });
        assert!(json.contains("\"requests\":{\"worker\":3}"), "{json}");
    }

    #[test]
    fn every_key_is_optional_so_an_older_document_reads() {
        let read: RoleUsageDto = serde_json::from_str("{}").expect("an empty document reads");
        assert_eq!(read, RoleUsageDto::default());
        assert!(read.requests.is_empty());
        assert_eq!(read.switches.today, 0);
        assert_eq!(read.switches.last, None);
    }

    #[test]
    fn a_document_round_trips_through_its_own_bytes() {
        let json = to_json(&document());
        let read: RoleUsageDto = serde_json::from_str(&json).expect("the document reads back");
        assert_eq!(read, document());
    }

    #[test]
    fn a_last_switch_without_a_mode_or_a_role_keeps_its_keys_as_null() {
        let dto = RoleUsageDto {
            switches: SwitchUsageDto {
                today: 1,
                since_start: 1,
                last: Some(LastSwitchDto {
                    at_ms: 7,
                    from: Some("a".to_owned()),
                    to: "b".to_owned(),
                    ..LastSwitchDto::default()
                }),
                ..SwitchUsageDto::default()
            },
            ..RoleUsageDto::default()
        };
        let json = to_json(&dto);
        assert!(json.contains("\"from_mode\":null"), "{json}");
        assert!(json.contains("\"role\":null"), "{json}");
        assert_eq!(
            serde_json::from_str::<RoleUsageDto>(&json).expect("reads"),
            dto
        );
    }
}
