//! How many times the model page's catalog is parsed for what it asks: the prices of a list of
//! options (`profile_costs`) read the file once however long the list is, and the preview of one
//! edit (`profile_preview`) reads it once for the edit and once for the file's own rows.
//!
//! The count is of parses of the text of the catalog, not of time: a catalog is parsed into an
//! editable document (`profile_edit::PreparedText`, once for the document of the call) and into
//! rows (`host_config::ParsedCatalog`, once for the file and once for each candidate, whose parse
//! is the one the loader lays its layers over). The catalog is named by its first line, so tests
//! that run beside this one are not in its count.

use super::preview::{MachineMemory, PreviewSource, profile_preview};
use super::preview_costs::{CostCandidate, profile_costs};
use super::preview_costs_tests::candidate;
use crate::config::text::render_checks_of;
use crate::host_config::ParsedCatalog;
use crate::profile_edit::{KnobEdit, PreparedText};
use crate::testkit::{TempDir, toml_path};

/// A catalog of one llama.cpp row, named by its first line. It names no model file: what these
/// tests count is the text of the catalog, which every candidate reads whether or not it can be
/// priced.
fn catalog(tag: &str, dir: &TempDir) -> String {
    format!(
        r#"{tag}
schema = 2

[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 18081
model_dir = {models}
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = {program}

[presets.balanced]
args = []

[[models]]
key = "alpha"
file = "alpha.gguf"
alias = "alpha"
purpose = "test"
context = 131072
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]
"#,
        models = toml_path(&dir.join("models")),
        program = toml_path(&dir.join("bin").join("llama-server")),
    )
}

struct Fixture {
    _dir: TempDir,
    source: PreviewSource,
    tag: &'static str,
}

impl Fixture {
    fn new(tag: &'static str) -> Self {
        let dir = TempDir::new("desktop-preview-parses");
        let path = dir.write("catalog.toml", catalog(tag, &dir).as_bytes());
        let machine = MachineMemory {
            gpu_total_mib: Some(24_576),
            gpu_free_mib: Some(24_000),
            gpu_held_by_model_mib: Some(0),
            ram_total_mib: Some(96_000),
            ram_free_mib: Some(90_000),
        };
        Self {
            source: PreviewSource::new(&path, machine),
            _dir: dir,
            tag,
        }
    }

    /// The parses of the document and of the rows that `work` costs.
    fn parses_of(&self, work: impl FnOnce(&PreviewSource)) -> (usize, usize) {
        let (document, rows) = (
            PreparedText::parses_of(self.tag),
            ParsedCatalog::parses_of(self.tag),
        );
        work(&self.source);
        (
            PreparedText::parses_of(self.tag) - document,
            ParsedCatalog::parses_of(self.tag) - rows,
        )
    }
}

/// `count` candidates that the engine takes: the cache types and the rope fields, all different.
fn options(count: usize) -> Vec<CostCandidate> {
    let kinds = ["f16", "q8_0", "q5_1", "q5_0", "q4_1", "q4_0"];
    (0..count)
        .map(|index| {
            let kind = kinds[index % kinds.len()];
            let scale = (index / kinds.len() + 2).to_string();
            candidate(
                &format!("option:{index}"),
                &[("kv.k", kind), ("kv.v", kind), ("rope.scale", &scale)],
            )
        })
        .collect()
}

#[test]
fn a_list_of_options_parses_the_document_once_whatever_its_length() {
    let fixture = Fixture::new("# parses of a list of options, one document");
    for count in [1, 5, 17] {
        let list = options(count);
        let (document, _) = fixture.parses_of(|source| {
            let priced = profile_costs(source, "alpha", &list).expect("the list is priced");
            assert_eq!(priced.options.len(), count);
        });
        assert_eq!(
            document, 1,
            "{count} options: one parse of the editable document for the whole call"
        );
    }
}

#[test]
fn a_list_of_options_makes_the_editable_document_and_the_render_check_once_whatever_its_length() {
    let fixture = Fixture::new("# a list of options, one editable document and one render check");
    let before = |tag: &str| (PreparedText::editables_of(tag), render_checks_of(tag));
    let list = options(17);
    let start = before(fixture.tag);

    profile_costs(&fixture.source, "alpha", &list).expect("the list is priced");

    let end = before(fixture.tag);
    assert_eq!(
        (end.0 - start.0, end.1 - start.1),
        (1, 1),
        "17 options clone the one document and check the one render, as one option does"
    );
}

#[test]
fn a_list_of_options_parses_the_file_once_and_each_option_once() {
    let fixture = Fixture::new("# parses of a list of options, one each");
    for count in [1, 5, 17] {
        let list = options(count);
        let (_, rows) = fixture.parses_of(|source| {
            profile_costs(source, "alpha", &list).expect("the list is priced");
        });
        assert_eq!(
            rows,
            1 + count,
            "{count} options: the file's own rows once, and the parse that read each option \
             back is the one its load is made from"
        );
    }
}

#[test]
fn an_option_the_engine_refuses_costs_no_parse() {
    let fixture = Fixture::new("# parses of a refused option");
    let mut list = options(3);
    list.push(candidate("no:such", &[("no.such.knob", "1")]));
    let (document, rows) = fixture.parses_of(|source| {
        let priced = profile_costs(source, "alpha", &list).expect("the list is answered");
        assert_eq!(
            priced.options.len(),
            4,
            "the refused option is answered too"
        );
    });
    assert_eq!((document, rows), (1, 1 + 3));
}

#[test]
fn the_preview_of_one_edit_parses_the_document_once_and_the_rows_twice() {
    let fixture = Fixture::new("# parses of one preview");
    let edits = [KnobEdit::new("kv.k", "q8_0"), KnobEdit::new("kv.v", "q8_0")];
    let (document, rows) = fixture.parses_of(|source| {
        profile_preview(source, "alpha", &edits).expect("the edit previews");
    });
    assert_eq!(document, 1, "one editable document for the edit");
    assert_eq!(
        rows, 2,
        "the file's own rows, and the candidate that read the edit back and was then loaded"
    );
}
