//! How each engine turns images on: every kind declares one `VisionSwitch`, and the declaration
//! agrees with the artifact table and the knob table of the same kind, so a call site that reads
//! the switch and one that reads those tables never tell two stories.

use super::BackendKind;
use super::edge0::{EDGE0_MODEL_FILES, EDGE0_MODEL_NAMES, EDGE0_READER, STRATA_ARG};
use super::knobs::Knob;
use super::vision::{TemplateReader, VisionSwitch};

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
        BackendKind::Vllm | BackendKind::FreeToken => VisionSwitch::Own,
        // Basalt: one flag with a word of the engine's own (`--vision dynamic`), and the projector
        // inside the model file, so no second artifact and no reader program.
        BackendKind::Basalt => VisionSwitch::FlagWithValue {
            flag: "--vision",
            on: "dynamic",
            off: "off",
        },
        BackendKind::PolyStrata => VisionSwitch::None,
        BackendKind::Edge0 => VisionSwitch::ProjectorInTemplate(&TemplateReader {
            wrapper: "--strata-arg",
            flag: "--vision",
            prefer: &["BF16", "F16"],
            engine_dir: "edge0-strata",
            program: "build/strata-vision",
            templates: &[
                "edge0/models/edge0-145b.json",
                "edge0/models/edge0-120b.json",
            ],
            text_model: "model-skeleton.gguf",
            max_tokens: 1_024,
        }),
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
            VisionSwitch::ProjectorAndFlag { flag, .. }
            | VisionSwitch::Flag { flag }
            | VisionSwitch::FlagWithValue { flag, .. } => flag,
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
        let prefer = match kind.capabilities().vision {
            VisionSwitch::ProjectorKey { prefer }
            | VisionSwitch::ProjectorAndFlag { prefer, .. } => prefer,
            VisionSwitch::ProjectorInTemplate(reader) => reader.prefer,
            _ => continue,
        };
        let mut words = prefer.to_vec();
        words.sort_unstable();
        assert_eq!(words, ["BF16", "F16"], "{}", kind.as_str());
    }
}

/// Edge0 is the one kind whose reader is named in the engine's launch template, and its row's key is
/// the way to name the reader file: `--mmproj` is a llama.cpp spelling its artifact table does not
/// take, so the declaration is no projector of the artifact table (the test above).
#[test]
fn edge0_alone_names_its_reader_in_the_launch_template() {
    for kind in BackendKind::ALL {
        let declared = kind.capabilities().vision;
        let in_template = matches!(declared, VisionSwitch::ProjectorInTemplate(_));
        assert_eq!(in_template, kind == BackendKind::Edge0, "{}", kind.as_str());
        assert_eq!(
            declared.reader_on_processor(),
            in_template,
            "{}",
            kind.as_str()
        );
        assert_eq!(
            declared.reader_on_demand(),
            kind == BackendKind::Strata,
            "{}: only Strata starts its reader with the first picture",
            kind.as_str()
        );
        // Nothing of the reader stands on the card for Edge0's program and for Basalt, whose
        // encoder runs inside the engine at no cost of the card at rest.
        assert_eq!(
            declared.adds_nothing_to_the_card(),
            in_template || kind == BackendKind::Basalt,
            "{}",
            kind.as_str()
        );
    }
}

/// The wrapper the reader's flag travels behind is the option the kind's own engine words travel
/// behind (`--strata-arg`, the thinking level's), and the declaration is the one constant the kind
/// publishes.
#[test]
fn the_template_readers_flag_travels_behind_the_kinds_engine_wrapper() {
    let VisionSwitch::ProjectorInTemplate(reader) = BackendKind::Edge0.capabilities().vision else {
        panic!("Edge0 names its reader in the launch template");
    };
    assert_eq!(*reader, EDGE0_READER);
    assert_eq!((reader.wrapper, reader.flag), (STRATA_ARG, "--vision"));
    let effort = (BackendKind::Edge0.spec().knobs.iter())
        .find(|decl| decl.knob == Knob::Reasoning)
        .expect("Edge0 declares the thinking level");
    assert_eq!(effort.wrapper, Some(reader.wrapper));
    assert!(
        !BackendKind::Edge0
            .spec()
            .knobs
            .iter()
            .any(|decl| decl.knob == Knob::Vision),
        "the flag is a word of `--strata-arg`, not a typed field of the page"
    );
}

/// The places the declaration names: one launch template per model family of the pinned engine, in
/// the template folder the launch contract names, the reader program below the engine directory
/// and the skeleton of the model folder.
#[test]
fn the_template_reader_names_the_places_of_the_pinned_engine() {
    assert_eq!(EDGE0_READER.engine_dir, "edge0-strata");
    assert_eq!(EDGE0_READER.program, "build/strata-vision");
    assert_eq!(EDGE0_READER.max_tokens, 1_024);
    assert!(EDGE0_MODEL_FILES.contains(&EDGE0_READER.text_model));
    assert_eq!(
        EDGE0_READER.text_model, "model-skeleton.gguf",
        "the text model is the skeleton the fit reads"
    );
    for name in EDGE0_MODEL_NAMES {
        let family = name
            .strip_suffix("-q3k")
            .or_else(|| name.strip_suffix("-fp4"))
            .unwrap_or(name);
        let template = format!("edge0/models/{family}.json");
        assert!(
            EDGE0_READER.templates.contains(&template.as_str()),
            "{name}: no template {template}"
        );
    }
    assert_eq!(EDGE0_READER.templates.len(), 2, "one per model family");
    for path in EDGE0_READER.templates.iter().chain(&[EDGE0_READER.program]) {
        assert!(
            !path.starts_with('/') && !path.contains(".."),
            "{path}: a place below the engine directory"
        );
    }
}
