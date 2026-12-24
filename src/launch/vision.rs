//! Whether a built launch reads images, as the engine declares it can be told to
//! (`BackendCapabilities::vision`).
//!
//! [`reads`] answers from the plan's own command, never from the catalog row: the projector of the
//! projector engines (`launch::projector`), the flag of the flag engines and, for an engine whose
//! reader is named in its launch template (Edge0), the engine word behind the launcher's wrapper
//! option ([`states_images`]; a bare `--vision` in the row's arguments is not it). `Some(true)` is a
//! launch that loads a reader; `Some(false)` is an engine that could and a launch that does not,
//! or an engine that reads no images at all; `None` is an engine that decides by the model, which
//! this launch has no word in. A projector kept in system memory still reads images, and so does
//! llama.cpp's projector fetched by URL (`--mmproj-url`, `-mmu`). `--no-mmproj` does not stop one:
//! it only decides whether `-hf` downloads a projector, the server loads any path it is given.
//!
//! This module reads no file and starts nothing; whether the model's own weights can read images
//! is not the launch's to say.

use super::argv::{has_option, last_stated_value, wrapped_flags};
use super::plan::LaunchPlan;
use super::projector::{self, Projector};
use crate::backend_kind::vision::{TemplateReader, VisionSwitch};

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
        VisionSwitch::ProjectorAndFlag { .. } => {
            Some(projector::of(plan) != Projector::None || setup_reads(&plan.built().args))
        }
        VisionSwitch::Flag { flag } => Some(has_option(&plan.built().args, flag)),
        // The flag states images with a word of the engine's own that is not its `off`.
        VisionSwitch::FlagWithValue { flag, off, .. } => Some(
            last_stated_value(&plan.built().args, flag)
                .is_some_and(|word| !word.is_empty() && word != off),
        ),
        VisionSwitch::ProjectorInTemplate(reader) => {
            Some(states_images(reader, &plan.built().args))
        }
        VisionSwitch::Own => None,
        VisionSwitch::None => Some(false),
    }
}

/// Whether a built command starts a model Strata's own setup prepared with its pictures on: the
/// setup's result names the reader, so the command names no projector.
pub(crate) fn setup_reads(args: &[String]) -> bool {
    has_option(args, "--setup-result") && has_option(args, "--vision")
}

/// Whether `args` state images for an engine whose reader is named in its launch template: the
/// engine word of `reader` (`--vision`) carried behind the launcher's wrapper option, in either
/// spelling (`--strata-arg --vision`, `--strata-arg=--vision`), as `argv::wrapper_words` reads the
/// line. The same word without its wrapper is no word of the engine (the launcher's own command
/// line has no such option), so it states nothing. This is the one test of "the row states images"
/// for the launch, the launcher's reader template and the product's edit of a row.
pub(crate) fn states_images(reader: &TemplateReader, args: &[String]) -> bool {
    !wrapped_flags(args, reader.wrapper, &[reader.flag]).is_empty()
}
