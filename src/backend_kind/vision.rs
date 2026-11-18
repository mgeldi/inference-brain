//! How an engine turns images on, declared once per kind as `BackendCapabilities::vision`.
//!
//! An engine reads images through a second artifact (the projector, `mmproj`), through a flag,
//! through a flag that takes a word of its own, on its own, or through a reader program that its
//! launch template names, and a call site that has to tell them apart asks [`VisionSwitch`] instead
//! of branching on the kind. Start at
//! [`VisionSwitch`]; the table of each kind is in `capabilities` (and `edge0`), next to its other
//! declarations.
//!
//! What the switch means for the **catalog row** is the product's to apply
//! (`ProductAction::SetVision`); what it means for a **launch** is read by `launch::vision`. This
//! module only names the engine's own way, and the quant words a projector file is picked by.

use std::path::{Path, PathBuf};

/// The engine's way to read images, as the row and the command state it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VisionSwitch {
    /// The row's `mmproj` key names the projector file the command passes (`--mmproj`), and the
    /// typed `vision.projector` turns it on or off: llama.cpp.
    ProjectorKey {
        /// The quant words of a projector file's name, the first wanted first.
        prefer: &'static [&'static str],
    },
    /// The row's `mmproj` key **and** one flag in the row's `args`: Strata's adapter passes the
    /// projector to its vision reader only for a launch that states the flag.
    ProjectorAndFlag {
        /// The flag that turns the reader on.
        flag: &'static str,
        /// The quant words of a projector file's name, the first wanted first.
        prefer: &'static [&'static str],
    },
    /// One flag in the row's `args`, and no projector file: the weights carry the reader (NInfer).
    Flag {
        /// The flag that turns the reader on.
        flag: &'static str,
    },
    /// One flag in the row's `args`, with a word of its own, and no projector file: the engine
    /// reads the projector out of the model file, so the word is all a row needs (Basalt's
    /// `--vision dynamic`). Turning the images on writes the pair; turning them off takes it away,
    /// which is the engine's own default.
    FlagWithValue {
        /// The flag that states the images.
        flag: &'static str,
        /// The word that turns the reader on.
        on: &'static str,
        /// The word that turns it off. A row that states the flag with this word reads no images.
        off: &'static str,
    },
    /// The row's `mmproj` key names the reader file, one engine word of the row's `args` (behind
    /// the launcher's wrapper option) states the images, and the reader program is the one the
    /// engine's **launch template** names: the launcher writes that `vision` object before a start
    /// that states images (Edge0, whose `edge0-infer serve` takes no word for it).
    ProjectorInTemplate(&'static TemplateReader),
    /// The engine decides by the model whether it reads images, and the launch has no word in it
    /// (vLLM, FreeToken).
    Own,
    /// The engine reads no images (PolyStrata).
    None,
}

/// What an engine whose reader is named in its launch template declares: the words of the row, the
/// template files the reader is written into and the places of the reader program and the text
/// model it is started with (Edge0's `EDGE0_READER`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TemplateReader {
    /// The launcher's option that carries one word of the engine's own command line
    /// (`--strata-arg`), behind which the flag travels.
    pub(crate) wrapper: &'static str,
    /// The engine word that states images (`--vision`), carried behind the wrapper.
    pub(crate) flag: &'static str,
    /// The quant words of a reader file's name, the first wanted first.
    pub(crate) prefer: &'static [&'static str],
    /// The engine directory below the runtime folder (`edge0-strata`).
    pub(crate) engine_dir: &'static str,
    /// The reader program below the engine directory (`build/strata-vision`); a Windows install
    /// adds `.exe`.
    pub(crate) program: &'static str,
    /// The launch template files below the engine directory that hold the `vision` object, as
    /// the engine reads one per model.
    pub(crate) templates: &'static [&'static str],
    /// The text model the reader is started with, in the model folder (`model-skeleton.gguf`).
    pub(crate) text_model: &'static str,
    /// The most tokens one picture may take (the `max_tokens` of the `vision` object).
    pub(crate) max_tokens: u32,
}

impl TemplateReader {
    /// The reader program of an install whose engine directory is `engine_dir`, with the suffix
    /// the system gives a program: the one place both the launcher and the switch read it from.
    pub(crate) fn program_in(&self, engine_dir: &Path, exe_suffix: &str) -> PathBuf {
        let path = self
            .program
            .split('/')
            .fold(engine_dir.to_path_buf(), |path, part| path.join(part));
        let mut name = path.into_os_string();
        name.push(exe_suffix);
        PathBuf::from(name)
    }
}

impl VisionSwitch {
    /// Whether the engine starts its picture reader with the first picture and stops it after a
    /// while without one, so that the reader holds no memory between pictures and runs on the
    /// processor when the card has no room: Strata 0.1.57 and later (measured on 0.1.59 with the
    /// card full: a picture read, the card's memory the same before and after, the text speed
    /// within the run-to-run spread). A launch that decodes several requests at once keeps it on
    /// the card all the same (`launch::projector::stands_on_card`). llama.cpp's projector stands
    /// on the card for as long as the model runs.
    pub(crate) fn reader_on_demand(self) -> bool {
        matches!(self, Self::ProjectorAndFlag { .. })
    }

    /// Whether the reader is a program of its own that runs on the processor for as long as the
    /// model runs and takes no memory of the card, so that placing the model is the same with and
    /// without images: the reader named in Edge0's launch template (`"gpu": false`).
    pub(crate) fn reader_on_processor(self) -> bool {
        matches!(self, Self::ProjectorInTemplate(_))
    }

    /// Whether the reader adds nothing of the card to the launch, so that the model is placed the
    /// same with and without images: Edge0's reader on the processor, and an engine that runs the
    /// encoder inside itself — Basalt's `dynamic` mode, whose row of `docs/running.md` states "none
    /// at rest (0.85 GiB pinned RAM)". Nothing of it is a file the product downloads either.
    pub(crate) fn adds_nothing_to_the_card(self) -> bool {
        matches!(
            self,
            Self::ProjectorInTemplate(_) | Self::FlagWithValue { .. }
        )
    }
}
