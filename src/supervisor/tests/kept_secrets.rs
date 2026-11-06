//! The secrets a launch resolved, kept by the model it started. A stop drops them by default: a
//! plain `stop_child` leaves the model no kept secrets, and the next start of that model reads the
//! keyring again. Only a stop entered through the name that says a restart of that model follows —
//! `stop_child_for_restart`, `stop_approval_child_for_restart`,
//! `stop_primary_and_approval_for_restart` — hands them over, and the caller passes that value
//! into the launch that restarts the model: the lease that ends, the probe that restores it, a
//! wake, a sidecar that comes back and a `/stop` of the model that is the fallback read the
//! keyring zero times. A start with nothing kept reads under the Supervisor lock: the first start
//! of a model, the first start of the sidecar, the fallback of another model, and the fallback
//! that restarts the model whose process died, because the reap of that death drops what its
//! launch kept. A catalog reload clears everything, so the next start reads again.
//!
//! A value a stop hands over names the model it was read for, and a launch of another model drops
//! it. The manual unload, the daemon's own stop, the reap of a model that died, a model that stays
//! stopped after an unexpected exit, a recovery whose fallback cannot start, and a lease reload
//! cancelled or given up each drop what the launch kept, and the start that follows reads the
//! keyring again. Only the model its own launch read a credential for may take it: a launch of
//! another model that names the same credential reads it itself.
//!
//! The keyring is a `StandInSource` that counts the names it was asked for, so "no read" is a fact
//! the test measures. The backend is a bash script that logs `fake <resolved|none> <arguments>`:
//! the second word says the kept secret reached the process, which is what makes a zero-read
//! restart mean something. The fixture of a rotated credential logs
//! `fake <fresh|stale|none>`, the word saying which of the two values the process was given, so a
//! test can tell a launch that read the store again from one that reused the secret of a launch
//! that died.

use super::credential_order::{
    CREDENTIALED, FALLBACK, ROTATED, SECRET, SERVING, catalog, catalog_that_crashes,
    catalog_that_crashes_on_a_rotation, launch_lines, request,
};
use super::*;
use crate::testkit::credentials::StandInSource;

/// A supervisor on a stand-in keyring that stores `hf-token`, with `CREDENTIALED` started and its
/// launch logged. The credential of that start is the only read so far.
fn serving_credentialed(temp: &TempDir, log: &Path) -> (Supervisor, Arc<StandInSource>) {
    let source = StandInSource::storing(&[("hf-token", SECRET)]);
    let mut supervisor =
        Supervisor::with_terminal_output(catalog(temp, log, &[CREDENTIALED]), None, false);
    supervisor.use_keyring(source.keyring());
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    wait_for_launches(log, 1);
    (supervisor, source)
}

/// Lend the card to a holder, take it back and let the watchdog reload the model: the two
/// `maintain_gpu_lease_at` calls are what the exit watchdog runs under the Supervisor lock, and
/// the second one is the reload.
fn lease_and_resume(supervisor: &mut Supervisor, log: &Path) {
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    assert!(!supervisor.primary.is_running(), "the lease stopped it");
    supervisor.release_gpu_lease(&grant.lease_id);
    let started = Instant::now();
    supervisor.maintain_gpu_lease_at("test", started);
    supervisor.maintain_gpu_lease_at("test", started + Duration::from_secs(11));
    assert!(supervisor.primary.is_running(), "the lease resumed it");
    wait_for_launches(log, 2);
}

/// The launches that logged their second word: `resolved` means the backend's `HF_TOKEN` was the
/// secret, `none` that it was not set.
fn resolved_launches(log: &Path) -> usize {
    launch_lines(log)
        .iter()
        .filter(|line| line.starts_with("fake resolved "))
        .count()
}

#[test]
fn a_lease_restore_restarts_the_model_with_zero_keyring_reads() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let (mut supervisor, source) = serving_credentialed(&temp, &log);
    let reads_of_the_start = source.asked_for();
    assert_eq!(
        reads_of_the_start,
        ["hf-token"],
        "the start of a credentialed model reads its credential once"
    );

    lease_and_resume(&mut supervisor, &log);

    assert_eq!(
        source.asked_for(),
        reads_of_the_start,
        "the restart of the model that was running read no credential"
    );
    let launches = launch_lines(&log);
    assert_eq!(launches.len(), 2, "{launches:?}");
    assert_eq!(
        resolved_launches(&log),
        2,
        "the restarted backend got the secret of the launch it restarts: {launches:?}"
    );
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_catalog_reload_makes_the_next_restart_read_the_credential_again() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let (mut supervisor, source) = serving_credentialed(&temp, &log);
    // The catalog the running model was read for is replaced: what it kept is no longer trusted.
    let config = supervisor.config_snapshot();
    supervisor.replace_config(config).unwrap();

    lease_and_resume(&mut supervisor, &log);

    assert_eq!(
        source.asked_for(),
        ["hf-token", "hf-token"],
        "the reload cleared the kept secrets, so the restart read the credential again"
    );
    assert_eq!(
        resolved_launches(&log),
        2,
        "both launches got their secret: {:?}",
        launch_lines(&log)
    );
    supervisor.unload_outcome().unwrap();
}

#[test]
fn the_first_sidecar_start_reads_and_its_restart_reads_nothing() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let source = StandInSource::storing(&[("hf-token", SECRET)]);
    let mut config = catalog(&temp, &log, &[CREDENTIALED]);
    config.settings.approval_model = Some(CREDENTIALED.to_string());
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.use_keyring(source.keyring());
    // The primary takes no credential: every read counted here is the sidecar's.
    supervisor
        .start_requested(request(SERVING), EventKind::Started)
        .unwrap();
    supervisor
        .start_approval_sidecar(EventKind::ApprovalStarted)
        .unwrap();
    wait_for_launches(&log, 2);
    assert_eq!(
        source.asked_for(),
        ["hf-token"],
        "the first start of the sidecar reads under the lock"
    );

    // A plain stop forgets; this stop names the restart below, which is what lets the sidecar
    // come back with no read.
    supervisor.stop_approval_child_for_restart().unwrap();
    supervisor
        .start_approval_sidecar(EventKind::ApprovalRestarted)
        .unwrap();
    wait_for_launches(&log, 3);

    assert_eq!(
        source.asked_for(),
        ["hf-token"],
        "the sidecar that comes back reuses the secrets of its launch"
    );
    assert_eq!(
        resolved_launches(&log),
        2,
        "both sidecar launches got the secret: {:?}",
        launch_lines(&log)
    );
    supervisor.shutdown();
}

#[test]
fn a_kept_secret_is_in_no_debug_no_event_and_no_status() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let (mut supervisor, source) = serving_credentialed(&temp, &log);
    // A restart, so the secret in the Debug below is the one the model kept, not one on the way
    // to a spawn.
    lease_and_resume(&mut supervisor, &log);
    assert_eq!(source.asked_for(), ["hf-token"], "the restart read nothing");

    let texts = [
        format!("{supervisor:?}"),
        supervisor.events_json(),
        supervisor.status_json(),
    ];
    for text in &texts {
        assert!(!text.contains(SECRET), "the secret is in {text}");
    }
    // The positive side of the redaction: the kept secrets are walked and printed as the variable
    // they are the value of. A `Debug` that stopped walking the field, or that printed a value,
    // fails here.
    let debug = &texts[0];
    assert!(
        debug.contains("SecretEnv") && debug.contains("HF_TOKEN"),
        "the kept secret is not there to be seen redacted: {debug}"
    );
    supervisor.unload_outcome().unwrap();
}

/// A credentialed model serving with the approval sidecar of the same model next to it: each side
/// read its own credential, so two reads and two launches.
fn serving_both_sides(temp: &TempDir, log: &Path) -> (Supervisor, Arc<StandInSource>) {
    let source = StandInSource::storing(&[("hf-token", SECRET)]);
    let mut config = catalog(temp, log, &[CREDENTIALED]);
    config.settings.approval_model = Some(CREDENTIALED.to_string());
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.use_keyring(source.keyring());
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    supervisor
        .start_approval_sidecar(EventKind::ApprovalStarted)
        .unwrap();
    wait_for_launches(log, 2);
    (supervisor, source)
}

/// Nothing is kept on either side any more, and the `Debug` of the supervisor shows it: the site
/// `name`s is the stop that had to forget.
fn assert_both_sides_forgot(supervisor: &Supervisor, name: &str) {
    assert!(
        supervisor.primary.secrets.is_none(),
        "{name} left the primary its kept secret"
    );
    assert!(
        supervisor.approval.secrets.is_none(),
        "{name} left the sidecar its kept secret"
    );
    assert!(
        !format!("{supervisor:?}").contains("variables"),
        "{name} left a kept secret for the `Debug` to walk: {supervisor:?}"
    );
}

/// The model and the sidecar come back through a start that reads at the spawn, so the reads below
/// are the proof that the stop forgot: a secret that survived would have restarted both sides with
/// no read at all, which is what `the_first_sidecar_start_reads_and_its_restart_reads_nothing`
/// measures for a stop that must keep them.
fn assert_both_sides_read_again(source: &StandInSource, log: &Path, name: &str) {
    wait_for_launches(log, 4);
    assert_eq!(
        source.asked_for(),
        ["hf-token", "hf-token", "hf-token", "hf-token"],
        "{name} forgot nothing: the model and the sidecar that came back read no credential"
    );
}

/// The default of a stop: a stop that does not say a restart follows carries nothing over. Against
/// the old keep-by-default rule this fails at the first assertion: `stop_child` left the launch's
/// secret in the slot, the `Debug` walked it, and the start below restarted the model with no read.
#[test]
fn a_plain_stop_forgets_the_kept_secrets_of_the_model_it_stopped() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let (mut supervisor, source) = serving_credentialed(&temp, &log);
    assert_eq!(
        source.asked_for(),
        ["hf-token"],
        "the start of a credentialed model reads its credential once"
    );

    supervisor.stop_child().unwrap();

    assert!(
        supervisor.primary.secrets.is_none(),
        "a plain stop left the model its kept secret"
    );
    assert!(
        !format!("{supervisor:?}").contains("variables"),
        "the plain stop left a kept secret for the `Debug` to walk: {supervisor:?}"
    );
    // The start that follows reads at the spawn, so its read is the proof that the stop forgot:
    // a secret that survived would have restarted the model with no read at all.
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 2);
    assert_eq!(
        source.asked_for(),
        ["hf-token", "hf-token"],
        "the model stopped plain restarted on a secret that outlived the stop: {:?}",
        source.asked_for()
    );
    supervisor.shutdown();
}

#[test]
fn the_manual_unload_forgets_the_secrets_of_the_launch_it_stopped() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let (mut supervisor, source) = serving_both_sides(&temp, &log);

    supervisor.unload_outcome().unwrap();

    assert_both_sides_forgot(&supervisor, "the `/unload`");
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    supervisor
        .start_approval_sidecar(EventKind::ApprovalRestarted)
        .unwrap();
    assert_both_sides_read_again(&source, &log, "the `/unload`");
    supervisor.shutdown();
}

#[test]
fn the_daemon_stop_forgets_the_kept_secrets_of_both_sides() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let (mut supervisor, source) = serving_both_sides(&temp, &log);
    assert_eq!(
        source.asked_for(),
        ["hf-token", "hf-token"],
        "each side read its credential once"
    );

    supervisor.shutdown();

    assert_both_sides_forgot(&supervisor, "the daemon stop");
    assert!(
        !format!("{supervisor:?}").contains(SECRET),
        "the secret is in the `Debug` of a stopped daemon"
    );
}

#[test]
fn a_model_that_stays_stopped_after_an_unexpected_exit_forgets_its_kept_secrets() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let trigger = temp.join("crash-now");
    let source = StandInSource::storing(&[("hf-token", SECRET)]);
    let mut config = catalog_that_crashes(&temp, &log, &trigger, &[CREDENTIALED]);
    config.settings.approval_model = Some(CREDENTIALED.to_string());
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.use_keyring(source.keyring());
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    supervisor
        .start_approval_sidecar(EventKind::ApprovalStarted)
        .unwrap();
    wait_for_launches(&log, 2);
    assert_eq!(
        source.asked_for(),
        ["hf-token", "hf-token"],
        "each side read its credential once"
    );

    // The model that is ready dies, and the policy leaves it stopped: no restart of it follows,
    // and the sidecar goes with it.
    fs::write(&trigger, "").unwrap();
    wait_until("the recovery decision", PATIENCE, || {
        supervisor.recover_exited_model("test");
        supervisor.recovery.record().is_some()
    });
    supervisor.maintain_approval_sidecar("test");

    assert_both_sides_forgot(&supervisor, "the stay_stopped recovery");
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    supervisor
        .start_approval_sidecar(EventKind::ApprovalRestarted)
        .unwrap();
    assert_both_sides_read_again(&source, &log, "the stay_stopped recovery");
    supervisor.shutdown();
}

#[test]
fn a_crash_whose_fallback_cannot_start_forgets_the_secrets_of_the_model_that_died() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let trigger = temp.join("crash-now");
    let source = StandInSource::storing(&[("hf-token", SECRET)]);
    let mut config = catalog_that_crashes(&temp, &log, &trigger, &[CREDENTIALED, FALLBACK]);
    config.settings.recovery_on_unexpected_exit = RecoveryPolicy::Fallback;
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.use_keyring(source.keyring());
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 1);
    assert_eq!(
        source.asked_for(),
        ["hf-token"],
        "the model read its credential once"
    );

    // The model dies, and the credential of the model that would replace it is gone: the recovery
    // stops trying, so no restart of the model that died follows and nothing serves.
    fs::write(&trigger, "").unwrap();
    source.forget("hf-token");
    wait_until("the failed fallback", PATIENCE, || {
        supervisor.recover_exited_model("test");
        supervisor
            .events_json()
            .contains("fallback_after_unexpected_exit_failed")
    });

    assert!(
        supervisor.primary.secrets.is_none(),
        "the abandoned recovery left the dead model's kept secret"
    );
    assert!(
        supervisor.approval.secrets.is_none(),
        "the abandoned recovery left the sidecar's kept secret"
    );
    assert!(
        !format!("{supervisor:?}").contains("variables"),
        "the abandoned recovery left a kept secret for the `Debug` to walk"
    );
    supervisor.shutdown();
}

/// The recovery of an unexpected exit is not a restart a stop promised: a process that died may
/// have died because its credential was rotated or revoked. The fallback that is that same model
/// reads the store again, and the value the dead launch kept is gone with the reap.
#[test]
fn the_fallback_after_an_unexpected_exit_reads_the_credential_of_the_model_that_died() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let trigger = temp.join("crash-now");
    let source = StandInSource::storing(&[("hf-token", SECRET)]);
    let mut config = catalog_that_crashes_on_a_rotation(&temp, &log, &trigger, &[CREDENTIALED]);
    config.settings.recovery_on_unexpected_exit = RecoveryPolicy::Fallback;
    // The fallback is the model that dies: the recovery restarts exactly the model whose launch
    // read the credential, which is the case a carried value would cover.
    config.settings.fallback_model = Some(CREDENTIALED.to_string());
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.use_keyring(source.keyring());
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 1);
    assert_eq!(
        source.asked_for(),
        ["hf-token"],
        "the start of a credentialed model reads its credential once"
    );
    assert!(
        launch_lines(&log)[0].starts_with("fake stale "),
        "the model did not start on the value the store held before the rotation: {:?}",
        launch_lines(&log)
    );

    // The credential is rotated, and the model dies: what its launch kept is the stale value, and
    // the recovery below is the restart of that same model.
    source.rotate("hf-token", ROTATED);
    fs::write(&trigger, "").unwrap();
    wait_until("the fallback start after the exit", PATIENCE, || {
        supervisor.recover_exited_model("test");
        launch_lines(&log).len() >= 2
    });

    assert_eq!(
        source.asked_for(),
        ["hf-token", "hf-token"],
        "the fallback of the model that died restarted on the secret that launch kept: {:?}",
        launch_lines(&log)
    );
    assert!(
        launch_lines(&log)[1].starts_with("fake fresh "),
        "the fallback did not get the rotated credential: {:?}",
        launch_lines(&log)
    );
    supervisor.shutdown();
}

#[test]
fn a_lease_resume_that_gave_up_forgets_the_secrets_of_the_launch_it_was_reloading() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let (mut supervisor, source) = serving_credentialed(&temp, &log);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.release_gpu_lease(&grant.lease_id);
    // The card never settles: the reload is the only restart this stop can have.
    supervisor.fake().on_free_mib(|| Ok(Mib::from(10)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at(
        "test",
        t0 + crate::gpu_lease::RESUME_DEADLINE + Duration::from_secs(1),
    );
    assert!(
        supervisor.events_json().contains("lease_resume_gave_up"),
        "the reload did not give up"
    );

    assert!(
        supervisor.primary.secrets.is_none(),
        "the give-up left the primary its kept secret"
    );
    assert!(
        !format!("{supervisor:?}").contains("variables"),
        "the give-up left a kept secret for the `Debug` to walk"
    );
    // The start that follows reads at the spawn, so the read is the proof.
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 2);
    assert_eq!(
        source.asked_for(),
        ["hf-token", "hf-token"],
        "the model whose reload gave up restarted on a secret that outlived the stop"
    );
    supervisor.unload_outcome().unwrap();
}

#[test]
fn the_same_credential_on_another_model_does_not_take_the_kept_value() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let source = StandInSource::storing(&[("hf-token", SECRET)]);
    // Two models, one credential name, one variable: only the model a secret was read for
    // separates the launch that may reuse it from the launch that may not.
    let mut supervisor = Supervisor::with_terminal_output(
        catalog(&temp, &log, &[CREDENTIALED, FALLBACK]),
        None,
        false,
    );
    supervisor.use_keyring(source.keyring());
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 1);

    // `/stop` stops on purpose and brings the fallback up: a start that reads at the spawn, so the
    // only thing that can keep the fallback from the model it replaces' secret is the model name
    // the secret was kept under.
    supervisor.stop_to_fallback_outcome().unwrap();
    wait_for_launches(&log, 2);

    assert_eq!(
        source.asked_for(),
        ["hf-token", "hf-token"],
        "the fallback of another model took the secrets the model it replaced kept: {:?}",
        launch_lines(&log)
    );
    assert_eq!(
        resolved_launches(&log),
        2,
        "both launches got a secret of their own: {:?}",
        launch_lines(&log)
    );
    supervisor.unload_outcome().unwrap();
}
