//! `ib import-history` on synthetic catalogs and histories, in temporary directories: the profile
//! ids it derives, what a dry run and a real run write, and what it refuses. The catalogs name
//! runtimes and weights that do not exist: the command needs neither.
use super::*;
use crate::backend_kind::knobs::Knob;
use crate::config::parse_config;
use crate::launch::plan::LaunchPlan;
use crate::launcher::identity::identity_diff;
use crate::model_history::{ModelHistory, PersistenceStatus};
use crate::testkit::{TempDir, isolate_cache_dirs, toml_path};
use serde_json::{Value, json};

/// A schema 1 catalog: two rows that launch, and one whose arguments the adapter refuses (it
/// owns the port). The runtimes and the weights are not there.
fn catalog_text(temp: &TempDir) -> String {
    let mut text = format!(
        "[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\ndefault_port = 18081\n\
         model_dir = {}\nprompt_cache = false\n\n\
         [backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = {}\n\n\
         [backends.freetoken]\nkind = \"freetoken\"\nprogram = {}\n\n\
         [backends.strata]\nkind = \"strata\"\nprogram = {}\nruntime_dir = {}\n\n\
         [presets.balanced]\nargs = []\n\n",
        toml_path(&temp.join("models")),
        toml_path(&temp.join("runtime/server")),
        toml_path(&temp.join("runtime/other")),
        toml_path(&temp.join("runtime/strata-engine")),
        toml_path(&temp.join("runtime/strata")),
    );
    for (key, backend, args) in [
        ("alpha", "llama-cpp", "[\"-c\", \"4096\"]"),
        (
            "beta",
            "llama-cpp",
            "[\"-c\", \"8192\", \"-ctk\", \"q8_0\"]",
        ),
        ("gamma", "freetoken", "[\"--port\", \"9\"]"),
    ] {
        let projector = if key == "beta" {
            "mmproj = \"beta-projector.gguf\"\n"
        } else {
            ""
        };
        text.push_str(&format!(
            "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\n{projector}alias = \"{key}\"\npurpose = \"test\"\n\
             context = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"{backend}\"\n\
             backend_kind = \"{backend}\"\nhint = \"test\"\nargs = {args}\n\n"
        ));
    }
    text.push_str(&strata_row(temp));
    text
}

/// A Strata row whose catalog entry names a projector. The launch carries no projector option
/// (Strata passes one only for a vision launch), so nothing in its command names the file.
fn strata_row(temp: &TempDir) -> String {
    let models = temp.join("models");
    format!(
        "[[models]]\nkey = \"delta\"\nfile = \"delta.gguf\"\nmmproj = \"delta-projector.gguf\"\n\
         alias = \"delta\"\npurpose = \"test\"\ncontext = 4096\nquant = \"backend-defined\"\n\
         kv = \"int8\"\nbackend = \"Strata\"\nbackend_kind = \"strata\"\nbackend_runtime = \"strata\"\n\
         hint = \"test\"\nargs = [\"--pack\", {}, \"--mtp\", {}, \"--kv\", \"int8\"]\n\n",
        toml_path(&models.join("delta-pack")),
        toml_path(&models.join("delta-mtp")),
    )
}

fn config(temp: &TempDir) -> Config {
    let mut config = parse_config(&catalog_text(temp)).unwrap();
    isolate_cache_dirs(&mut config, temp);
    config
}

fn places(temp: &TempDir) -> Places {
    Places {
        log_dir: temp.join("state/logs"),
        socket: temp.join("run/control.sock"),
    }
}

fn launch_of<'a>(launches: &'a [CurrentLaunch], model: &str) -> &'a CurrentLaunch {
    launches
        .iter()
        .find(|launch| launch.model == model)
        .unwrap()
}

fn stored(model: &str, id: char, label: &str, sessions: u64) -> Value {
    json!({
        "model": model,
        "profile_id": id.to_string().repeat(32),
        "label": label,
        "prompt_tokens": 100 * sessions,
        "decode_tokens": 50 * sessions,
        "prompt_seconds": 2.0 * sessions as f64,
        "decode_seconds": 4.0 * sessions as f64,
        "sessions": sessions,
        "last_used_ms": 1_000 + sessions,
        "peak_vram_mib": 700 + sessions,
        "electricity": {
            "gpu": {"energy_j": 0.5, "output_tokens": 10, "requests": 1, "approximate_requests": 0},
            "system": {"energy_j": 0.75, "output_tokens": 8, "requests": 1, "approximate_requests": 0},
            "reported_output_tokens": 12,
            "observed_requests": 2
        }
    })
}

/// A history file: three ids of alpha's launch, one of beta's and one beta under another label,
/// a row with no launch, and a model the catalog does not have.
fn write_history(temp: &TempDir, launches: &[CurrentLaunch]) -> std::path::PathBuf {
    let alpha = &launch_of(launches, "alpha").label;
    let beta = &launch_of(launches, "beta").label;
    let document = json!({
        "schema_version": 1,
        "saved_at_ms": 1_700_000_000_000_u64,
        "profiles": [
            stored("alpha", '1', alpha, 1),
            stored("alpha", '2', alpha, 2),
            stored("alpha", '3', alpha, 3),
            stored("beta", '4', beta, 4),
            stored("beta", '5', "engine · another launch", 5),
            stored("gamma", '6', "engine · old launch", 6),
            stored("retired", '7', "engine · old launch", 7),
        ]
    });
    temp.write("old/history.json", document.to_string().as_bytes())
}

fn id_of(digit: char) -> String {
    digit.to_string().repeat(32)
}

fn plan(source: &std::path::Path, dry_run: bool) -> Plan {
    Plan {
        source: source.to_path_buf(),
        dry_run,
    }
}

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(ToString::to_string).collect()
}

#[test]
fn a_row_without_a_projector_has_the_profile_id_that_profile_set_prints() {
    let temp = TempDir::new("import-ids");
    let config = config(&temp);
    let found = current_launches(&config);
    let request = LaunchRequest {
        model: "alpha".to_owned(),
        preset: config.settings.default_preset.clone(),
        port: None,
        extra_args: Vec::new(),
    };
    let plan = preview(&config, &request).unwrap();
    let printed = identity_diff((&config, &plan), (&config, &plan))
        .unwrap()
        .profile
        .0;
    assert_eq!(launch_of(&found.launches, "alpha").profile_id, printed);
}

#[test]
fn the_profile_of_a_row_hashes_the_projector_the_catalog_names() {
    let temp = TempDir::new("import-projector");
    let config = config(&temp);
    let with = current_launches(&config);
    let mut bare = config;
    bare.models.iter_mut().for_each(|model| model.mmproj = None);
    let without = current_launches(&bare);
    assert_eq!(
        launch_of(&with.launches, "alpha"),
        launch_of(&without.launches, "alpha")
    );
    assert_ne!(
        launch_of(&with.launches, "beta").profile_id,
        launch_of(&without.launches, "beta").profile_id
    );
}

/// The id as the weights and the projector are read off the launch command: the projector option
/// of the engine's knobs (only llama.cpp has one), and the model the arguments name. That is how
/// `ib profile set` and the desktop preview worked out the id before they asked the daemon's
/// function, and a Strata launch names no projector.
fn id_read_off_the_command(plan: &LaunchPlan) -> String {
    let artifact = plan.facts().model_artifact.as_deref().unwrap_or_default();
    let projector = plan
        .knobs()
        .readings
        .iter()
        .find(|reading| (reading.knob, reading.field) == (Knob::Vision, "projector"))
        .map(|reading| std::path::PathBuf::from(&reading.value));
    plan.profile_identity(std::path::Path::new(artifact), projector.as_deref())
        .id
}

#[test]
fn a_strata_row_with_a_projector_is_filed_under_the_catalogs_projector_not_the_commands() {
    let temp = TempDir::new("import-strata-projector");
    let config = config(&temp);
    let request = LaunchRequest {
        model: "delta".to_owned(),
        preset: config.settings.default_preset.clone(),
        port: None,
        extra_args: Vec::new(),
    };
    let plan = preview(&config, &request).unwrap();
    assert!(
        !plan
            .built()
            .args
            .iter()
            .any(|argument| argument == "--mmproj"),
        "the launch does not carry the projector: {:?}",
        plan.built().args
    );
    let launch = current_launches(&config)
        .launches
        .into_iter()
        .find(|l| l.model == "delta")
        .unwrap();

    // What an import keyed by the command would write: not what the daemon reads.
    assert_ne!(launch.profile_id, id_read_off_the_command(&plan));
    // The projector of the catalog is in the id: the same row without it is another profile.
    let mut bare = config.clone();
    bare.models.iter_mut().for_each(|model| model.mmproj = None);
    let bare_plan = preview(&bare, &request).unwrap();
    assert_eq!(
        id_read_off_the_command(&plan),
        id_read_off_the_command(&bare_plan)
    );
    assert_ne!(
        launch.profile_id,
        bare_plan.history_profile(&bare).unwrap().id
    );
    // `ib profile set` and the desktop preview print the same id.
    let printed = identity_diff((&config, &plan), (&config, &plan))
        .unwrap()
        .profile
        .0;
    assert_eq!(launch.profile_id, printed);
}

/// The daemon serves each row's history under the profile in `stats`; an import writes under the
/// same one, or the imported history would show as `other_profiles` and nothing else.
#[cfg(unix)]
#[test]
fn the_daemon_reads_each_row_under_the_profile_the_import_writes() {
    use crate::supervisor::Supervisor;
    let temp = TempDir::new("import-daemon-view");
    let config = config(&temp);
    let launches = current_launches(&config).launches;
    let supervisor = Supervisor::new(config, None);

    let stats: Value = serde_json::from_str(&supervisor.stats_json()).unwrap();

    for launch in &launches {
        let row = stats["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["model"] == launch.model.as_str())
            .unwrap();
        assert_eq!(
            row["profile"]["id"],
            launch.profile_id.as_str(),
            "{}",
            launch.model
        );
        assert_eq!(
            row["profile"]["label"],
            launch.label.as_str(),
            "{}",
            launch.model
        );
    }
}

#[test]
fn a_row_that_launches_nothing_is_noted_and_the_others_are_found() {
    let temp = TempDir::new("import-notes");
    let found = current_launches(&config(&temp));
    let models: Vec<&str> = found.launches.iter().map(|l| l.model.as_str()).collect();
    assert_eq!(models, ["alpha", "beta", "delta"]);
    assert_eq!(found.notes.len(), 1);
    assert!(
        found.notes[0].starts_with("note: model gamma renders no launch ("),
        "{:?}",
        found.notes
    );
}

#[test]
fn the_merged_profile_returns_the_summed_totals_and_the_rest_shows_as_other_profiles() {
    let temp = TempDir::new("import-run");
    let config = config(&temp);
    let launches = current_launches(&config).launches;
    let source = write_history(&temp, &launches);
    let places = places(&temp);

    let outcome = execute(&config, &plan(&source, false), &places).unwrap();

    assert!(outcome.written);
    let destination = history_path(&places.log_dir);
    assert_eq!(outcome.destination, destination);
    let history = ModelHistory::open(Some(destination));
    let alpha = launch_of(&launches, "alpha");
    let merged = history.lookup("alpha", &alpha.profile_id).unwrap();
    assert_eq!(
        (merged.sessions, merged.prompt_tokens, merged.decode_tokens),
        (6, 600, 300)
    );
    assert_eq!((merged.prompt_seconds, merged.decode_seconds), (12.0, 24.0));
    assert_eq!(merged.last_used_ms, Some(1_003));
    assert_eq!(history.peak_vram_mib("alpha", &alpha.profile_id), Some(703));
    assert_eq!(merged.electricity.gpu.energy_j, 1.5);
    assert_eq!(history.count_other_profiles("alpha", &alpha.profile_id), 0);
    let beta = launch_of(&launches, "beta");
    assert_eq!(
        history.lookup("beta", &beta.profile_id).unwrap().sessions,
        4
    );
    assert_eq!(
        history.count_other_profiles("beta", &beta.profile_id),
        1,
        "beta keeps the one profile that is not its launch"
    );
    assert_eq!(history.count_other_profiles("gamma", &id_of('6')), 0);
    assert_eq!(history.all_profiles().len(), outcome.report.profiles_out());
}

#[test]
fn a_dry_run_writes_nothing_and_reports_what_the_real_run_reports() {
    let temp = TempDir::new("import-dry");
    let config = config(&temp);
    let source = write_history(&temp, &current_launches(&config).launches);
    let places = places(&temp);

    let dry = execute(&config, &plan(&source, true), &places).unwrap();

    assert!(!dry.written);
    assert!(!places.log_dir.exists(), "not even its directory");
    let real = execute(&config, &plan(&source, false), &places).unwrap();
    assert_eq!(dry.report, real.report);
    let lines = |outcome: &Outcome| {
        let mut lines = report_lines(outcome);
        lines.pop();
        lines
    };
    assert_eq!(lines(&dry), lines(&real));
    assert!(report_lines(&dry).last().unwrap().starts_with("dry run: "));
    assert!(report_lines(&real).last().unwrap().starts_with("written: "));
}

#[test]
fn the_report_gives_rows_profiles_and_every_total_before_and_after() {
    let temp = TempDir::new("import-report");
    let config = config(&temp);
    let source = write_history(&temp, &current_launches(&config).launches);
    let outcome = execute(&config, &plan(&source, true), &places(&temp)).unwrap();

    let lines = report_lines(&outcome);

    assert_eq!(
        lines[..5],
        [
            "rows merged: 2 (4 profiles folded)",
            "profiles kept under their own id: 3",
            "profiles: 7 -> 5",
            "sessions: 28 -> 28",
            "prompt tokens: 2800 -> 2800",
        ]
    );
    assert!(
        lines.contains(&"prompt seconds: 56.000 -> 56.000".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"electricity observed requests: 14 -> 14".to_owned()),
        "{lines:?}"
    );
}

#[test]
fn a_history_that_is_there_is_refused_by_name_and_left_alone() {
    let temp = TempDir::new("import-exists");
    let config = config(&temp);
    let source = write_history(&temp, &current_launches(&config).launches);
    let places = places(&temp);
    let destination = history_path(&places.log_dir);
    temp.write(
        "state/logs/telemetry/model-speeds.json",
        b"the daemon's own",
    );

    for dry_run in [false, true] {
        let error = execute(&config, &plan(&source, dry_run), &places)
            .err()
            .unwrap();
        assert_eq!(
            error.to_string(),
            format!(
                "{} already exists; it is never overwritten",
                destination.display()
            )
        );
    }
    assert_eq!(std::fs::read(&destination).unwrap(), b"the daemon's own");
}

#[cfg(unix)]
#[test]
fn a_daemon_that_answers_on_the_control_socket_is_refused() {
    use crate::http_lite::fake_daemon_tests::{OK_EMPTY, serve_reply};
    let temp = TempDir::new("import-daemon");
    let config = config(&temp);
    let source = write_history(&temp, &current_launches(&config).launches);
    let served = TempDir::new("import-daemon-socket");
    let (socket, server) = serve_reply(&served, OK_EMPTY);
    let places = Places {
        socket: socket.clone(),
        ..places(&temp)
    };

    let error = execute(&config, &plan(&source, false), &places)
        .err()
        .unwrap();

    assert!(
        matches!(error, ImportCommandError::DaemonRunning { .. }),
        "{error}"
    );
    assert!(
        error.to_string().contains(&socket.display().to_string()),
        "{error}"
    );
    assert!(!history_path(&places.log_dir).exists());
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn a_socket_file_nobody_serves_is_no_daemon() {
    let temp = TempDir::new("import-stale");
    let config = config(&temp);
    let source = write_history(&temp, &current_launches(&config).launches);
    temp.write("run/keep", b"");
    let socket = temp.join("run/control.sock");
    drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
    assert!(socket.exists());
    let places = Places {
        socket,
        ..places(&temp)
    };

    let outcome = execute(&config, &plan(&source, false), &places).unwrap();

    assert!(outcome.written);
}

#[test]
fn a_source_that_is_not_a_schema_1_history_writes_nothing() {
    let temp = TempDir::new("import-bad-source");
    let config = config(&temp);
    let places = places(&temp);
    temp.write(
        "old/history.json",
        b"{\"schema_version\":2,\"saved_at_ms\":1,\"profiles\":[]}",
    );

    let error = execute(
        &config,
        &plan(&temp.join("old/history.json"), false),
        &places,
    )
    .err()
    .unwrap();

    assert_eq!(
        error.to_string(),
        "only a schema 1 speed history can be imported; this one is schema 2"
    );
    assert!(!places.log_dir.exists());
}

#[test]
fn the_command_line_is_a_flag_and_one_file() {
    for words in [
        &["--dry-run", "history.json"][..],
        &["history.json", "--dry-run"][..],
    ] {
        let parsed = parse(args(words)).unwrap();
        assert!(parsed.dry_run);
        assert_eq!(parsed.source, std::path::PathBuf::from("history.json"));
    }
    assert!(!parse(args(&["history.json"])).unwrap().dry_run);
    for (words, expected) in [
        (
            &[][..],
            "import-history needs the schema 1 history file to read",
        ),
        (
            &["--dry-run"][..],
            "import-history needs the schema 1 history file to read",
        ),
        (
            &["a.json", "b.json"][..],
            "import-history reads one file; unexpected argument: b.json",
        ),
        (
            &["--force", "a.json"][..],
            "unknown option to import-history: --force",
        ),
        (
            &[""][..],
            "the history file to read needs a path, not an empty one",
        ),
    ] {
        assert_eq!(
            parse(args(words)).err().unwrap().to_string(),
            expected,
            "{words:?}"
        );
    }
}

/// A daemon that listens on another socket (or none that answers in time) still holds the writer
/// lock of the history it writes, and its next save would replace the imported file.
#[test]
fn a_daemon_that_holds_the_history_lock_is_refused_though_nothing_answers_on_the_socket() {
    let temp = TempDir::new("import-lock");
    let config = config(&temp);
    let source = write_history(&temp, &current_launches(&config).launches);
    let places = places(&temp);
    let destination = history_path(&places.log_dir);
    let daemon = ModelHistory::open(Some(destination.clone()));
    assert_eq!(daemon.persistence().status, PersistenceStatus::Writable);

    for dry_run in [false, true] {
        let error = execute(&config, &plan(&source, dry_run), &places)
            .err()
            .unwrap();
        assert!(
            matches!(
                error,
                ImportCommandError::Import(ImportFileError::WriterLocked { .. })
            ),
            "dry run {dry_run}: {error}"
        );
    }
    assert!(!destination.exists());

    drop(daemon);
    assert!(
        execute(&config, &plan(&source, false), &places)
            .unwrap()
            .written
    );
}

#[test]
fn a_run_leaves_the_writer_lock_free_for_the_daemon() {
    let temp = TempDir::new("import-lock-free");
    let config = config(&temp);
    let source = write_history(&temp, &current_launches(&config).launches);
    let places = places(&temp);

    let outcome = execute(&config, &plan(&source, false), &places).unwrap();

    let daemon = ModelHistory::open(Some(history_path(&places.log_dir)));
    assert_eq!(daemon.persistence().status, PersistenceStatus::Writable);
    assert_eq!(daemon.all_profiles().len(), outcome.report.profiles_out());
}
