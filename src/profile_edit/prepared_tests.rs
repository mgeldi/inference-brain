//! The text of an edit made on a catalog parsed once (`PreparedText`): the bytes are those of the
//! same edit made on a text parsed afresh (pinned here, edit by edit, on a table that covers the
//! memory, a preset, the thinking, the rope fields, the lifts that move arguments into the
//! profile, a value replaced where it stands, fields that leave the row, and a switch that needs
//! its second spelling), a list of candidates costs one parse of the document and one of each
//! candidate, and nothing one candidate does is seen by the next or by another thread.
//!
//! The expectations are the file as it is with the change each edit makes spelled out, and they
//! were taken from the text the engine wrote before the document was kept (`candidate_text` of a
//! text parsed for the one edit), not from what it writes now.

use std::path::Path;

use super::{KnobEdit, PreparedText, apply, lift_all_with};
use crate::config::{Config, ModelConfig, parse_config};
use crate::host_config::ParsedCatalog;

/// A schema 2 catalog of two llama.cpp rows, named by its first line, a comment (the name a test
/// counts its parses under): the first row keeps raw arguments and a `context` key, the second has a typed
/// profile with a table of rope fields and a comment above it.
fn catalog(tag: &str) -> String {
    format!(
        r#"{tag}
schema = 2

[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 18081
model_dir = "models"
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "bin/server"

[presets.balanced]
args = []

# the row
[[models]]
key = "alpha"
file = "alpha.gguf"
alias = "alpha"
purpose = "test"
context = 524288
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
{ARGS}
# the next row
[[models]]
key = "beta"
file = "beta.gguf"
alias = "beta"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["--jinja"]

[models.profile]
slots = 2

# the long memory
[models.profile.rope]
scaling = "yarn"
scale = "2"
original_context = 262144
"#
    )
}

/// The first row's arguments, with the comment that stays beside them.
const ARGS: &str =
    "args = [\"-t\", \"4\", \"-ctk\", \"q8_0\", \"--rope-scale\", \"4\"] # keep this comment\n";

/// The second row's `context` key and the keys before it.
const BETA_CONTEXT: &str = "alias = \"beta\"\npurpose = \"test\"\ncontext = 4096\n";
const BETA_PROFILE: &str = "[models.profile]\nslots = 2\n";
const BETA_ROPE: &str =
    "[models.profile.rope]\nscaling = \"yarn\"\nscale = \"2\"\noriginal_context = 262144\n";

/// One edit, the row it is made on, and what the file is afterwards, as replacements in the file
/// as it was (each `from` stands once in it).
struct Case {
    name: &'static str,
    row: &'static str,
    unset: &'static [&'static str],
    set: &'static [(&'static str, &'static str)],
    changes: Vec<(String, String)>,
}

fn change(from: &str, to: &str) -> (String, String) {
    (from.to_owned(), to.to_owned())
}

/// `ARGS` with `tokens` of the argument list, and `after` as the lines that follow the row's keys.
fn args_then(tokens: &str, after: &str) -> (String, String) {
    let line = format!("args = [{tokens}] # keep this comment\n");
    change(ARGS, &format!("{line}{after}"))
}

fn alpha_context_goes() -> (String, String) {
    change(
        "purpose = \"test\"\ncontext = 524288\n",
        "purpose = \"test\"\n",
    )
}

fn beta_context_goes() -> (String, String) {
    change(BETA_CONTEXT, "alias = \"beta\"\npurpose = \"test\"\n")
}

fn cases() -> Vec<Case> {
    let all = r#""-t", "4", "-ctk", "q8_0", "--rope-scale", "4""#;
    let without_ctk = r#""-t", "4", "--rope-scale", "4""#;
    let without_rope = r#""-t", "4", "-ctk", "q8_0""#;
    let only_t = r#""-t", "4""#;
    vec![
        Case {
            name: "memory: the context key leaves, the profile states the figure",
            row: "alpha",
            unset: &[],
            set: &[("context_per_slot", "262144")],
            changes: vec![
                alpha_context_goes(),
                args_then(all, "\n[models.profile]\ncontext_per_slot = 262144\n"),
            ],
        },
        Case {
            name: "slots: the engine's other keys of the profile come with it",
            row: "alpha",
            unset: &[],
            set: &[("slots", "2")],
            changes: vec![
                alpha_context_goes(),
                args_then(
                    all,
                    "\n[models.profile]\nslots = 2\nslot_policy = \"shared_pool\"\ncontext_per_slot = 524288\n",
                ),
            ],
        },
        Case {
            name: "preset: the cache types and the look-ahead, the raw cache token lifted",
            row: "alpha",
            unset: &[],
            set: &[
                ("kv.k", "q8_0"),
                ("kv.v", "q8_0"),
                ("speculative.mode", "mtp"),
                ("speculative.depth", "4"),
            ],
            changes: vec![args_then(
                without_ctk,
                "\n[models.profile.kv]\nk = \"q8_0\"\nv = \"q8_0\"\n\n[models.profile.speculative]\nmode = \"mtp\"\ndepth = 4\n",
            )],
        },
        Case {
            name: "thinking: a table of the profile is made",
            row: "alpha",
            unset: &[],
            set: &[("reasoning.mode", "on")],
            changes: vec![change(
                ARGS,
                &format!("{ARGS}\n[models.profile.reasoning]\nmode = \"on\"\n"),
            )],
        },
        Case {
            name: "rope: the raw token moves into the profile's rope table",
            row: "alpha",
            unset: &[],
            set: &[
                ("rope.scaling", "yarn"),
                ("rope.scale", "2"),
                ("rope.original_context", "262144"),
            ],
            changes: vec![args_then(
                without_rope,
                "\n[models.profile.rope]\nscale = 2\nscaling = \"yarn\"\noriginal_context = 262144\n",
            )],
        },
        Case {
            name: "moves: two lifts at once leave the other arguments as they were",
            row: "alpha",
            unset: &[],
            set: &[("kv.k", "f16"), ("rope.scale", "2")],
            changes: vec![args_then(
                only_t,
                "\n[models.profile.kv]\nk = \"f16\"\n\n[models.profile.rope]\nscale = 2\n",
            )],
        },
        Case {
            name: "placement: a count of layers is a number",
            row: "alpha",
            unset: &[],
            set: &[("placement.gpu_layers", "20")],
            changes: vec![change(
                ARGS,
                &format!("{ARGS}\n[models.profile.placement]\ngpu_layers = 20\n"),
            )],
        },
        Case {
            name: "sampling: a decimal keeps its spelling",
            row: "alpha",
            unset: &[],
            set: &[("sampling.temperature", "0.80")],
            changes: vec![change(
                ARGS,
                &format!("{ARGS}\n[models.profile.sampling]\ntemperature = \"0.80\"\n"),
            )],
        },
        Case {
            name: "experts in system memory: the cell's word is the catalog's other word",
            row: "alpha",
            unset: &[],
            set: &[("placement.moe_experts_in_ram", "on")],
            changes: vec![change(
                ARGS,
                &format!("{ARGS}\n[models.profile.placement]\nmoe_experts_in_ram = \"all\"\n"),
            )],
        },
        Case {
            name: "a switch: written as text first, as a boolean when that does not read back",
            row: "alpha",
            unset: &[],
            set: &[("reasoning.preserve", "on")],
            changes: vec![change(
                ARGS,
                &format!("{ARGS}\n[models.profile.reasoning]\npreserve = true\n"),
            )],
        },
        Case {
            name: "a switch off, beside a table the row did not have",
            row: "beta",
            unset: &[],
            set: &[("reasoning.preserve", "off"), ("kv.k", "q4_0")],
            changes: vec![change(
                "original_context = 262144\n",
                "original_context = 262144\n\n[models.profile.reasoning]\npreserve = false\n\n[models.profile.kv]\nk = \"q4_0\"\n",
            )],
        },
        Case {
            name: "a value replaced where it stands, in the quotes of the file",
            row: "beta",
            unset: &[],
            set: &[("rope.scale", "4")],
            changes: vec![change("scale = \"2\"\n", "scale = 4\n")],
        },
        Case {
            name: "a value that is the file's already is no change",
            row: "beta",
            unset: &[],
            set: &[("rope.scale", "2")],
            changes: vec![],
        },
        Case {
            name: "three values replaced where they stand, and the figure that follows the slots",
            row: "beta",
            unset: &[],
            set: &[
                ("rope.scale", "4"),
                ("rope.original_context", "131072"),
                ("slots", "3"),
            ],
            changes: vec![
                beta_context_goes(),
                change(
                    BETA_PROFILE,
                    "[models.profile]\nslots = 3\nslot_policy = \"split_evenly\"\ncontext_per_slot = 2048\n",
                ),
                change(
                    BETA_ROPE,
                    "[models.profile.rope]\nscaling = \"yarn\"\nscale = 4\noriginal_context = 131072\n",
                ),
            ],
        },
        Case {
            name: "unset: the rope table and the comment above it go with the fields",
            row: "beta",
            unset: &["rope.scale", "rope.original_context", "rope.scaling"],
            set: &[],
            changes: vec![change(&format!("\n# the long memory\n{BETA_ROPE}"), "")],
        },
        Case {
            name: "unset and set at once",
            row: "beta",
            unset: &["rope.scale"],
            set: &[("context_per_slot", "65536")],
            changes: vec![
                beta_context_goes(),
                change(
                    BETA_PROFILE,
                    "[models.profile]\nslots = 2\nslot_policy = \"split_evenly\"\ncontext_per_slot = 65536\n",
                ),
                change("scale = \"2\"\n", ""),
            ],
        },
        Case {
            name: "unset: the raw occurrence leaves the arguments, nothing typed to clear",
            row: "alpha",
            unset: &["rope.scale"],
            set: &[],
            changes: vec![args_then(without_rope, "")],
        },
        Case {
            name: "no edit at all",
            row: "alpha",
            unset: &[],
            set: &[],
            changes: vec![],
        },
    ]
}

/// How the file is framed: its line endings, a byte order mark, a last line left open.
#[derive(Clone, Copy, Debug)]
enum Framing {
    Lf,
    Crlf,
    BomCrlf,
    LastLineOpen,
}

impl Framing {
    const ALL: [Self; 4] = [Self::Lf, Self::Crlf, Self::BomCrlf, Self::LastLineOpen];

    /// The file `lf` (every line ended by `\n`) as a file of this framing.
    fn of(self, lf: &str) -> String {
        match self {
            Self::Lf => lf.to_owned(),
            Self::Crlf => lf.replace('\n', "\r\n"),
            Self::BomCrlf => format!("\u{feff}{}", lf.replace('\n', "\r\n")),
            Self::LastLineOpen => lf.trim_end().to_owned(),
        }
    }
}

/// The file as it was, with each of `changes` made once.
fn expected(original: &str, case: &Case) -> String {
    case.changes
        .iter()
        .fold(original.to_owned(), |text, (from, to)| {
            assert_eq!(
                text.matches(from.as_str()).count(),
                1,
                "{}: {from:?}",
                case.name
            );
            text.replacen(from.as_str(), to, 1)
        })
}

fn row_of<'a>(config: &'a Config, key: &str) -> &'a ModelConfig {
    config
        .models
        .iter()
        .find(|row| row.key == key)
        .expect("the row")
}

/// What `prepared` makes of one case: the text and the catalog that read it back.
fn made(prepared: &PreparedText, case: &Case) -> Result<super::Candidate, super::ProfileEditError> {
    let config = parse_config(prepared.original()).expect("the fixture loads");
    let row = row_of(&config, case.row);
    let unset: Vec<String> = case.unset.iter().map(ToString::to_string).collect();
    let set: Vec<KnobEdit> = case
        .set
        .iter()
        .map(|(field, value)| KnobEdit::new(*field, *value))
        .collect();
    let lifted = lift_all_with(row.backend_kind().spec(), row, &unset, &set)?;
    prepared.candidate_text(row, &lifted)
}

fn prepare(text: &str) -> PreparedText {
    PreparedText::parse(text.to_owned()).expect("the fixture parses")
}

#[test]
fn every_edit_of_the_table_writes_the_bytes_of_the_edit_made_alone() {
    for framing in Framing::ALL {
        let original = catalog("# table of edits");
        // one document for the whole table, in order: what a list of candidates does
        let shared = prepare(&framing.of(&original));
        for case in &cases() {
            let want = framing.of(&expected(&original, case));
            let together = made(&shared, case).expect("the edit applies").text;
            let alone = made(&prepare(&framing.of(&original)), case)
                .expect("the edit applies")
                .text;
            assert_eq!(
                together, want,
                "{framing:?}, {}: on the document the other edits were made on",
                case.name
            );
            assert_eq!(
                alone, want,
                "{framing:?}, {}: on a document of its own",
                case.name
            );
        }
    }
}

#[test]
fn the_order_of_the_edits_does_not_show_in_any_of_them() {
    let original = catalog("# table, backwards");
    let shared = prepare(&original);
    for case in cases().iter().rev() {
        assert_eq!(
            made(&shared, case).expect("the edit applies").text,
            expected(&original, case),
            "{}",
            case.name
        );
    }
}

#[test]
fn the_catalog_that_read_a_candidate_back_loads_as_the_text_does() {
    let original = catalog("# load of a parse");
    let shared = prepare(&original);
    let path = Path::new("catalog.toml");
    let none = |_: &str| -> Option<std::ffi::OsString> { None };
    let mut loaded = 0;
    for case in &cases() {
        let candidate = made(&shared, case).expect("the edit applies");
        // some of the candidates are not launchable rows (a rope scale with no scaling): a refusal
        // of the load is the same refusal from the parse
        let by_text = Config::load_text_with_env(path, &candidate.text, none)
            .map_err(|error| error.to_string());
        let by_parse = Config::load_parsed_with_env(path, candidate.parsed, none)
            .map_err(|error| error.to_string());
        assert_eq!(by_parse, by_text, "{}", case.name);
        loaded += usize::from(by_text.is_ok());
    }
    assert!(
        loaded >= 10,
        "most of the table loads, so the equality is of catalogs: {loaded}"
    );
}

#[test]
fn the_refusals_are_the_same_on_a_shared_document() {
    let original = catalog("# refusals");
    let shared = prepare(&original);
    // a row that is not in the file, a file the render does not reproduce, a text that is no TOML
    let case = Case {
        name: "a field the engine does not have",
        row: "alpha",
        unset: &[],
        set: &[("no.such.field", "1")],
        changes: vec![],
    };
    assert!(matches!(
        made(&shared, &case),
        Err(super::ProfileEditError::UnknownField { .. })
    ));
    let mixed = original.replacen("key = \"alpha\"\n", "key = \"alpha\"\r\n", 1);
    let reproduce = Case {
        name: "a file with mixed line endings",
        row: "alpha",
        unset: &[],
        set: &[("reasoning.mode", "on")],
        changes: vec![],
    };
    let after = made(&prepare(&mixed), &reproduce);
    assert!(
        matches!(
            after,
            Err(super::ProfileEditError::Text {
                source: super::RewriteError::Unreproducible
            })
        ),
        "mixed line endings are refused whichever way the file is parsed"
    );
    assert!(PreparedText::parse("not toml = = =".to_owned()).is_err());
}

#[test]
fn a_list_of_candidates_parses_the_document_once_and_each_candidate_once() {
    let tag = "# list of candidates, parsed once";
    let original = catalog(tag);
    let shared = prepare(&original);
    let list: Vec<Case> = cases()
        .into_iter()
        .filter(|case| {
            ["memory", "preset", "thinking", "rope:"]
                .iter()
                .any(|name| case.name.starts_with(name))
        })
        .collect();
    assert_eq!(list.len(), 4, "the cases this test asks for");

    for case in &list {
        made(&shared, case).expect("the edit applies");
    }

    assert_eq!(
        PreparedText::parses_of(tag),
        1,
        "the document of the file is parsed once, whatever the number of candidates"
    );
    assert_eq!(
        ParsedCatalog::parses_of(tag),
        list.len(),
        "one read-back of each candidate, and none of the file"
    );
}

#[test]
fn candidates_make_the_editable_document_and_the_render_check_once_between_them() {
    let tag = "# editable document and render check, once";
    let shared = prepare(&catalog(tag));
    shared.warm();
    let list: Vec<Case> = cases()
        .into_iter()
        .filter(|case| {
            ["memory", "preset", "thinking", "rope:"]
                .iter()
                .any(|name| case.name.starts_with(name))
        })
        .collect();
    assert_eq!(list.len(), 4, "the cases this test asks for");
    assert_eq!(
        (
            PreparedText::editables_of(tag),
            crate::config::text::render_checks_of(tag)
        ),
        (1, 1),
        "warming makes both"
    );

    for case in &list {
        made(&shared, case).expect("the edit applies");
    }

    assert_eq!(
        PreparedText::editables_of(tag),
        1,
        "a candidate clones the document that was made, it does not make another"
    );
    assert_eq!(
        crate::config::text::render_checks_of(tag),
        1,
        "the file is rendered once, not once per candidate (`survives_a_render` of the text parses it again)"
    );
}

#[test]
fn a_switch_that_needs_its_second_spelling_still_parses_the_document_once() {
    let tag = "# second spelling, parsed once";
    let shared = prepare(&catalog(tag));
    let case = cases()
        .into_iter()
        .find(|case| case.name.starts_with("a switch: written"))
        .expect("the case");

    made(&shared, &case).expect("the edit applies");

    assert_eq!(PreparedText::parses_of(tag), 1);
    assert_eq!(
        ParsedCatalog::parses_of(tag),
        2,
        "the read-back of the text spelling that did not read back, and of the boolean one"
    );
}

/// The whole table on `shared`, starting at the case `offset`, against what each case writes.
fn run_table_from(shared: &PreparedText, original: &str, offset: usize) {
    let cases = cases();
    for step in 0..cases.len() {
        let case = &cases[(step + offset) % cases.len()];
        let text = made(shared, case).expect("the edit applies").text;
        assert_eq!(text, expected(original, case), "{}", case.name);
    }
}

#[test]
fn the_table_on_several_threads_at_once_writes_what_it_writes_on_one() {
    let original = catalog("# table on threads");
    let shared = prepare(&original);
    std::thread::scope(|scope| {
        // each thread starts at another case, so the first render and the first check of the
        // file are made by whichever gets there first
        let threads: Vec<_> = (0..4)
            .map(|offset| {
                let (shared, original) = (&shared, &original);
                scope.spawn(move || run_table_from(shared, original, offset))
            })
            .collect();
        for thread in threads {
            thread
                .join()
                .expect("a thread of the table ends without a panic");
        }
    });
}

#[test]
fn a_prepared_text_is_shared_by_reference_across_threads() {
    fn shared<T: Sync + Send>() {}
    shared::<PreparedText>();
}

#[test]
fn the_save_path_writes_the_bytes_of_the_table() {
    // `apply` is what `ib profile set` and the product service write: the text of the same edits,
    // with the document parsed once for the schema check and the rewrite
    for framing in Framing::ALL {
        let original = catalog("# the save path");
        let text = framing.of(&original);
        for case in cases().iter().filter(|case| case.unset.is_empty()) {
            let edits: Vec<KnobEdit> = case
                .set
                .iter()
                .map(|(field, value)| KnobEdit::new(*field, *value))
                .collect();
            let applied = apply(&text, case.row, &edits).expect("the edits apply");
            assert_eq!(
                applied.text,
                framing.of(&expected(&original, case)),
                "{framing:?}, {}",
                case.name
            );
        }
    }
}

#[test]
fn the_save_path_parses_the_document_once() {
    let tag = "# the save path, parsed once";
    let text = catalog(tag);
    let edits = [KnobEdit::new("reasoning.mode", "on")];
    apply(&text, "alpha", &edits).expect("the edit applies");
    assert_eq!(
        PreparedText::parses_of(tag),
        1,
        "the schema check and the rewrite read one document"
    );
    assert_eq!(
        ParsedCatalog::parses_of(tag),
        1,
        "and the edit is read back once"
    );
}
