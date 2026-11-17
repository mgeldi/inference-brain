//! Whether a built launch reads images, as the engine declares it can be told to
//! (`BackendCapabilities::vision`).
//!
//! [`reads`] answers from the plan's own command, never from the catalog row: the projector of the
//! projector engines (`launch::projector`) and the flag of the flag engines. `Some(true)` is a
//! launch that loads a reader; `Some(false)` is an engine that could and a launch that does not,
//! or an engine that reads no images at all; `None` is an engine that decides by the model, which
//! this launch has no word in. A projector kept in system memory still reads images, and so does
//! llama.cpp's projector fetched by URL (`--mmproj-url`, `-mmu`). `--no-mmproj` does not stop one:
//! it only decides whether `-hf` downloads a projector, the server loads any path it is given.
//!
//! This module reads no file and starts nothing; whether the model's own weights can read images
//! is not the launch's to say.

use super::argv::has_option;
use super::plan::LaunchPlan;
use super::projector::{self, Projector};
use crate::backend_kind::vision::VisionSwitch;

/// The options that name llama.cpp's projector by URL, which it downloads and loads.
const PROJECTOR_URL_FLAGS: [&str; 2] = ["--mmproj-url", "-mmu"];

/// Whether the launch of `plan` reads images: see the module header for the three answers.
pub(crate) fn reads(plan: &LaunchPlan) -> Option<bool> {
    match plan.spec().caps.vision {
        VisionSwitch::ProjectorKey { .. } => Some(
            projector::of(plan) != Projector::None
                || PROJECTOR_URL_FLAGS
                    .iter()
                    .any(|flag| has_option(&plan.built().args, flag)),
        ),
        VisionSwitch::ProjectorAndFlag { .. } => Some(projector::of(plan) != Projector::None),
        VisionSwitch::Flag { flag } => Some(has_option(&plan.built().args, flag)),
        VisionSwitch::Own => None,
        // Off until the launch work of the Edge0 reader fills it: `Some(true)` for a command that
        // states the wrapped flag.
        VisionSwitch::ProjectorInTemplate(_) | VisionSwitch::None => Some(false),
    }
}
