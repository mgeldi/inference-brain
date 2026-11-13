//! The facts behind the options of the Expert view, on synthetic catalogs: the cache types the
//! engine declares and the build lacks, the choices a closed word set rules out, the MTP head and
//! the layers of a file, the projector, the sampling sets of a model family, and the draft model
//! that the library cannot match to a tokenizer. A catalog is built in a `TempDir` with fake engine
//! programs (a file holding the strings a real build has) and GGUF documents from `testkit::gguf`;
//! no process starts and no card is probed.

use super::facts::{OptionFact, OptionLock, ProfileFacts, profile_facts};
use super::preview::PreviewError;
use crate::testkit::gguf::{Gguf, UINT8};
use crate::testkit::{TempDir, toml_path};
use std::path::{Path, PathBuf};

pub(super) const MIB: usize = 1_048_576;

/// A build with the TurboQuant types: the type names are in a library beside the program.
const TURBO_BUILD: &str = "turbo2 turbo3 turbo4 --ctx-size --jinja --chat-template-file";
/// A build of the upstream options only.
const PLAIN_BUILD: &str = "q8_0 q4_0 --ctx-size --jinja --chat-template-file";

const SETTINGS: &str = r#"schema = 2

[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 18081
model_dir = @MODELS@
prompt_cache = false

[presets.balanced]
args = []

"#;

fn runtime(id: &str, program: &Path) -> String {
    format!(
        "[backends.{id}]\nkind = \"llama-cpp\"\nprogram = {}\n\n",
        toml_path(program)
    )
}

pub(super) fn row(key: &str, runtime: &str, extra: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"test\"\n\
         context = 8192\nquant = \"Q4\"\nkv = \"f16\"\nbackend = \"llama-cpp\"\n\
         backend_kind = \"llama-cpp\"\nbackend_runtime = \"{runtime}\"\nhint = \"test\"\n{extra}\
         args = [\"-ngl\", \"99\"]\n\n"
    )
}

/// A catalog directory: `plain` and `turbo` are the two llama.cpp runtimes, and `models` holds the
/// files the rows name.
pub(super) struct Case {
    pub(super) dir: TempDir,
    pub(super) catalog: PathBuf,
}

impl Case {
    /// `rows` after two runtimes; `files` are the GGUFs under `models/`.
    pub(super) fn new(name: &str, rows: &str, files: &[(&str, Vec<u8>)]) -> Self {
        let dir = TempDir::new(name);
        let plain = dir.write("plain/llama-server", PLAIN_BUILD);
        let turbo = dir.write("turbo/llama-server", TURBO_BUILD);
        let text = format!(
            "{}{}{}{rows}",
            SETTINGS.replace("@MODELS@", &toml_path(&dir.join("models"))),
            runtime("plain", &plain),
            runtime("turbo", &turbo),
        );
        for (file, bytes) in files {
            dir.write(format!("models/{file}"), bytes);
        }
        let catalog = dir.write("catalog.toml", text.as_bytes());
        Self { dir, catalog }
    }

    pub(super) fn facts(&self, key: &str) -> ProfileFacts {
        profile_facts(&self.catalog, key).expect("the row has facts")
    }
}

pub(super) fn gguf(layers: u64, tail: usize) -> Vec<u8> {
    Gguf::new()
        .number("llama.context_length", 32_768)
        .number("llama.block_count", layers)
        .tail(vec![7u8; tail])
        .bytes()
}

/// A template that asks the model to reason first: the flag a converter writes, and the block it
/// wraps. The two words the reader looks for.
pub(super) const WANTS_THINKING: &str =
    "{% if enable_thinking %}<think>{{ reasoning }}</think>{% endif %}\n<|im_start|>assistant\n";
/// The template of a model that answers at once: a template that was read, and speaks of neither.
pub(super) const ANSWERS_AT_ONCE: &str =
    "<|im_start|>user\n{{ messages }}\n<|im_start|>assistant\n";

/// A document of `layers` layers whose chat template is `text`.
pub(super) fn gguf_with_template(layers: u64, text: &str) -> Vec<u8> {
    Gguf::new()
        .number("llama.context_length", 32_768)
        .number("llama.block_count", layers)
        .string("tokenizer.chat_template", text)
        .tail(vec![7u8; MIB])
        .bytes()
}

fn option<'a>(facts: &'a ProfileFacts, field: &str, value: &str) -> &'a OptionFact {
    facts
        .options
        .iter()
        .find(|fact| fact.field == field && fact.value == value)
        .unwrap_or_else(|| panic!("no option {field} {value}: {:?}", facts.options))
}

#[test]
fn a_cache_type_only_another_build_has_is_locked_and_names_that_build() {
    let case = Case::new(
        "facts-turbo",
        &row("alpha", "plain", ""),
        &[("alpha.gguf", gguf(32, MIB))],
    );

    let facts = case.facts("alpha");

    for field in ["kv.k", "kv.v"] {
        assert_eq!(option(&facts, field, "q8_0").lock, None, "{field}");
        assert_eq!(option(&facts, field, "f16").lock, None, "{field}");
        assert_eq!(
            option(&facts, field, "turbo3").lock,
            Some(OptionLock::NeedsBuild {
                build: Some("turbo".into())
            }),
            "{field}: the build the row runs on lacks it and the other one has it"
        );
    }
}

#[test]
fn the_build_with_the_types_locks_nothing() {
    let case = Case::new(
        "facts-turbo-active",
        &row("alpha", "turbo", ""),
        &[("alpha.gguf", gguf(32, MIB))],
    );

    let facts = case.facts("alpha");

    assert!(
        facts
            .options
            .iter()
            .filter(|fact| fact.field.starts_with("kv."))
            .all(|fact| fact.lock.is_none()),
        "{:?}",
        facts.options
    );
    assert!(
        facts
            .options
            .iter()
            .any(|fact| fact.field == "kv.k" && fact.value == "turbo4"),
        "every type the engine declares is listed, from its own table"
    );
}

#[test]
fn a_build_whose_program_is_gone_cannot_tell_so_a_choice_that_needs_it_is_unknown() {
    // The program is not there: the rules read it as unknown. The choice that needs a feature of
    // that build is "cannot tell", never "available"; a choice that needs none is open.
    let case = Case::new(
        "facts-unreadable",
        &row("alpha", "plain", ""),
        &[("alpha.gguf", gguf(32, MIB))],
    );
    std::fs::remove_file(case.dir.join("plain/llama-server")).expect("the program goes");

    let facts = case.facts("alpha");

    for field in ["kv.k", "kv.v"] {
        assert_eq!(
            option(&facts, field, "turbo3").lock,
            Some(OptionLock::Unknown),
            "{field}"
        );
        assert_eq!(option(&facts, field, "q8_0").lock, None, "{field}");
    }
}

#[test]
fn a_build_whose_parser_is_not_found_cannot_tell_either() {
    // A launcher the rules do not know the layout of: the program is there, the strings of the
    // engine's option parser are not. That is not proof the type is missing.
    let case = Case::new(
        "facts-wrapper",
        &row("alpha", "plain", ""),
        &[("alpha.gguf", gguf(32, MIB))],
    );
    case.dir
        .write("plain/llama-server", "#!/bin/sh\nexec elsewhere \"$@\"\n");

    let facts = case.facts("alpha");

    assert_eq!(
        option(&facts, "kv.k", "turbo3").lock,
        Some(OptionLock::Unknown)
    );
    assert_eq!(option(&facts, "kv.k", "f16").lock, None);
}

#[test]
fn a_verdict_of_the_active_build_is_not_softened_to_unknown_by_a_sibling_that_cannot_tell() {
    // The active build says it lacks the type; the other runtime's program is gone. The lock is
    // still `NeedsBuild`, with no build to name.
    let case = Case::new(
        "facts-sibling-unreadable",
        &row("alpha", "plain", ""),
        &[("alpha.gguf", gguf(32, MIB))],
    );
    std::fs::remove_file(case.dir.join("turbo/llama-server")).expect("the sibling program goes");

    let facts = case.facts("alpha");

    assert_eq!(
        option(&facts, "kv.k", "turbo3").lock,
        Some(OptionLock::NeedsBuild { build: None })
    );
}

#[test]
fn a_build_that_lacks_the_types_and_has_no_sibling_with_them_names_none() {
    let rows = row("alpha", "plain", "");
    let case = Case::new("facts-no-sibling", &rows, &[("alpha.gguf", gguf(32, MIB))]);
    // The other runtime is gone from the catalog's reach: its files lack the strings too.
    case.dir.write("turbo/llama-server", PLAIN_BUILD);

    let facts = case.facts("alpha");

    assert_eq!(
        option(&facts, "kv.k", "turbo3").lock,
        Some(OptionLock::NeedsBuild { build: None })
    );
}

#[test]
fn the_speculative_methods_the_profile_spells_are_listed_with_the_engines_words_behind_them() {
    let case = Case::new(
        "facts-speculative",
        &row("alpha", "plain", ""),
        &[("alpha.gguf", gguf(32, MIB))],
    );

    let facts = case.facts("alpha");

    for word in ["off", "mtp", "draft", "ngram"] {
        assert_eq!(
            option(&facts, "speculative.mode", word).lock,
            None,
            "{word}"
        );
    }
}

#[test]
fn the_layers_and_the_mtp_head_come_from_the_file() {
    let with_head = Gguf::new()
        .number("llama.block_count", 48)
        .tensor("blk.47.nextn.eh_proj.weight", &[8], UINT8, 0)
        .tail(vec![7u8; MIB])
        .bytes();
    let without = Gguf::new()
        .number("llama.block_count", 36)
        .tensor("blk.0.attn_q.weight", &[8], UINT8, 0)
        .tail(vec![7u8; MIB])
        .bytes();
    let rows = format!(
        "{}{}{}",
        row("alpha", "plain", ""),
        row("headed", "plain", ""),
        row("gone", "plain", "")
    );
    let case = Case::new(
        "facts-file",
        &rows,
        &[("alpha.gguf", without), ("headed.gguf", with_head)],
    );

    let alpha = case.facts("alpha");
    assert_eq!((alpha.layers, alpha.mtp_head), (Some(36), Some(false)));
    let headed = case.facts("headed");
    assert_eq!((headed.layers, headed.mtp_head), (Some(48), Some(true)));
    // A file that is not there is not read: nothing is claimed of it, "missing" included.
    let gone = case.facts("gone");
    assert_eq!((gone.layers, gone.mtp_head), (None, None));
}

#[test]
fn the_thinking_of_the_row_comes_from_the_chat_template_of_its_file() {
    let rows = format!(
        "{}{}{}",
        row("alpha", "plain", ""),
        row("thinker", "plain", ""),
        row("gone", "plain", "")
    );
    let case = Case::new(
        "facts-thinking",
        &rows,
        &[
            ("alpha.gguf", gguf_with_template(36, ANSWERS_AT_ONCE)),
            ("thinker.gguf", gguf_with_template(48, WANTS_THINKING)),
        ],
    );

    // A template that was read and speaks of neither word: the model does not think.
    assert_eq!(case.facts("alpha").thinks, Some(false));
    // The block, or the flag a request sets: the file asks for thinking.
    assert_eq!(case.facts("thinker").thinks, Some(true));
    // A file that is not there is not read: unknown, never "does not think".
    assert_eq!(case.facts("gone").thinks, None);
}

#[test]
fn a_draft_model_is_unknown_when_a_smaller_model_is_there_and_none_when_it_is_not() {
    let rows = format!("{}{}", row("alpha", "plain", ""), row("small", "plain", ""));
    let case = Case::new(
        "facts-draft",
        &rows,
        &[
            ("alpha.gguf", gguf(32, 4 * MIB)),
            ("small.gguf", gguf(12, MIB)),
        ],
    );

    // `alpha` has a smaller model beside it, and the tokenizer of the two is not compared.
    assert_eq!(case.facts("alpha").draft_model, Some(OptionLock::Unknown));
    // `small` is the smallest model there is: nothing could draft for it.
    assert_eq!(
        case.facts("small").draft_model,
        Some(OptionLock::NoDraftModel)
    );
}

#[test]
fn a_launch_that_names_its_draft_model_has_one() {
    let rows = format!(
        "{}{}",
        row("alpha", "plain", "").replace(
            "args = [\"-ngl\", \"99\"]",
            "args = [\"-ngl\", \"99\", \"-md\", \"/models/draft.gguf\"]"
        ),
        row("small", "plain", "")
    );
    let case = Case::new(
        "facts-draft-named",
        &rows,
        &[
            ("alpha.gguf", gguf(32, 4 * MIB)),
            ("small.gguf", gguf(12, MIB)),
        ],
    );

    assert_eq!(case.facts("alpha").draft_model, None);
}

#[test]
fn the_projector_is_the_file_the_launch_names_with_its_size() {
    let rows = row("alpha", "plain", "mmproj = \"vision/mmproj.gguf\"\n");
    let case = Case::new(
        "facts-projector",
        &rows,
        &[
            ("alpha.gguf", gguf(32, MIB)),
            ("vision/mmproj.gguf", gguf(4, 3 * MIB)),
        ],
    );

    let projector = case.facts("alpha").projector.expect("a projector");

    assert_eq!(projector.file, "mmproj.gguf");
    assert!(
        projector.size_mib.is_some_and(|mib| mib >= 3),
        "{projector:?}"
    );
}

#[test]
fn a_row_with_no_projector_and_no_profile_has_neither_projector_nor_sampling_sets() {
    let case = Case::new(
        "facts-bare",
        &row("alpha", "plain", ""),
        &[("alpha.gguf", gguf(32, MIB))],
    );

    let facts = case.facts("alpha");

    assert_eq!(facts.projector, None);
    assert!(facts.sampling_sets.is_empty());
}

#[test]
fn the_sampling_sets_are_those_of_the_family_the_row_names() {
    let case = Case::new(
        "facts-sampling",
        &row("alpha", "plain", "runtime_mode_profile = \"qwen\"\n"),
        &[("alpha.gguf", gguf(32, MIB))],
    );

    let sets = case.facts("alpha").sampling_sets;

    assert!(!sets.is_empty());
    assert!(
        sets.iter().all(|set| set.id.starts_with("qwen-")),
        "{sets:?}"
    );
    let coding = sets
        .iter()
        .find(|set| set.id == "qwen-coding")
        .expect("the coding set of the family");
    assert!(
        coding
            .values
            .iter()
            .any(|value| value.name == "temperature"),
        "{coding:?}"
    );
}

#[test]
fn a_model_the_catalog_lacks_and_a_catalog_that_is_not_there_are_the_previews_errors() {
    let case = Case::new(
        "facts-errors",
        &row("alpha", "plain", ""),
        &[("alpha.gguf", gguf(32, MIB))],
    );

    assert!(matches!(
        profile_facts(&case.catalog, "nope"),
        Err(PreviewError::UnknownModel { model }) if model == "nope"
    ));
    assert!(matches!(
        profile_facts(&case.dir.join("no-catalog.toml"), "alpha"),
        Err(PreviewError::Catalog { .. })
    ));
}

#[test]
fn the_facts_write_nothing() {
    let case = Case::new(
        "facts-readonly",
        &row("alpha", "plain", ""),
        &[("alpha.gguf", gguf(32, MIB))],
    );
    let before = std::fs::read(&case.catalog).expect("the catalog");

    let _ = case.facts("alpha");

    assert_eq!(std::fs::read(&case.catalog).expect("the catalog"), before);
}
