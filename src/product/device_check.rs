//! What a llama.cpp build can drive on this PC, asked once right after its install and kept beside
//! its files.
//!
//! A GPU build of llama.cpp starts and passes `--version` whether or not it can use the card: its
//! backend library (`libggml-cuda.so`, `libggml-vulkan.so`) is loaded at start-up, and a library
//! that does not load (a missing CUDA runtime, no Vulkan loader, a symbol an older runtime lacks) is
//! skipped without a word in a release build, so the build runs on the processor. `--list-devices`
//! names the devices the build did load. [`probe`] runs it once, through the builds' probe host (an
//! owned child, started without a shell, with a deadline, its output capped, killed with its group
//! at the deadline), and never while a model serves, because listing devices makes a CUDA context
//! and takes video memory for a moment. The answer, [`DeviceCheck`], is written next to the build
//! ([`write`]) and read back by the Engines facts ([`read`]), which say plainly that a build runs
//! on the processor and why (`engine_facts::compute`).
//!
//! Start at [`probe`]. An answer is kept only when the program was asked and answered in the shape
//! the listing has: a program that does not know the option, one that fails, one that does not
//! finish and a model that serves leave no file, and the build reads as unchecked. The file is a
//! hint about one PC at one time; it is replaced by an install and goes with the folder when the
//! build is removed.

use crate::backends::builds::{ProbeCtx, ProbeHost};
use crate::platform::fs::{Mode, open_regular_within, write_atomic};
use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

/// The file, in the folder of the build.
pub(crate) const FILE: &str = ".device-check.json";

/// The arguments of the listing. They start no model and bind no port.
pub(crate) const ARGS: [&str; 1] = ["--list-devices"];

/// The longest the listing may take: a CUDA context on a cold driver takes a few seconds.
pub(crate) const DEADLINE: Duration = Duration::from_secs(15);

/// The most devices kept, and the most bytes of the file read back.
const MAX_DEVICES: usize = 16;
const MAX_FILE: u64 = 64 * 1024;

/// What the listing of a build said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DeviceCheck {
    /// The build lists a device that is not the processor.
    pub(crate) gpu: bool,
    /// The devices it listed (`CUDA0`, `Vulkan0`), in its order.
    pub(crate) devices: Vec<String>,
}

/// Asks the build at `program` which devices it can drive. `None` when nothing was asked or the
/// answer is none: a model serves, the program could not be run, failed, did not finish, or printed
/// something that is no listing.
pub(crate) fn probe(host: &dyn ProbeHost, ctx: &ProbeCtx, program: &Path) -> Option<DeviceCheck> {
    // The question comes last, right before the process: a model may have started meanwhile.
    if ctx.model_serving() {
        return None;
    }
    let output = host.run(program, &ARGS, DEADLINE).ok()?;
    output.success.then(|| parse(&output.text)).flatten()
}

/// The devices a listing names. The listing is the lines after `Available devices:`, each
/// `<id>: <name> (<memory>)` with an id of letters and a number (`CUDA0`); a listing with the header
/// and no such line has none. Text without the header is no listing.
pub(crate) fn parse(text: &str) -> Option<DeviceCheck> {
    let mut lines = text.lines();
    lines.find(|line| line.trim().eq_ignore_ascii_case("available devices:"))?;
    let devices: Vec<String> = lines
        .filter_map(|line| line.trim().split_once(':').map(|(id, _)| id.trim()))
        .filter(|id| is_device_id(id))
        .take(MAX_DEVICES)
        .map(str::to_owned)
        .collect();
    Some(DeviceCheck {
        gpu: devices.iter().any(|id| !id.starts_with("CPU")),
        devices,
    })
}

/// `CUDA0`, `Vulkan1`: ASCII letters, then digits.
fn is_device_id(text: &str) -> bool {
    let letters = text.chars().take_while(char::is_ascii_alphabetic).count();
    letters > 0 && letters < text.len() && text[letters..].bytes().all(|byte| byte.is_ascii_digit())
}

/// Keeps `check` in `folder`, the folder of the build, atomically and for this user only.
pub(crate) fn write(folder: &Path, check: &DeviceCheck) -> io::Result<()> {
    let bytes = serde_json::to_vec(check).map_err(io::Error::other)?;
    write_atomic(&folder.join(FILE), &bytes, Mode::Private)
}

/// The check kept in `folder`; `None` when there is none or it is no check.
pub(crate) fn read(folder: &Path) -> Option<DeviceCheck> {
    let file = open_regular_within(&folder.join(FILE), MAX_FILE).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(test)]
mod tests;
