//! The preview over raw arguments that are being typed and not saved: the same document, about the
//! row as it would be with those `args`. The catalog is never written, the revision stays the
//! file's, and a typed edit lifts out of the arguments that were typed. What the preview over
//! typed arguments says of the launch (command, conflicts, locks, warnings) is what the preview
//! says after those arguments are saved: one table holds the two to each other.

use super::preview::{
    KnobEdit, KnobGate, MAX_ARGS, MAX_ARGS_BYTES, MachineMemory, PreviewError, PreviewSource,
    ProfilePreview, Source, profile_preview, profile_preview_over,
};
use crate::profile_edit;
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, toml_path};
use std::path::PathBuf;

const CATALOG: &str = r#"# the catalog
schema = 2

[settings]
default_model = "plain"
default_preset = "balanced"
default_port = 18081
model_dir = @MODELS@
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = @PROGRAM@

[presets.balanced]
args = []

[[models]]
key = "plain"
file = "plain.gguf"
alias = "plain"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99", "--jinja"]

[[models]]
key = "bare"
file = "plain.gguf"
alias = "bare"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = []
"#;

struct Case {
    dir: TempDir,
    catalog: PathBuf,
    machine: MachineMemory,
    source: PreviewSource,
}

impl Case {
    fn new() -> Self {
        let dir = TempDir::new("desktop-preview-args");
        let text = CATALOG
            .replace("@MODELS@", &toml_path(&dir.join("models")))
            .replace("@PROGRAM@", &toml_path(&dir.join("bin/llama-server")));
        // A head of 80 values: a 32-wide cache block does not divide it (R-02).
        dir.write(
            "models/plain.gguf",
            Gguf::new()
                .number("qwen35.context_length", 32_768)
                .number("qwen35.attention.key_length", 80)
                .number("qwen35.attention.value_length", 80)
                .tail(vec![7u8; 1_048_576])
                .bytes(),
        );
        let catalog = dir.write("catalog.toml", text.as_bytes());
        let machine = MachineMemory {
            gpu_total_mib: Some(24_000),
            gpu_free_mib: Some(24_000),
            gpu_held_by_model_mib: Some(0),
            ram_total_mib: Some(60_000),
            ram_free_mib: Some(50_000),
        };
        Self {
            source: PreviewSource::new(&catalog, machine),
            catalog,
            machine,
            dir,
        }
    }

    /// The preview source of a copy of the catalog in which `args` are saved as the `args` of
    /// `model`: the text a save of them writes (`profile_edit::with_args`), in a file of its own.
    fn saved_with(&self, model: &str, args: &[String]) -> PreviewSource {
        let original = std::fs::read_to_string(&self.catalog).expect("the catalog");
        let text = profile_edit::with_args(&original, model, args).expect("the args are saved");
        let copy = self.dir.write(format!("saved-{model}.toml"), text);
        PreviewSource::new(&copy, self.machine)
    }

    fn over(&self, model: &str, edits: &[KnobEdit], args: &[&str]) -> ProfilePreview {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        profile_preview_over(&self.source, model, edits, Some(&args)).expect("the row previews")
    }
}

fn knob<'a>(preview: &'a ProfilePreview, name: &str) -> &'a super::preview::KnobState {
    preview
        .knobs
        .iter()
        .find(|knob| knob.name == name)
        .unwrap_or_else(|| panic!("no knob {name}"))
}

fn texts(preview: &ProfilePreview) -> Vec<&str> {
    preview
        .effective_args
        .iter()
        .map(|span| span.text.as_str())
        .collect()
}

#[test]
fn the_row_as_it_is_saved_is_the_preview_over_its_own_arguments() {
    let case = Case::new();
    let saved = profile_preview(&case.source, "plain", &[]).expect("the saved row");

    let over = case.over("plain", &[], &["-ngl", "99", "--jinja"]);

    assert_eq!(over, saved);
}

#[test]
fn typed_arguments_change_the_command_the_knobs_and_the_untyped_list() {
    let case = Case::new();

    let preview = case.over(
        "plain",
        &[],
        &[
            "-ngl",
            "99",
            "-ctk",
            "q4_0",
            "--chat-template-file",
            "t.jinja",
        ],
    );

    let command = texts(&preview);
    assert!(command.contains(&"-ctk q4_0"), "{command:?}");
    assert!(command.contains(&"--chat-template-file"), "{command:?}");
    assert!(
        !command.contains(&"--jinja"),
        "the saved argument is gone: {command:?}"
    );
    let kv = knob(&preview, "kv.k");
    assert_eq!(kv.value.as_deref(), Some("q4_0"));
    assert_eq!(kv.source, Some(Source::Raw));
    assert!(
        matches!(kv.gate, KnobGate::SetByRaw { .. }),
        "{:?}",
        kv.gate
    );
    assert_eq!(preview.untyped_args, ["--chat-template-file t.jinja"]);
}

#[test]
fn a_rule_that_the_typed_arguments_break_warns_and_the_saved_row_does_not() {
    let case = Case::new();
    let saved = profile_preview(&case.source, "plain", &[]).expect("the saved row");
    assert!(saved.warnings.is_empty(), "{:?}", saved.warnings);

    let preview = case.over(
        "plain",
        &[],
        &["-ngl", "99", "-ctk", "q8_0", "-ctv", "q8_0"],
    );

    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.rule == "R-02"),
        "a block of 32 does not divide a head of 80: {:?}",
        preview.warnings
    );
}

#[test]
fn a_typed_edit_lifts_out_of_the_arguments_that_were_typed() {
    let case = Case::new();
    let typed = ["-ngl", "99", "-ctk", "q8_0", "--jinja", "--no-warmup"];

    let preview = case.over("plain", &[KnobEdit::new("kv.k", "q4_0")], &typed);

    let diff = preview
        .lift_required
        .expect("the edit lifts a raw argument");
    assert_eq!(diff.from, typed, "the diff starts from what was typed");
    assert_eq!(diff.to, ["-ngl", "99", "--jinja", "--no-warmup"]);
    assert_eq!(diff.lifted, ["-ctk q8_0"]);
    assert_eq!(preview.untyped_args, ["--jinja", "--no-warmup"]);
}

#[test]
fn the_catalog_is_not_written_and_the_revision_is_the_files() {
    let case = Case::new();
    let before = std::fs::read(&case.catalog).expect("the catalog");
    let saved = profile_preview(&case.source, "plain", &[]).expect("the saved row");

    let over = case.over("plain", &[], &["--only-this"]);

    assert_eq!(std::fs::read(&case.catalog).expect("the catalog"), before);
    assert_eq!(over.catalog_revision, saved.catalog_revision);
    assert_eq!(over.untyped_args, ["--only-this"]);
}

#[test]
fn a_row_with_an_empty_list_takes_the_typed_arguments_too() {
    let case = Case::new();

    let preview = case.over("bare", &[], &["-ngl", "20"]);

    assert_eq!(
        knob(&preview, "placement.gpu_layers").value.as_deref(),
        Some("20")
    );
    assert!(preview.untyped_args.is_empty());
}

#[test]
fn an_empty_list_is_no_arguments_at_all() {
    let case = Case::new();

    let preview = case.over("plain", &[], &[]);

    assert!(preview.untyped_args.is_empty());
    assert!(!texts(&preview).contains(&"--jinja"));
    assert!(texts(&preview).iter().all(|text| !text.starts_with("-ngl")));
}

/// A PolyStrata row added from its file: it names no `--tokenizer`, which its launch needs.
const POLY: &str = r#"
[backends.polystrata]
kind = "polystrata"
program = @PROGRAM@
runtime_dir = @RUNTIME@

[[models]]
key = "poly"
file = "plain.gguf"
alias = "poly"
purpose = "test"
context = 8192
quant = "backend-defined"
kv = "backend-defined"
backend = "polystrata"
backend_kind = "polystrata"
backend_runtime = "polystrata"
hint = "test"
args = []
"#;

/// A saved row that cannot launch (a PolyStrata row without its tokenizer, as the
/// installed app adds one) is refused as it is, and the typed `--tokenizer` that repairs it
/// previews, so the page can save it. The saved row had no launch, so no id moves.
#[test]
fn typed_arguments_that_repair_a_row_that_cannot_launch_preview() {
    let case = Case::new();
    let original = std::fs::read_to_string(&case.catalog).expect("the catalog");
    let text = original
        + &POLY
            .replace("@PROGRAM@", &toml_path(&case.dir.join("bin/python")))
            .replace("@RUNTIME@", &toml_path(&case.dir.join("runtime")));
    let broken = PreviewSource::new(case.dir.write("poly.toml", text), case.machine);
    assert!(profile_preview(&broken, "poly", &[]).is_err());

    let tokenizer = case.dir.join("tokenizer").display().to_string();
    let args = ["--tokenizer".to_owned(), tokenizer.clone()];
    let preview =
        profile_preview_over(&broken, "poly", &[], Some(&args)).expect("the repair previews");

    assert!(
        texts(&preview)
            .join(" ")
            .contains(&format!("--tokenizer {tokenizer}")),
        "{:?}",
        texts(&preview)
    );
    assert!(preview.identity_change.is_none());
}

/// WIN-215: the page's effective command said `--port 8081` while the engine listened on the
/// gateway's private port with `--metrics --host 127.0.0.1`. The command drawn is the one a start
/// runs (`LaunchPlan::started`).
#[test]
fn the_effective_command_is_the_start_line() {
    let case = Case::new();
    let preview = profile_preview(&case.source, "plain", &[]).expect("the row previews");
    let line = preview
        .effective_args
        .iter()
        .filter(|span| !span.struck)
        .map(|span| span.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let private = crate::inference_gateway::private_port(crate::units::Port::from(18_081))
        .expect("a private port");
    assert!(
        line.ends_with(&format!("--host 127.0.0.1 --port {private}")),
        "{line}"
    );
    assert!(line.contains("--metrics"), "{line}");
    assert!(!line.contains("--port 18081"), "{line}");
}

/// WIN-225: a typed option the adapter owns (the port the engine listens on, the memory, the model file)
/// was shown as the winner while the start dropped it. The preview refuses it in plain words, and
/// the same rule refuses its save.
#[test]
fn an_option_the_launch_sets_itself_is_refused_when_typed() {
    let case = Case::new();
    for typed in [
        &["--threads", "6", "--port", "9999"][..],
        &["-c", "4096"],
        &["--ctx-size=4096"],
        &["-m", "other.gguf"],
    ] {
        let args: Vec<String> = typed.iter().map(ToString::to_string).collect();
        let refused = profile_preview_over(&case.source, "plain", &[], Some(&args));
        let Err(error @ PreviewError::Managed(_)) = refused else {
            panic!("{typed:?} is not refused: {refused:?}");
        };
        assert!(error.to_string().contains("is refused"), "{error}");
        // WIN-272: the window words the refusal itself, from the word and the option it names.
        let raw = error.raw_refusal().expect("a refusal of the product's own");
        assert!(
            ["raw_listen", "raw_memory", "raw_model_file"].contains(&raw.word.word()),
            "{raw:?}"
        );
        assert!(
            typed.iter().any(|arg| arg.starts_with(raw.option.as_str())),
            "{raw:?}"
        );
    }
}

/// The host option is the gateway's public host, the one way to reach the port from the home
/// network: typed in the raw arguments it is accepted, and the engine still listens on the loopback.
#[test]
fn the_host_option_is_accepted_when_typed() {
    let case = Case::new();
    let args: Vec<String> = ["--host", "0.0.0.0"]
        .iter()
        .map(ToString::to_string)
        .collect();
    let preview = profile_preview_over(&case.source, "plain", &[], Some(&args))
        .expect("the host option previews");
    let line = preview
        .effective_args
        .iter()
        .filter(|span| !span.struck)
        .map(|span| span.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(line.contains("--host 127.0.0.1 --port"), "{line}");
}

/// WIN-224: `--gibts-nicht 5` was applied without a check, the model that served was stopped, and
/// the start failed at the engine's argument parser. Where the installed engine's files hold its
/// parser, an option it does not have is refused while it is typed; an option it has passes.
#[test]
fn an_option_the_installed_engine_does_not_know_is_refused_when_typed() {
    let case = Case::new();
    case.dir.write(
        "bin/llama-server",
        b"\0--ctx-size\0--threads\0--jinja\0-ngl\0".as_slice(),
    );
    let typed = |items: &[&str]| -> Vec<String> { items.iter().map(ToString::to_string).collect() };

    let refused = profile_preview_over(
        &case.source,
        "plain",
        &[],
        Some(&typed(&["--gibts-nicht", "5"])),
    );
    let Err(error @ PreviewError::UnknownOption { .. }) = refused else {
        panic!("an unknown option is not refused: {refused:?}");
    };
    assert!(
        error.to_string().contains("`--gibts-nicht` was refused"),
        "{error}"
    );
    let raw = error.raw_refusal().expect("a refusal of the product's own");
    assert_eq!(
        (raw.word.word(), raw.option.as_str()),
        ("raw_unknown_option", "--gibts-nicht")
    );

    let known = profile_preview_over(
        &case.source,
        "plain",
        &[],
        Some(&typed(&["--threads", "6"])),
    );
    assert!(known.is_ok(), "{known:?}");
}

#[test]
fn an_unknown_model_is_the_previews_refusal_with_or_without_arguments() {
    let case = Case::new();
    let args = ["-x".to_owned()];

    let refused = profile_preview_over(&case.source, "nope", &[], Some(&args));

    assert!(matches!(refused, Err(PreviewError::UnknownModel { model }) if model == "nope"));
}

// --- the preview over arguments is the preview of the row once they are saved ----------------------

/// What the preview says of the launch itself. The revision names the text the answer was made from
/// and the identity change is measured against what is saved, so those two differ by design
/// between a row not yet saved and one that is.
fn launch_of(mut preview: ProfilePreview) -> ProfilePreview {
    preview.catalog_revision.clear();
    preview.identity_change = None;
    preview
}

/// The rows, the raw arguments typed over them and the typed edits staged beside them. The
/// arguments conflict with each other (`-ngl` twice; what the adapter
/// owns, `-c`, `--port`, `-m`, is refused when typed, WIN-225), carry characters a text format treats specially (quotes, `=`, braces, a
/// backslash, a space), or are empty.
fn typed_cases() -> Vec<(&'static str, Vec<&'static str>, Vec<KnobEdit>)> {
    vec![
        ("plain", vec!["-ngl", "20", "-ngl", "99"], vec![]),
        (
            "plain",
            vec!["-ngl", "99", "--threads", "1", "--jinja"],
            vec![],
        ),
        ("plain", vec!["-t", "4", "-ngl", "99"], vec![]),
        (
            "plain",
            vec![
                "--chat-template-kwargs",
                r#"{"enable_thinking": false, "k": "a=b"}"#,
                r#"--alias=say "hi" \ there"#,
            ],
            vec![],
        ),
        ("plain", vec!["-ctk", "q8_0", "-ctv", "q8_0"], vec![]),
        (
            "plain",
            vec!["-ctk", "q8_0", "--threads", "1"],
            vec![KnobEdit::new("kv.k", "q4_0")],
        ),
        ("plain", vec![], vec![KnobEdit::new("kv.k", "q4_0")]),
        ("plain", vec![], vec![]),
        ("bare", vec!["-ngl", "20", "--threads", "1"], vec![]),
        ("bare", vec![], vec![]),
    ]
}

#[test]
fn the_preview_over_typed_arguments_is_the_preview_after_saving_them() {
    let case = Case::new();
    for (model, args, edits) in typed_cases() {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let context = format!("{model} over {args:?} with {edits:?}");

        let over = profile_preview_over(&case.source, model, &edits, Some(&args))
            .unwrap_or_else(|error| panic!("{context}: {error}"));
        let saved = profile_preview(&case.saved_with(model, &args), model, &edits)
            .unwrap_or_else(|error| panic!("{context} (saved): {error}"));

        assert_eq!(launch_of(over), launch_of(saved), "{context}");
    }
}

#[test]
fn the_table_has_a_conflict_a_lift_and_a_warning_to_compare() {
    // The comparison above is not vacuous: the cases carry what it is about.
    let case = Case::new();
    let over = |model: &str, args: &[&str], edits: &[KnobEdit]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        profile_preview_over(&case.source, model, edits, Some(&args)).expect("the row previews")
    };

    let conflict = over("plain", &["-ngl", "20", "-ngl", "99"], &[]);
    let struck: Vec<&str> = conflict
        .effective_args
        .iter()
        .filter(|span| span.struck)
        .map(|span| span.text.as_str())
        .collect();
    assert!(
        !struck.is_empty() || conflict.precedence.iter().any(|row| !row.counts),
        "a raw -ngl stated twice: one of them is overridden: {conflict:?}"
    );

    let lift = over(
        "plain",
        &["-ctk", "q8_0", "--threads", "1"],
        &[KnobEdit::new("kv.k", "q4_0")],
    );
    assert!(lift.lift_required.is_some(), "{lift:?}");

    let rule = over("plain", &["-ctk", "q8_0", "-ctv", "q8_0"], &[]);
    assert!(
        rule.warnings.iter().any(|warning| warning.rule == "R-02"),
        "{:?}",
        rule.warnings
    );
}

// --- the arguments have a size -----------------------------------------------------------------------

#[test]
fn as_many_arguments_as_the_cap_allows_preview() {
    let case = Case::new();
    let args = vec!["-x".to_owned(); MAX_ARGS];

    let preview = profile_preview_over(&case.source, "plain", &[], Some(&args))
        .expect("the most a preview takes is taken");

    assert_eq!(
        preview.untyped_args.len(),
        MAX_ARGS,
        "every token is read, as written"
    );
}

#[test]
fn more_arguments_than_the_cap_are_refused_in_words() {
    let case = Case::new();
    let before = std::fs::read(&case.catalog).expect("the catalog");
    let args = vec!["-x".to_owned(); MAX_ARGS + 1];

    let refused = profile_preview_over(&case.source, "plain", &[], Some(&args));

    let Err(error @ PreviewError::TooManyArguments { count, max }) = refused else {
        panic!("not refused for its count: {refused:?}");
    };
    assert_eq!((count, max), (MAX_ARGS + 1, MAX_ARGS));
    assert!(
        error
            .to_string()
            .contains("1025 raw arguments are too many"),
        "{error}"
    );
    assert_eq!(std::fs::read(&case.catalog).expect("the catalog"), before);
}

#[test]
fn as_many_bytes_as_the_cap_allows_preview() {
    let case = Case::new();
    let args = vec!["x".repeat(MAX_ARGS_BYTES)];

    profile_preview_over(&case.source, "plain", &[], Some(&args))
        .expect("the most a preview takes is taken");
}

#[test]
fn more_bytes_than_the_cap_are_refused_whether_in_one_token_or_in_many() {
    let case = Case::new();
    let one = vec!["x".repeat(MAX_ARGS_BYTES + 1)];
    let many = vec!["y".repeat(MAX_ARGS_BYTES / 2 + 1); 2];

    for args in [one, many] {
        let refused = profile_preview_over(&case.source, "plain", &[], Some(&args));

        let Err(error @ PreviewError::ArgumentsTooLong { bytes, max }) = refused else {
            panic!("not refused for its size: {refused:?}");
        };
        assert_eq!(max, MAX_ARGS_BYTES);
        assert!(bytes > MAX_ARGS_BYTES, "{bytes}");
        assert!(
            error.to_string().contains("bytes, too long to preview"),
            "{error}"
        );
    }
}

#[test]
fn the_cap_is_checked_before_the_catalog_is_read() {
    // A catalog that is not there would be a `Catalog` error: the size is refused first, so a paste
    // costs no read, no parse and no scan.
    let missing = TempDir::new("desktop-preview-args-missing");
    let source = PreviewSource::new(missing.join("nothing.toml"), MachineMemory::default());
    let args = vec!["-x".to_owned(); MAX_ARGS + 1];

    let refused = profile_preview_over(&source, "plain", &[], Some(&args));

    assert!(
        matches!(refused, Err(PreviewError::TooManyArguments { .. })),
        "{refused:?}"
    );
}
