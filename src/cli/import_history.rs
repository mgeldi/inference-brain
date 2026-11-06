//! `ib import-history`: bring a schema 1 speed history into the profiles of the current catalog.
//!
//! `ib [--config PATH] import-history [--dry-run] <FILE>`. The catalog (`--config`) is loaded as
//! `doctor` loads it. For every row that renders a command, the command's default launch (the
//! plan `ib dry-run` prints) gives the profile id and label the daemon files the row's history
//! under: `LaunchPlan::history_profile`, which the daemon asks too, from the command as the adapter
//! renders it and without probing an engine (`ib profile set` and the desktop preview print the
//! same id, through the same function). `model_history::prepare` folds the file into those
//! profiles and the result is created as `<log dir>/telemetry/model-speeds.json`, private and
//! atomic.
//!
//! The command refuses to replace a history that is already there, and to write while a daemon is
//! running (it would write over the file at its next save): one that answers on the control
//! socket, and one that holds the history's writer lock, which the command takes itself while it
//! creates the file. A dry run makes the same checks and reads the same file, so a dry run that
//! succeeds is a real run that will: it only does not write. The command needs no keyring, network, GPU or daemon, and works for
//! rows whose weights or runtime are missing (their ids then come from the paths alone).

use std::path::PathBuf;

use super::error::CliError;
use super::launch::preview;
use crate::args::{ArgsError, take_flag};
use crate::config::{Config, ConfigError, ModelConfig};
use crate::launch::{LaunchError, LaunchRequest};
use crate::model_history::{
    Claim, Counters, CurrentLaunch, ImportFileError, ImportReport, claim_writer, history_path,
    prepare, require_absent,
};
use crate::platform::paths::{default_log_dir, default_socket_path};
use crate::protocol::client::ControlClient;

#[cfg(test)]
mod tests;

/// Why `ib import-history` stopped. Nothing is written for any of them, except `Import` when
/// the file is in place and only its directory could not be synced.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ImportCommandError {
    #[error(transparent)]
    Args(#[from] ArgsError),
    #[error("import-history needs the schema 1 history file to read")]
    NeedsFile,
    #[error("import-history reads one file; unexpected argument: {argument}")]
    UnexpectedArgument { argument: String },
    #[error("unknown option to import-history: {option}")]
    UnknownOption { option: String },
    #[error("the history file to read needs a path, not an empty one")]
    EmptyPath,
    #[error(
        "there is no log directory to import into: set INFERENCE_BRAIN_LOG_DIR (or HOME, for the default one)"
    )]
    NoLogDirectory,
    #[error(
        "a daemon answers on {}: stop it first, it would write over the imported history at its next save",
        .socket.display()
    )]
    DaemonRunning { socket: PathBuf },
    #[error(transparent)]
    Import(#[from] ImportFileError),
}

/// What was asked of the command.
struct Plan {
    source: PathBuf,
    dry_run: bool,
}

/// Where the imported history goes and which daemon would own it.
struct Places {
    log_dir: PathBuf,
    socket: PathBuf,
}

impl Places {
    /// The places this process is configured for: the environment of a daemon started here.
    fn configured() -> Result<Self, ImportCommandError> {
        Ok(Self {
            log_dir: default_log_dir().ok_or(ImportCommandError::NoLogDirectory)?,
            socket: default_socket_path(),
        })
    }
}

/// The launches of the catalog, and a note for each row that has none.
struct Launches {
    launches: Vec<CurrentLaunch>,
    notes: Vec<String>,
}

/// What a run did.
struct Outcome {
    destination: PathBuf,
    report: ImportReport,
    notes: Vec<String>,
    written: bool,
}

pub(super) fn import_history(config: &Config, args: Vec<String>) -> Result<(), CliError> {
    Ok(run(config, args)?)
}

fn run(config: &Config, args: Vec<String>) -> Result<(), ImportCommandError> {
    let plan = parse(args)?;
    let outcome = execute(config, &plan, &Places::configured()?)?;
    for note in &outcome.notes {
        eprintln!("{note}");
    }
    for line in report_lines(&outcome) {
        println!("{line}");
    }
    Ok(())
}

fn parse(mut args: Vec<String>) -> Result<Plan, ImportCommandError> {
    let dry_run = take_flag(&mut args, "--dry-run");
    if let Some(option) = args.iter().find(|argument| argument.starts_with('-')) {
        return Err(ImportCommandError::UnknownOption {
            option: option.clone(),
        });
    }
    let mut words = args.into_iter();
    let source = words.next().ok_or(ImportCommandError::NeedsFile)?;
    if let Some(argument) = words.next() {
        return Err(ImportCommandError::UnexpectedArgument { argument });
    }
    if source.is_empty() {
        return Err(ImportCommandError::EmptyPath);
    }
    Ok(Plan {
        source: PathBuf::from(source),
        dry_run,
    })
}

/// Reads and folds the history, makes the checks of a write, and writes unless it is a dry run.
fn execute(config: &Config, plan: &Plan, places: &Places) -> Result<Outcome, ImportCommandError> {
    let Launches { launches, notes } = current_launches(config);
    let prepared = prepare(&plan.source, &launches)?;
    let destination = history_path(&places.log_dir);
    require_absent(&destination)?;
    if ControlClient::new(places.socket.clone()).ping() {
        return Err(ImportCommandError::DaemonRunning {
            socket: places.socket.clone(),
        });
    }
    // The lock of the history is kept while the file is made; a dry run only looks at it.
    let claim = claim_writer(&destination, claim_for(plan))?;
    if !plan.dry_run {
        prepared.publish(&destination)?;
    }
    drop(claim);
    Ok(Outcome {
        destination,
        report: prepared.report().clone(),
        notes,
        written: !plan.dry_run,
    })
}

fn claim_for(plan: &Plan) -> Claim {
    if plan.dry_run {
        Claim::Probe
    } else {
        Claim::Hold
    }
}

/// The default launch of every row that renders one. A row that renders none keeps its stored
/// history under the old ids, and says so.
fn current_launches(config: &Config) -> Launches {
    let mut found = Launches {
        launches: Vec::new(),
        notes: Vec::new(),
    };
    for model in &config.models {
        match default_launch(config, model) {
            Ok(launch) => found.launches.push(launch),
            Err(error) => found.notes.push(format!(
                "note: model {} renders no launch ({error}); its stored history keeps its old ids",
                model.key
            )),
        }
    }
    found
}

/// The profile the daemon keys the history of `model` by when it starts the row with the default
/// preset: the one its stats and `/models` read the row's history under.
fn default_launch(config: &Config, model: &ModelConfig) -> Result<CurrentLaunch, LaunchError> {
    let request = LaunchRequest {
        model: model.key.clone(),
        preset: config.settings.default_preset.clone(),
        port: None,
        extra_args: Vec::new(),
    };
    let plan = preview(config, &request)?;
    let profile = plan.history_profile(config).ok_or_else(|| {
        LaunchError::Config(ConfigError::UnknownModel {
            requested: model.key.clone(),
        })
    })?;
    Ok(CurrentLaunch {
        model: model.key.clone(),
        profile_id: profile.id,
        label: profile.label,
    })
}

/// The lines the command prints: what was folded, each total before and after, and what was done
/// with the file.
fn report_lines(outcome: &Outcome) -> Vec<String> {
    let report = &outcome.report;
    let mut lines = vec![
        format!(
            "rows merged: {} ({} profiles folded)",
            report.rows_merged, report.profiles_folded
        ),
        format!("profiles kept under their own id: {}", report.profiles_kept),
        change("profiles", report.profiles_in(), report.profiles_out()),
    ];
    lines.extend(counter_lines(&report.before, &report.after));
    lines.push(if outcome.written {
        format!("written: {}", outcome.destination.display())
    } else {
        format!(
            "dry run: {} is not written; run again without --dry-run to create it",
            outcome.destination.display()
        )
    });
    lines
}

fn counter_lines(before: &Counters, after: &Counters) -> Vec<String> {
    let decimals = |value: f64| format!("{value:.3}");
    let (gpu, system) = (
        (&before.electricity.gpu, &after.electricity.gpu),
        (&before.electricity.system, &after.electricity.system),
    );
    vec![
        change("sessions", before.sessions, after.sessions),
        change("prompt tokens", before.prompt_tokens, after.prompt_tokens),
        change("decode tokens", before.decode_tokens, after.decode_tokens),
        change(
            "prompt seconds",
            decimals(before.prompt_seconds),
            decimals(after.prompt_seconds),
        ),
        change(
            "decode seconds",
            decimals(before.decode_seconds),
            decimals(after.decode_seconds),
        ),
        change(
            "electricity gpu joules",
            decimals(gpu.0.energy_j),
            decimals(gpu.1.energy_j),
        ),
        change(
            "electricity system joules",
            decimals(system.0.energy_j),
            decimals(system.1.energy_j),
        ),
        change(
            "electricity observed requests",
            before.electricity.observed_requests,
            after.electricity.observed_requests,
        ),
        change(
            "electricity reported output tokens",
            before.electricity.reported_output_tokens,
            after.electricity.reported_output_tokens,
        ),
    ]
}

fn change(label: &str, before: impl std::fmt::Display, after: impl std::fmt::Display) -> String {
    format!("{label}: {before} -> {after}")
}
