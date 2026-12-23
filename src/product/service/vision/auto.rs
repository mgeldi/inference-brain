//! The default of a model that was just added: images on when the picture reader fits easily, and
//! the word the add's result says of it.
//!
//! A row added from Hugging Face (`hf::register`) or from a file (`RegisterModel`) is looked at
//! once its row is written. Nothing is done for an engine with no automatic default (NInfer's rows
//! state `--vision` themselves; vLLM, FreeToken and PolyStrata have no switch), for a row that
//! already reads images, and for a model whose own chat template says it reads none. The
//! reader is then looked for as `SetVision` looks for it (a file added from this PC reaches no
//! further than its folder, a download reaches the repository's listing), and **nothing is fetched
//! unless images come on**: the reader's size decides first, by the rule of the design "Vision by
//! default", section 3.2 (`product::vision::easy_resident`, `easy_on_demand`; Edge0's reader runs
//! on the processor and takes nothing of the card, so it is always easy). "On" is then the same
//! write as the action's and can fail like it: that is kept as the word `failed` beside the error's
//! own words (an Edge0 install without the reader program among them: the words say to reinstall
//! it), and the add itself stays as it was. Start at `ProductService::auto_vision`.

use super::{Reach, Reader, Search, Subject};
use crate::backend_kind::artifacts::artifact_files;
use crate::backend_kind::vision::VisionSwitch;
use crate::model_file::gguf::{self, Want};
use crate::product::ProductError;
use crate::product::engine_recommendation::Machine;
use crate::product::jobs::JobHandle;
use crate::product::service::{CatalogBinding, ProductService};
use crate::product::vision::{self as plan, ResidentRow, RowView};
use crate::sync::LockExt;

/// What the setup decided for a row that was just added.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::product::service) enum Decision {
    /// Images are on: the reader was found, fits easily and is written into the row.
    On,
    /// The reader does not fit easily, or the engine is too old for it: nothing was fetched, and the
    /// model page switches it on or says why not.
    Off,
    /// A reader was to be switched on and the fetch or the write failed; these are its words.
    Failed(String),
}

impl Decision {
    /// The word of the add's result (`vision`).
    pub(in crate::product::service) fn word(&self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::Failed(_) => "failed",
        }
    }

    /// The words of the failure, for the result's `vision_error`.
    pub(in crate::product::service) fn error(&self) -> Option<&str> {
        match self {
            Self::Failed(words) => Some(words),
            Self::On | Self::Off => None,
        }
    }
}

impl ProductService {
    /// The decision for the row `key` the catalog `pin` names, `None` when there is nothing to
    /// decide: no automatic default for the engine, the row reads images already, the model reads
    /// none, or no reader is to be found.
    pub(in crate::product::service) fn auto_vision(
        &self,
        pin: &CatalogBinding,
        key: &str,
        reach: Reach,
        job: &JobHandle,
    ) -> Option<Decision> {
        let subject = self.subject(pin, key).ok()?;
        let prefer = plan::prefer_of(subject.switch)?;
        let view = &subject.view;
        if view.reads(subject.switch) {
            return None;
        }
        if super::require_build(pin, &subject).is_err() {
            return Some(Decision::Off);
        }
        let search = Search {
            prefer,
            file: None,
            reach,
        };
        let found = match self.find_reader(&subject, &search, job) {
            Ok(found) => found?,
            Err(error) => return Some(Decision::Failed(error.to_string())),
        };
        if !self.easy(&subject, found.bytes()) {
            return Some(Decision::Off);
        }
        Some(match self.switch_on(pin, &subject, found, job) {
            Ok(()) => Decision::On,
            Err(error) => Decision::Failed(error.to_string()),
        })
    }

    /// The write of "on" for a reader that was found.
    fn switch_on(
        &self,
        pin: &CatalogBinding,
        subject: &Subject,
        reader: Reader,
        job: &JobHandle,
    ) -> Result<(), ProductError> {
        self.require_encoder(pin, subject)?;
        let change = self.place(pin, reader, job)?;
        self.write_vision(pin, subject, &change).map(drop)
    }

    /// Whether a reader of `reader_bytes` changes nothing of how the model is placed.
    fn easy(&self, subject: &Subject, reader_bytes: u64) -> bool {
        match subject.switch {
            VisionSwitch::ProjectorAndFlag { .. } => plan::easy_on_demand(&subject.view),
            VisionSwitch::ProjectorKey { .. } => self.easy_resident(&subject.view, reader_bytes),
            // A program of its own on the processor: nothing of it stands on the card, whatever
            // the card is, so only the disk could say no.
            VisionSwitch::ProjectorInTemplate(_) => true,
            // The encoder runs inside the engine and costs "none at rest"
            // (`docs/running.md`, the `dynamic` row of the `--vision` table): no file, and no term
            // of the card, so a row's placement does not move.
            VisionSwitch::FlagWithValue { .. } => true,
            VisionSwitch::Flag { .. } | VisionSwitch::Own | VisionSwitch::None => false,
        }
    }

    /// The resident rule for the row's own memory, the model file's own header and this PC's card.
    fn easy_resident(&self, view: &RowView, reader_bytes: u64) -> bool {
        let hardware = self.inner.snapshot.lock_recover().hardware.clone();
        let machine = Machine::of(&hardware);
        let (Some(card_mib), Some(context)) = (machine.largest_card_mib(), view.context) else {
            return false;
        };
        let Ok(header) = gguf::read(&view.file, Want::Metadata) else {
            return false;
        };
        let weights_bytes = (artifact_files(&view.file).iter())
            .filter_map(|shard| plan::file_len(shard))
            .sum();
        let row = ResidentRow {
            header: &header,
            weights_bytes,
            context,
            card_mib,
            ram_mib: machine.ram_mib,
        };
        plan::easy_resident(&row, reader_bytes)
    }
}
