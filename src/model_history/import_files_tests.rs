//! The files around the fold: the source is read as the daemon reads its history, the result is
//! created private and never over a file, and preparing touches nothing.
use super::*;
use crate::testkit::TempDir;
use serde_json::json;
use std::fs;

const CURRENT: &str = "cccccccccccccccccccccccccccccccc";
const LABEL: &str = "engine · ctx 4096";

fn launches() -> Vec<CurrentLaunch> {
    vec![CurrentLaunch {
        model: "alpha".to_owned(),
        profile_id: CURRENT.to_owned(),
        label: LABEL.to_owned(),
    }]
}

fn stored(id: &str, label: &str, sessions: u64) -> serde_json::Value {
    json!({
        "model": "alpha",
        "profile_id": id,
        "label": label,
        "prompt_tokens": 100 * sessions,
        "decode_tokens": 50 * sessions,
        "prompt_seconds": 2.0 * sessions as f64,
        "decode_seconds": 4.0 * sessions as f64,
        "sessions": sessions,
        "last_used_ms": 1_000 + sessions,
        "peak_vram_mib": 700,
        "electricity": {
            "gpu": {"energy_j": 0.0, "output_tokens": 0, "requests": 0, "approximate_requests": 0},
            "system": {"energy_j": 0.0, "output_tokens": 0, "requests": 0, "approximate_requests": 0},
            "reported_output_tokens": 0,
            "observed_requests": 0
        }
    })
}

/// Two ids for the launch and one under another label.
fn source_text() -> String {
    json!({
        "schema_version": 1,
        "saved_at_ms": 1_700_000_000_000_u64,
        "profiles": [
            stored(&"1".repeat(32), LABEL, 1),
            stored(&"2".repeat(32), LABEL, 2),
            stored(&"3".repeat(32), "engine · ctx 1024", 4),
        ]
    })
    .to_string()
}

fn source_in(temp: &TempDir) -> std::path::PathBuf {
    temp.write("old/history.json", source_text().as_bytes());
    temp.join("old/history.json")
}

#[test]
fn preparing_reads_and_folds_without_writing_anything() {
    let temp = TempDir::new("import-prepare");
    let source = source_in(&temp);
    let before = fs::read_dir(temp.path()).unwrap().count();

    let prepared = prepare(&source, &launches()).unwrap();

    let report = prepared.report();
    assert_eq!(
        (
            report.rows_merged,
            report.profiles_folded,
            report.profiles_kept
        ),
        (1, 2, 1)
    );
    assert_eq!(report.before, report.after);
    assert_eq!(report.before.sessions, 7);
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), before);
    assert_eq!(fs::read_dir(temp.join("old")).unwrap().count(), 1);
}

#[test]
fn publishing_creates_the_file_the_daemon_opens() {
    let temp = TempDir::new("import-publish");
    let source = source_in(&temp);
    let destination = temp.join("state/logs/telemetry/model-speeds.json");

    let prepared = prepare(&source, &launches()).unwrap();
    require_absent(&destination).unwrap();
    prepared.publish(&destination).unwrap();

    let opened = ModelHistory::open(Some(destination));
    assert_eq!(opened.persistence().status, PersistenceStatus::Writable);
    let merged = opened.lookup("alpha", CURRENT).unwrap();
    assert_eq!((merged.sessions, merged.prompt_tokens), (3, 300));
    assert_eq!(opened.count_other_profiles("alpha", CURRENT), 1);
    assert_eq!(opened.persistence().last_saved_ms, Some(1_700_000_000_000));
}

#[cfg(unix)]
#[test]
fn the_file_is_private_and_so_are_the_directories_it_made() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("import-private");
    let source = source_in(&temp);
    let destination = temp.join("state/logs/telemetry/model-speeds.json");

    prepare(&source, &launches())
        .unwrap()
        .publish(&destination)
        .unwrap();

    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&destination), 0o600);
    assert_eq!(mode(destination.parent().unwrap()), 0o700);
    assert_eq!(mode(&temp.join("state")), 0o700);
}

#[test]
fn a_history_that_is_there_is_never_replaced() {
    let temp = TempDir::new("import-exists");
    let source = source_in(&temp);
    let destination = temp.join("telemetry/model-speeds.json");
    temp.write("telemetry/model-speeds.json", b"the daemon's own");
    let prepared = prepare(&source, &launches()).unwrap();

    let error = require_absent(&destination).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "{} already exists; it is never overwritten",
            destination.display()
        )
    );
    // Even a caller that did not look first (the file appeared meanwhile) cannot replace it.
    let error = prepared.publish(&destination).unwrap_err();
    assert!(error.to_string().contains("already exists"), "{error}");
    assert_eq!(fs::read(&destination).unwrap(), b"the daemon's own");
    let names: Vec<_> = fs::read_dir(temp.join("telemetry")).unwrap().collect();
    assert_eq!(names.len(), 1, "no staged file is left behind");
}

#[cfg(unix)]
#[test]
fn a_dangling_link_at_the_destination_counts_as_a_file() {
    let temp = TempDir::new("import-link");
    let source = source_in(&temp);
    temp.write("telemetry/keep", b"");
    let destination = temp.join("telemetry/model-speeds.json");
    std::os::unix::fs::symlink(temp.join("nowhere"), &destination).unwrap();

    assert!(require_absent(&destination).is_err());
    let prepared = prepare(&source, &launches()).unwrap();
    assert!(prepared.publish(&destination).is_err());
    assert!(!temp.join("nowhere").exists(), "the link was not followed");
}

#[test]
fn a_source_that_is_not_there_or_not_a_history_is_refused() {
    let temp = TempDir::new("import-source");
    let missing = temp.join("missing.json");
    let error = prepare(&missing, &launches()).err().unwrap();
    assert_eq!(
        error.to_string(),
        format!("{} does not exist", missing.display())
    );

    temp.write("text.json", b"not a history");
    let error = prepare(&temp.join("text.json"), &launches()).err().unwrap();
    assert!(
        matches!(
            error,
            ImportFileError::History(HistoryError::Unparseable { .. })
        ),
        "{error}"
    );

    fs::create_dir(temp.join("folder")).unwrap();
    let error = prepare(&temp.join("folder"), &launches()).err().unwrap();
    assert!(
        matches!(
            error,
            ImportFileError::History(HistoryError::NotRegularFile { .. })
        ),
        "{error}"
    );

    let big = vec![b' '; usize::try_from(MAX_DOCUMENT_BYTES).unwrap() + 1];
    temp.write("big.json", &big);
    let error = prepare(&temp.join("big.json"), &launches()).err().unwrap();
    assert!(
        matches!(error, ImportFileError::History(HistoryError::FileTooLarge)),
        "{error}"
    );
}

#[test]
fn a_history_of_another_schema_is_refused_with_the_fold_s_reason() {
    let temp = TempDir::new("import-schema");
    let text = source_text().replace("\"schema_version\":1", "\"schema_version\":2");
    temp.write("history.json", text.as_bytes());

    let error = prepare(&temp.join("history.json"), &launches())
        .err()
        .unwrap();

    assert!(matches!(error, ImportFileError::Fold(_)), "{error}");
    assert_eq!(
        error.to_string(),
        "only a schema 1 speed history can be imported; this one is schema 2"
    );
}

/// A daemon as far as the history is concerned: it opened the history and holds its writer lock.
fn daemon_on(destination: &Path) -> ModelHistory {
    let daemon = ModelHistory::open(Some(destination.to_path_buf()));
    assert_eq!(daemon.persistence().status, PersistenceStatus::Writable);
    daemon
}

#[test]
fn a_daemon_that_holds_the_writer_lock_refuses_the_claim_whatever_the_intent() {
    let temp = TempDir::new("import-lock-held");
    let destination = temp.join("logs/telemetry/model-speeds.json");
    let daemon = daemon_on(&destination);

    for claim in [Claim::Probe, Claim::Hold] {
        let error = claim_writer(&destination, claim).err().unwrap();
        assert!(
            matches!(&error, ImportFileError::WriterLocked { path }
                if path == &temp.join("logs/telemetry/model-speeds.lock")),
            "{claim:?}: {error}"
        );
        assert!(error.to_string().contains("stop it first"), "{error}");
    }
    assert!(!destination.exists(), "the refusals wrote nothing");

    drop(daemon);
    claim_writer(&destination, Claim::Hold).unwrap();
}

#[test]
fn a_claim_keeps_a_daemon_out_until_it_is_dropped() {
    let temp = TempDir::new("import-lock-keeps");
    let destination = temp.join("logs/telemetry/model-speeds.json");

    let claim = claim_writer(&destination, Claim::Hold).unwrap();
    let late = ModelHistory::open(Some(destination.clone()));
    assert_eq!(late.persistence().status, PersistenceStatus::ReadOnly);
    drop(late);
    drop(claim);

    let daemon = ModelHistory::open(Some(destination));
    assert_eq!(daemon.persistence().status, PersistenceStatus::Writable);
}

#[test]
fn a_probe_makes_nothing_and_finds_a_lock_nobody_holds() {
    let temp = TempDir::new("import-lock-probe");
    let destination = temp.join("logs/telemetry/model-speeds.json");

    claim_writer(&destination, Claim::Probe).unwrap();
    assert!(!temp.join("logs").exists(), "no directory, no lock file");

    temp.write("logs/telemetry/model-speeds.lock", b"");
    claim_writer(&destination, Claim::Probe).unwrap();
    assert_eq!(
        fs::read_dir(temp.join("logs/telemetry")).unwrap().count(),
        1
    );
}

#[cfg(unix)]
#[test]
fn a_hold_makes_private_what_it_makes_and_leaves_an_existing_directory_alone() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("import-lock-modes");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

    let fresh = temp.join("fresh/telemetry/model-speeds.json");
    let claim = claim_writer(&fresh, Claim::Hold).unwrap();
    assert_eq!(mode(fresh.parent().unwrap()), 0o700);
    assert_eq!(mode(&fresh.with_file_name("model-speeds.lock")), 0o600);
    drop(claim);

    let existing = temp.join("existing/telemetry/model-speeds.json");
    fs::create_dir_all(existing.parent().unwrap()).unwrap();
    fs::set_permissions(
        existing.parent().unwrap(),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    claim_writer(&existing, Claim::Hold).unwrap();
    assert_eq!(mode(existing.parent().unwrap()), 0o755);
}
