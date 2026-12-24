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
//! on the processor and takes nothing of the card, so it is always easy; a Qwen4 or a Muse model of
//! Strata goes by the room of the card, `easy_shape`). A Basalt pack holds its reader, so images come
//! on wherever the pack has one. "On" is then the same
//! write as the action's and can fail like it: that is kept as the word `failed` beside the error's
//! own words (an Edge0 install without the reader program among them: the words say to reinstall
//! it), and the add itself stays as it was. Start at `ProductService::auto_vision`.

use super::{Reach, Reader, Search, Subject};
use crate::backend_kind::artifacts::artifact_files;
use crate::backend_kind::vision::VisionSwitch;
use crate::backends::{strata_glimmer as glimmer, strata_qwen4 as qwen4};
use crate::model_file::basalt::holds_reader;
use crate::model_file::gguf::{self, Want};
use crate::product::ProductError;
use crate::product::engine_recommendation::Machine;
use crate::product::jobs::JobHandle;
use crate::product::service::{CatalogBinding, ProductService};
use crate::product::vision::{self as plan, Change, ResidentRow, RowView};
use crate::sync::LockExt;

/// The smallest card on which a Qwen4 model of Strata gets images by itself. Its experts move between
/// the card and the memory, and the reader takes about 1 GiB of the card when a picture comes.
const QWEN4_CARD_MIB: u64 = 15 * 1024;
/// What a Muse model needs of the card beside its weights and its reader: its memory and its work
/// space at 64K (18.5 GiB measured in all for 14.6 GiB of weights and a reader of 1.9 GiB), and the
/// reserve for the screen.
const MUSE_BESIDE_MIB: u64 = 5 * 1024;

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
        let view = &subject.view;
        if view.reads(subject.switch) {
            return None;
        }
        if matches!(subject.switch, VisionSwitch::FlagWithValue { .. }) {
            // The reader lies in the model file and costs the card nothing at rest.
            let change = holds_reader(&view.file).then_some(Change::On { reader: None })?;
            return Some(decided(self.write_vision(pin, &subject, &change).map(drop)));
        }
        let prefer = plan::prefer_of(subject.switch)?;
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
        Some(decided(self.switch_on(pin, &subject, found, job)))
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
            VisionSwitch::ProjectorAndFlag { .. } => {
                plan::easy_on_demand(&subject.view) || self.easy_shape(&subject.view, reader_bytes)
            }
            VisionSwitch::ProjectorKey { .. } => self.easy_resident(&subject.view, reader_bytes),
            // A program of its own on the processor: nothing of it stands on the card, whatever
            // the card is, so only the disk could say no.
            VisionSwitch::ProjectorInTemplate(_) => true,
            VisionSwitch::FlagWithValue { .. }
            | VisionSwitch::Flag { .. }
            | VisionSwitch::Own
            | VisionSwitch::None => false,
        }
    }

    /// Whether a Qwen4 or a Muse model of Strata has room for its reader on this PC's card.
    fn easy_shape(&self, view: &RowView, reader_bytes: u64) -> bool {
        let hardware = self.inner.snapshot.lock_recover().hardware.clone();
        let Some(card_mib) = Machine::of(&hardware).largest_card_mib() else {
            return false;
        };
        if glimmer::row(&view.args) {
            muse_has_room(weights_bytes(view), reader_bytes, card_mib)
        } else {
            (qwen4::gguf_row(&view.args) || qwen4::local_pack(&view.file))
                && card_mib >= QWEN4_CARD_MIB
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
        let row = ResidentRow {
            header: &header,
            weights_bytes: weights_bytes(view),
            context,
            card_mib,
            ram_mib: machine.ram_mib,
        };
        plan::easy_resident(&row, reader_bytes)
    }
}

/// What the attempt to switch images on came to.
fn decided(written: Result<(), ProductError>) -> Decision {
    match written {
        Ok(()) => Decision::On,
        Err(error) => Decision::Failed(error.to_string()),
    }
}

/// The bytes of the model's files.
fn weights_bytes(view: &RowView) -> u64 {
    (artifact_files(&view.file).iter())
        .filter_map(|shard| plan::file_len(shard))
        .sum()
}

/// Whether a Muse model, which stands on the card as a whole, fits there with its reader.
fn muse_has_room(weights_bytes: u64, reader_bytes: u64, card_mib: u64) -> bool {
    let files_mib = weights_bytes.saturating_add(reader_bytes) / (1024 * 1024);
    files_mib.saturating_add(MUSE_BESIDE_MIB) <= card_mib
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muse_gets_images_by_itself_only_where_the_card_holds_both() {
        const GB: u64 = 1_000_000_000;
        // 24 GB hold the 15.7 GB Q4 file with the 2 GB reader; 16 GB do not hold it.
        assert!(muse_has_room(15_700 * GB / 1000, 2 * GB, 24 * 1024));
        assert!(!muse_has_room(15_700 * GB / 1000, 2 * GB, 16 * 1024));
        assert!(!muse_has_room(
            15_700 * GB / 1000,
            3_900 * GB / 1000,
            20 * 1024
        ));
    }
}
