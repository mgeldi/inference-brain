//! How an engine turns images on, declared once per kind as `BackendCapabilities::vision`.
//!
//! An engine reads images through a second artifact (the projector, `mmproj`), through a flag, or
//! on its own, and a call site that has to tell them apart asks [`VisionSwitch`] instead of
//! branching on the kind. Start at [`VisionSwitch`]; the table of each kind is in `capabilities`
//! (and `edge0`), next to its other declarations.
//!
//! What the switch means for the **catalog row** is the product's to apply
//! (`ProductAction::SetVision`); what it means for a **launch** is read by `launch::vision`. This
//! module only names the engine's own way, and the quant words a projector file is picked by.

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
    /// The engine decides by the model whether it reads images, and the launch has no word in it
    /// (vLLM, FreeToken, Edge0).
    Own,
    /// The engine reads no images (PolyStrata).
    None,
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
}
