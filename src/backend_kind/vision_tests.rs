//! How each engine turns images on: every kind declares one `VisionSwitch`, and the declaration
//! agrees with the artifact table and the knob table of the same kind, so a call site that reads
//! the switch and one that reads those tables never tell two stories.

use super::BackendKind;
use super::knobs::Knob;
use super::vision::VisionSwitch;

/// What each kind is declared to do. The match is exhaustive: a new kind fails to compile here
/// until someone has decided how it turns images on.
fn declared(kind: BackendKind) -> VisionSwitch {
    match kind {
        BackendKind::LlamaCpp => VisionSwitch::ProjectorKey {
            prefer: &["F16", "BF16"],
        },
        BackendKind::Strata => VisionSwitch::ProjectorAndFlag {
            flag: "--vision",
            prefer: &["BF16", "F16"],
        },
        BackendKind::NInfer => VisionSwitch::Flag { flag: "--vision" },
        BackendKind::Vllm | BackendKind::FreeToken | BackendKind::Edge0 => VisionSwitch::Own,
        BackendKind::PolyStrata => VisionSwitch::None,
    }
}

#[test]
fn every_kind_declares_how_it_turns_images_on() {
    for kind in BackendKind::ALL {
        assert_eq!(
            kind.capabilities().vision,
            declared(kind),
            "{}",
            kind.as_str()
        );
    }
}

/// An engine loads a projector exactly when its artifact table names the `--mmproj` option: the
/// launch's own reading (`launch::projector`) goes by that table, so the declaration must too.
#[test]
fn a_projector_is_declared_where_the_artifact_table_names_one() {
    for kind in BackendKind::ALL {
        let names_projector = kind
            .capabilities()
            .artifact_arguments
            .additional
            .iter()
            .any(|option| option.names.contains(&"--mmproj"));
        let declares_projector = matches!(
            kind.capabilities().vision,
            VisionSwitch::ProjectorKey { .. } | VisionSwitch::ProjectorAndFlag { .. }
        );
        assert_eq!(names_projector, declares_projector, "{}", kind.as_str());
    }
}

/// The flag a kind declares is the flag its knob table reads as the switch, so the typed profile
/// and the row's `args` speak of the same option.
#[test]
fn a_declared_flag_is_the_flag_of_the_kinds_vision_knob() {
    for kind in BackendKind::ALL {
        let flag = match kind.capabilities().vision {
            VisionSwitch::ProjectorAndFlag { flag, .. } | VisionSwitch::Flag { flag } => flag,
            _ => continue,
        };
        let spelled = kind
            .spec()
            .knobs
            .iter()
            .any(|decl| decl.knob == Knob::Vision && decl.flags.contains(&flag));
        assert!(
            spelled,
            "{}: no vision knob is spelled {flag}",
            kind.as_str()
        );
    }
}

/// The quant words a projector is picked by are the two a projector file comes in, each once.
#[test]
fn the_wanted_quant_words_name_both_projector_quants_once() {
    for kind in BackendKind::ALL {
        let (VisionSwitch::ProjectorKey { prefer } | VisionSwitch::ProjectorAndFlag { prefer, .. }) =
            kind.capabilities().vision
        else {
            continue;
        };
        let mut words = prefer.to_vec();
        words.sort_unstable();
        assert_eq!(words, ["BF16", "F16"], "{}", kind.as_str());
    }
}
