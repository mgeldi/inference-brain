//! `ProductAction::SetVision`: the images switch of one model row, for every engine that can read
//! images (`BackendCapabilities::vision`), on and off.
//!
//! **Off** edits the row and nothing else (`product::vision::edit_row`). **On** is the one action
//! that fetches what is missing: it finds the picture reader, in this order and stopping at the
//! first hit — the row's own `mmproj` when that file is there, the file the person chose (`file`,
//! taken as given), the one a shipped pair pins,
//! a projector file beside the model file that is the model's own (`vision::beside`), and last the
//! listing of the repository the model came from, which is downloaded and verified against the
//! hub's SHA-256 — then writes the row. Nothing is found: the refusal is `no_projector_found`, and
//! the page offers to choose the file. A Strata whose install has no `strata-vision` program, and an
//! Edge0 whose install has no executable `edge0-strata/build/strata-vision` (an install that
//! predates the reader: the person reinstalls Edge0), is refused before anything is fetched
//! (`vision_encoder_missing`); Edge0's judgement is the launcher's own, so a row that states
//! `--strata-dir` and an install the product did not make are not refused. A llama.cpp too old for the
//! model's reader is refused as early (`vision_engine_too_old`, [`build`]). Edge0's reader file lies
//! inside the model's folder, where its pin puts it (`product::vision::pinned`); "on" writes the
//! row's `mmproj` and the wrapped flag, and the launcher writes the engine's launch template from
//! them. The caller restarts the model once; this action stops and starts nothing.
//!
//! The row is read, the reader fetched with no lock held, and the row then edited and written by
//! one `Operation` (`binding`), so a download never stops another catalog change. Start at
//! `ProductService::set_vision`; the default for a row that was just added is in [`auto`].

use super::actions::ActionResult;
use super::hf::projector;
use super::{CatalogBinding, ProductService};
use crate::backend_kind::BackendKind;
use crate::backend_kind::vision::{TemplateReader, VisionSwitch};
use crate::backends::strata::native_engine;
use crate::backends::{strata_glimmer as glimmer, strata_qwen4 as qwen4};
use crate::config::Config;
use crate::launcher::fit::screen_reserve::launch_mib;
use crate::launcher::reader_template;
use crate::product::engine_recommendation::Machine;
use crate::product::jobs::JobHandle;
use crate::product::vision::{
    self as plan, Change, ReaderDownload, ReaderFile, RowView, beside, choose, file_len,
    names_word, pinned,
};
use crate::product::vision_edit::{Edit, edit_text};
use crate::product::{Cause, ProductAction, ProductError, catalog, storage};
use crate::profile_edit::ProfileEditError;
use crate::sync::LockExt;
use serde_json::json;
use std::path::{Path, PathBuf};

pub(super) mod auto;
mod build;
#[cfg(test)]
mod pack_tests;

/// The reader program of a Strata install, in its `engine` folder.
const ENCODER: &str = "strata-vision";

/// The engine word of a refusal (`Strata`, `Edge0`): the kind's own name, written with a capital.
fn engine_name(kind: BackendKind) -> String {
    let name = kind.as_str();
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// The row a switch is for, as it was read before anything was fetched.
pub(super) struct Subject {
    pub(super) key: String,
    /// The catalog text the row was read from.
    pub(super) text: String,
    pub(super) view: RowView,
    pub(super) switch: VisionSwitch,
}

/// A picture reader found for a row, and its size.
pub(super) struct Reader {
    source: Source,
    bytes: u64,
}

/// Where a reader is.
enum Source {
    /// The file the row's own `mmproj` names: nothing to write.
    Own,
    /// A file on this PC the row does not name yet.
    Local(PathBuf),
    /// A file of a repository, to fetch and verify (it is not fetched again when it is there).
    Download(ReaderDownload),
}

impl Reader {
    fn download(reader: ReaderDownload) -> Self {
        Self {
            bytes: reader.bytes,
            source: Source::Download(reader),
        }
    }

    /// The size of the file, which the setup weighs before it fetches or writes anything.
    pub(super) fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// How far a search for the reader may reach.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// This PC only: the row, the chosen file, the model's folder.
    Files,
    /// The origin repository's listing as well.
    Hub,
}

/// What a search for the reader goes by.
pub(super) struct Search<'a> {
    /// The quant words the engine wants, the first wanted first.
    pub(super) prefer: &'a [&'static str],
    /// The file the person chose.
    pub(super) file: Option<&'a Path>,
    pub(super) reach: Reach,
}

impl ProductService {
    /// One `SetVision` on the catalog `pin` names: the fields of the action `action` is; any other
    /// action is nothing to switch.
    pub(super) fn set_vision(
        &self,
        pin: &CatalogBinding,
        action: &ProductAction,
        job: &JobHandle,
    ) -> ActionResult {
        let ProductAction::SetVision { key, on, file } = action else {
            return Ok((json!({"changed": false}), "Nothing to switch".into()));
        };
        let subject = self.subject(pin, key)?;
        let change = if *on {
            self.change_to_on(pin, &subject, file.as_deref(), job)?
        } else {
            Change::Off
        };
        let changed = self.write_vision(pin, &subject, &change)?;
        let result = json!({
            "model": key,
            "vision": if *on { "on" } else { "off" },
            "changed": changed,
        });
        let words = match (*on, changed) {
            (_, false) => format!("Images were already as asked for `{key}`; nothing was changed"),
            (true, true) => format!("Images switched on for `{key}`"),
            (false, true) => format!("Images switched off for `{key}`"),
        };
        Ok((result, words))
    }

    /// The row `key` as the catalog `pin` names holds it now, and how its engine turns images on:
    /// refused for an engine that has no switch.
    pub(super) fn subject(&self, pin: &CatalogBinding, key: &str) -> Result<Subject, ProductError> {
        let text = storage::read_or_empty(&pin.catalog)?;
        let view = catalog::row_view(&text, key)?;
        let switch = view
            .switch()
            .filter(|switch| !matches!(switch, VisionSwitch::Own | VisionSwitch::None))
            .ok_or_else(|| ProductError::VisionNoSwitch {
                engine: view
                    .kind
                    .map_or("this engine", BackendKind::as_str)
                    .to_owned(),
            })?;
        Ok(Subject {
            key: key.to_owned(),
            text,
            view,
            switch,
        })
    }

    /// What "on" writes: the reader found or fetched (for an engine that has one), after the check
    /// of the reader program, which comes before any byte is fetched.
    fn change_to_on(
        &self,
        pin: &CatalogBinding,
        subject: &Subject,
        file: Option<&Path>,
        job: &JobHandle,
    ) -> Result<Change, ProductError> {
        let Some(prefer) = plan::prefer_of(subject.switch) else {
            return Ok(Change::On { reader: None });
        };
        self.require_encoder(pin, subject)?;
        require_build(pin, subject)?;
        let search = Search {
            prefer,
            file,
            reach: Reach::Hub,
        };
        let reader = self.find_reader(subject, &search, job)?.ok_or_else(|| {
            ProductError::NoProjectorFound {
                key: subject.key.clone(),
            }
        })?;
        self.place(pin, reader, job)
    }

    /// The reader `subject` is switched on with, by the order of the module header: `None` when
    /// there is none to be found within the search's reach.
    pub(super) fn find_reader(
        &self,
        subject: &Subject,
        search: &Search<'_>,
        job: &JobHandle,
    ) -> Result<Option<Reader>, ProductError> {
        let view = &subject.view;
        let on_disk = |path: &PathBuf| file_len(path);
        if let Some(bytes) = view.reader.as_ref().and_then(on_disk) {
            return Ok(Some(Reader {
                source: Source::Own,
                bytes,
            }));
        }
        if let Some(file) = search.file {
            return chosen_file(file).map(Some);
        }
        if let Some(pin) = pinned(view) {
            return Ok(Some(Reader::download(pin)));
        }
        if let Some((path, bytes)) =
            beside(&view.file, search.prefer).filter(|(path, _)| engine_reads(view, path))
        {
            return Ok(Some(Reader {
                source: Source::Local(path),
                bytes,
            }));
        }
        if matches!(search.reach, Reach::Files) {
            return Ok(None);
        }
        let listed = match &view.repo {
            Some(repo) => self.listed_reader(repo, search, job)?,
            None => None,
        };
        Ok(listed.or_else(|| plan::qwen4_reader(view).map(Reader::download)))
    }

    /// The reader the origin repository lists for the model, chosen as the module header says.
    fn listed_reader(
        &self,
        repo: &str,
        search: &Search<'_>,
        job: &JobHandle,
    ) -> Result<Option<Reader>, ProductError> {
        let listed = projector::list(self, repo, job)?;
        let files: Vec<ReaderFile> = listed
            .iter()
            .map(|reader| ReaderFile {
                path: reader.file.clone(),
                bytes: reader.bytes,
            })
            .collect();
        let chosen = choose(&files, search.prefer).map(|file| file.path.clone());
        Ok(listed
            .into_iter()
            .find(|reader| Some(&reader.file) == chosen.as_ref())
            .map(Reader::download))
    }

    /// The change that names `reader`: fetched and verified first when it is a file of a
    /// repository.
    pub(super) fn place(
        &self,
        pin: &CatalogBinding,
        reader: Reader,
        job: &JobHandle,
    ) -> Result<Change, ProductError> {
        let reader = match reader.source {
            Source::Own => None,
            Source::Local(path) => Some(path),
            Source::Download(download) => Some(projector::fetch(self, pin, &download, job)?),
        };
        Ok(Change::On { reader })
    }

    /// Refuses an engine whose install has no reader program (Strata's, Edge0's): the product
    /// changes no runtime it did not install, and an install made by this version always has the
    /// program. Edge0's judgement is the launcher's own (`reader_template::missing_program`: the
    /// same program, the same test, and no refusal for a row that states `--strata-dir` or an
    /// install the product did not make), so the switch never turns on what the start refuses, and
    /// never says to reinstall what the product cannot.
    fn require_encoder(&self, pin: &CatalogBinding, subject: &Subject) -> Result<(), ProductError> {
        let program = match subject.switch {
            VisionSwitch::ProjectorAndFlag { .. } => missing_strata_encoder(pin, subject)?,
            VisionSwitch::ProjectorInTemplate(declared) => {
                self.missing_template_reader(pin, subject, declared)?
            }
            _ => None,
        };
        let Some(path) = program else {
            return Ok(());
        };
        Err(ProductError::VisionEncoderMissing {
            engine: subject.view.kind.map(engine_name).unwrap_or_default(),
            path,
        })
    }

    /// The reader program of an Edge0 row's install when the launcher would call it missing.
    fn missing_template_reader(
        &self,
        pin: &CatalogBinding,
        subject: &Subject,
        declared: &TemplateReader,
    ) -> Result<Option<PathBuf>, ProductError> {
        let config = config_of(pin, subject)?;
        let Some(model) = config.models.iter().find(|model| model.key == subject.key) else {
            return Ok(None);
        };
        let Ok(runtime) = config.backend_runtime(model) else {
            return Ok(None);
        };
        Ok(reader_template::missing_program(
            declared,
            &runtime.program,
            &model.args,
            &self.inner.paths.runtimes,
        ))
    }

    /// Writes the row as `change` asks, in one operation on the pinned catalog. `false` when the
    /// row already was as asked and nothing was written.
    pub(super) fn write_vision(
        &self,
        pin: &CatalogBinding,
        subject: &Subject,
        change: &Change,
    ) -> Result<bool, ProductError> {
        let edit = Edit {
            switch: subject.switch,
            change,
            reserve_mib: self.reserve_mib(),
        };
        let mut operation = self.begin(pin)?;
        let text = operation.text()?;
        let before = catalog::row_table(&text, &subject.key)?;
        let edited =
            edit_text(&text, &subject.key, &before, &edit).map_err(|error| match error {
                ProfileEditError::NeedsMigration => ProductError::CatalogSchemaV1 {
                    path: pin.catalog.clone(),
                },
                other => ProductError::ProfileEdit(Cause::new(other)),
            })?;
        let Some(candidate) = edited else {
            return Ok(false);
        };
        operation.save(&candidate)?;
        Ok(true)
    }

    /// The `--vram-reserve-mib` a switched-on Strata row states: the setup's, for the largest card.
    fn reserve_mib(&self) -> u64 {
        let hardware = self.inner.snapshot.lock_recover().hardware.clone();
        launch_mib(Machine::of(&hardware).largest_card_mib().unwrap_or(0))
    }
}

/// The catalog of the row as the daemon loads it.
fn config_of(pin: &CatalogBinding, subject: &Subject) -> Result<Config, ProductError> {
    pin.load_as_daemon(&subject.text)
        .map_err(|error| ProductError::Validator(Cause::new(error)))
}

/// Refuses a llama.cpp the product installed that ends at the start with the model's picture
/// reader, before anything is fetched.
fn require_build(pin: &CatalogBinding, subject: &Subject) -> Result<(), ProductError> {
    if subject.view.kind != Some(BackendKind::LlamaCpp) {
        return Ok(());
    }
    let config = config_of(pin, subject)?;
    let runtime = (config.models.iter().find(|model| model.key == subject.key))
        .and_then(|model| config.backend_runtime(model).ok());
    match runtime.and_then(|runtime| build::too_old(&runtime.program, &subject.view.file)) {
        Some((installed, needed)) => Err(ProductError::VisionBuildTooOld { installed, needed }),
        None => Ok(()),
    }
}

/// Strata's reader program when it is not in the runtime folder of the row's install.
fn missing_strata_encoder(
    pin: &CatalogBinding,
    subject: &Subject,
) -> Result<Option<PathBuf>, ProductError> {
    let config = config_of(pin, subject)?;
    let root = (config.models.iter().find(|model| model.key == subject.key))
        .and_then(|model| config.backend_runtime(model).ok())
        .and_then(|runtime| runtime.runtime_dir.clone())
        .unwrap_or_default();
    let view = &subject.view;
    let program = if glimmer::row(&view.args) {
        // The Muse engine reads the images itself.
        glimmer::program(&glimmer::component(&root))
    } else if qwen4::gguf_row(&view.args) || qwen4::local_pack(&view.file) {
        qwen4::reader(&qwen4::component(&root))
    } else {
        native_engine(&root, ENCODER)
    };
    Ok((!program.is_file()).then_some(program))
}

/// Whether the row's engine can use the reader `path`. The Muse engine wants the patch weights as
/// F32, which an F16 file does not have: it starts and then refuses every image. The search goes on
/// to the repository, whose BF16 file it reads.
fn engine_reads(view: &RowView, path: &Path) -> bool {
    !(glimmer::row(&view.args) && names_word(&path.to_string_lossy().replace('\\', "/"), "F16"))
}

/// The file the person chose as the reader: it must be there and, named like a GGUF, a whole one.
/// Nothing more is asked of it: the person knows which file goes with the model, and no fact of the
/// two headers is strong enough to refuse a choice.
fn chosen_file(file: &Path) -> Result<Reader, ProductError> {
    let bytes = file_len(file).ok_or_else(|| ProductError::ArtifactMissing {
        path: file.to_path_buf(),
    })?;
    if let Some((path, fault)) = crate::product::file_fault::artifact_fault(file) {
        return Err(crate::product::file_fault::refusal(path, fault));
    }
    Ok(Reader {
        source: Source::Local(file.to_path_buf()),
        bytes,
    })
}
