//! The guided setup of an engine the product cannot install on this system (vLLM on Windows runs in
//! WSL2, which Windows sets up for an administrator): four steps, and which of them can be seen
//! from here.
//!
//! Two can. `wsl` is done when `wsl.exe --list --verbose` lists a distribution that runs as WSL 2,
//! and `gpu` when `nvidia-smi` answers inside the selected distribution. We only query a running
//! distribution. `install` and `check` are not reported done. Each WSL command is bounded.
//!
//! [`WslReader`] is the seam: the system's reader runs `wsl.exe`, a test hands in a list, so no test
//! calls WSL. Start at [`steps`].

use super::WSL_DEADLINE;
use crate::platform::process::spawn_owned;
use serde::{Deserialize, Serialize};
use std::io;
use std::process::{Command, Stdio};

/// The steps of the route, by the id the window has words for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepId {
    /// WSL2 is on and holds a distribution.
    Wsl,
    /// The GPU is there for it.
    Gpu,
    /// The engine is installed in the distribution.
    Install,
    /// The installation was found and started once.
    Check,
}

/// One step of the route, as far as it can be seen from here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuidedStep {
    /// Which step.
    pub id: StepId,
    /// Whether it was found done.
    pub done: bool,
    /// What was found, for a step that is done (`WSL 2 with Ubuntu-24.04`).
    pub found: Option<String>,
}

/// The route: its steps and the command of the install step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuidedSetup {
    /// All four steps, in order.
    pub steps: Vec<GuidedStep>,
    /// The command to run in the distribution, with the tested version pinned.
    pub command: Option<String>,
    /// The version that command installs, the route's tested version. On Windows it is vLLM's
    /// Linux pin, which may differ from the version the native install gets.
    pub version: Option<String>,
}

/// A WSL distribution, as `wsl.exe --list --verbose` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Distribution {
    /// Its name (`Ubuntu-24.04`).
    pub(crate) name: String,
    /// The WSL version it runs as, 1 or 2.
    pub(crate) version: u8,
}

/// Why the distributions could not be listed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum WslError {
    /// `wsl.exe` could not be run, or missed its deadline.
    #[error("wsl.exe could not be read: {source}")]
    Run {
        /// The runner's own error.
        #[source]
        source: io::Error,
    },
    /// `wsl.exe` ran and refused: the feature is not on.
    #[error("wsl.exe refused to list distributions (exit code {code:?})")]
    Refused {
        /// The exit code, when it had one.
        code: Option<i32>,
    },
}

/// Who lists the distributions.
pub(crate) trait WslReader: Send + Sync {
    /// The distributions, or why they could not be listed.
    fn distributions(&self) -> Result<Vec<Distribution>, WslError>;
    /// A GPU seen from inside the named distribution, when it can be checked.
    fn gpu(&self, _distribution: &Distribution) -> Option<String> {
        None
    }
}

/// Runs `wsl.exe --list --verbose` as an owned child, bounded by [`WSL_DEADLINE`].
pub(crate) struct SystemWsl;

impl WslReader for SystemWsl {
    fn distributions(&self) -> Result<Vec<Distribution>, WslError> {
        run(&["--list", "--verbose"]).map(|text| parse(&text))
    }

    fn gpu(&self, distribution: &Distribution) -> Option<String> {
        let running = run(&["--list", "--running", "--quiet"]).ok()?;
        if !running
            .lines()
            .any(|line| trimmed(line) == distribution.name)
        {
            return None;
        }
        let result = run(&[
            "--distribution",
            &distribution.name,
            "--exec",
            "/usr/lib/wsl/lib/nvidia-smi",
            "--query-gpu=name,driver_version",
            "--format=csv,noheader",
        ])
        .ok()?;
        let (name, driver) = result.lines().next()?.split_once(',')?;
        let (name, driver) = (name.trim(), driver.trim());
        (!name.is_empty() && !driver.is_empty()).then(|| format!("{name}, driver {driver}"))
    }
}

fn run(args: &[&str]) -> Result<String, WslError> {
    let mut command = Command::new("wsl.exe");
    command
        .args(args)
        .env("WSL_UTF8", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = spawn_owned(&mut command)
        .and_then(|child| child.output_within(&[], WSL_DEADLINE))
        .map_err(|source| WslError::Run { source })?;
    if !output.status.success() {
        return Err(WslError::Refused {
            code: output.status.code(),
        });
    }
    Ok(decode(&output.stdout))
}

/// The text `wsl.exe` wrote: UTF-8 when it was asked for (`WSL_UTF8`), else UTF-16 little endian,
/// which is what an older `wsl.exe` writes whatever is asked.
pub(super) fn decode(bytes: &[u8]) -> String {
    if bytes.contains(&0) {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// The distributions of a `--list --verbose` text: a header (in the language of Windows, so it is
/// skipped by position), then a line per distribution — an optional `*` for the default, the name,
/// the state, the version.
pub(super) fn parse(text: &str) -> Vec<Distribution> {
    text.lines()
        .map(trimmed)
        .filter(|line| !line.is_empty())
        .skip(1)
        .filter_map(|line| {
            let mut words = line.trim_start_matches('*').split_whitespace();
            let name = words.next()?.to_owned();
            let version = words.last()?.parse().ok()?;
            Some(Distribution { name, version })
        })
        .collect()
}

fn trimmed(line: &str) -> &str {
    line.trim_matches(|c: char| c == '\u{feff}' || c.is_whitespace())
}

/// The distributions Docker Desktop keeps for itself are not a place to set an engine up.
fn is_docker_internal(distribution: &Distribution) -> bool {
    distribution.name.starts_with("docker-desktop")
}

fn step(id: StepId, found: Option<String>) -> GuidedStep {
    GuidedStep {
        id,
        done: found.is_some(),
        found,
    }
}

/// The route of an engine whose install step runs `command`: all four steps, `wsl` and `gpu` as
/// found, `install` and `check` not seen.
pub(crate) fn steps(command: &str, version: &str, wsl: &dyn WslReader) -> GuidedSetup {
    let distribution = wsl.distributions().ok().and_then(|distributions| {
        distributions
            .into_iter()
            .find(|entry| entry.version == 2 && !is_docker_internal(entry))
    });
    let found_wsl = distribution
        .as_ref()
        .map(|entry| format!("WSL 2 with {}", entry.name));
    let found_gpu = distribution.as_ref().and_then(|entry| wsl.gpu(entry));
    GuidedSetup {
        steps: vec![
            step(StepId::Wsl, found_wsl),
            step(StepId::Gpu, found_gpu),
            step(StepId::Install, None),
            step(StepId::Check, None),
        ],
        command: Some(command.to_owned()),
        version: Some(version.to_owned()),
    }
}
