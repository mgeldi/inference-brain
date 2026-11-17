//! A catalog text parsed once, for every edit made on it.
//!
//! The model page asks for the cost of each option of a list (`desktop::preview_costs`), and each
//! option is a candidate of the same catalog: the text with one row rewritten. A candidate used to
//! parse the whole catalog again for each of its steps (the replacement in place, the check that a
//! render reproduces the file, the editable document), which is several milliseconds for a
//! 150 KB catalog and the larger part of the price of an option. [`PreparedText`] parses the text
//! once, keeps the editable document and the answer of the render check the first time an edit
//! needs them, and derives each candidate from them: a candidate clones the document, rewrites its
//! row, and renders. The bytes are the bytes a text parsed afresh for each edit gives; the tests
//! pin that on a table of edits (`prepared_tests`).
//!
//! Start at [`PreparedText::candidate_text`] (the text of a lifted row and what reads it back), or
//! at [`PreparedText::rewrite`] for one row edit.
//!
//! What a reader must not break: a `PreparedText` is read-only after it is made (`&self` is shared
//! by the threads that price candidates side by side; the two `OnceLock`s are filled at most once
//! and never held across anything), a candidate never writes into the shared document (it clones
//! it), and nothing here touches a file. Platform neutral.

use std::sync::OnceLock;

use toml_edit::{Document, DocumentMut, TomlError};

use super::{
    Candidate, Lifted, ProfileEditError, RewriteError, RowEdit, Spelling, reads_back, row_mut,
    set_args, splice, write_profile,
};
use crate::config::ModelConfig;
use crate::config::text::restore_framing;
use crate::launch::lift::ProfileWrite;

/// How many times each catalog text was parsed into a document here, by the first line of the text
/// (`testkit::first_line`), for the tests that pin "once".
#[cfg(test)]
static PARSES: crate::testkit::Tally = crate::testkit::Tally::new();

/// How many times each catalog text's editable document was made here, by the first line of the
/// text (`testkit::first_line`), for the tests that pin "once".
#[cfg(test)]
static EDITABLES: crate::testkit::Tally = crate::testkit::Tally::new();

/// A catalog text and its document, parsed once.
pub(crate) struct PreparedText {
    /// The text with the spans of its values: what the replacement in place reads.
    document: Document<String>,
    /// The document an edit changes, made from `document` the first time an edit needs it. A
    /// candidate clones it.
    editable: OnceLock<DocumentMut>,
    /// Whether a render of the document, with the file's framing put back, is the file byte for
    /// byte (`config::text::survives_a_render`, without a second parse).
    survives: OnceLock<bool>,
}

impl PreparedText {
    /// The text parsed; the only parse of it that any edit made on this value costs.
    pub(crate) fn parse(original: String) -> Result<Self, TomlError> {
        #[cfg(test)]
        PARSES.note(crate::testkit::first_line(&original));
        Ok(Self {
            document: Document::parse(original)?,
            editable: OnceLock::new(),
            survives: OnceLock::new(),
        })
    }

    /// Makes what the first edit that rewrites a row needs (the editable document and the render
    /// check), so that a caller with time to spare, such as one that waits for another read of the
    /// same text, spends it here and the edits find them made.
    pub(crate) fn warm(&self) {
        self.survives_a_render();
    }

    /// The text as it was read.
    pub(crate) fn original(&self) -> &str {
        self.document.raw()
    }

    /// The text names a `schema`: it is not the v1 form, which refuses an edit that writes a typed
    /// profile (`require_schema_2`, on the document already parsed).
    pub(crate) fn require_schema_2(&self) -> Result<(), ProfileEditError> {
        if self.document.contains_key("schema") {
            return Ok(());
        }
        Err(ProfileEditError::NeedsMigration)
    }

    fn editable(&self) -> &DocumentMut {
        self.editable.get_or_init(|| self.make_editable())
    }

    /// The editable document, made from the parsed one without reading the text again: what every
    /// candidate clones, made once per text.
    fn make_editable(&self) -> DocumentMut {
        #[cfg(test)]
        EDITABLES.note(crate::testkit::first_line(self.original()));
        self.document.clone().into_mut()
    }

    fn survives_a_render(&self) -> bool {
        *self.survives.get_or_init(|| self.check_render())
    }

    /// The render check of the editable document: made once per text.
    fn check_render(&self) -> bool {
        #[cfg(test)]
        crate::config::text::note_render_check(self.original());
        restore_framing(self.original(), &self.editable().to_string()) == self.original()
    }

    /// The text with `edit` applied to its row and nothing else changed.
    pub(super) fn rewrite(&self, edit: &RowEdit<'_>) -> Result<String, RewriteError> {
        if let Some(text) = splice(&self.document, edit)? {
            return Ok(text);
        }
        if !self.survives_a_render() {
            return Err(RewriteError::Unreproducible);
        }
        let mut document = self.editable().clone();
        let row = row_mut(&mut document, edit.model)?;
        set_args(row, edit)?;
        if edit.drop_context {
            row.remove("context");
        }
        write_profile(row, edit)?;
        Ok(restore_framing(self.original(), &document.to_string()))
    }

    /// The catalog text with a lifted row applied, in the spelling that reads back, and the catalog
    /// that read it back. Nothing is written to disk: the text is only what the caller validates,
    /// shows, or writes; the parse it gives is what `Config::load_parsed` lays the layers over
    /// instead of reading the text a second time.
    pub(crate) fn candidate_text(
        &self,
        file: &ModelConfig,
        lifted: &Lifted,
    ) -> Result<Candidate, ProfileEditError> {
        self.candidate(
            file,
            &lifted.row,
            &lifted.result.writes,
            lifted.result.context.is_some(),
        )
        .map_err(|source| ProfileEditError::Text { source })
    }

    /// The text with a lifted row applied, in the spelling that reads back: the row's `args` as the
    /// lift left them, the profile fields it wrote, and the row's `context` key when the profile
    /// states that figure now. Nothing is written for any refusal. A word that may be a switch is
    /// first written as text, and as a boolean when that does not read back; the refusal of the
    /// first try is the one reported.
    fn candidate(
        &self,
        row: &ModelConfig,
        lifted: &ModelConfig,
        writes: &[ProfileWrite],
        drop_context: bool,
    ) -> Result<Candidate, RewriteError> {
        let mut refusal = None;
        for spelling in Spelling::ALL {
            if !spelling.matters(writes) {
                continue;
            }
            let edit = RowEdit {
                model: &row.key,
                args: &lifted.args,
                drop_context,
                writes,
                spelling,
            };
            let text = self.rewrite(&edit)?;
            match reads_back(&text, row, lifted) {
                Ok(parsed) => return Ok(Candidate { text, parsed }),
                Err(error) => {
                    refusal.get_or_insert(error);
                }
            }
        }
        Err(refusal.unwrap_or(RewriteError::NotReproduced {
            model: row.key.clone(),
        }))
    }

    /// How many times a text named `name` was parsed into a document here (test builds).
    #[cfg(test)]
    pub(crate) fn parses_of(name: &str) -> usize {
        PARSES.count(name)
    }

    /// How many times the editable document of a text named `name` was made here (test builds).
    #[cfg(test)]
    pub(crate) fn editables_of(name: &str) -> usize {
        EDITABLES.count(name)
    }
}

/// The text with `edit` applied, for a test that edits a text once: parsed afresh for the call.
#[cfg(test)]
pub(super) fn rewrite(original: &str, edit: &RowEdit<'_>) -> Result<String, RewriteError> {
    PreparedText::parse(original.to_owned())?.rewrite(edit)
}

/// The catalog text of a lifted row, for a test that edits a text once: parsed afresh for the call.
#[cfg(test)]
pub(crate) fn candidate_text(
    original: &str,
    file: &ModelConfig,
    lifted: &Lifted,
) -> Result<String, ProfileEditError> {
    PreparedText::parse(original.to_owned())
        .map_err(|error| ProfileEditError::Text {
            source: error.into(),
        })?
        .candidate_text(file, lifted)
        .map(|candidate| candidate.text)
}
