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

/// One file of the report. `required` is `always` or the option that requires it (`du=q8`,
/// `du=q4`, `experts=q3k`), as edge0-infer 0.2.0 writes it; the report lists the files of every
/// option, so a file for an option word the launch does not state is not counted.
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
    match missing_files(&stdout, &inspect_args(inspect, &command.args)) {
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

/// The required files the report says are missing; `None` for output that is no report. `checked`
/// is the check's own command line ([`inspect_args`]): a file required by a `key=value` word counts
/// unless the launch states that key with another value (the D/U file the launch does not pick).
pub(crate) fn missing_files(stdout: &str, checked: &[String]) -> Option<Vec<String>> {
    let report: InspectReport = serde_json::from_str(stdout.trim()).ok()?;
    if report.ok {
        return Some(Vec::new());
    }
    Some(
        report
            .files
            .into_iter()
            .filter(|file| !file.exists && needed(file.required.as_deref(), checked))
            .map(|file| file.filename)
            .collect(),
    )
}

/// Whether a file the report requires as `required` is needed by the launch whose check is
/// `checked`: `no` never, a `key=value` word unless `checked` states `key=` another value.
fn needed(required: Option<&str>, checked: &[String]) -> bool {
    match required {
        Some("no") => false,
        Some(word) => match word.split_once('=') {
            Some((key, _)) => {
                let prefix = format!("{key}=");
                let stated: Vec<&String> = checked
                    .iter()
                    .filter(|arg| arg.starts_with(&prefix))
                    .collect();
                stated.is_empty() || stated.iter().any(|arg| arg.as_str() == word)
            }
            None => true,
        },
        None => true,
    }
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

    /// The report shape edge0-infer 0.2.0 writes (`inspect --json` on a folder without its table,
    /// 2026-11-14; the other files cut).
    #[test]
    fn a_report_that_is_not_ok_names_its_missing_required_files() {
        let report = r#"{"adapter":"edge0_145b","delegated":true,"engine":"edge0-strata","ok":false,"files":[
            {"filename":"model.json","required":"always","exists":true,"bytes":1531},
            {"filename":"latent_dense_q8.bin","required":"du=q8","exists":false,"bytes":0},
            {"filename":"latent_dense_q4.bin","required":"du=q4","exists":false,"bytes":0},
            {"filename":"ple-fp8.gguf","required":"always","exists":false,"bytes":0}]}"#;
        let q8 = strings(&["inspect", "--model-option", "du=q8", "--json"]);
        assert_eq!(
            missing_files(report, &q8),
            Some(strings(&["latent_dense_q8.bin", "ple-fp8.gguf"])),
            "the q4 file is not the launch's"
        );
        assert_eq!(
            missing_files(report, &strings(&["inspect", "--json"])),
            Some(strings(&[
                "latent_dense_q8.bin",
                "latent_dense_q4.bin",
                "ple-fp8.gguf"
            ])),
            "a launch that states no D/U word is not judged for the engine"
        );
        assert_eq!(
            missing_files(r#"{"ok":true,"files":[]}"#, &q8),
            Some(Vec::new())
        );
        assert_eq!(missing_files("usage: edge0-infer inspect", &q8), None);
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
