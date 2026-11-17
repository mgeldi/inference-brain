//! The vision projector of a launch: the file the card holds for it.
//!
//! A model that takes images loads a second artifact, the projector (`mmproj`), and the engine
//! puts it **on the card** unless the launch says it keeps it in system memory. The projector is
//! then part of what a launch of that model needs on the GPU, at the size of its file, and the
//! estimate has to count it: a vision model looks smaller than it is without it.
//!
//! The reading is the launch's, not the catalog row's: [`of`] answers from the plan's own
//! projector path and its offload switch. The path is looked up by the **flag** the engine's
//! artifact table declares for the projector (`backend_kind::artifacts`: `--mmproj`, `-mm` on
//! llama.cpp) and read off the built command, the way the artifact check of the same launch
//! reads it — so the file the fit weighs is the file the launch is given, on an engine whose knob
//! table has no projector field of its own (Strata's projector is the adapter's, written from the
//! row's `mmproj` for a `--vision` launch). The offload switch stays the engine's knob field
//! (`Knob::Vision`, `offload`): llama.cpp's `--mmproj-offload`; an engine that names no such
//! field keeps what it is given on the card. A launch that names no projector has none; one that
//! keeps it off the card is not counted on it, and neither is a reader the engine starts on demand
//! (`VisionSwitch::reader_on_demand`, Strata) in a launch that decodes one request at a time: it
//! holds no memory between pictures and takes the processor when the card has none to give. The
//! reader that Edge0's launch template names is a program of its own on the processor
//! (`VisionSwitch::reader_on_processor`): the command carries no projector option, the file is the
//! row's and the launcher's, and nothing of it ever stands on the card.
//!
//! The path is the command's, so it is absolute for a row of the catalog (`launcher::plan`
//! joins the row key under `model_dir` before the adapter renders it) and exactly as written for
//! a raw argument. Weighing it is the caller's, as weighing the weights is (`launcher::preflight`):
//! this module reads no file, and hands back the path with [`ProjectorBytes::Unknown`] as the
//! state a caller reports when the file is not there or cannot be read — the estimate says
//! nothing then, and never counts a projector as zero.

use std::path::PathBuf;

use super::argv;
use super::plan::LaunchPlan;
use super::vision::states_images;
use crate::backend_kind::knobs::Knob;
use crate::backend_kind::vision::VisionSwitch;

/// The flag every engine that loads a vision projector names in its **artifact table**: the
/// option whose value is the file the card holds. An engine whose table names no such option
/// loads no projector, whatever its row key holds.
const PROJECTOR_FLAG: &str = "--mmproj";

/// What a launch does with its projector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Projector {
    /// The launch names no projector: nothing of it stands on the card.
    None,
    /// It names one and keeps it off the card (`--no-mmproj-offload`, or the typed knob that
    /// turns the projector off, or the reader program of Edge0's launch template, which runs on
    /// the processor): system memory holds it.
    OffCard,
    /// It names one the engine starts with the first picture and stops after a while without one:
    /// nothing of it stands on the card between pictures ([`stands_on_card`]).
    OnDemand(PathBuf),
    /// It names one the card holds: the file as the command names it.
    OnCard(PathBuf),
}

/// The projector of `plan`'s launch: the path its command names, and where the engine puts it.
pub(crate) fn of(plan: &LaunchPlan) -> Projector {
    if let VisionSwitch::ProjectorInTemplate(reader) = plan.spec().caps.vision {
        // The command carries no `--mmproj`: the reader is a program the launch template starts,
        // so the flag behind the wrapper is the whole of the launch's say, and none of it is on the
        // card.
        return if states_images(reader, &plan.built().args) {
            Projector::OffCard
        } else {
            Projector::None
        };
    }
    let Some(path) = projector_from_artifacts(plan) else {
        return Projector::None;
    };
    let path = PathBuf::from(path);
    if plan.command_states(Knob::Vision, "offload") == Some("off") {
        Projector::OffCard
    } else if stands_on_card(plan) {
        Projector::OnCard(path)
    } else {
        Projector::OnDemand(path)
    }
}

/// Whether a reader that `plan`'s launch loads stands on the card for as long as the model runs:
/// always, unless the engine starts it on demand and the launch decodes one request at a time (two
/// or more at once keep the reader on the card, as upstream's reader does), or the reader is a
/// program on the processor, which never stands on it.
pub(crate) fn stands_on_card(plan: &LaunchPlan) -> bool {
    if plan.spec().caps.vision.reader_on_processor() {
        return false;
    }
    let together = (plan.command_states(Knob::Slots, "count"))
        .and_then(|count| count.parse::<u64>().ok())
        .is_some_and(|count| count >= 2);
    !plan.spec().caps.vision.reader_on_demand() || together
}

/// The projector path of `plan`'s launch, looked up by the projector **flag** of the engine's
/// artifact table and read off its built command: the last value the command states for any of
/// the option's names, in the `--mmproj path` and the `--mmproj=path` spelling. It is the one
/// reading `ArtifactArguments::validate` makes of the same launch, so the file the fit weighs is
/// the file the launch is given; a projector option the command does not carry is no projector.
fn projector_from_artifacts(plan: &LaunchPlan) -> Option<String> {
    plan.spec()
        .artifacts
        .additional
        .iter()
        .find(|artifact| artifact.names.contains(&PROJECTOR_FLAG))
        .and_then(|artifact| argv::last_option_value(&plan.built().args, artifact.names))
}

/// The projector as the estimate counts it: the projector of a launch, weighed. `Absent` covers
/// both a launch with no projector and one whose projector stays in system memory, because
/// neither stands on the card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ProjectorBytes {
    /// Nothing of it stands on the card. The default: a launch with no plan, and a row whose
    /// engine has no projector, state no bytes.
    #[default]
    Absent,
    /// The card holds a projector of these bytes.
    Known(u64),
    /// The card holds one whose file the caller could not weigh: the estimate says nothing, as it
    /// does for weights it cannot measure, and never counts it as zero.
    Unknown,
}

impl ProjectorBytes {
    /// The projector's MiB: `Some(0)` for a card that holds none, the file's whole MiB for one
    /// that does, and `None` for a launch the estimate has nothing to say about.
    pub(crate) fn mib(self) -> Option<u64> {
        match self {
            Self::Absent => Some(0),
            Self::Known(bytes) => Some(bytes / BYTES_PER_MIB),
            Self::Unknown => None,
        }
    }

    /// The bytes of a projector file as the estimate takes them: a file the caller weighed is
    /// `Known`, at its size (a placeholder of no bytes adds nothing, which is what it is), and a
    /// file that is not there, or cannot be read, is `Unknown`. The one difference from the
    /// weights is that the estimate sets no floor on this file: the launch loads what the engine
    /// is given, and a small projector is a small one.
    pub(crate) fn on_card(bytes: Option<u64>) -> Self {
        bytes.map_or(Self::Unknown, Self::Known)
    }
}

const BYTES_PER_MIB: u64 = 1_048_576;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::builds::EngineBuilds;
    use crate::config::{Config, parse_config};
    use crate::launch::LaunchRequest;
    use crate::launch::plan::{LaunchPlan, LaunchRole};

    const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");
    /// The rows of the fit fixture, whose Strata row states `--vision` beside the placement flags
    /// and names the projector its card holds.
    const FIT_CATALOG: &str = include_str!("../../tests/fixtures/fit-catalog.toml");
    const MIB: u64 = 1_048_576;
    const MODEL_DIR: &str = "/tmp/inference-test-models";

    /// The plan of `key` of `source`, with `mmproj` as its row key and `args` written over its
    /// own arguments (an empty `args` leaves the row's arguments as the fixture states them).
    fn plan_in(source: &str, key: &str, args: &[&str], mmproj: Option<&str>) -> LaunchPlan {
        let mut config: Config = parse_config(source).expect("parse the fixture catalog");
        let model = config
            .models
            .iter_mut()
            .find(|model| model.key == key)
            .expect("the fixture has the model");
        if !args.is_empty() {
            model.args = args.iter().map(ToString::to_string).collect();
        }
        model.mmproj = mmproj.map(str::to_owned);
        let request = LaunchRequest {
            model: key.to_owned(),
            preset: "balanced".to_owned(),
            port: None,
            extra_args: Vec::new(),
        };
        LaunchPlan::resolve(
            &config,
            &EngineBuilds::static_only(),
            &request,
            LaunchRole::Preview,
        )
        .unwrap_or_else(|error| panic!("the fixture launch of {key} resolves: {error}"))
    }

    /// The plan of `key` of the plain fixture catalog, with `args` and `mmproj` written in.
    fn plan_of(key: &str, args: &[&str], mmproj: Option<&str>) -> LaunchPlan {
        plan_in(CATALOG, key, args, mmproj)
    }

    /// The projector of a llama.cpp row that names `mmproj` and states `args`.
    fn llama(args: &[&str], mmproj: Option<&str>) -> Projector {
        of(&plan_of("llama-test", args, mmproj))
    }

    #[test]
    fn a_row_that_names_no_projector_has_none() {
        assert_eq!(llama(&["-ngl", "99"], None), Projector::None);
        assert_eq!(
            of(&plan_of("freetoken-test", &[], Some("mmproj.gguf"))),
            Projector::None,
            "FreeToken takes no projector: the command names none"
        );
    }

    #[test]
    fn the_projector_the_command_names_is_on_the_card() {
        // The row key, read as the path the command names (under `model_dir`).
        assert_eq!(
            llama(&["-ngl", "99"], Some("vision/mmproj.gguf")),
            Projector::OnCard(PathBuf::from(
                "/tmp/inference-test-models/vision/mmproj.gguf"
            )),
            "the engine offloads a projector it is given, so the card holds it"
        );
        // A raw argument states the same setting and counts as the launch's own.
        assert_eq!(
            llama(&["--mmproj", "/elsewhere/mmproj.gguf"], None),
            Projector::OnCard(PathBuf::from("/elsewhere/mmproj.gguf")),
            "the command is the reading, not the row key"
        );
    }

    #[test]
    fn a_projector_the_launch_keeps_off_the_card_is_not_on_it() {
        assert_eq!(
            llama(&["--no-mmproj-offload"], Some("m.gguf")),
            Projector::OffCard,
            "the raw switch"
        );
        assert_eq!(
            llama(&["--mmproj-offload"], Some("m.gguf")),
            Projector::OnCard(PathBuf::from("/tmp/inference-test-models/m.gguf")),
            "and the switch the other way is the engine's own default"
        );
    }

    #[test]
    fn a_projector_file_that_was_not_weighed_is_unknown_and_never_zero() {
        assert_eq!(ProjectorBytes::on_card(None), ProjectorBytes::Unknown);
        assert_eq!(
            ProjectorBytes::on_card(Some(0)).mib(),
            Some(0),
            "a placeholder file the caller did weigh is measured, and costs nothing"
        );
        assert_eq!(ProjectorBytes::on_card(Some(5 * MIB)).mib(), Some(5));
        assert_eq!(
            ProjectorBytes::on_card(Some(5 * MIB + 1_000)).mib(),
            Some(5),
            "whole MiB, the way the weights are counted"
        );
        assert_eq!(
            ProjectorBytes::Absent.mib(),
            Some(0),
            "nothing on the card is a figure, not an unknown"
        );
        assert_eq!(
            ProjectorBytes::Unknown.mib(),
            None,
            "an unweighed file stops the estimate"
        );
        assert_eq!(
            ProjectorBytes::default(),
            ProjectorBytes::Absent,
            "a launch with no plan to read states nothing"
        );
    }

    /// An engine whose **artifact table** names no projector option has none, whatever its row key
    /// holds: the reading is the command's, and a projector the command does not carry is not on
    /// the card. PolyStrata is one of them: its table lists the runtime, the server, the engine,
    /// the expert-profile seed, the draft block and the tokenizer, and no `--mmproj`.
    #[test]
    fn an_engine_whose_artifact_table_names_no_projector_names_none() {
        for key in ["vllm-test", "ninfer-test", "freetoken-test"] {
            let plan = plan_of(key, &[], Some("mmproj.gguf"));
            assert_eq!(
                of(&plan),
                Projector::None,
                "{key}: its engine states no projector option, so the launch loads none"
            );
        }
        let polystrata = plan_in(FIT_CATALOG, "polystrata-test", &[], Some("mmproj.gguf"));
        assert_eq!(
            of(&polystrata),
            Projector::None,
            "PolyStrata's table names no projector: the row key reaches no command"
        );
    }

    /// The projector is read by the **flag** the engine's artifact table declares for it, not by
    /// a knob field of the engine: Strata's adapter writes `--mmproj <path>` for a `--vision`
    /// launch (R-14) from the row's `mmproj`, and the engine names no `Vision` field for it. The
    /// pack rule of the fit places that file on the card, so it has to be found.
    #[test]
    fn a_strata_vision_launch_names_the_projector_its_adapter_writes() {
        let strata = plan_in(
            FIT_CATALOG,
            "strata-vision",
            &[],
            Some("strata/mmproj.gguf"),
        );
        let file = PathBuf::from(format!("{MODEL_DIR}/strata/mmproj.gguf"));
        assert_eq!(
            of(&strata),
            Projector::OnDemand(file.clone()),
            "the built command carries the projector the row names, and the engine starts its \
             reader with the first picture: nothing of it stands on the card"
        );
        // Two requests at once keep the reader on the card.
        let together = plan_in(
            FIT_CATALOG,
            "strata-vision",
            &[
                "--pack",
                "${model_dir}/strata/pack",
                "--expert-cache",
                "auto",
                "--kv",
                "int8",
                "--vram-reserve-mib",
                "512",
                "--image-max-tokens",
                "1024",
                "--vision",
                "--batch",
                "2",
            ],
            Some("strata/mmproj.gguf"),
        );
        assert_eq!(of(&together), Projector::OnCard(file));
        assert!(stands_on_card(&together) && !stands_on_card(&strata));
        // The same row without `--vision` loads no projector: the adapter writes no `--mmproj`,
        // and an absent flag is the launch's own state, not a figure to guess at.
        let no_vision = plan_in(
            FIT_CATALOG,
            "strata-vision",
            &[
                "--pack",
                "${model_dir}/strata/pack",
                "--mtp",
                "${model_dir}/strata/mtp",
                "--expert-cache",
                "auto",
                "--kv",
                "int8",
                "--kv-resident",
                "4096",
                "--vram-reserve-mib",
                "512",
            ],
            None,
        );
        assert_eq!(of(&no_vision), Projector::None);
    }

    /// Both spellings of the engine's projector option are the artifact table's reading: llama.cpp
    /// lists `-mm` beside `--mmproj`.
    #[test]
    fn the_projector_option_spelling_the_artifact_table_lists_is_the_reading() {
        assert_eq!(
            llama(&["-mm", "/elsewhere/mmproj.gguf"], None),
            Projector::OnCard(PathBuf::from("/elsewhere/mmproj.gguf")),
            "the table's short name for the same artifact"
        );
        assert_eq!(
            llama(&["--mmproj=/elsewhere/mmproj.gguf"], None),
            Projector::OnCard(PathBuf::from("/elsewhere/mmproj.gguf")),
            "the inline spelling of the option"
        );
    }
}
