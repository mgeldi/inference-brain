//! The revision of the model list covers every field of a row.
//!
//! The desktop shell sends the model list to its window only when `models_revision` moves (`desktop/
//! src-tauri/src/sent.rs`), the terminal UI and the shell's own poller hold the list back from the
//! daemon by the same number, and the window shows a row for as long as the number says it is the
//! list it has. So a field of a row that changes **without** the revision moving is a screen that
//! keeps showing the old value, and the walk here is the check that there is none: it names the
//! source of every key of a row on the wire ([`FIELDS`]), changes each source in a running daemon
//! one at a time, and requires that the list and its revision move together. The list is built
//! only when [`ListingKey`] changes and its revision moves exactly when the built bytes do, so the
//! two directions are one rule: **the revision moves if and only if a field of a row moved**.
//!
//! The walk has three parts. The table says where each field comes from; the steps change a
//! catalog row, the files under it and the launch that runs, and list the fields each step is
//! expected to move; the last test requires that between them the steps moved every field of the
//! table, so a field added to a row fails here until it has a source and a step that moves it. Two
//! kinds of field are not in the supervisor's list and are walked where they are written: `fit`
//! and the electricity rate inside `performance_history` are the control plane's, counted by the
//! ledgers of `control_plane::model_fit` and `control_plane::energy` (their tests walk the parts of
//! `fit`, and a price).
//!
//! `fit_machine`, the card the verdicts were judged against, is the one part of the list the
//! revision deliberately does not cover: it moves with every MiB of free memory and the dashboard
//! serves it beside `gpu` (`DASHBOARD_FIELDS`), outside the list a client holds back.

use super::model_rows::{args, catalog_daemon, model_mut, rows_of};
use super::projector_rows::{KEY, dense_model, write_model};
use super::*;
use crate::config::{Config, ModelArchive, ModelSource};
use crate::launch::LaunchRequest;
use crate::protocol::models::{ModelRowDto, ModelsDto};
use crate::telemetry::EventKind;
use crate::testkit::Gguf;
use crate::units::Port;
use serde_json::Value;
use std::collections::BTreeSet;

/// Where the value of a row's field comes from: what changes it, and so what moves the revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// The catalog (the row, and the settings and runtimes it reads): `config_generation`.
    Catalog,
    /// The weights and the backend program on disk, read through the availability window of the
    /// host's clock: `availability_epoch`.
    Disk,
    /// What was measured of the model and what the history says of itself: `history_revision`, the
    /// persistence view and the history error of the key.
    History,
    /// The launch that runs, with its process generation: the `running` part of the key.
    Launch,
    /// Written by the control plane at every publish, outside the cached list: the ledgers of the
    /// verdict and the rate move the revision the dashboard serves.
    Plane,
}

use Source::{Catalog, Disk, History, Launch, Plane};

/// Every key a row has on the wire, and where its value comes from. A key can have a second
/// source (the vision word follows the launch that runs, the estimate follows the weights on disk);
/// the table names the one that decides it, and the steps below move both.
const FIELDS: &[(&str, Source)] = &[
    ("key", Catalog),
    ("display_name", Catalog),
    ("file", Catalog),
    ("model_ref", Catalog),
    ("alias", Catalog),
    ("purpose", Catalog),
    ("context", Catalog),
    ("parallel_slots", Catalog),
    ("slot_context", Catalog),
    ("effective_slots", Catalog),
    ("slot_policy", Catalog),
    ("quant", Catalog),
    ("kv", Catalog),
    ("backend", Catalog),
    ("backend_kind", Catalog),
    ("engine_family", Catalog),
    ("backend_runtime", Catalog),
    ("backend_program", Catalog),
    ("prompt_cache_enabled", Catalog),
    ("hint", Catalog),
    ("traits", Catalog),
    ("capabilities", Catalog),
    ("vision", Launch),
    ("routing_status", Catalog),
    ("preferred_roles", Catalog),
    ("task_horizons", Catalog),
    ("architecture", Catalog),
    ("active_parameters_b", Catalog),
    ("total_parameters_b", Disk),
    ("speed_tier", Catalog),
    ("availability", Disk),
    ("available", Disk),
    ("archived_at", Catalog),
    ("freed_bytes", Catalog),
    ("source", Catalog),
    ("artifact_available", Disk),
    ("backend_executable", Disk),
    ("local_path", Catalog),
    ("artifact_bytes", Disk),
    ("offloads_weights", Catalog),
    ("vram_estimate_mib", Disk),
    ("fit", Plane),
    ("runtime_mode_profile", Catalog),
    ("performance_history", History),
];

/// The keys a row leaves out of its document while they are empty (`skip_serializing_if`): a row
/// of `ModelRowDto::default()` does not show them, and the serialization of the default row is how
/// the table is held to the type.
const KEYS_LEFT_OUT_WHEN_EMPTY: &[&str] =
    &["total_parameters_b", "archived_at", "freed_bytes", "source"];

/// The keys of the list beside its rows, and where they come from. `fit_machine` is the one the
/// revision does not cover on purpose (see the header): the cached list holds `null` there, the
/// plane writes it at every publish, and the dashboard serves it beside `gpu`.
const LIST_FIELDS: &[(&str, Source)] = &[
    ("default_model", Catalog),
    ("history_persistence", History),
    ("models", Catalog),
    ("roles", Catalog),
    ("fit_machine", Plane),
];

#[test]
fn every_key_of_a_row_on_the_wire_has_a_source_in_the_table() {
    let row = serde_json::to_value(ModelRowDto::default()).expect("a row is JSON");
    let mut written: BTreeSet<&str> = row
        .as_object()
        .expect("a row is an object")
        .keys()
        .map(String::as_str)
        .collect();
    written.extend(KEYS_LEFT_OUT_WHEN_EMPTY);
    let table: BTreeSet<&str> = FIELDS.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        written, table,
        "a field of `ModelRowDto` has no source in FIELDS (or the table names one the row no \
         longer has): add it with the source that changes it, and a step below that moves it"
    );
    assert_eq!(table.len(), FIELDS.len(), "a key is in the table twice");

    let list = serde_json::to_value(ModelsDto::default()).expect("a list is JSON");
    let written: BTreeSet<&str> = list
        .as_object()
        .expect("a list is an object")
        .keys()
        .map(String::as_str)
        .collect();
    let table: BTreeSet<&str> = LIST_FIELDS.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        written, table,
        "a key of the list beside its rows has no source in LIST_FIELDS"
    );
}

/// What one step is expected to have moved, and the change that moves it.
struct Step {
    name: &'static str,
    /// The fields of the row `row` the change is expected to move, at the least.
    moves: &'static [&'static str],
    row: &'static str,
    apply: fn(&mut Supervisor, &TempDir),
}

/// The catalog of `daemon`, edited and installed.
fn edit_catalog(daemon: &mut Supervisor, edit: impl FnOnce(&mut Config)) {
    let mut config = daemon.config.clone();
    edit(&mut config);
    daemon
        .replace_config(config)
        .expect("an idle daemon takes a catalog");
}

/// The path of the weights of `KEY`.
fn weights_of(daemon: &Supervisor) -> PathBuf {
    let model = daemon.config.model(KEY).expect("the fixture has the model");
    daemon.config.settings.model_dir.join(&model.file)
}

/// The steps that change the catalog: one key of the row each, and then the keys that decide the
/// launch (its slots, its reader, its offload), the engine, the settings it reads and the row's
/// own origin and archive.
fn catalog_steps() -> Vec<Step> {
    macro_rules! set {
        ($name:literal, $field:ident, $value:expr) => {
            Step {
                name: concat!("the catalog row's ", $name),
                moves: &[$name],
                row: KEY,
                apply: |daemon, _| {
                    edit_catalog(daemon, |config| model_mut(config, KEY).$field = $value);
                },
            }
        };
    }
    vec![
        set!("display_name", display_name, "Renamed".to_owned()),
        set!("alias", alias, "llama-test,second-name".to_owned()),
        set!("purpose", purpose, "another purpose".to_owned()),
        set!("context", context, 65_536),
        set!("quant", quant, "Q8".to_owned()),
        set!("kv", kv, "K=f16,V=f16".to_owned()),
        set!("hint", hint, "another hint".to_owned()),
        set!("traits", traits, vec!["fast".to_owned()]),
        set!("capabilities", capabilities, vec!["coding".to_owned()]),
        set!("routing_status", routing_status, "qualified".to_owned()),
        set!("preferred_roles", preferred_roles, vec!["scout".to_owned()]),
        set!("task_horizons", task_horizons, vec!["short".to_owned()]),
        set!("architecture", architecture, "moe".to_owned()),
        set!("active_parameters_b", active_parameters_b, Some(3)),
        set!("speed_tier", speed_tier, "fast".to_owned()),
        set!("model_ref", model_ref, Some("example/other".to_owned())),
        set!("file", file, "renamed.gguf".to_owned()),
        set!("runtime_mode_profile", runtime_mode_profile, None),
        Step {
            name: "the slots the row's launch states",
            moves: &[
                "parallel_slots",
                "effective_slots",
                "slot_context",
                "slot_policy",
            ],
            row: KEY,
            apply: |daemon, _| {
                edit_catalog(daemon, |config| {
                    model_mut(config, KEY).args = args(&["--parallel", "2", "-c", "65536"]);
                });
            },
        },
        Step {
            name: "the layers the launch keeps off the card",
            moves: &["offloads_weights"],
            row: KEY,
            apply: |daemon, _| {
                edit_catalog(daemon, |config| {
                    model_mut(config, KEY).args = args(&["-ngl", "20", "-fit", "off"]);
                });
            },
        },
        Step {
            name: "the reader the row names",
            moves: &["vision"],
            row: KEY,
            apply: |daemon, _| {
                edit_catalog(daemon, |config| {
                    model_mut(config, KEY).mmproj = Some("vision/mmproj.gguf".to_owned());
                });
            },
        },
        Step {
            name: "the program of the backend",
            moves: &["backend_program"],
            row: KEY,
            apply: |daemon, temp| {
                let program = temp.join("backend/server");
                fs::create_dir_all(program.parent().expect("a folder")).expect("the folder");
                write_fake_server(&program, "#!/usr/bin/env bash\nexit 0\n");
                edit_catalog(daemon, |config| {
                    for backend in config.backends.values_mut() {
                        backend.replace_with_declared_program(program.clone());
                    }
                });
            },
        },
        Step {
            name: "the program of the backend gone from disk",
            moves: &["backend_executable", "availability", "available"],
            row: "ninfer-test",
            apply: |daemon, temp| {
                fs::remove_file(temp.join("backend/server")).expect("remove the program");
                daemon.expire_availability_for_test();
            },
        },
        Step {
            name: "the engine of the row",
            moves: &[
                "backend_kind",
                "engine_family",
                "backend",
                "backend_runtime",
            ],
            row: "ninfer-test",
            apply: |daemon, _| {
                edit_catalog(daemon, |config| {
                    let model = model_mut(config, "ninfer-test");
                    model.backend_kind = crate::backend_kind::BackendKind::LlamaCpp;
                    model.backend = "llama-cpp".to_owned();
                    model.backend_runtime = "llama-cpp".to_owned();
                });
            },
        },
        Step {
            name: "the prompt cache of the settings",
            moves: &["prompt_cache_enabled"],
            row: KEY,
            apply: |daemon, _| {
                edit_catalog(daemon, |config| {
                    config.settings.prompt_cache = !config.settings.prompt_cache;
                });
            },
        },
        Step {
            name: "the origin a download recorded",
            moves: &["source"],
            row: KEY,
            apply: |daemon, _| {
                edit_catalog(daemon, |config| {
                    model_mut(config, KEY).source = Some(ModelSource {
                        repo: "owner/name".to_owned(),
                        revision: None,
                        files: vec!["test.gguf".to_owned()],
                        sha256: Vec::new(),
                    });
                });
            },
        },
        Step {
            name: "the archive of the row",
            moves: &["archived_at", "freed_bytes", "availability"],
            row: KEY,
            apply: |daemon, _| {
                edit_catalog(daemon, |config| {
                    model_mut(config, KEY).archive = Some(ModelArchive {
                        archived_at: "2026-11-04T09:12:31Z".to_owned(),
                        freed_bytes: 5,
                    });
                });
            },
        },
        Step {
            name: "the default model and the roles of the catalog",
            moves: &["default_model", "roles"],
            row: KEY,
            apply: |daemon, _| {
                edit_catalog(daemon, |config| {
                    config.settings.default_model = "ninfer-test".to_owned();
                    config.roles.insert(
                        "reader".to_owned(),
                        crate::config::Role {
                            name: "reader".to_owned(),
                            model: KEY.to_owned(),
                            mode: None,
                        },
                    );
                });
            },
        },
        Step {
            name: "a row added to the catalog",
            moves: &["key"],
            row: "added-test",
            apply: |daemon, _| {
                edit_catalog(daemon, |config| {
                    let mut added = model_mut(config, "ninfer-test").clone();
                    added.key = "added-test".to_owned();
                    added.alias = "added-test".to_owned();
                    config.models.push(added);
                });
            },
        },
    ]
}

/// The steps that change the files under the catalog, which the list reads through the
/// availability window (the test says the window is over before it looks).
fn disk_steps() -> Vec<Step> {
    vec![
        Step {
            name: "the size of the weights on disk",
            moves: &["artifact_bytes", "vram_estimate_mib"],
            row: KEY,
            apply: |daemon, _| {
                let file = fs::OpenOptions::new()
                    .write(true)
                    .open(weights_of(daemon))
                    .expect("the weights are there");
                file.set_len(2_048 * 1_048_576).expect("size the weights");
            },
        },
        Step {
            name: "the parameters the file's own header states",
            moves: &["total_parameters_b"],
            row: KEY,
            apply: |daemon, _| {
                let header = Gguf::new()
                    .string("general.architecture", "moeexample")
                    .string("general.size_label", "35B-A3B")
                    .tensor("blk.0.ffn.weight", &[1_024, 34 * 1_000_000], 1, 0)
                    .bytes();
                write_model(daemon, &header, 2_048);
            },
        },
        Step {
            name: "the cache dimensions the file's own header states",
            moves: &["vram_estimate_mib"],
            row: KEY,
            apply: |daemon, _| write_model(daemon, &dense_model(32), 2_048),
        },
        Step {
            name: "the weights gone from disk",
            moves: &[
                "available",
                "artifact_available",
                "availability",
                "artifact_bytes",
            ],
            row: KEY,
            apply: |daemon, _| fs::remove_file(weights_of(daemon)).expect("remove the weights"),
        },
        Step {
            name: "the weights back on disk",
            moves: &[
                "available",
                "artifact_available",
                "availability",
                "artifact_bytes",
            ],
            row: KEY,
            apply: |daemon, _| write_model(daemon, &dense_model(32), 2_048),
        },
    ]
}

/// The names of the keys the two documents of a row differ in.
fn differing_keys(was: &Value, now: &Value) -> BTreeSet<String> {
    let names: BTreeSet<&String> = was
        .as_object()
        .into_iter()
        .chain(now.as_object())
        .flat_map(|row| row.keys())
        .collect();
    names
        .into_iter()
        .filter(|name| was.get(*name) != now.get(*name))
        .cloned()
        .collect()
}

/// The fields of the rows of `before` and `after` that differ, as `(row key, field)`; a row that
/// only one of them has differs in its `key`.
fn moved(before: &[Value], after: &[Value]) -> BTreeSet<(String, String)> {
    let by_key = |rows: &[Value]| {
        rows.iter()
            .map(|row| {
                (
                    row["key"].as_str().unwrap_or_default().to_owned(),
                    row.clone(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let (before, after) = (by_key(before), by_key(after));
    let mut moved = BTreeSet::new();
    for key in before.keys().chain(after.keys()) {
        let fields = match (before.get(key), after.get(key)) {
            (Some(was), Some(now)) => differing_keys(was, now),
            _ => BTreeSet::from(["key".to_owned()]),
        };
        moved.extend(fields.into_iter().map(|field| (key.clone(), field)));
    }
    moved
}

/// The keys of the list beside its rows whose value differs between two documents of the list.
fn list_level_moved(before: &str, after: &str) -> BTreeSet<String> {
    let read = |text: &str| -> serde_json::Map<String, Value> {
        match serde_json::from_str(text) {
            Ok(Value::Object(list)) => list,
            other => panic!("the list is an object: {other:?}"),
        }
    };
    let (before, after) = (read(before), read(after));
    before
        .keys()
        .chain(after.keys())
        .filter(|name| name.as_str() != "models" && before.get(*name) != after.get(*name))
        .cloned()
        .collect()
}

/// Runs `step` on `daemon` and checks the rule: the list moved the fields the step names (at the
/// least), and the revision moved because the list did. Returns the names of the fields that moved,
/// the row's and the list's own.
fn walk_step(daemon: &mut Supervisor, temp: &TempDir, step: &Step) -> BTreeSet<String> {
    let before_rows = rows_of(daemon);
    let before_list = daemon.models_json();
    let before = daemon.models_revision();

    (step.apply)(daemon, temp);
    daemon.expire_availability_for_test();

    let after_rows = rows_of(daemon);
    let after = daemon.models_revision();
    let changed = moved(&before_rows, &after_rows);
    let beside = list_level_moved(&before_list, &daemon.models_json());
    let mut names: BTreeSet<String> = changed.iter().map(|(_, name)| name.clone()).collect();
    names.extend(beside.iter().cloned());
    for field in step.moves {
        let of_the_list = LIST_FIELDS.iter().any(|(name, _)| name == field);
        assert!(
            if of_the_list {
                beside.contains(*field)
            } else {
                changed.contains(&(step.row.to_owned(), (*field).to_owned()))
            },
            "{}: `{field}` of {} did not move (moved: {changed:?}, beside the rows: {beside:?})",
            step.name,
            step.row
        );
    }
    assert_eq!(
        daemon.models_json() != before_list,
        after != before,
        "{}: the revision moves if and only if the list does ({before} -> {after})",
        step.name
    );
    assert!(
        after > before,
        "{}: the list moved ({changed:?}, {beside:?}) and the revision stayed {before}",
        step.name
    );
    names
}

#[test]
fn every_field_of_the_cached_list_is_moved_by_a_step_and_each_step_moves_the_revision() {
    let temp = TempDir::new("supervisor-walk");
    let mut daemon = catalog_daemon(&temp, |config| {
        // The rows' launches state their layers, so a step that changes the weights moves the
        // estimate (a row that leaves them to the engine's fit has none to move)
        model_mut(config, KEY).args = args(&["-ngl", "99", "-fit", "off"]);
        let reader = config.settings.model_dir.join("vision/mmproj.gguf");
        fs::create_dir_all(reader.parent().expect("a folder")).expect("the folder");
        fs::write(reader, "").expect("the reader file");
    });
    let mut walked = BTreeSet::new();
    for step in disk_steps().iter().chain(catalog_steps().iter()) {
        walked.extend(walk_step(&mut daemon, &temp, step));
    }

    // `fit` is the plane's and has its own walk (`control_plane::model_fit_ledger_tests`) and the
    // history's keys are walked with a launch, below; every other key of the tables is the cached
    // list's, and a step above moves it
    let table: BTreeSet<String> = FIELDS
        .iter()
        .chain(LIST_FIELDS.iter().filter(|(name, _)| *name != "models"))
        .filter(|(_, source)| *source != Plane && *source != History)
        .map(|(name, _)| (*name).to_owned())
        .collect();
    let never: BTreeSet<&String> = table.difference(&walked).collect();
    assert!(
        never.is_empty(),
        "no step moved {never:?}: a field the walk never moves is a field nothing proves the \
         revision covers"
    );
}

#[test]
fn a_rebuild_that_changes_no_field_leaves_the_revision_where_it_was() {
    let temp = TempDir::new("supervisor-walk");
    let daemon = catalog_daemon(&temp, |_| {});
    let before = daemon.models_revision();
    let list = daemon.models_json();
    for _ in 0..3 {
        daemon.expire_availability_for_test();
        daemon.performance.model_history().bump_revision_for_test();
        assert_eq!(daemon.models_json(), list);
    }
    assert_eq!(
        daemon.models_revision(),
        before,
        "a client that holds the list is not sent it again for a rebuild that wrote the same bytes"
    );
}

/// A daemon over the supervisor fixture whose backend is a fake server that logs each launch.
fn running_daemon(temp: &TempDir) -> (Supervisor, PathBuf) {
    let log = temp.join("fake.log");
    let config = config_with_fake_server(temp, &ready_script(&log));
    (Supervisor::new(config, None), log)
}

/// One telemetry observation with tokens in it: the history gains a sample.
fn record_one_sample(supervisor: &mut Supervisor) {
    let PerformanceObservationStart::Observe(request) = supervisor.begin_performance_observation()
    else {
        panic!("running telemetry observation");
    };
    supervisor.complete_performance_observation(request.observe(|_, _| {
        Ok("llamacpp:prompt_tokens_total 10\nllamacpp:prompt_seconds_total 1\nllamacpp:tokens_predicted_total 5\nllamacpp:tokens_predicted_seconds_total 1\n".to_string())
    }));
}

#[test]
fn the_launch_and_what_is_measured_of_it_move_the_revision_of_the_rows_they_change() {
    let temp = TempDir::new("supervisor-walk");
    let (mut daemon, log) = running_daemon(&temp);
    let key = daemon
        .config
        .model(&daemon.config.settings.default_model)
        .expect("the catalog names its default model")
        .key
        .clone();
    let row = |daemon: &Supervisor| -> Value {
        rows_of(daemon)
            .into_iter()
            .find(|row| row["key"] == key.as_str())
            .expect("the daemon lists its default model")
    };
    let idle = row(&daemon);
    let r0 = daemon.models_revision();

    // the launch that runs: the speed profile is the running one
    daemon.start_fallback().expect("the fake backend starts");
    wait_for_file_contains(&log, "fake");
    let running = row(&daemon);
    assert_ne!(
        running["performance_history"], idle["performance_history"],
        "the row of the model that runs has the profile that runs"
    );
    let r1 = daemon.models_revision();
    assert!(r1 > r0, "a launch is a change of the list ({r0} -> {r1})");

    // what was measured under it, and the history that is now not yet written to disk
    let persistence = |daemon: &Supervisor| -> Value {
        serde_json::from_str::<Value>(&daemon.models_json()).expect("the list is JSON")
            ["history_persistence"]
            .clone()
    };
    let saved = persistence(&daemon);
    record_one_sample(&mut daemon);
    assert_ne!(
        persistence(&daemon),
        saved,
        "the list says the history is dirty now"
    );
    let measured = row(&daemon);
    assert_ne!(
        measured["performance_history"],
        running["performance_history"]
    );
    let r2 = daemon.models_revision();
    assert!(
        r2 > r1,
        "a recorded sample is a change of the list ({r1} -> {r2})"
    );

    // the history that cannot be kept
    daemon
        .performance
        .set_history_error(HistoryError::CounterOverflow(Counter::Sessions).into());
    assert_eq!(row(&daemon)["performance_history"]["status"], "unavailable");
    let r3 = daemon.models_revision();
    assert!(
        r3 > r2,
        "a history error is a change of the list ({r2} -> {r3})"
    );

    // the model stopped
    daemon.shutdown();
    assert!(
        daemon.models_revision() > r3,
        "a stop is a change of the list"
    );
}

#[test]
fn a_launch_that_adds_the_reader_the_row_does_not_have_moves_the_revision() {
    let temp = TempDir::new("supervisor-walk");
    let (mut daemon, log) = running_daemon(&temp);
    let plain = "dense-test";
    let vision_of = |daemon: &Supervisor| {
        rows_of(daemon)
            .into_iter()
            .find(|row| row["key"] == plain)
            .expect("the fixture lists the model")["vision"]
            .clone()
    };
    assert_eq!(vision_of(&daemon), false, "the row's default has no reader");
    let r0 = daemon.models_revision();

    let reader = temp.join("models/vision/mmproj.gguf").display().to_string();
    let preset = daemon.config.settings.default_preset.clone();
    daemon
        .switch(
            LaunchRequest {
                model: plain.to_owned(),
                preset,
                port: Some(Port::from(0)),
                extra_args: vec!["--mmproj".to_owned(), reader],
            },
            EventKind::Switched,
        )
        .expect("the fake backend starts");
    wait_for_file_contains(&log, "fake");

    assert_eq!(
        vision_of(&daemon),
        true,
        "the launch that runs loads a reader"
    );
    assert!(
        daemon.models_revision() > r0,
        "the list says it, so the revision moves with it"
    );
    daemon.shutdown();
}
