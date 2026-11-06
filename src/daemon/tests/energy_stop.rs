//! The daemon's stop and the energy ledger: the sampler is joined and the ledger flushed, so the
//! last tick is on disk, and a flush that fails is the daemon's `EnergyFlush`.

use super::daemon_test_config;
use crate::config;
use crate::context_probe::ContextProbeManager;
use crate::daemon::connection::test_connection_context_using;
use crate::daemon::error::DaemonError;
use crate::daemon::stop_energy;
use crate::energy::Owner;
use crate::energy::meter::{Part, Tick};
use crate::energy::store::DayFiles;
use crate::gpu::GpuCollector;
use crate::supervisor::Supervisor;
use crate::telemetry::RequestHistory;
use crate::testkit::TempDir;
use std::sync::{Arc, Mutex};

fn context_with_log_dir(temp: &TempDir) -> crate::control_protocol::context::ConnectionContext {
    let config = daemon_test_config(
        config::parse_config(include_str!(
            "../../../tests/fixtures/supervisor-catalog.toml"
        ))
        .unwrap(),
    );
    let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output_and_log_dir(
        config,
        None,
        false,
        Some(temp.join("state")),
    )));
    test_connection_context_using(
        supervisor,
        Arc::new(Mutex::new(RequestHistory::new(8))),
        Arc::new(GpuCollector::new()),
        Arc::new(ContextProbeManager::new(temp.join("probes"))),
        None,
    )
}

fn a_tick() -> Tick {
    let part = Part {
        joules: 100.0,
        seconds: 1.0,
        watts: 100.0,
    };
    Tick {
        at_ms: crate::clock::unix_ms(),
        seconds: 1.0,
        cpu: Some(part),
        gpu: Some(part),
        gpu_source: None,
        owner: Owner::None,
    }
}

#[test]
fn stopping_joins_the_sampler_and_writes_what_the_ledger_holds() {
    let temp = TempDir::new("daemon-energy");
    let context = context_with_log_dir(&temp);
    context.control.energy().add(&a_tick());
    let files = DayFiles::under(&temp.join("state"));
    assert!(
        files.days().is_empty(),
        "nothing is written before the stop"
    );

    let sampler = std::thread::spawn(|| {});
    stop_energy(sampler, &context).expect("a clean stop");
    assert_eq!(files.days().len(), 1, "the last tick is on disk");
}

#[test]
fn a_ledger_that_cannot_be_written_at_stop_is_the_daemons_energy_flush_error() {
    let temp = TempDir::new("daemon-energy");
    let context = context_with_log_dir(&temp);
    context.control.energy().add(&a_tick());
    // A file where the year directory belongs.
    let year = temp.join(format!(
        "state/telemetry/energy/{}",
        crate::energy::calendar::day_name(
            crate::energy::calendar::utc_day(crate::clock::unix_ms())
        )
        .split('-')
        .next()
        .unwrap()
    ));
    std::fs::write(&year, "in the way").unwrap();

    let sampler = std::thread::spawn(|| {});
    let error = stop_energy(sampler, &context).unwrap_err();
    assert!(matches!(error, DaemonError::EnergyFlush(_)), "{error}");
    assert!(
        error
            .to_string()
            .starts_with("energy history save failed during shutdown: cannot write")
    );
}

#[test]
fn a_sampler_that_panicked_is_reported_and_the_ledger_is_still_flushed() {
    let temp = TempDir::new("daemon-energy");
    let context = context_with_log_dir(&temp);
    context.control.energy().add(&a_tick());
    let sampler = std::thread::spawn(|| {
        // The test's own stand-in for a sampler that died; the harness would print the panic.
        std::panic::resume_unwind(Box::new("sampler gone"));
    });
    let error = stop_energy(sampler, &context).unwrap_err();
    assert!(
        matches!(error, DaemonError::EnergySamplerPanicked),
        "{error}"
    );
    let files = DayFiles::under(&temp.join("state"));
    assert_eq!(files.days().len(), 1);
}
