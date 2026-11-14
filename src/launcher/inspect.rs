//! The engine's own completeness check of a model before a start (`capabilities().inspect`):
//! Edge0's `edge0-infer inspect --model <folder> [--model-option k=v ...] --json`.
//!
//! [`check`] runs it as an owned child with a deadline, before the running model is stopped, with
//! the launch's own model folder and model options, so that the D/U choice is judged as the start
//! will read it. The report is parsed here, at the edge: `ok` and, per file, `filename`, `exists`
//! and `required` (the delegated `inspect` of `edge0-infer`, `tools/cli/serve_delegate_commands.cpp`).
//! Only a report that says `ok: false` and names a missing required file refuses the start; a check
//! that cannot run, times out, or answers with something else lets the start go on, and the
//! engine's own start says what is wrong. Nothing is downloaded or written.

use crate::backend_kind::edge0::InspectCheck;
use crate::launch::argv::matches_option;
use crate::launch::{LaunchCommand, LaunchError};
use serde::Deserialize;
use std::process::{Command, Stdio};

/// The report `inspect --json` writes for a delegated model folder.
#[derive(Debug, Deserialize)]
struct InspectReport {
    ok: bool,
    #[serde(default)]
    files: Vec<InspectedFile>,
}

/// One file of the report. `required` is `yes` or the option that requires it (`du=q8`,
/// `experts=q3k`); a file the selected configuration does not need is not counted.
#[derive(Debug, Deserialize)]
struct InspectedFile {
    filename: String,
    exists: bool,
    #[serde(default)]
    required: Option<String>,
}

/// Refuses the start of `command` when its engine declares a completeness check and that check
/// names a required file the model folder lacks.
pub(crate) fn check(command: &LaunchCommand) -> Result<(), LaunchError> {
    let Some(inspect) = command.backend.capabilities().inspect else {
        return Ok(());
    };
    let Some(stdout) = run(command, inspect) else {
        return Ok(());
    };
    match missing_files(&stdout) {
        Some(missing) if !missing.is_empty() => Err(LaunchError::ModelIncomplete {
            model: command.model_key.clone(),
            missing,
        }),
        _ => Ok(()),
    }
}

/// The arguments of the check: its command, the options of the launch it repeats with their
/// values, and its report words.
pub(crate) fn inspect_args(inspect: &InspectCheck, launch: &[String]) -> Vec<String> {
    let mut args: Vec<String> = inspect
        .command
        .iter()
        .map(|word| (*word).to_owned())
        .collect();
    let mut rest = launch.iter();
    while let Some(argument) = rest.next() {
        let Some(option) = inspect
            .forwarded
            .iter()
            .find(|option| matches_option(argument, option))
        else {
            continue;
        };
        let value = match argument.strip_prefix(*option) {
            Some(inline) if !inline.is_empty() => Some(inline[1..].to_owned()),
            _ => rest.next().cloned(),
        };
        if let Some(value) = value {
            args.extend([(*option).to_owned(), value]);
        }
    }
    args.extend(inspect.report.iter().map(|word| (*word).to_owned()));
    args
}

/// The required files the report says are missing; `None` for output that is no report.
pub(crate) fn missing_files(stdout: &str) -> Option<Vec<String>> {
    let report: InspectReport = serde_json::from_str(stdout.trim()).ok()?;
    if report.ok {
        return Some(Vec::new());
    }
    Some(
        report
            .files
            .into_iter()
            .filter(|file| !file.exists && file.required.as_deref() != Some("no"))
            .map(|file| file.filename)
            .collect(),
    )
}

/// The check's standard output, or `None` when it could not be run in time.
fn run(command: &LaunchCommand, inspect: &InspectCheck) -> Option<String> {
    let mut child = Command::new(&command.program);
    child
        .args(inspect_args(inspect, &command.args))
        .envs(command.env.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = crate::platform::process::spawn_owned(&mut child)
        .ok()?
        .output_within(&[], inspect.deadline)
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::edge0::EDGE0_INSPECT;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_check_repeats_the_folder_and_the_model_options_of_the_launch() {
        let launch = strings(&[
            "serve",
            "--model",
            "/m/Edge0-145B-q3k",
            "--alias",
            "edge0_145b",
            "--model-option",
            "du=q4",
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "2048",
            "--model-option=ple-io=ram",
        ]);
        assert_eq!(
            inspect_args(&EDGE0_INSPECT, &launch),
            strings(&[
                "inspect",
                "--model",
                "/m/Edge0-145B-q3k",
                "--model-option",
                "du=q4",
                "--model-option",
                "ple-io=ram",
                "--json",
            ])
        );
    }

    /// The report shape of `serve_delegate_commands.cpp` (synthetic values).
    #[test]
    fn a_report_that_is_not_ok_names_its_missing_required_files() {
        let report = r#"{"ok":false,"files":[
            {"filename":"model.json","exists":true,"bytes":1531,"required":"yes"},
            {"filename":"latent_dense_q8.bin","exists":false,"bytes":0,"required":"du=q8"},
            {"filename":"ple-fp8.gguf","exists":false,"bytes":0,"required":"yes"}]}"#;
        assert_eq!(
            missing_files(report),
            Some(strings(&["latent_dense_q8.bin", "ple-fp8.gguf"]))
        );
        assert_eq!(missing_files(r#"{"ok":true,"files":[]}"#), Some(Vec::new()));
        assert_eq!(missing_files("usage: edge0-infer inspect"), None);
    }

    #[test]
    fn an_engine_without_a_check_and_a_check_that_cannot_run_let_the_start_go_on() {
        let command = LaunchCommand {
            program: "/synthetic/no-such-edge0-infer".into(),
            args: strings(&["serve", "--model", "/synthetic/folder"]),
            env: Vec::new(),
            model_key: "edge0-test".into(),
            port: crate::units::Port::from(18080),
            backend: crate::backend_kind::BackendKind::Edge0,
            backend_label: "Edge0".into(),
        };
        assert!(check(&command).is_ok());
        let llama = LaunchCommand {
            backend: crate::backend_kind::BackendKind::LlamaCpp,
            ..command
        };
        assert!(check(&llama).is_ok());
    }
}
