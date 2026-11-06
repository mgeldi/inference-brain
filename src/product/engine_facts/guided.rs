//! The guided setup of an engine the product cannot install on this system (vLLM on Windows runs in
//! WSL2, which Windows sets up for an administrator): four steps, and which of them can be seen
//! from here.
//!
//! Two can. `wsl` is done when `wsl.exe --list --verbose` lists a distribution that runs as WSL 2,
//! and `gpu` when the product's hardware inventory holds an NVIDIA card (its driver is what gives
//! WSL the GPU). `install` and `check` happen inside the distribution, where the product does not
//! look, so they are never reported done; the window says the steps are the way and that it cannot
//! check them. Nothing here installs anything or starts an engine: `wsl.exe` is run to list the
//! distributions, once, for 5 seconds at most.
//!
//! [`WslReader`] is the seam: the system's reader runs `wsl.exe`, a test hands in a list, so no test
//! calls WSL. Start at [`steps`].

use super::WSL_DEADLINE;
use crate::platform::process::spawn_owned;
use crate::product::types::HardwareInventory;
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
}

/// Runs `wsl.exe --list --verbose` as an owned child, bounded by [`WSL_DEADLINE`].
pub(crate) struct SystemWsl;

impl WslReader for SystemWsl {
    fn distributions(&self) -> Result<Vec<Distribution>, WslError> {
        let mut command = Command::new("wsl.exe");
        command
            .args(["--list", "--verbose"])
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
        Ok(parse(&decode(&output.stdout)))
    }
}

/// The text `wsl.exe` wrote: UTF-8 when it was asked for (`WSL_UTF8`), else UTF-16 little endian,
/// which is what an older `wsl.exe` writes whatever is asked.
pub(super) fn decode(bytes: &[u8]) -> String {
    if bytes.contains(&0) {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| <[u8; 2]>::try_from(pair).map_or(0, u16::from_le_bytes))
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
        .map(|line| line.trim_matches(|c: char| c == '\u{feff}' || c.is_whitespace()))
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

/// The distributions Docker Desktop keeps for itself are not a place to set an engine up.
fn is_docker_internal(distribution: &Distribution) -> bool {
    distribution.name.starts_with("docker-desktop")
}

fn wsl_step(read: Result<Vec<Distribution>, WslError>) -> GuidedStep {
    let found = match read {
        Ok(distributions) => distributions
            .into_iter()
            .find(|distribution| distribution.version == 2 && !is_docker_internal(distribution))
            .map(|distribution| format!("WSL 2 with {}", distribution.name)),
        // The step reads as not done; its words say how to do it.
        Err(_) => None,
    };
    GuidedStep {
        id: StepId::Wsl,
        done: found.is_some(),
        found,
    }
}

fn gpu_step(hardware: &HardwareInventory) -> GuidedStep {
    let found = hardware.gpu.first().map(|gpu| match &gpu.driver {
        Some(driver) => format!("{}, driver {driver}", gpu.name),
        None => gpu.name.clone(),
    });
    GuidedStep {
        id: StepId::Gpu,
        done: found.is_some(),
        found,
    }
}

/// The route of an engine whose install step runs `command`: all four steps, `wsl` and `gpu` as
/// found, `install` and `check` not seen.
pub(crate) fn steps(
    command: &str,
    hardware: &HardwareInventory,
    wsl: &dyn WslReader,
) -> GuidedSetup {
    let unseen = |id| GuidedStep {
        id,
        done: false,
        found: None,
    };
    GuidedSetup {
        steps: vec![
            wsl_step(wsl.distributions()),
            gpu_step(hardware),
            unseen(StepId::Install),
            unseen(StepId::Check),
        ],
        command: Some(command.to_owned()),
    }
}
