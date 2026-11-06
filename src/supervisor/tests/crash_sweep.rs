//! A daemon that dies while writing a crash bundle leaves its hidden staging directory in
//! `crashes/`. Publishing the next bundle removes the ones that are old enough to be dead, and
//! the daemon's event log says what the sweep did.
use super::*;
use crate::platform::fs::temp_sibling;
use crate::supervisor::crash_bundle::{publish, sweep_stale_staging};
use crate::testkit::entry_names;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::time::{Duration, SystemTime};

const FILES: [(&str, &[u8]); 3] = [
    ("metadata.json", b"{}"),
    ("raw-logs.json", b"{\"lines\":[]}"),
    ("events.json", b"{\"events\":[]}"),
];
const HOUR: Duration = Duration::from_secs(60 * 60);

/// A staging directory as an interrupted `publish` of `bundle` leaves it, last touched `age`
/// ago, holding one finished file.
fn staging_dir(crashes: &Path, bundle: &str, age: Duration) -> PathBuf {
    let staging = temp_sibling(&crashes.join(bundle));
    fs::create_dir_all(&staging).unwrap();
    fs::write(staging.join("metadata.json"), b"{}").unwrap();
    back_date(&staging, age);
    staging
}

fn back_date(directory: &Path, age: Duration) {
    fs::File::open(directory)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
}

#[test]
fn publishing_a_bundle_removes_old_staging_directories_and_only_those() {
    let temp = TempDir::new("crash-sweep");
    let crashes = temp.join("logs/crashes");
    fs::create_dir_all(&crashes).unwrap();
    let dead = staging_dir(&crashes, "1-dense-pid2", 2 * HOUR);
    let dead_long_ago = staging_dir(&crashes, "3-moe-pid4", 100 * HOUR);
    let alive = staging_dir(&crashes, "5-dense-pid6", Duration::from_secs(60));
    // Neither is a staging directory, however old: a finished bundle, and a hidden directory
    // that does not carry the staging name.
    let finished = crashes.join("7-dense-pid8");
    fs::create_dir_all(&finished).unwrap();
    back_date(&finished, 100 * HOUR);
    let hidden = crashes.join(".somebody-elses");
    fs::create_dir_all(&hidden).unwrap();
    back_date(&hidden, 100 * HOUR);
    // A file with a staging name is not a directory this code made.
    let file = temp_sibling(&crashes.join("9-dense-pid10"));
    fs::write(&file, b"x").unwrap();

    let bundle = crashes.join("11-dense-pid12");
    publish(&bundle, &FILES, |_| {}).unwrap();

    assert!(
        !dead.exists(),
        "a staging directory from 2 hours ago stayed"
    );
    assert!(!dead_long_ago.exists());
    assert!(alive.exists(), "a staging directory a minute old went");
    assert!(finished.exists() && hidden.exists() && file.exists());
    assert!(bundle.join("events.json").exists());
    let visible = entry_names(&crashes);
    assert!(
        visible.contains(&"11-dense-pid12".to_string()),
        "{visible:?}"
    );
}

#[test]
fn the_sweep_never_removes_the_directory_it_is_told_to_keep() {
    let temp = TempDir::new("crash-sweep-keep");
    let crashes = temp.path();
    let keep = staging_dir(crashes, "1-dense-pid2", 5 * HOUR);
    let other = staging_dir(crashes, "3-dense-pid4", 5 * HOUR);

    sweep_stale_staging(crashes, &keep, HOUR);

    assert!(keep.exists());
    assert!(!other.exists());
}

/// A stale staging directory that cannot be removed: a directory inside it cannot be written
/// to, so its content stays. `None` when the permission bits do not stop this user (root).
fn stuck_staging(crashes: &Path, bundle: &str) -> Option<PathBuf> {
    let stuck = staging_dir(crashes, bundle, 2 * HOUR);
    let inner = stuck.join("inner");
    fs::create_dir(&inner).unwrap();
    fs::write(inner.join("pinned"), b"x").unwrap();
    fs::set_permissions(&inner, fs::Permissions::from_mode(0o500)).unwrap();
    back_date(&stuck, 2 * HOUR);
    // Root can write there and removes it anyway: the failure cannot be made.
    if fs::write(inner.join("write-check"), b"").is_ok() {
        crate::testkit::skip("directory permissions do not bind this user");
        unstick(&stuck);
        return None;
    }
    Some(stuck)
}

/// Lets the temporary directory be removed after a test that left a directory it could not.
fn unstick(stuck: &Path) {
    fs::set_permissions(stuck.join("inner"), fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn a_staging_directory_that_cannot_be_removed_is_reported_and_does_not_fail_the_bundle() {
    let temp = TempDir::new("crash-sweep-stuck");
    let crashes = temp.join("logs/crashes");
    fs::create_dir_all(&crashes).unwrap();
    let Some(stuck) = stuck_staging(&crashes, "1-dense-pid2") else {
        return;
    };

    let bundle = crashes.join("3-dense-pid4");
    let result = publish(&bundle, &FILES, |_| {});

    let still_there = stuck.exists();
    unstick(&stuck);
    let report = result.unwrap();
    assert!(
        still_there,
        "the sweep removed what it was told it could not"
    );
    assert_eq!(report.removed, 0);
    assert_eq!(report.failures.len(), 1, "{:?}", report.failures);
    assert!(
        report.failures[0].contains("cannot remove"),
        "{:?}",
        report.failures
    );
    assert!(
        report.failures[0].contains(".1-dense-pid2.tmp-"),
        "{:?}",
        report.failures
    );
    assert!(bundle.join("metadata.json").exists());
}

#[test]
fn a_link_named_like_a_staging_directory_is_neither_followed_nor_removed() {
    let temp = TempDir::new("crash-sweep-link");
    let crashes = temp.join("logs/crashes");
    fs::create_dir_all(&crashes).unwrap();
    // A directory outside `crashes/`, old enough to be swept were it a staging directory there,
    // and a link to it that carries a staging name.
    let outside = temp.join("somewhere-else");
    fs::create_dir_all(&outside).unwrap();
    let precious = temp.write("somewhere-else/precious.txt", b"keep");
    back_date(&outside, 50 * HOUR);
    let link = temp_sibling(&crashes.join("1-dense-pid2"));
    symlink(&outside, &link).unwrap();

    let report = sweep_stale_staging(&crashes, &crashes.join(".none"), HOUR);

    assert_eq!(report.removed, 0);
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    assert!(
        fs::symlink_metadata(&link).unwrap().is_symlink(),
        "the link was removed"
    );
    assert_eq!(fs::read(&precious).unwrap(), b"keep");
}

// ---- the event log -----------------------------------------------------------------------

/// A supervisor whose fake model dies at once, with `log_dir` as the crash-bundle root. The
/// bundle is written, and the sweep reported, by the exit watchdog.
fn supervisor_whose_model_crashes(
    temp: &TempDir,
    log_dir: &Path,
) -> (Arc<Mutex<Supervisor>>, ExitWatchdog) {
    let config = config_with_fake_server(
        temp,
        "#!/usr/bin/env bash\necho 'model died with cuda oom' >&2\nsleep 0.05\nexit 42\n",
    );
    let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output_and_log_dir(
        config,
        None,
        false,
        Some(log_dir.to_path_buf()),
    )));
    supervisor.lock_recover().start_fallback().unwrap();
    let watchdog = spawn_exit_watchdog(Arc::clone(&supervisor), Duration::from_millis(10));
    (supervisor, watchdog)
}

fn wait_for_event(supervisor: &Arc<Mutex<Supervisor>>, kind: &str) -> String {
    wait_for(&format!("a {kind} event"), PATIENCE, || {
        let events = supervisor.lock_recover().events_json();
        events.contains(kind).then_some(events)
    })
}

#[test]
fn the_event_log_says_how_many_stale_staging_directories_a_new_bundle_removed() {
    let temp = TempDir::new("crash-sweep-event");
    let log_dir = temp.join("logs");
    let crashes = log_dir.join("crashes");
    fs::create_dir_all(&crashes).unwrap();
    let dead = staging_dir(&crashes, "1-dense-pid2", 2 * HOUR);
    let (supervisor, _watchdog) = supervisor_whose_model_crashes(&temp, &log_dir);

    let events = wait_for_event(&supervisor, "crash_bundle_staging_swept");

    assert!(
        events.contains("removed 1 stale crash bundle staging directory"),
        "{events}"
    );
    assert!(!events.contains("crash_bundle_sweep_failed"), "{events}");
    assert!(!dead.exists());
}

#[test]
fn the_event_log_warns_when_a_stale_staging_directory_cannot_be_removed() {
    let temp = TempDir::new("crash-sweep-event-stuck");
    let log_dir = temp.join("logs");
    let crashes = log_dir.join("crashes");
    fs::create_dir_all(&crashes).unwrap();
    let Some(stuck) = stuck_staging(&crashes, "1-dense-pid2") else {
        return;
    };
    let (supervisor, watchdog) = supervisor_whose_model_crashes(&temp, &log_dir);

    let events = wait_for_event(&supervisor, "crash_bundle_sweep_failed");
    drop(watchdog);
    unstick(&stuck);

    assert!(events.contains("cannot remove"), "{events}");
    assert!(events.contains(".1-dense-pid2.tmp-"), "{events}");
}
