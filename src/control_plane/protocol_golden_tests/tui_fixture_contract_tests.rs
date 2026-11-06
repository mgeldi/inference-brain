//! The terminal dashboard's fixtures against the daemon's own serialization. The files under
//! `tests/fixtures/tui/` come from `scripts/generate-tui-fixtures.py`, which writes the
//! documents by hand; this test builds a control plane, reads `/dashboard`, `/status` and
//! `/telemetry/history` from it and requires every fixture to have the same keys, at every
//! depth. A field added to the daemon's documents and not to the generator fails here, in the
//! gate, instead of showing up as a column the fixtures never filled.
//!
//! Only keys are compared, never values (the golden files cover those). An object is compared
//! with the object at the same path; an array of objects is compared by the union of its
//! elements' keys, so a field of a model row or an event counts. Where the daemon's own answer
//! has no shape to compare, the path is left alone: a block that is `null` or empty in both
//! the stopped and the running daemon (`recovery`, `lease.resume`, `runtime.slots`), a scalar,
//! and any object whose keys differ between the two. A `null` in one state and an object in
//! the other compares as the object (`startup`). `telemetry` is left out by name: its keys follow what the
//! backend reported, and a control plane over a fake backend has only the unavailable form.
//! This is a known limit: `telemetry` is the largest block the generator writes by hand and
//! nothing here compares it. Feeding a fake backend's metrics through the observer, or
//! serializing a typed telemetry document, would close it.
//! The board is observed through a synthetic NVML sample, so `gpu` has the keys of a real one.

use super::*;
use crate::context_probe::ContextProbeManager;
use crate::http_lite::HttpError;
use crate::platform::gpu::nvml::NvmlSample;
use crate::units::Mib;
use std::collections::BTreeMap;

/// The directory of the fixtures, one JSON document per file.
const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tui");
/// The fixture that stands for a daemon from before some of today's keys, and so may lack them.
const OLD_DAEMON: &str = "old-daemon";
/// The fixture that holds a `/telemetry/history` document, not a dashboard.
const HISTORY: &str = "telemetry-history";
/// Dashboard keys the daemon has in more than one form, of which a test control plane can serve
/// only one: not compared.
const UNOBSERVED: [&str; 1] = ["telemetry"];
/// Dashboard keys a stopped daemon serves as a placeholder (`gpu` says the observation is
/// pending until a model runs): the running daemon's form is the one compared.
const RUNNING_ONLY: [&str; 1] = ["gpu"];
/// Keys the daemon leaves out until it has something to say (`skip_serializing_if`): a fixture
/// may carry them, and the daemon in the test never does. Matched at the end of a path, so they
/// apply to `/status` and to the `status` of `/dashboard` alike.
const OPTIONAL: [&str; 1] = ["startup.progress"];
/// Paths of the dashboard the comparison must reach. If the daemon's answer stops having a
/// shape there, the test would pass without checking anything, so it fails instead.
const COVERED: [&str; 18] = [
    "status.approval",
    "status.startup",
    "status.configuration",
    "status.hibernation",
    "status.hibernation.policy",
    "status.lease",
    "status.transition",
    "runtime.primary",
    "runtime.approval",
    "gpu",
    "gpu.processes",
    "models.models",
    "models.models.performance_history",
    "events.events",
    "configuration",
    "transition",
    "context_probe",
    "models.history_persistence",
];

/// The keys of a JSON document, nested. A `Leaf` is a value without keys to compare; an
/// `Unseen` is a `null` or an empty array, which may still turn out to hold an object in
/// another state of the daemon (`startup` is `null` until a model starts).
#[derive(Clone, Debug, PartialEq)]
enum Shape {
    Leaf,
    Unseen,
    Object(BTreeMap<String, Shape>),
}

impl Shape {
    /// The shape of `value`. An array has the union of the shapes of its objects.
    fn of(value: &Value) -> Self {
        match value {
            Value::Object(map) if !map.is_empty() => Self::Object(
                map.iter()
                    .map(|(key, child)| (key.clone(), Self::of(child)))
                    .collect(),
            ),
            Value::Array(items) => items.iter().map(Self::of).fold(Self::Unseen, Self::union),
            Value::Null => Self::Unseen,
            _ => Self::Leaf,
        }
    }

    /// The keys of both, at every depth.
    fn union(self, other: Self) -> Self {
        match (self, other) {
            (Self::Object(mut keys), Self::Object(more)) => {
                for (key, child) in more {
                    let merged = match keys.remove(&key) {
                        Some(held) => held.union(child),
                        None => child,
                    };
                    keys.insert(key, merged);
                }
                Self::Object(keys)
            }
            (Self::Unseen, other) | (other, Self::Unseen) => other,
            (Self::Leaf, other) | (other, Self::Leaf) => other,
        }
    }

    /// What two observations of the same document agree on: an object with the same keys in
    /// both, down to the first level where they differ.
    fn agreed(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Object(a), Self::Object(b)) if a.keys().eq(b.keys()) => Self::Object(
                a.iter()
                    .map(|(key, child)| (key.clone(), child.agreed(&b[key])))
                    .collect(),
            ),
            (Self::Unseen, other) | (other, Self::Unseen) => other.clone(),
            _ => Self::Leaf,
        }
    }

    /// The same shape with the top-level `key` replaced by `shape`.
    fn with(mut self, key: &str, shape: Self) -> Self {
        if let Self::Object(keys) = &mut self {
            keys.insert(key.to_owned(), shape);
        }
        self
    }

    /// The shape at a dotted path of keys.
    fn at(&self, path: &str) -> Option<&Self> {
        path.split('.').try_fold(self, |shape, key| match shape {
            Self::Object(keys) => keys.get(key),
            Self::Leaf | Self::Unseen => None,
        })
    }

    /// How a fixture's shape differs from the daemon's (`self`), one line per path. A fixture
    /// that `may_lack` keys is allowed to leave the daemon's out, never to add its own.
    fn differences(&self, fixture: &Self, path: &str, may_lack: bool, found: &mut Vec<String>) {
        let (Self::Object(served), Self::Object(held)) = (self, fixture) else {
            return;
        };
        let missing: Vec<_> = served
            .keys()
            .filter(|key| !held.contains_key(*key))
            .collect();
        let extra: Vec<_> = held
            .keys()
            .filter(|key| !served.contains_key(*key) && !is_optional(&join(path, key)))
            .collect();
        let at = if path.is_empty() {
            "the document"
        } else {
            path
        };
        if !missing.is_empty() && !may_lack {
            found.push(format!(
                "{at}: the daemon serializes {missing:?} and the fixture has no such key"
            ));
        }
        if !extra.is_empty() {
            found.push(format!(
                "{at}: the fixture has {extra:?} and the daemon serializes no such key"
            ));
        }
        for (key, child) in served {
            let Some(held_child) = held.get(key) else {
                continue;
            };
            child.differences(held_child, &join(path, key), may_lack, found);
        }
    }
}

/// Whether the daemon may leave out the key at `path`.
fn is_optional(path: &str) -> bool {
    OPTIONAL
        .iter()
        .any(|optional| path == *optional || path.ends_with(&format!(".{optional}")))
}

/// The dotted path of `key` below `path`.
fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// Every fixture, by file stem.
fn fixtures() -> Vec<(String, Value)> {
    let mut found: Vec<(String, Value)> = fs::read_dir(FIXTURE_DIR)
        .expect("the fixture directory")
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .map(|path| {
            let text = fs::read_to_string(&path).unwrap();
            let document = serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()));
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            (stem, document)
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// The shapes of the three documents a control plane serves.
struct DaemonShapes {
    dashboard: Shape,
    status: Shape,
    history: Shape,
}

impl DaemonShapes {
    /// Read from `served`, which also answers `/status` as a route of its own.
    fn read(served: &Served) -> Self {
        let dashboard = served.read("/dashboard");
        let status = served.read("/status");
        assert_eq!(
            Shape::of(&dashboard["status"]),
            Shape::of(&status),
            "/status is the status of /dashboard"
        );
        Self {
            dashboard: Shape::of(&dashboard),
            status: Shape::of(&status),
            history: Shape::of(&served.read("/telemetry/history")),
        }
    }
}

/// An NVML board with every optional reading, at no load.
fn board() -> NvmlSample {
    NvmlSample {
        index: 0,
        name: "Synthetic test GPU".to_owned(),
        gpu_util: 1,
        mem_util: 1,
        mem_total_mib: Mib::from(32_768),
        mem_used_mib: Mib::from(1_024),
        mem_free_mib: Mib::from(31_744),
        temperature_c: 35,
        power_draw_w: 30.0,
        power_limit_w: 200.0,
        graphics_clock_mhz: Some(210),
        memory_clock_mhz: Some(405),
        throttle_mask: Some(0),
        energy_mj: Some(1_000),
        processes: vec![(Pid::from(std::process::id()), Mib::from(512))],
    }
}

/// One observation of `served` over an NVML board and a backend that serves no slots, which
/// fills `gpu` and `context_probe` the way a daemon with a GPU does.
fn observe(served: &Served) {
    let probe = ContextProbeManager::new(served.dir.join("probes"));
    served.plane.observe_with_gpu(
        &served.supervisor,
        &probe,
        Sensors {
            sample_gpu: |model, approval| crate::gpu::nvml_snapshot_dto(board(), model, approval),
            read_energy_mj: || Some(1_000),
            fetch_slots: |_, _| Err(HttpError::Connect("no backend behind the fixture".into())),
        },
    );
}

/// What a stopped and a running daemon serialize alike, which is what a fixture of any state
/// has to match.
fn daemon_shapes() -> DaemonShapes {
    let idle = Served::with_server(READY_SERVER, |_| {});
    observe(&idle);
    let stopped = DaemonShapes::read(&idle);

    let running = Served::with_server(READY_SERVER, |_| {});
    running.supervisor.lock_recover().start_fallback().unwrap();
    running.ready_status();
    observe(&running);
    let started = DaemonShapes::read(&running);

    for (what, stopped, started) in [
        ("dashboard", &stopped.dashboard, &started.dashboard),
        ("status", &stopped.status, &started.status),
        ("history", &stopped.history, &started.history),
    ] {
        let (Shape::Object(before), Shape::Object(after)) = (stopped, started) else {
            panic!("the {what} document has keys");
        };
        assert!(
            before.keys().eq(after.keys()),
            "a model starting changes the top-level keys of the {what}"
        );
    }
    let mut dashboard = stopped.dashboard.agreed(&started.dashboard);
    for key in RUNNING_ONLY {
        dashboard = dashboard.with(
            key,
            started.dashboard.at(key).cloned().unwrap_or(Shape::Leaf),
        );
    }
    for key in UNOBSERVED {
        dashboard = dashboard.with(key, Shape::Leaf);
    }
    DaemonShapes {
        dashboard,
        status: stopped.status.agreed(&started.status),
        history: stopped.history.agreed(&started.history),
    }
}

#[test]
fn tui_fixtures_have_the_key_sets_the_daemon_serializes() {
    let daemon = daemon_shapes();
    for path in COVERED {
        assert!(
            matches!(daemon.dashboard.at(path), Some(Shape::Object(_))),
            "the daemon's dashboard has no comparable shape at `{path}`: the contract no longer reaches it"
        );
    }
    let fixtures = fixtures();
    assert!(
        fixtures.len() >= 12,
        "the directory holds the dashboard fixtures, found {}",
        fixtures.len()
    );

    let mut problems = Vec::new();
    let mut old_daemon_lacks_a_key = false;
    for (name, document) in &fixtures {
        let old = name == OLD_DAEMON;
        let mut compare = |what: &str, served: &Shape, fixture: &Value| {
            let mut found = Vec::new();
            served.differences(&Shape::of(fixture), "", old, &mut found);
            problems.extend(
                found
                    .into_iter()
                    .map(|line| format!("{name}.json, {what}, {line}")),
            );
        };
        if name == HISTORY {
            compare("telemetry history", &daemon.history, document);
        } else {
            compare("dashboard", &daemon.dashboard, document);
            compare("status", &daemon.status, &document["status"]);
        }
        if old {
            let mut strict = Vec::new();
            daemon
                .dashboard
                .differences(&Shape::of(document), "", false, &mut strict);
            old_daemon_lacks_a_key = !strict.is_empty();
        }
    }

    assert!(
        problems.is_empty(),
        "update scripts/generate-tui-fixtures.py and regenerate tests/fixtures/tui:\n{}",
        problems.join("\n")
    );
    assert!(
        old_daemon_lacks_a_key,
        "{OLD_DAEMON}.json has every key of today's daemon, so it no longer stands for an old one"
    );
}

#[test]
fn a_shape_compares_nested_objects_and_the_elements_of_arrays() {
    let served = Shape::of(&json!({
        "gpu": {"name": null, "processes": [{"pid": 1, "name": "x"}]},
        "rows": [{"key": "a"}, {"key": "b", "extra": 1}],
        "none": null,
        "empty": [],
    }));
    let fixture_with = |document: Value, may_lack: bool| {
        let mut found = Vec::new();
        served.differences(&Shape::of(&document), "", may_lack, &mut found);
        found
    };
    let complete = json!({
        "gpu": {"name": "g", "processes": [{"pid": 2}, {"name": "y"}]},
        "rows": [{"key": "c", "extra": 2}],
        "none": {"anything": 1},
        "empty": [{"anything": 1}],
    });

    assert!(fixture_with(complete.clone(), false).is_empty());

    let mut nested = complete.clone();
    nested["gpu"]["processes"] = json!([{"pid": 2}]);
    assert_eq!(
        fixture_with(nested.clone(), false),
        ["gpu.processes: the daemon serializes [\"name\"] and the fixture has no such key"]
    );
    assert!(
        fixture_with(nested, true).is_empty(),
        "an old daemon may lack a key"
    );

    let mut added = complete;
    added["gpu"]["power"] = json!(1);
    added["rows"] = json!([{"key": "c", "extra": 2, "invented": true}]);
    let found = fixture_with(added, true);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].starts_with("gpu: the fixture has [\"power\"]"),
        "{found:?}"
    );
    assert!(
        found[1].starts_with("rows: the fixture has [\"invented\"]"),
        "{found:?}"
    );

    assert!(is_optional("status.startup.progress") && is_optional("startup.progress"));
    assert!(!is_optional("startup.progressive") && !is_optional("startup"));
}
