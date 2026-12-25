//! The `ib` command line: argument parsing and the dispatch to the command modules. The binary
//! calls [`main`]; the daemon behind `ib daemon` lives in the crate-private `daemon` module.
use crate::args::take_option;
use crate::config::Config;
use crate::daemon;
use crate::launcher::model_summary;
#[cfg(windows)]
use crate::platform;
use crate::platform::paths::default_socket_path;
use crate::platform::signals;
use crate::platform::stdio::error_line;
use crate::{app, doctor, tui};
use catalog_source::CatalogRequest;
use client::{client_get, client_mode, client_post, client_switch};
use error::CliError;
use health::health;
use help::print_help;
use import_history::import_history;
use launch::{LaunchMode, launch, performance_run};
use migrate::migrate;
use profile::profile;
use session::run_one_shot_tui_session;
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod arity;
mod catalog_source;
mod client;
pub(crate) mod error;
mod gateway;
mod health;
mod help;
mod import_history;
mod launch;
mod migrate;
pub(crate) mod profile;
mod session;
#[cfg(all(test, unix))]
mod tests;
mod uninstall_data;

/// Entry point of the `ib` binary: runs the command line and reports a failure on stderr.
///
/// The two lines go through [`error_line!`], not `eprintln!`: `ib daemon` and `ib app` keep SIGPIPE
/// ignored, so their standard error can be a pipe whose reader is gone (the app that started a
/// daemon died), and a `eprintln!` there is a panic on the `EPIPE` — status 101 for a failure that
/// has already been cleaned up after.
pub fn main() -> ExitCode {
    if let Err(error) = signals::disable_core_dumps() {
        error_line!("warning: failed to disable core dumps: {error}");
    }

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            error_line!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), CliError> {
    #[cfg(windows)]
    if env::var_os("INFERENCE_BRAIN_SOCKET").is_none() {
        platform::paths::default_control_socket_path()?;
    }
    let cwd = env::current_dir().map_err(CliError::CurrentDirectory)?;
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().map(String::as_str) == Some("performance-run") {
        return performance_run(&args[1..]);
    }

    let option = take_option(&mut args, "--config")?.map(PathBuf::from);
    // `--verbose` is an option of `ib` itself and comes before the command: after it, the
    // arguments are the command's (`ib launch <model> --verbose` passes it to the server).
    let verbose = args.first().map(String::as_str) == Some("--verbose");
    if verbose {
        args.remove(0);
    }
    // `performance-run` was not the first argument when it was looked for above, so an option
    // came before it: it reads no catalog, which makes `--config` and `--verbose` meaningless
    // there.
    if args.first().map(String::as_str) == Some("performance-run") {
        return Err(CliError::PerformanceRunConfig);
    }
    // A command that takes no argument refuses one before anything runs.
    arity::refuse_extra(&args)?;
    let request = CatalogRequest {
        option,
        working_dir: cwd,
        verbose,
    };
    match invocation_mode(&args) {
        InvocationMode::Help => {
            print_help();
            Ok(())
        }
        // The version reads no catalog: it is what a fresh install is checked with, before any
        // catalog exists (the Windows installer makes none; the setup's first write does).
        InvocationMode::Version => {
            println!("ib {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        InvocationMode::OneShotTui => {
            let catalog = request.resolve(None);
            run_one_shot_tui_session(Config::load(&catalog.path)?, catalog.path)
        }
        InvocationMode::Command => run_command(args, &request),
    }
}

/// Whether a command ends quietly when its output is closed (`ib status | head`). The daemon, the
/// terminal UI, the app and the preferences editor must survive losing their stdout, so they keep
/// Rust's ignored SIGPIPE; every other command dies quietly, as a Unix tool does.
fn restores_sigpipe(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some("daemon" | "tui" | "app") => false,
        Some("hibernation") => args.get(1).map(String::as_str) != Some("settings"),
        _ => true,
    }
}

/// A command word and its arguments. The ones that only talk to a running daemon (or are the
/// app, the terminal UI, or `migrate` and `profile`, which read the catalog as text) answer
/// before any catalog is loaded; the rest load the catalog the lookup of [`catalog_source`] names.
fn run_command(mut args: Vec<String>, request: &CatalogRequest) -> Result<(), CliError> {
    if restores_sigpipe(&args) {
        signals::restore_default_sigpipe();
    }
    if args.first().map(String::as_str) == Some("app") {
        return Ok(app::run_app(args[1..].to_vec())?);
    }
    if args.first().map(String::as_str) == Some("migrate") {
        return migrate(&request.resolve(Some("migrate")).path, args[1..].to_vec());
    }
    if args.first().map(String::as_str) == Some("profile") {
        return profile(&request.resolve(Some("profile")).path, args[1..].to_vec());
    }
    // `ib uninstall-data` deletes the person's folders, a catalog among them: no load either.
    if args.first().map(String::as_str) == Some("uninstall-data") {
        return uninstall_data::uninstall_data(&args[1..]);
    }
    // `ib gateway token` reads the OS keyring, not the catalog: it answers before any load.
    if args.first().map(String::as_str) == Some("gateway") {
        return gateway::gateway(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("hibernation")
        && args.get(1).map(String::as_str) == Some("settings")
    {
        return Ok(app::hibernation_settings::run_editor(
            &default_socket_path(),
        )?);
    }
    if let Some(command) = args.first() {
        if command == "tui" {
            return Ok(tui::run(&default_socket_path())?);
        }
        if let Some(path) = control_read_path(command) {
            return client_get(default_socket_path(), path);
        }
        match command.as_str() {
            "switch" => return client_switch(default_socket_path(), args[1..].to_vec()),
            "mode" => return client_mode(default_socket_path(), args[1..].to_vec()),
            "stop" | "fallback" | "restart" | "shutdown" | "unload" | "start" => {
                return client_post(default_socket_path(), &format!("/{command}"));
            }
            _ => {}
        }
    }
    let command = args.remove(0);
    let catalog = request.resolve(Some(&command));
    if command == "daemon" {
        let (config, refusals) = Config::load_to_start(&catalog.path)?;
        for refusal in refusals {
            eprintln!("starting without a model that cannot run: {refusal}");
        }
        let scrub = crate::product::scrub_line;
        return Ok(daemon::run(config, catalog.path, args, scrub)?);
    }
    run_cli_command(&command, &Config::load(&catalog.path)?, &catalog.path, args)
}

fn run_cli_command(
    command: &str,
    config: &Config,
    config_path: &Path,
    args: Vec<String>,
) -> Result<(), CliError> {
    match command {
        "launch" => launch(config, args, LaunchMode::Run),
        "dry-run" => launch(config, args, LaunchMode::DryRun),
        "models" | "--list" => {
            for model in &config.models {
                println!("{}", model_summary(model));
            }
            Ok(())
        }
        "doctor" => Ok(doctor::run(
            config_path,
            config,
            &args,
            &doctor::DaemonPlaces::of_this_process(),
        )?),
        "import-history" => import_history(config, args),
        "health" => health(config_path, config),
        "print-env" => {
            doctor::print_env(
                config_path,
                config,
                &doctor::DaemonPlaces::of_this_process(),
            );
            Ok(())
        }
        other => Err(CliError::UnknownCommand {
            command: other.to_owned(),
        }),
    }
}

fn control_read_path(command: &str) -> Option<&'static str> {
    match command {
        "hibernation" => Some("/hibernation"),
        "status" => Some("/status"),
        "telemetry" => Some("/telemetry"),
        "stats" => Some("/stats"),
        "events" => Some("/events"),
        "requests" => Some("/requests"),
        "logs" => Some("/logs"),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InvocationMode {
    OneShotTui,
    Help,
    Version,
    Command,
}

fn invocation_mode(args: &[String]) -> InvocationMode {
    match args.first().map(String::as_str) {
        None => InvocationMode::OneShotTui,
        Some("help" | "--help" | "-h") => InvocationMode::Help,
        Some("version" | "--version" | "-V") => InvocationMode::Version,
        Some(_) => InvocationMode::Command,
    }
}
